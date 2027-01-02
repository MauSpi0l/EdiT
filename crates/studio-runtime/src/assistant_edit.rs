//! Frame-accurate rough cuts and verified batch ingestion.
use crate::{
    commands::{Action, Edit, View},
    media_ingestion as media,
    studio_tools::Cue,
    *,
};
use std::collections::BTreeSet;

pub fn batch(
    j: &Path,
    revision: u64,
    files: &[PathBuf],
    still: u64,
    r: &Runner,
) -> Result<(View, usize)> {
    batch_with_color(j, revision, files, still, r, false).map(|(v, keys)| (v, keys.len()))
}

/// Keep source order for the first edit. One reversible registration for the entire batch.
pub fn batch_with_color(j:&Path, revision:u64, files:&[PathBuf], still:u64, r:&Runner, assume_709:bool) -> Result<(View,Vec<String>)> {
    if files.is_empty() || files.len() > 32 {
        return Err(err("Elige de uno a 32 archivos"));
    }
    let before = commands::view(j)?;
    if before.status.revision != revision {
        return Err(err("Recarga el montaje antes de importar"));
    }
    let mut seen: BTreeSet<_> = before.document.sequence.assets.keys().cloned().collect();
    let mut ops = vec![];
    for path in files {
        r.check()?;
        let kind = media::kind_for(path).ok_or("Elige videos, fotografías o audios compatibles")?;
        let m = media::prepare_with_color(j, path, kind, still, None, r, assume_709).map_err(|e| {
            err(format!(
                "{} · {e}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ))
        })?;
        if seen.insert(m.media_sha256.clone()) {
            ops.push(Edit::RegisterMedia { media: m })
        }
    }
    let keys = ops.iter().filter_map(|op| match op {
        Edit::RegisterMedia { media } => Some(media.media_sha256.clone()),
        _ => None,
    }).collect::<Vec<_>>();
    if keys.is_empty() {
        return Ok((before, keys));
    }
    r.check()?;
    commands::commit(
        j,
        commands::Request {
            expected_revision: revision,
            request_id: format!("import-{revision}"),
            change: Action::Edit { ops },
        },
    )?;
    Ok((commands::view(j)?, keys))
}

// Peak in either channel, per exact frame. Keep padding on both edges.
pub fn quiet(peaks: &[f32], start: i64, db: i32, min: usize, pad: usize) -> Vec<[i64; 2]> {
    let ceiling = 10f32.powf(db.clamp(-80, -12) as f32 / 20.);
    let mut begin = 0;
    let mut ranges = vec![];
    for i in 0..=peaks.len() {
        if i < peaks.len() && peaks[i] < ceiling {
            continue;
        }
        let len = i - begin;
        if len >= min && len > pad.saturating_mul(2) {
            ranges.push([start + (begin + pad) as i64, start + (i - pad) as i64]);
        }
        begin = i + 1;
    }
    ranges
}
pub fn levels(
    j: &Path,
    cache: &Path,
    mix: &sequence_audio::Mix,
    a: u64,
    b: u64,
    r: &Runner,
) -> Result<Vec<f32>> {
    let v = commands::view(j)?;
    let (first, count) = editorial::audio_range(&v.document, a, b)?;
    if !(2048..=30 * 48000).contains(&count) {
        return Err(err("Selecciona de 0.05 a 30 segundos"));
    }
    let clock = timebase::Clock::new(v.document.sequence.profile.fps)?;
    let scratch = Temp::new(&env::temp_dir())?;
    let raw = scratch.0.join("energy.raw");
    let report = sequence_audio::render_cached(
        j,
        &raw,
        cache,
        first,
        count,
        mix,
        r,
        2048,
        &cache.with_extension("mix-blocks"),
        256,
    )?;
    if sequence_audio::output_sha256(&report) != Some(hash(&raw)?.as_str()) {
        return Err(err("Cambió la mezcla"));
    }
    // Niveles por frame sobre todos los canales del layout (en 5.1
    // el pico puede venir de C/LFE/surrounds, no solo de L/R).
    let channels = report["channels"].as_u64().unwrap_or(2) as usize;
    let bytes = fs::read(&raw)?;
    if bytes.len() != count as usize * channels * 4 {
        return Err(err("Intervalo incompleto"));
    }
    let pcm: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect();
    let mut peaks = Vec::new();
    for f in a..b {
        let l = (clock.boundary(f)? - first) as usize * channels;
        let h = (clock.boundary(f + 1)? - first) as usize * channels;
        peaks.push(pcm[l..h].iter().fold(0f32, |m, v| m.max(v.abs())));
    }
    Ok(peaks)
}
pub fn audition(
    j: &Path,
    cache: &Path,
    mix: &sequence_audio::Mix,
    a: u64,
    b: u64,
    r: &Runner,
) -> Result<()> {
    let v = commands::view(j)?;
    let (first, count) = editorial::audio_range(&v.document, a, b)?;
    if count > 30 * 48000 {
        return Err(err("Escucha hasta 30 segundos por selección"));
    }
    let tmp = Temp::new(&env::temp_dir())?;
    let wav = tmp.0.join("review.wav");
    sequence_audio::render_wav(
        j,
        &wav,
        cache,
        first,
        count,
        mix,
        r,
        2048,
        &cache.with_extension("mix-blocks"),
        256,
    )?;
    let player = env::var_os("DOUNO_FFMPEG")
        .map(|x| PathBuf::from(x).with_file_name(format!("ffplay{}", env::consts::EXE_SUFFIX)))
        .unwrap_or_else(|| PathBuf::from("ffplay"));
    r.run(
        &strpath(&player)?,
        &ss(&[
            "-nodisp",
            "-autoexit",
            "-loglevel",
            "error",
            "-i",
            &strpath(&wav)?,
        ]),
        None,
    )
    .map_err(|_| err("Verifica la salida de audio y el reproductor FFplay de la instalación"))?;
    Ok(())
}
/// Native audition of the same revision-bound float32 mix as the export path.
/// Reuses the existing cache, and streams the verified raw file through CPAL.
#[cfg(feature="native-audio")]
pub fn audition_native(
    j:&Path,cache:&Path,mix:&sequence_audio::Mix,a:u64,b:u64,r:&Runner,
    meter:Arc<crate::audio_meter::Meter>,
)->Result<()> {
    let result=(||->Result<()>{
        let v=commands::view(j)?;
        let (first,count)=editorial::audio_range(&v.document,a,b)?;
        if count>crate::audio_loudness::LIVE_MAX{return Err(err("Escucha fuera del límite de secuencia"))}
        let tmp=Temp::new(&env::temp_dir())?;
        let raw=tmp.0.join("review.raw");
        let mut timeline=crate::audio_graph::MeterTimeline::default();
        let report=sequence_audio::render_cached_metered(j,&raw,cache,first,count,mix,r,2048,&cache.with_extension("mix-blocks"),256,(count<=30*48000).then_some(&mut timeline))?;
        if sequence_audio::output_sha256(&report)!=Some(hash(&raw)?.as_str()){return Err(err("Cambió la mezcla"))}
        let names=|key:&str|report["mix"][key].as_array().into_iter().flatten().map(|m|m["id"].as_str().unwrap_or("").to_owned()).collect::<Vec<_>>();
        let tracks=names("track_meters").into_iter().map(|id|report["track_map"].as_array().and_then(|a|a.iter().find(|x|x["graph_id"].as_str()==Some(id.as_str()))).and_then(|x|x["journal_track"].as_str()).map(str::to_owned).unwrap_or(id)).collect();
        if count<=30*48000{meter.prepare(crate::audio_meter::Prepared{timeline,tracks,buses:names("bus_meters")});}
        crate::playback::audition_raw(&raw,count,r,meter.clone())?;
        if count<=30*48000{meter.analyzing();meter.set_advanced(crate::audio_loudness::measure_raw_excerpt(&raw,count,r)?);}Ok(())
    })();
    meter.finish();
    result
}
pub fn protected(cues: &[Cue], shift: i64, a: i64, b: i64) -> bool {
    cues.iter()
        .any(|c| c.start.saturating_add(shift) < b && c.end.saturating_add(shift) > a)
}
pub fn remap(cues: &[Cue], shift: i64, ranges: &[[i64; 2]]) -> Result<Vec<Cue>> {
    let mut out = vec![];
    for cue in cues {
        let a = cue.start.checked_add(shift).ok_or("Desfase inválido")?;
        let b = cue.end.checked_add(shift).ok_or("Desfase inválido")?;
        if a < 0 || b <= a {
            return Err(err("Revisa el tiempo de las frases"));
        }
        if ranges.iter().any(|&[l, h]| l <= a && b <= h) {
            continue;
        }
        if ranges.iter().any(|&[l, h]| l < b && h > a) {
            return Err(err("Divide antes la frase que cruza el recorte"));
        }
        let delta: i64 = ranges
            .iter()
            .filter(|p| p[1] <= a)
            .map(|[l, h]| h - l)
            .sum();
        out.push(Cue {
            start: a - delta,
            end: b - delta,
            text: cue.text.clone(),
        });
    }
    Ok(out)
}
#[test]
fn e36_quiet_and_shift() {
    let mut levels = vec![0.; 55];
    levels[21] = 0.6;
    assert_eq!(quiet(&levels, 5, -45, 22, 3), vec![[30, 57]]);
    let cues = [
        Cue {
            start: 5,
            end: 15,
            text: "uno".into(),
        },
        Cue {
            start: 30,
            end: 45,
            text: "dos".into(),
        },
    ];
    assert!(remap(&cues, 2, &[[9, 14]]).is_err());
    let after = remap(&cues, 2, &[[7, 17], [20, 23]]).unwrap();
    assert_eq!((after.len(), after[0].start), (1, 19));
    assert!(protected(&cues, 2, 7, 8));
    assert!(!protected(&cues, 2, 17, 32));
}
