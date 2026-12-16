//! Append-only mix versions belong to one exact sequence document.
//! Opening an older cut must never apply faders from a different cut.
use super::*;

fn folder(journal: &Path, digest: &str, create: bool) -> Result<PathBuf> {
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err("Invalid mix document digest"));
    }
    let dir = journal.join(format!("mix-{digest}"));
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

pub fn save_version(journal: &Path, mix: &Mix) -> Result<u32> {
    let digest = mix
        .expected_document_sha256
        .as_deref()
        .ok_or("Falta la identidad de la secuencia")?;
    let dir = folder(journal, digest, true)?;
    let n = latest(&dir)? + 1;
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
    let dir = folder(journal, &v.status.document_sha256, false)?;
    let n = match version {
        Some(n @ 1..=999) => n,
        Some(_) => return Err(err("Invalid mix version")),
        None => latest(&dir)?,
    };
    if n == 0 {
        return Ok(None);
    }
    let path = dir.join(format!("{n:04}.json"));
    if !fs::symlink_metadata(&path)?.file_type().is_file() {
        return Err(err("Invalid mix file"));
    }
    let mut mix = read_mix(&path)?;
    let music = v.document.settings["music_gain"].as_f64().unwrap_or(0.22);
    check_mix(&mix, &v.document.sequence, &v.status, music)?;
    mix.expected_revision = None;
    mix.expected_document_sha256 = None;
    mix.stem_role = None;
    for t in mix.tracks.values_mut() {
        t.solo = false;
    }
    Ok(Some((n, mix)))
}
