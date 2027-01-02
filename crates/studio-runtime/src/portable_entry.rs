//! Shortcuts from Explorer and media programs shipped alongside a portable build.
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
fn provider(exe: &Path, name: &str) -> Option<PathBuf> {
    let dir = exe.parent()?;
    [dir.join("bin").join(name), dir.join(name)]
        .into_iter()
        .find(|file| file.is_file())
}

/// Called by main before eframe or any workers start. Never search media directories.
#[cfg(windows)]
pub(super) fn configure() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    for (key, file) in [
        ("DOUNO_FFMPEG", "ffmpeg.exe"),
        ("DOUNO_FFPROBE", "ffprobe.exe"),
    ] {
        if std::env::var_os(key).is_none_or(|v| v.is_empty()) {
            if let Some(path) = provider(&exe, file) {
                // SAFETY: configure() runs in main before eframe or any worker threads start.
                unsafe { std::env::set_var(key, path) };
            }
        }
    }
}

pub(super) fn dropped(args: &[String]) -> Option<Vec<PathBuf>> {
    let first = Path::new(args.first()?);
    // Explorer passes absolute paths. Leave all CLI commands and flags alone.
    if !first.is_absolute() {
        return None;
    }
    let files = args.iter().map(PathBuf::from).collect::<Vec<_>>();
    let project = files.len() == 1
        && (first.join("baseline.json").is_file()
            || first.is_file()
                && first.file_name().is_some_and(|s| {
                    s.eq_ignore_ascii_case("baseline.json")
                        || s.to_string_lossy()
                            .to_ascii_lowercase()
                            .ends_with(".studio.json")
                }));
    let media = files.iter().all(|file| {
        file.is_absolute() && file.is_file() && crate::desktop_sequence::supported_media_path(file)
    });
    (project || media).then_some(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explorer_arguments_and_provider_paths_are_independent_of_working_directory() {
        let dir = std::env::temp_dir().join(format!("EdiT raíz {}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let bin = dir.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let exe = dir.join("douno-studio.exe");
        let clip = dir.join("Día uno.MOV");
        let wav = dir.join("Audio 2.wav");
        let project = dir.join("baseline.json");
        for p in [
            &clip,
            &wav,
            &project,
            &dir.join("ffprobe.exe"),
            &bin.join("ffprobe.exe"),
        ] {
            std::fs::write(p, b"").unwrap();
        }
        let arg = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(provider(&exe, "ffprobe.exe"), Some(bin.join("ffprobe.exe")));
        assert_eq!(provider(&exe, "ffmpeg.exe"), None);
        assert!(dropped(&[]).is_none());
        assert!(dropped(&["gui".into(), arg(&clip)]).is_none());
        assert!(dropped(&["edit-commit".into(), arg(&dir), arg(&project)]).is_none());
        assert!(dropped(&[arg(&project), arg(&clip)]).is_none());
        assert!(dropped(&[arg(&dir)]).is_some());
        assert!(dropped(&[arg(&project)]).is_some());
        assert_eq!(dropped(&[arg(&clip), arg(&wav)]), Some(vec![clip, wav]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
