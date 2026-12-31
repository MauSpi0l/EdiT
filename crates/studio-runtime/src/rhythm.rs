//! Offline edit suggestions. Only explicit editorial actions touch the journal.
use crate::{
    audio_intelligence, sequence_audio,
    studio_tools::{parse_srt, Cue},
    *,
};
use douno_core::Rational;

#[path = "rhythm_adaptive.rs"]
pub mod adaptive;
#[path = "rhythm_director.rs"]
pub mod director;

pub enum Review {
    Speech(Vec<Cue>),
    Hits(Vec<(u64, f64)>),
}
pub fn speech_dir() -> Result<PathBuf> {
    Ok(env::current_exe()?
        .parent()
        .ok_or("Falta instalación")?
        .join("speech"))
}
pub struct Speech<'a> {
    pub language: &'a str,
    pub vocabulary: &'a str,
    pub quick: bool,
}

/// Proveedor opcional de voz: artefacto aparte, nunca en el repo ni
/// en el camino crítico. Base multilingüe (español) fijado por hash.
pub fn proveedor_voz(quick: bool) -> (&'static str, &'static str, u64) {
    if quick {
        ("ggml-tiny.bin", "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21", 75)
    } else {
        ("ggml-base.bin", "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe", 142)
    }
}

/// WAV float32 estéreo 48 kHz del editor -> WAV PCM16 mono 16 kHz
/// (downmix y diezmado 3:1 con media móvil, acotado en memoria).
pub fn convertir_voz_16k(entrada: &Path, salida: &Path) -> Result<()> {
    use std::io::{Read as _, Write as _};
    let mut f = std::io::BufReader::new(fs::File::open(entrada)?);
    let mut cab = [0u8; 12];
    f.read_exact(&mut cab)?;
    if &cab[0..4] != b"RIFF" || &cab[8..12] != b"WAVE" {
        return Err(err("Voz: la mezcla no es WAV del editor"));
    }
    let mut datos: Option<(u64, u64)> = None; // (desplazamiento, bytes)
    let mut pos = 12u64;
    let mut formato_ok = false;
    loop {
        let mut ch = [0u8; 8];
        if f.read_exact(&mut ch).is_err() { break; }
        let len = u32::from_le_bytes(ch[4..8].try_into().unwrap()) as u64;
        pos += 8;
        if &ch[0..4] == b"fmt " {
            let mut fmt = vec![0u8; len as usize];
            f.read_exact(&mut fmt)?;
            formato_ok = len >= 16
                && u16::from_le_bytes(fmt[0..2].try_into().unwrap()) == 3
                && u16::from_le_bytes(fmt[2..4].try_into().unwrap()) == 2
                && u32::from_le_bytes(fmt[4..8].try_into().unwrap()) == 48000;
            pos += len + (len & 1);
            if len & 1 == 1 { f.read_exact(&mut [0u8; 1])?; }
        } else if &ch[0..4] == b"data" {
            datos = Some((pos, len));
            break;
        } else {
            use std::io::Seek as _;
            f.seek(std::io::SeekFrom::Current((len + (len & 1)) as i64))?;
            pos += len + (len & 1);
        }
    }
    let (_, bytes) = datos.ok_or_else(|| err("Voz: WAV sin datos"))?;
    if !formato_ok || bytes % 8 != 0 {
        return Err(err("Voz: se esperaba mezcla float32 estéreo 48 kHz"));
    }
    let cuadros = bytes / 8;
    let salida_cuadros = cuadros / 3;
    let mut w = std::io::BufWriter::new(fs::File::create(salida)?);
    let data_len = (salida_cuadros * 2) as u32;
    w.write_all(b"RIFF")?;
    w.write_all(&(36 + data_len).to_le_bytes())?;
    w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&16000u32.to_le_bytes())?;
    w.write_all(&32000u32.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_len.to_le_bytes())?;
    let mut bloque = vec![0u8; 8 * 3 * 1024];
    let mut restantes = salida_cuadros;
    while restantes > 0 {
        let n = restantes.min(1024) as usize;
        f.read_exact(&mut bloque[..n * 24])?;
        for i in 0..n {
            let mut suma = 0f32;
            for k in 0..3 {
                let o = (i * 3 + k) * 8;
                let l = f32::from_le_bytes(bloque[o..o + 4].try_into().unwrap());
                let r = f32::from_le_bytes(bloque[o + 4..o + 8].try_into().unwrap());
                suma += (l + r) * 0.5;
            }
            let v = (suma / 3.0).clamp(-1.0, 1.0);
            w.write_all(&((v * 32767.0) as i16).to_le_bytes())?;
        }
        restantes -= n as u64;
    }
    w.flush()?;
    Ok(())
}

