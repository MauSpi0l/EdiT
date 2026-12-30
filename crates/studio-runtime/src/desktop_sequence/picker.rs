//! Windows Explorer file dialogs. No shell, path splitting on spaces or cwd changes.
//! El filtro de importar sale de la puerta única
//! (`superficie_importar::EXTENSIONES_IMPORTAR`): medios, RAW
//! foto/vídeo, .aep/.ffx/.blend, .obj/.gltf, .html y .srt/.vtt.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pick {
    Import,
    Project,
    Output,
    Review,
    Notes,
}

impl Pick {
    fn saving(self) -> bool {
        matches!(self, Self::Output | Self::Review)
    }
}

#[cfg(any(windows, test))]
fn paths(buffer: &[u16]) -> Result<Vec<PathBuf>> {
    let mut parts = buffer
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(|s| String::from_utf16(s).map(PathBuf::from));
    let root = parts.next().ok_or("No se recibió una ruta")??;
    let names = parts.collect::<std::result::Result<Vec<_>, _>>()?;
    if names.is_empty() {
        return Ok(vec![root]);
    }
    if names.iter().any(|p| {
        !matches!(
            p.components().collect::<Vec<_>>().as_slice(),
            [std::path::Component::Normal(_)]
        )
    }) {
        return Err("Nombre de archivo inválido".into());
    }
    Ok(names.into_iter().map(|name| root.join(name)).collect())
}

#[cfg(windows)]
pub(super) fn choose(kind: Pick) -> Result<Vec<PathBuf>> {
    use windows_sys::Win32::UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::GetActiveWindow};
    let importar = studio::superficie_importar::filtro_windows_importar();
    let (title,filter)=match kind {
        Pick::Import=>("Importar material y proyectos",importar.as_str()),
        Pick::Project=>("Abrir proyecto de EdiT","Proyecto de EdiT\0baseline.json;*.studio.json\0JSON\0*.json\0\0"),
        Pick::Review=>("Crear revisión para navegador","Revisión de EdiT\0*.html\0\0"),
        Pick::Notes=>("Recibir notas","Notas de EdiT\0*.editmarks\0\0"),
        Pick::Output=>("Exportar a un archivo nuevo","Video MP4\0*.mp4\0\0"),
    };
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let (filter, title, ext) = (
        wide(filter),
        wide(title),
        wide(if kind == Pick::Review { "html" } else { "mp4" }),
    );
    let mut buf = vec![0u16; 65536];
    // SAFETY: OPENFILENAMEW accepts a zero initial value. All fields pointing into
    // vectors are valid for the complete modal call. nMaxFile counts UTF-16 units.
    let mut spec: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    spec.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    spec.hwndOwner = unsafe { GetActiveWindow() };
    spec.lpstrFilter = filter.as_ptr();
    spec.lpstrTitle = title.as_ptr();
    spec.nFilterIndex = 1;
    spec.lpstrFile = buf.as_mut_ptr();
    spec.nMaxFile = buf.len() as u32;
    spec.Flags = OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
    if kind == Pick::Import {
        spec.Flags |= OFN_ALLOWMULTISELECT;
    }
    if kind.saving() {
        spec.lpstrDefExt = ext.as_ptr();
    } else {
        spec.Flags |= OFN_FILEMUSTEXIST;
    }
    let ok = unsafe {
        if kind.saving() {
            GetSaveFileNameW(&mut spec)
        } else {
            GetOpenFileNameW(&mut spec)
        }
    };
    if ok == 0 {
        let code = unsafe { CommDlgExtendedError() };
        if code == 0 {
            return Ok(vec![]);
        }
        return Err(format!("No se pudo abrir el selector de Windows ({code})").into());
    }
    let files = paths(&buf)?;
    if kind.saving() && files[0].exists() {
        return Err("Ese archivo ya existe. Elige otro nombre.".into());
    }
    Ok(files)
}

#[cfg(not(windows))]
pub(super) fn choose(kind: Pick) -> Result<Vec<PathBuf>> {
    let mut cmd = std::process::Command::new("zenity");
    cmd.arg("--file-selection");
    if kind.saving() {
        cmd.arg("--save");
    }
    if kind == Pick::Import {
        cmd.args(["--multiple", "--separator=\n"]);
        cmd.arg(format!(
            "--file-filter={}",
            studio::superficie_importar::filtro_zenity_importar()
        ));
        cmd.arg("--file-filter=Todos | *");
    }
    let out = cmd
        .output()
        .map_err(|_| "Arrastra los archivos a Studio o pega una ruta en Proyecto.")?;
    if !out.status.success() {
        return Ok(vec![]);
    }
    Ok(std::str::from_utf8(&out.stdout)?
        .lines()
        .map(PathBuf::from)
        .collect())
}

#[cfg(test)]
#[test]
fn explorer_utf16_one_or_many() {
    let utf = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    assert_eq!(
        paths(&utf("toma 1.mov\0\0")).unwrap(),
        vec![PathBuf::from("toma 1.mov")]
    );
    assert_eq!(
        paths(&utf("Película\0Niño 1.mov\0Voz 2.wav\0\0")).unwrap(),
        vec![
            PathBuf::from("Película").join("Niño 1.mov"),
            PathBuf::from("Película").join("Voz 2.wav")
        ]
    );
    assert!(paths(&utf("Película\0../otro\0\0")).is_err());
}
