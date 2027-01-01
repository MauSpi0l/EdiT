//! E2E conform Y4M extendido desde el editor (2026-12-28):
//! material de cámara 10-bit 4:2:2 (`C422p10`) entra por la
//! superficie del editor sin FFmpeg — importar (plan nativo),
//! panel de motor con motivo declarado, analizar (gris/medición)
//! y exportar en perfil base y extendido con reimportación y
//! paridad medida. La abstención de un perfil no declarado
//! (`C444`) se nombra en el panel, sin fallback silencioso.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{OpcionesNativas, PerfilY4m, render_nativo_con};
use douno_media_io::motor::{Motor, Solicitud};
use douno_media_io::native::{self, Pcm, Y4m};
use douno_studio::{Runner, panel_motor, plan};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-conform-extendido-e2e-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}

const W: usize = 160;
const H: usize = 90;
const FRAMES: usize = 60;

/// Fotograma canónico conocido: degradado de luma + croma suave.
fn canonico() -> Vec<u8> {
    let mut f = vec![0u8; W * H * 3 / 2];
    for y in 0..H {
        for x in 0..W {
            f[y * W + x] = (16 + (x * 219 / W) + (y % 8)) as u8;
        }
    }
    for i in 0..W * H / 4 {
        f[W * H + i] = (100 + (i % (W / 2)) / 2) as u8;
        f[W * H + W * H / 4 + i] = (150 - (i % (W / 2)) / 2) as u8;
    }
    f
}