fn transcribe(
    dir: &Path,
    wav: &Path,
    temp: &Path,
    options: Speech,
    fps: Rational,
    start: u64,
    end: u64,
    r: &Runner,
) -> Result<Vec<Cue>> {
    let exe = dir.join(format!("whisper-cli{}", env::consts::EXE_SUFFIX));
    let lang = options.language;
    if options.vocabulary.len() > 512 || options.vocabulary.chars().any(char::is_control) {
        return Err("Acorta el vocabulario a una línea breve".into());
    }
    let (name, digest, _mib) = proveedor_voz(options.quick);
    let model = dir.join(name);
    if !regular(&exe) || !regular(&model) || hash(&model)? != digest {
        return Err("Instala el paquete de voz local de Studio".into());
    }
    if !matches!(lang, "es" | "en" | "auto") {
        return Err("Idioma inválido".into());
    }
    // Conversión propia: la mezcla del editor (float32 estéreo
    // 48 kHz) pasa a mono PCM16 16 kHz sin FFmpeg en esta ruta.
    convertir_voz_16k(wav, &temp.join("voz.wav"))?;
    r.run(
        &strpath(&exe)?,
        &ss(&[
            "-ng",
            "-t",
            "4",
            "-l",
            lang,
            "-m",
            &strpath(&model)?,
            "-f",
            "voz.wav",
            "-of",
            "voz",
            "-osrt",
            "-ml",
            "48",
            "-sow",
            "--prompt",
            options.vocabulary,
        ]),
        Some(temp),
    )
    .map_err(|_| err("No se pudo transcribir la selección"))?;
    let path = temp.join("voz.srt");
    if fs::metadata(&path)?.len() > 1048576 {
        return Err("Demasiado texto".into());
    }
    let mut cues = parse_srt(&fs::read_to_string(path)?, fps)?;
    for c in &mut cues {
        c.start += start as i64;
        c.end = (c.end + start as i64).min(end as i64);
    }
    cues.retain(|c| c.start < c.end);
    if cues.is_empty() {
        return Err("No se detectó diálogo en el intervalo".into());
    }
    Ok(cues)
}
pub fn review(
    j: &Path,
    cache: &Path,
    start: u64,
    end: u64,
    mix: &sequence_audio::Mix,
    lang: Option<Speech>,
    r: &Runner,
) -> Result<Review> {
    if mix.es_51() {
        return Err("Revisión de ritmo/voz es estéreo; con master_layout 5.1 analiza una mezcla estéreo".into());
    }
    let v = commands::view(j)?;
    let fps = v.document.sequence.profile.fps;
    let (first, count) = editorial::audio_range(&v.document, start, end)?;
    let limit = 600;
    if count > limit * 48000 || count < 2048 {
        return Err(format!("Selecciona entre 0.05 y {limit} segundos").into());
    }
    let temp = Temp::new(&env::temp_dir())?;
    let blocks = cache.with_extension("mix-blocks");
    let result = if let Some(language) = lang {
        let wav = temp.0.join("mix.wav");
        sequence_audio::render_wav(j, &wav, cache, first, count, mix, r, 2048, &blocks, 256)?;
        Review::Speech(transcribe(
            &speech_dir()?,
            &wav,
            &temp.0,
            language,
            fps,
            start,
            end,
            r,
        )?)
    } else {
        let raw = temp.0.join("mix.raw");
        let report = sequence_audio::render_cached(
            j, &raw, cache, first, count, mix, r, 2048, &blocks, 256,
        )?;
        if sequence_audio::output_sha256(&report) != Some(hash(&raw)?.as_str()) {
            return Err("La mezcla cambió".into());
        }
        let samples = audio_intelligence::load_pcm_budgeted(&raw, r, limit * 48000)?;
        Review::Hits(hits(&samples, fps, start, end, r)?)
    };
    r.check()?;
    let current = commands::view(j)?.status;
    if current.revision != v.status.revision || current.document_sha256 != v.status.document_sha256
    {
        return Err("El montaje cambió. Repite el análisis".into());
    }
    Ok(result)
}

