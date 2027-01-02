//! Two-pass loudness match. Measure exactly the delivery mix, then render
//! again to verify the candidate including limiter, gating and float rounding.
use super::*;
const CEILING: f64 = -1.05;

#[derive(Debug, Serialize)]
pub struct Matched {
    pub revision: u64,
    pub digest: String,
    pub target_lufs: f64,
    pub before_lufs: f64,
    pub after_lufs: f64,
    pub peak_dbtp: f64,
    pub trim_db: f64,
    pub limited: bool,
}

struct Reading {
    loudness: f64,
    peak: f64,
}

fn measure(
    journal: &Path,
    cache: &Path,
    path: &Path,
    count: u64,
    mix: &Mix,
    r: &Runner,
) -> Result<Reading> {
    let result = render(journal, path, cache, 0, count, mix, r, 2048)?;
    if result["mix"]["clipped_samples"].as_u64() != Some(0) {
        return Err(err(
            "Hay saturación. Baja el máster o activa el limitador y vuelve a igualar.",
        ));
    }
    let m = audio_loudness::measure_raw_stream(&mut File::open(path)?, count, r)?;
    let loudness = m
        .integrated_lufs
        .ok_or("Sonoridad insuficiente para igualar la mezcla")?;
    let peak = m
        .estimated_true_peak_db
        .ok_or("No se pudo medir el pico de la mezcla")?;
    Ok(Reading { loudness, peak })
}

/// Return a verified proposal without modifying the journal or the input.
/// Source and block caches remain independent of the scratch mix.
pub fn match_loudness(
    journal: &Path,
    cache: &Path,
    input: &Mix,
    target: f64,
    r: &Runner,
) -> Result<Matched> {
    r.check()?;
    if !(-36.0..=-10.).contains(&target)
        || input.stem_role.is_some()
        || input.tracks.values().any(|t| t.solo)
    {
        return Err(err(
            "Elige el máster completo sin Solo y una meta de −36 a −10 LUFS.",
        ));
    }
    let (doc, original, status) = commands::render_snapshot(journal)?;
    check_mix(input, &doc.sequence, &status, original.music_gain)?;
    let count = doc.sequence.samples.try_into()?;
    if !(19200..=48000 * 1200u64).contains(&count) {
        return Err(err(
            "Igualar admite secuencias de 0.4 segundos a 20 minutos.",
        ));
    }
    let mut mix = input.clone();
    mix.expected_revision = Some(status.revision);
    mix.expected_document_sha256 = Some(status.document_sha256.clone());
    fs::create_dir_all(cache)?;
    let scratch = Temp::new(parent(cache))?;
    let file = scratch.0.join("master.raw");
    let before = measure(journal, cache, &file, count, &mix, r)?;
    fs::remove_file(&file)?;
    let ceiling = if mix.dsp.limiter.enabled {
        CEILING.min(mix.dsp.limiter.ceiling_db - 0.01)
    } else {
        CEILING
    };
    let delta = audio_loudness::normalization_gain(before.loudness, before.peak, target, ceiling)
        .ok_or("Meta o techo de pico fuera de rango")?
        .gain_db;
    let trim_db = (mix.dsp.output_trim_db + delta).clamp(-48., 24.);
    mix.dsp.output_trim_db = trim_db;
    let after = measure(journal, cache, &file, count, &mix, r)?;
    r.check()?;
    if after.peak > ceiling + 0.02 {
        return Err(err(
            "No hay margen de pico suficiente. Revisa la dinámica del máster.",
        ));
    }
    let current = commands::status(journal)?;
    if current.revision != status.revision || current.document_sha256 != status.document_sha256 {
        return Err(err("La secuencia cambió durante la medición."));
    }
    Ok(Matched {
        revision: status.revision,
        digest: status.document_sha256,
        target_lufs: target,
        before_lufs: before.loudness,
        after_lufs: after.loudness,
        peak_dbtp: after.peak,
        trim_db,
        limited: (after.loudness - target).abs() > 0.1,
    })
}