fn escribir_y4m(dir: &Path, nombre: &str, perfil: PerfilY4m) -> PathBuf {
    let mut bytes =
        format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 {}\n", perfil.etiqueta()).into_bytes();
    let mut crudo = Vec::new();
    native::expandir_desde_canonico(perfil, W, H, &canonico(), &mut crudo).unwrap();
    for _ in 0..FRAMES {
        bytes.extend(b"FRAME\n");
        bytes.extend(&crudo);
    }
    let path = dir.join(nombre);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn proyecto(dir: &Path, clip: PathBuf) -> Project {
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(
        &mut wav,
        &Pcm {
            channels: 2,
            data: vec![0; 96_000 * 2],
        },
        96_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    let mapa = |duration: u64| ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "conform-e2e".into(),
        duration,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio: false,
    };
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: W as u32,
            height: H as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "conform-e2e".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "camara".into(),
            path: clip,
            map: mapa(96_000),
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 1,
                asset_id: "camara".into(),
                start_frame: 0,
                frames: FRAMES as u64,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

#[test]
fn camara_10bit_422_importa_analiza_y_exporta_sin_ffmpeg() {
    let fx = Fixture::new();
    let clip = escribir_y4m(&fx.0, "camara.y4m", PerfilY4m::Extendido422Diez);

    // Importar desde el editor: plan nativo sin probe externo.
    let p = plan(&Runner::default(), &[clip.clone()], "", "cine", "", false).unwrap();
    assert_eq!(p.shots.len(), 1);
    assert_eq!(p.shots[0].available, FRAMES as u64);

    // Panel de motor: filas nativas con conform declarado, sin
    // excepción ni abstención para imagen.
    let materiales = vec![("camara.y4m".to_string(), clip.clone())];
    let filas = panel_motor::filas(Solicitud::Solo(Motor::Nativo), &materiales);
    for op in ["probe", "gris", "proxy", "rgb"] {
        let fila = filas
            .iter()
            .find(|f| f.material == "camara.y4m" && f.operacion == op)
            .unwrap();
        assert_eq!(fila.motor.as_deref(), Some("nativo"), "{op}: {}", fila.motivo);
        assert!(!fila.excepcion);
        assert!(
            fila.motivo.contains("perfil extendido con conform propio declarado"),
            "{op}: {}",
            fila.motivo
        );
        assert!(
            fila.motivo.contains("más detalle de color y más niveles de tono"),
            "{op} sin lenguaje de editor: {}",
            fila.motivo
        );
    }

    // Analizar: gris de movimiento y medición del inspector.
    let gris = native::gray(&clip).unwrap();
    assert_eq!(gris.len(), 96 * 54 * 10);
    let medicion = panel_motor::medicion(&materiales);
    let texto = medicion[0].to_string();
    assert!(texto.contains("160"), "medición sin geometría: {texto}");

    // Exportar en perfil base: luma exacta del conform, croma con
    // el suavizado declarado del filtro de siting.
    let proyecto = proyecto(&fx.0, clip);
    let out_base = fx.0.join("salida-base.y4m");
    let informe = render_nativo_con(&proyecto, &out_base, false, &OpcionesNativas::default())
        .unwrap();
    assert_eq!(informe.perfil_salida, "base");
    assert_eq!(informe.cuadros, FRAMES as u64);
    let mut v = Y4m::open(&out_base).unwrap();
    assert_eq!(v.perfil, PerfilY4m::Base420);
    let mut frame_base = Vec::new();
    v.read_ordinal(0, &mut frame_base).unwrap();
    drop(v);
    assert_eq!(&frame_base[..W * H], &canonico()[..W * H], "luma exacta");
    let max_croma = frame_base[W * H..]
        .iter()
        .zip(&canonico()[W * H..])
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    println!("E2E conform C422p10→salida base: error máx croma = {max_croma} niveles");
    assert!(max_croma <= 2, "croma suave: {max_croma}");

    // Exportar en perfil extendido y reimportar: mismo fotograma
    // canónico (luma exacta; croma dentro del suavizado declarado).
    let out_ext = fx.0.join("salida-extendida.y4m");
    let opciones = OpcionesNativas {
        perfil_salida: PerfilY4m::Extendido422Diez,
        ..Default::default()
    };
    let informe = render_nativo_con(&proyecto, &out_ext, false, &opciones).unwrap();
    assert_eq!(informe.perfil_salida, "color-y-profundidad");
    let cabecera = std::fs::read(&out_ext).unwrap();
    let primera = String::from_utf8_lossy(&cabecera[..cabecera.iter().position(|&b| b == b'\n').unwrap()]);
    assert!(primera.contains("C422p10"), "{primera}");
    let mut v = Y4m::open(&out_ext).unwrap();
    assert_eq!(v.perfil, PerfilY4m::Extendido422Diez);
    assert_eq!(v.frame_count(), FRAMES);
    let mut frame_ext = Vec::new();
    v.read_ordinal(0, &mut frame_ext).unwrap();
    assert_eq!(&frame_ext[..W * H], &frame_base[..W * H], "luma ida/vuelta exacta");
    let max_croma = frame_ext[W * H..]
        .iter()
        .zip(&frame_base[W * H..])
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    println!("E2E salida extendida reimportada: error máx croma = {max_croma} niveles");
    assert!(max_croma <= 2, "croma ida/vuelta: {max_croma}");
}

#[test]
fn perfil_no_declarado_se_abstiene_nombrando() {
    let fx = Fixture::new();
    let path = fx.0.join("fuera.y4m");
    // C444 ya entra con conform declarado (Paquete C, C1); el
    // perfil no declarado de verdad es C411.
    std::fs::write(&path, b"YUV4MPEG2 W160 H90 F30:1 Ip A1:1 C411\nFRAME\n").unwrap();
    let materiales = vec![("fuera.y4m".to_string(), path)];
    let filas = panel_motor::filas(Solicitud::Solo(Motor::Nativo), &materiales);
    let fila = filas
        .iter()
        .find(|f| f.material == "fuera.y4m" && f.operacion == "probe")
        .unwrap();
    assert_eq!(fila.motor, None, "debió abstenerse: {}", fila.motivo);
    assert!(fila.motivo.contains("C411"), "{}", fila.motivo);
    assert!(!fila.excepcion);
}