// Positive log spectral flux. Compare both sides of each peak against the
// local median and deviation. Independent channels preserve anti-phase hits.
fn hits(
    x: &[[f32; 2]],
    fps: Rational,
    start: u64,
    end: u64,
    r: &Runner,
) -> Result<Vec<(u64, f64)>> {
    const N: usize = 2048;
    const H: usize = 512;
    let mut previous = [[0.; N / 2]; 2];
    let mut flux = vec![];
    let window: [f64; N] =
        std::array::from_fn(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / N as f64).cos());
    for block in x.windows(N).step_by(H) {
        r.check()?;
        let mut sum = 0.;
        for ch in 0..2 {
            let mut re = std::array::from_fn(|i| block[i][ch] as f64 * window[i]);
            let mut im = [0.; N];
            audio_intelligence::fft(&mut re, &mut im);
            for k in 2..640 {
                let now = (re[k].hypot(im[k])).ln_1p();
                sum += (now - previous[ch][k]).max(0.);
                previous[ch][k] = now;
            }
        }
        flux.push(sum);
    }
    let mut out: Vec<(u64, f64)> = vec![];
    for i in 2..flux.len().saturating_sub(2) {
        let p = flux[i];
        if p < 1. || p <= flux[i - 1] || p < flux[i + 1] {
            continue;
        }
        let mut local = flux[i.saturating_sub(24)..(i + 25).min(flux.len())].to_vec();
        local.sort_by(f64::total_cmp);
        let mid = local[local.len() / 2];
        for f in &mut local {
            *f = (*f - mid).abs()
        }
        local.sort_by(f64::total_cmp);
        let score = (p - mid) / (1. + local[local.len() / 2]);
        if score < 2. {
            continue;
        }
        let den = 48000 * u64::from(fps.den);
        let frame = start + (((i * H + N / 2) as u64) * u64::from(fps.num) + den / 2) / den;
        if frame >= end {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if (frame - last.0) * 10 * u64::from(fps.den) < u64::from(fps.num) {
                if score > last.1 {
                    *last = (frame, score)
                }
                continue;
            }
        }
        out.push((frame, score));
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn e31_impulses() {
        let mut x = vec![[0.; 2]; 96000];
        let fps = Rational {
            num: 30000,
            den: 1001,
        };
        let r = Runner::default();
        assert!(hits(&x, fps, 100, 160, &r).unwrap().is_empty());
        for i in [24000, 48000, 72000] {
            x[i] = [0.8, -0.8];
        }
        let marks = hits(&x, fps, 100, 160, &r).unwrap();
        assert_eq!(marks.len(), 3);
        for (m, n) in marks.iter().zip([115, 130, 145]) {
            assert!(m.0.abs_diff(n) <= 1);
        }
    }
    #[test]
    #[ignore = "requires packaged multilingual model and whisper.cpp JFK fixture"]
    fn e32_real_voice() {
        let tmp = Temp::new(&env::temp_dir()).unwrap();
        let cues = transcribe(
            &speech_dir().unwrap(),
            Path::new(&env::var("JFK_WAV").unwrap()),
            &tmp.0,
            Speech {
                language: "en",
                vocabulary: "",
                quick: true,
            },
            Rational { num: 30, den: 1 },
            120,
            450,
            &Runner::default(),
        )
        .unwrap();
        eprintln!("{cues:?}");
        assert!(cues.iter().all(|c| c.start >= 120 && c.end <= 450));
        assert!(cues
            .iter()
            .any(|c| c.text.to_lowercase().contains("country")));
    }
    #[test]
    #[ignore = "requires es_MX ald medium speaker_0 WAV and base model"]
    fn e32_spanish() {
        for vocabulary in ["", "Arcoíris, arco iris, gotas, refracción."] {
            let tmp = Temp::new(&env::temp_dir()).unwrap();
            let cues = transcribe(
                &speech_dir().unwrap(),
                Path::new(&env::var("ES_WAV").unwrap()),
                &tmp.0,
                Speech {
                    language: "es",
                    vocabulary,
                    quick: false,
                },
                Rational { num: 30, den: 1 },
                0,
                630,
                &Runner::default(),
            )
            .unwrap();
            let text = cues
                .iter()
                .map(|c| c.text.to_lowercase())
                .collect::<Vec<_>>()
                .join(" ");
            eprintln!("{text}");
            assert!(text.contains("fenómeno"));
            if !vocabulary.is_empty() {
                assert!(text.contains("arco iris") || text.contains("arcoíris"))
            }
        }
    }
}

