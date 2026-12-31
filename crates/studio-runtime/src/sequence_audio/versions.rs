//! Append-only mix version snapshots belong to one sequence.
//!
//! La mezcla que manda vive en el journal (`mezcla_cues`); estas
//! versiones son snapshots restaurables. Se archivan por identidad
//! de secuencia (estable entre revisiones: journalar la mezcla
//! cambia el digest del documento, así que la carpeta por digest
//! fragmentaba las versiones en cada guardado). Las carpetas
//! heredadas `mix-<digest>` se siguen leyendo como respaldo.
use super::*;

fn folder(journal: &Path, name: &str, create: bool) -> Result<PathBuf> {
    let dir = journal.join(name);
    if create {
        match fs::create_dir(&dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => (),
        }
    }
    match fs::symlink_metadata(&dir) {
        Ok(meta) if !meta.file_type().is_dir() => Err(err("Invalid mix directory")),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(dir),
    }
}

/// Carpeta de versiones de esta secuencia + carpeta heredada por
/// digest del documento actual (solo lectura, migración).
fn folders(journal: &Path, v: &commands::View, create: bool) -> Result<(PathBuf, PathBuf)> {
    let identidad = key(&v.document.sequence.id)?;
    Ok((
        folder(journal, &format!("mix-seq-{identidad}"), create)?,
        folder(journal, &format!("mix-{}", v.status.document_sha256), false)?,
    ))
}

fn latest(dir: &Path) -> Result<u32> {
    if !dir.try_exists()? {
        return Ok(0);
    }
    let mut last = 0;
    for (i, entry) in fs::read_dir(dir)?.enumerate() {
        if i >= 1024 {
            return Err(err("Demasiadas versiones de mezcla"));
        }
        let entry = entry?;
        let name = entry.file_name();
        if let Some(version) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .filter(|s| s.len() == 4)
            .and_then(|s| s.parse::<u32>().ok())
        {
            last = last.max(version);
        }
    }
    Ok(last)
}

pub fn save_version(journal: &Path, v: &commands::View, mix: &Mix) -> Result<u32> {
    if mix.expected_revision != Some(v.status.revision)
        || mix.expected_document_sha256.as_deref() != Some(v.status.document_sha256.as_str())
    {
        return Err(err("Falta la identidad de la secuencia"));
    }
    let (dir, heredada) = folders(journal, v, true)?;
    let n = latest(&dir)?.max(latest(&heredada)?) + 1;
    if n > 999 {
        return Err(err("Límite de 999 mezclas para este montaje"));
    }
    let mut saved = mix.clone();
    for t in saved.tracks.values_mut() {
        t.solo = false;
    }
    saved.stem_role = None;
    // save_profile validates pins and uses a no-overwrite, atomic hard link.
    save_profile(journal, &dir.join(format!("{n:04}.json")), &saved)?;
    Ok(n)
}

pub fn restore_version(
    journal: &Path,
    v: &commands::View,
    version: Option<u32>,
) -> Result<Option<(u32, Mix)>> {
    let (dir, heredada) = folders(journal, v, false)?;
    let n = match version {
        Some(n @ 1..=999) => n,
        Some(_) => return Err(err("Invalid mix version")),
        None => latest(&dir)?.max(latest(&heredada)?),
    };
    if n == 0 {
        return Ok(None);
    }
    let nombre = format!("{n:04}.json");
    let path = if dir.join(&nombre).try_exists()? {
        dir.join(&nombre)
    } else {
        heredada.join(&nombre)
    };
    if !fs::symlink_metadata(&path)?.file_type().is_file() {
        return Err(err("Invalid mix file"));
    }
    let mut mix = read_mix(&path)?;
    let music = v.document.settings["music_gain"].as_f64().unwrap_or(0.22);
    // El snapshot se valida contra la secuencia actual (pistas/clips
    // existentes), sin pines: es de esta secuencia, no de un digest.
    mix.expected_revision = None;
    mix.expected_document_sha256 = None;
    check_mix(&mix, &v.document.sequence, &v.status, music)?;
    mix.stem_role = None;
    for t in mix.tracks.values_mut() {
        t.solo = false;
    }
    Ok(Some((n, mix)))
}
