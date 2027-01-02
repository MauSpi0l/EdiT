//! CMX picture lists. Source timecode origin is media zero, in sequence frames.
use super::*;
use douno_core::project_v2::{Role, Source};
use douno_linear_render::dissolve::Kind;
#[derive(Clone, Copy)]
struct Rate(u64, u64);
impl Rate {
    fn tc(self, f: u64) -> Result<String> {
        let Self(n, d) = self;
        let ten = n * 600 - 9 * d;
        if f >= ten * 144 {
            return Err("CMX supera 24 horas".into());
        }
        let v = f + 9 * d * (f / ten) + d * ((f % ten).saturating_sub(d) / (60 * n - d));
        Ok(format!(
            "{:02}:{:02}:{:02}{}{:02}",
            v / n / 3600,
            v / n / 60 % 60,
            v / n % 60,
            if d == 0 { ':' } else { ';' },
            v % n
        ))
    }
}
pub fn export(v: &commands::View, path: &Path) -> Result<()> {
    let s = &v.document.sequence;
    s.validate()?;
    let fps = s.profile.fps;
    let (num, den) = (fps.num as u64, fps.den as u64);
    let rate = match (num, den) {
        (30000, 1001) => Rate(30, 2),
        (60000, 1001) => Rate(60, 4),
        (24000, 1001) => Rate(24, 0),
        (24 | 25 | 30 | 50 | 60, 1) => Rate(num, 0),
        _ => return Err("Frecuencia CMX no admitida".into()),
    };
    let cuts = transitions::cuts(&v.document)?;
    let mut warnings=vec!["Solo vídeo. Se omiten audio, títulos, efectos, automatización y composición. Origen de fuente 00:00:00:00. Las disoluciones pierden su curva.".to_owned()];
    let mut reels = std::collections::BTreeMap::new();
    let mut tracks = vec![];
    let mut files = vec![];
    for t in s
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video && !t.items.is_empty())
    {
        let index = tracks.len() + 1;
        let mut text = format!(
            "TITLE: EDIT V{index}\r\nFCM: {}DROP FRAME\r\n\r\n",
            if rate.1 == 0 { "NON-" } else { "" }
        );
        let mut prev = None;
        for (j, item) in t.items.iter().enumerate() {
            if j >= 999 {
                return Err("CMX permite 999 eventos por lista".into());
            }
            let Source::Media(hash) = &item.source else {
                return Err("Aplana las secuencias antes de exportar CMX".into());
            };
            let reel = format!("R{:07}", reels.len() + 1);
            let reel = reels.entry(hash.clone()).or_insert(reel);
            let start = u64::try_from(item.timeline.start.ticks)?;
            let end = u64::try_from(item.timeline.end_exclusive.ticks)?;
            let ticks = u64::try_from(item.source_range.start.ticks)?;
            let divisor = 48000 * den;
            let raw = ticks.checked_mul(num).ok_or("Desbordamiento de tiempo")?;
            let src = raw / divisor + u64::from(raw % divisor >= divisor / 2);
            if raw % divisor != 0 {
                warnings.push(format!(
                    "{} · entrada redondeada al frame más próximo",
                    item.id
                ));
            }
            let dissolve = |i: usize| {
                cuts.get(&t.items[i].id)
                    .filter(|corte| corte.spec.kind == Kind::Dissolve && corte.spec.duration <= 999)
            };
            let mut op = "C    ".to_string();
            let mut pre = 0;
            if j > 0 {
                if let Some(corte) = dissolve(j - 1) {
                    pre = corte.spec.handles().1;
                    let (old, tc, at) = prev.take().ok_or("Falta evento saliente")?;
                    text += &format!("{:03}  {old} V     C        {tc} {tc} {at} {at}\r\n", j + 1);
                    op = format!("D {:03}", corte.spec.duration);
                }
            }
            if cuts.contains_key(&item.id) && dissolve(j).is_none() {
                warnings.push(format!("{} · transición convertida a corte", item.id));
            }
            let tail = dissolve(j).map_or(0, |corte| corte.spec.handles().1);
            let a = rate.tc(src.checked_sub(pre).ok_or("Falta margen de entrada")?)?;
            let b = rate.tc(src + end - start - tail)?;
            let c = rate.tc(start - pre)?;
            let d = rate.tc(end - tail)?;
            text += &format!(
                "{:03}  {reel} V     {op}    {a} {b} {c} {d}\r\n* FROM CLIP NAME: {hash}\r\n\r\n",
                j + 1
            );
            prev = Some((reel.clone(), b, d));
        }
        tracks.push(&t.id);
        files.push((
            if index == 1 {
                path.to_owned()
            } else {
                path.with_extension(format!("V{index}.edl"))
            },
            text.into_bytes(),
        ));
    }
    if tracks.is_empty() {
        return Err("No hay pistas de vídeo".into());
    }
    files.push((path.with_extension("edl.json"),serde_json::to_vec_pretty(&json!({"revision":v.status.revision,"tracks":tracks,"sha256_to_reel":reels,"warnings":warnings,"fps":[num,den]}))?));
    let tmp = Temp::new(parent(path))?;
    for (i, (_, bytes)) in files.iter().enumerate() {
        let mut file = File::create(tmp.0.join(i.to_string()))?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    for (i, (dest, _)) in files.iter().enumerate() {
        if let Err(e) = fs::hard_link(tmp.0.join(i.to_string()), dest) {
            for (old, _) in &files[..i] {
                let _ = fs::remove_file(old);
            }
            return Err(e.into());
        }
    }
    Ok(())
}
#[test]
fn drop_frame_round_trip() {
    for Rate(n, d) in [Rate(30, 2), Rate(60, 4), Rate(24, 0)] {
        let rate = Rate(n, d);
        let ten = 600 * n - 9 * d;
        for f in
            (0..ten * 144)
                .step_by(977)
                .chain([0, n * 60 - 1, n * 60, ten - 1, ten, ten * 144 - 1])
        {
            let tc = rate.tc(f).unwrap();
            let p: Vec<u64> = tc.split([':', ';']).map(|x| x.parse().unwrap()).collect();
            let m = p[0] * 60 + p[1];
            assert_eq!(((m * 60 + p[2]) * n + p[3]) - d * (m - m / 10), f);
            if m % 10 != 0 && p[2] == 0 {
                assert!(p[3] >= d)
            }
        }
        assert!(rate.tc(ten * 144).is_err());
    }
    assert_eq!(Rate(30, 2).tc(1800).unwrap(), "00:01:00;02");
}