/// Learn one cut threshold from explicit examples. Balance both classes,
/// preferring fewer false alarms on ties. This is local calibration only.
pub fn calibrate(labels: &[(f64, bool)]) -> Option<f64> {
    let yes = labels.iter().filter(|p| p.1).count();
    let no = labels.len() - yes;
    if yes == 0 || no == 0 {
        return None;
    }
    let mut best = (usize::MAX, 0.);
    for &(t, _) in labels {
        let mut loss = 0;
        for &(score, want) in labels {
            if (score >= t) != want {
                loss += if want { no } else { yes };
            }
        }
        if loss < best.0 || loss == best.0 && t > best.1 {
            best = (loss, t)
        }
    }
    Some(best.1)
}

pub fn split(cues: &mut Vec<Cue>, index: usize, at: i64) -> Result<()> {
    let c = cues.get(index).ok_or("Selecciona una frase")?;
    if cues.len() >= 4096 || at.saturating_sub(c.start) < 3 || c.end.saturating_sub(at) < 3 {
        return Err("Deja al menos tres cuadros a cada lado".into());
    }
    let words: Vec<_> = c.text.split_whitespace().collect();
    if words.len() < 2 {
        return Err("Se necesitan dos palabras".into());
    }
    let n =
        ((at - c.start) as f64 / (c.end - c.start) as f64 * words.len() as f64).round() as usize;
    let (l, r) = words.split_at(n.clamp(1, words.len() - 1));
    let right = Cue {
        start: at,
        end: c.end,
        text: r.join(" "),
    };
    let left = l.join(" ");
    cues[index].end = at;
    cues[index].text = left;
    cues.insert(index + 1, right);
    Ok(())
}
pub fn srt(cues: &[Cue], fps: Rational, shift: i64, frames: i64) -> Result<String> {
    crate::timebase::Clock::new(fps)?;
    let stamp = |frame: i64| {
        let ms = (frame as i128 * 1000 * fps.den as i128 + fps.num as i128 / 2) / fps.num as i128;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3600000,
            ms / 60000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    };
    let mut result = String::new();
    let mut last = 0;
    for (i, c) in cues.iter().enumerate() {
        let a = c.start.checked_add(shift).ok_or("Desfase inválido")?;
        let b = c.end.checked_add(shift).ok_or("Desfase inválido")?;
        if a < last || a >= b || b > frames || c.text.contains(['\n', '\r']) {
            return Err(format!("Revisa el texto y los tiempos de la frase {}", i + 1).into());
        }
        result.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            stamp(a),
            stamp(b),
            c.text.trim()
        ));
        last = b;
    }
    parse_srt(&result, fps)?;
    Ok(result)
}

#[test]
fn e33_calibration() {
    assert_eq!(calibrate(&[(4., true)]), None);
    assert_eq!(
        calibrate(&[(7., true), (5., true), (4., false), (3., false)]),
        Some(5.)
    );
}
#[test]
fn e33_split_roundtrip() {
    let mut c = vec![Cue {
        start: 10,
        end: 70,
        text: "Una canción más".into(),
    }];
    assert!(split(&mut c, 0, 11).is_err());
    split(&mut c, 0, 50).unwrap();
    let fps = Rational {
        num: 30000,
        den: 1001,
    };
    let v = parse_srt(&srt(&c, fps, 4, 100).unwrap(), fps).unwrap();
    assert_eq!(
        (v[0].start, v[1].start, v[1].text.as_str()),
        (14, 54, "más")
    );
    assert!(srt(&c, fps, -20, 100).is_err());
}

#[test]
fn voz_16k_sin_ffmpeg_y_proveedor_base() {
    assert_eq!(proveedor_voz(false).0, "ggml-base.bin");
    assert_eq!(proveedor_voz(false).2, 142);
    let dir = std::env::temp_dir().join(format!("edit-voz16k-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let entrada = dir.join("mezcla.wav");
    let mut bytes = Vec::new();
    let cuadros = 4800u32;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(48 + cuadros * 8).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&48000u32.to_le_bytes());
    bytes.extend_from_slice(&384000u32.to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"fact");
    bytes.extend_from_slice(&4u32.to_le_bytes());
    bytes.extend_from_slice(&cuadros.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(cuadros * 8).to_le_bytes());
    for _ in 0..cuadros {
        bytes.extend_from_slice(&0.5f32.to_le_bytes());
        bytes.extend_from_slice(&0.5f32.to_le_bytes());
    }
    fs::write(&entrada, bytes).unwrap();
    let salida = dir.join("voz.wav");
    convertir_voz_16k(&entrada, &salida).unwrap();
    let out = fs::read(&salida).unwrap();
    assert_eq!(out.len(), 44 + 1600 * 2);
    assert_eq!(i16::from_le_bytes(out[44..46].try_into().unwrap()), 16383);
    let _ = fs::remove_dir_all(&dir);
}
