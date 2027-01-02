//! Backend Kokoro de EdiT Voice (`au.voice` / `edit_voice`).
//!
//! Kokoro-82M int8 (pesos Apache-2.0, ~116 MB) NO viaja en el
//! repo ni se sube: se instala aparte (manifiesto verificable en
//! `tools/kokoro/manifiesto.json`, espejo de [`MANIFIESTO_KOKORO`])
//! y este backend lo localiza, en orden: `EDIT_KOKORO_DIR` /
//! `EDIT_VOICE_DIR`, `assets/kokoro` junto al ejecutable o al
//! directorio de trabajo, y datos de usuario (`%LOCALAPPDATA%\
//! BY-MAUCHRYS\kokoro`, `~/Library/Application Support/EdiT/
//! kokoro`, `$XDG_DATA_HOME/edit/kokoro` o `~/.local/share/edit/
//! kokoro`). Archivos del manifiesto se verifican por tamaño y
//! SHA-256 en streaming; si no coinciden, fallback declarado con
//! motivo (nunca se ejecuta un modelo corrupto en silencio) y un
//! `.onnx` fuera del manifiesto se usa solo declarándolo no
//! verificado en el recibo.
//!
//! Inferencia: puente de proceso local documentado — script
//! propio `tools/kokoro/sintetizar.py` (kokoro-onnx MIT +
//! onnxruntime) con el Python de `EDIT_KOKORO_PYTHON` o
//! `python3`, timeout `EDIT_KOKORO_TIMEOUT_S` (def. 120 s) y
//! recibo JSON. No hay crate ONNX en el árbol offline (ort/tract
//! no están en el registro local y ort descarga binarios), así
//! que el runtime nativo Rust queda como brecha nombrada en
//! `docs/KOKORO-RUNTIME.md`, no fingido. En español los fonemas
//! los produce el G2P propio [`crate::g2p_kokoro`] y espeak-ng
//! (GPL) no se carga; otros idiomas lo usan como herramienta
//! separada declarada en el recibo, nunca empaquetada.
//!
//! Contrato abierto: cualquier perfil de
//! [`douno_core::voz_catalogo::PerfilVozAbierto`] se sintetiza;
//! ningún tipo de voz se rechaza. Si el modelo/script/Python no
//! están, o la inferencia falla, o una voz de la mezcla no existe
//! en el modelo, el resultado es el fallback por formantes de
//! EdiT Voice DECLARADO en el recibo (`backend:
//! "fallback_formantes"`, motivo nombrado) — nunca otra voz en
//! silencio ni un éxito fingido de Kokoro.
//!
//! Semitonos: desplazamiento de tono sin cambiar duración
//! (remuestreo + WSOLA propio) sobre la salida Kokoro; en el
//! fallback, F0 multiplicada por 2^(st/12). Español mexicano
//! es-MX por defecto: R/rr pesada y poderosa (`peso_rr=2` ->
//! rɾ, abierto), modismos mexas con prosodia propia y emociones
//! centradas (16 modos independientes de la voz: estilo hacia
//! voz expresiva <=0.10, velocidad/tono/pausas suaves, silencios
//! dramáticos; intensidad abierta escala). Emoción libre no
//! listada se conserva y suena neutra declarada, no se rechaza.

use crate::g2p_kokoro::{moldear_fonemas, moldear_mexicano, texto_a_fonemas_es_peso};
use crate::pipeline_voz::Sha256;
use crate::voz::{ControlesVoz, Emocion, prosodia, render_formante};
use crate::{SR, normalizar_pico, rms};
use douno_core::voz_catalogo::{ModoEmocion, PerfilVozAbierto, resolver_modo_emocion};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Recibo de síntesis: qué sonó de verdad, con qué perfil y qué
/// ajustes/fallback hubo. Es lo que devuelven puente y nativo.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReciboVoz {
    /// "kokoro" | "fallback_formantes".
    pub backend: &'static str,
    pub licencia_pesos: &'static str,
    /// Motivo del fallback; `None` si sonó Kokoro.
    pub motivo_fallback: Option<String>,
    pub perfil: serde_json::Value,
    pub ajustes: Vec<String>,
    pub archivo: Option<String>,
    pub sr: u32,
    pub muestras: u64,
    pub duracion_s: f64,
    pub rms: f32,
    pub pico: f32,
    /// Huella FNV-1a del PCM16 entregado (identidad, no seguridad).
    pub huella_pcm16: String,
    /// Quién fonemizó: "edit-g2p-es" (propio, sin espeak) |
    /// "espeak-ng-separado" | "formantes" (fallback).
    pub g2p: &'static str,
    /// Identidad verificada del modelo usado (o motivo de
    /// fallback): dir, archivos, tamaños y SHA-256 del manifiesto.
    pub modelo: serde_json::Value,
    pub declaracion: String,
}

/// Manifiesto empaquetado del modelo Kokoro que el instalador
/// copia y este backend verifica. Medido sobre los archivos
/// reales instalados 2027-01-01; espejo en
/// `tools/kokoro/manifiesto.json` (test de consistencia).
pub const MANIFIESTO_KOKORO: &[(&str, u64, &str)] = &[
    (
        "kokoro-v1.0.int8.onnx",
        92_361_271,
        "6e742170d309016e5891a994e1ce1559c702a2ccd0075e67ef7157974f6406cb",
    ),
    (
        "voices-v1.0.bin",
        28_214_398,
        "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d",
    ),
];

/// SHA-256 de un archivo en streaming (sin cargarlo entero).
pub fn sha256_archivo(ruta: &Path) -> Result<String, String> {
    let mut archivo =
        std::fs::File::open(ruta).map_err(|e| format!("no se abre {}: {e}", ruta.display()))?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = archivo
            .read(&mut buf)
            .map_err(|e| format!("no se lee {}: {e}", ruta.display()))?;
        if n == 0 {
            break;
        }
        h.actualizar(&buf[..n]);
    }
    Ok(h.finalizar_hex())
}

/// Verifica un archivo contra el manifiesto si su nombre está en
/// él. `Ok(Some(true))` verificado, `Ok(None)` fuera del
/// manifiesto (se declara no verificado), `Err(motivo)` nombre
/// del manifiesto con tamaño/hash distinto: no se ejecuta.
/// Caché de verificación por (ruta, tamaño, mtime): hashear
/// ~120 MB en cada `localizar_modelo`/`disponibilidad` dominaría
/// la latencia; si el archivo cambia, cambia la clave.
type CacheVerificacion =
    std::sync::Mutex<std::collections::HashMap<(PathBuf, u64, i64), Result<Option<bool>, String>>>;

fn cache_verificacion() -> &'static CacheVerificacion {
    static CACHE: std::sync::OnceLock<CacheVerificacion> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

pub fn verificar_contra_manifiesto(ruta: &Path) -> Result<Option<bool>, String> {
    let clave = std::fs::metadata(ruta).ok().map(|m| {
        let mtime = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        (ruta.to_path_buf(), m.len(), mtime)
    });
    if let Some(previo) = clave
        .as_ref()
        .and_then(|c| cache_verificacion().lock().unwrap().get(c).cloned())
    {
        return previo;
    }
    let resultado = verificar_sin_cache(ruta);
    if let Some(clave) = clave {
        cache_verificacion()
            .lock()
            .unwrap()
            .insert(clave, resultado.clone());
    }
    resultado
}

fn verificar_sin_cache(ruta: &Path) -> Result<Option<bool>, String> {
    let nombre = ruta
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let Some((_, bytes, sha)) = MANIFIESTO_KOKORO.iter().find(|(n, _, _)| *n == nombre) else {
        return Ok(None);
    };
    let meta = std::fs::metadata(ruta).map_err(|e| format!("no se lee {}: {e}", ruta.display()))?;
    if meta.len() != *bytes {
        return Err(format!(
            "{nombre} mide {} bytes y el manifiesto declara {bytes}: modelo corrupto o de otra versión, no se ejecuta",
            meta.len()
        ));
    }
    let real = sha256_archivo(ruta)?;
    if real != *sha {
        return Err(format!(
            "{nombre} sha256 {real} != manifiesto {sha}: no se ejecuta un modelo que no coincide"
        ));
    }
    Ok(Some(true))
}

/// Directorios de datos de usuario donde el instalador puede
/// dejar el modelo (sin admin), por plataforma.
pub fn dirs_datos_usuario() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        out.push(PathBuf::from(local).join("BY-MAUCHRYS").join("kokoro"));
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        out.push(PathBuf::from(xdg).join("edit").join("kokoro"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        out.push(
            home.join("Library")
                .join("Application Support")
                .join("EdiT")
                .join("kokoro"),
        );
        out.push(
            home.join(".local")
                .join("share")
                .join("edit")
                .join("kokoro"),
        );
    }
    out
}

/// Dónde está el modelo Kokoro instalado, si está.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeloKokoro {
    pub dir: PathBuf,
    pub onnx: PathBuf,
    pub voces: PathBuf,
    pub script: PathBuf,
    pub python: String,
    /// true si onnx+voces coinciden con el manifiesto (tamaño y
    /// SHA-256); false = fuera del manifiesto, declarado.
    pub verificado_manifiesto: bool,
}

impl ModeloKokoro {
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "dir": self.dir.display().to_string(),
            "onnx": self.onnx.file_name().map(|n| n.to_string_lossy().to_string()),
            "voces": self.voces.file_name().map(|n| n.to_string_lossy().to_string()),
            "verificado_manifiesto": self.verificado_manifiesto,
            "licencia_pesos": "Apache-2.0",
            "puente": "proceso local tools/kokoro/sintetizar.py (kokoro-onnx MIT + onnxruntime), sin crate ONNX en el arbol offline",
        })
    }
}

fn buscar_en(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let entradas = std::fs::read_dir(dir).ok()?;
    let (mut onnx, mut voces) = (None, None);
    for e in entradas.flatten() {
        let ruta = e.path();
        let nombre = ruta.file_name()?.to_string_lossy().to_lowercase();
        if nombre.ends_with(".onnx") {
            onnx = Some(ruta);
        } else if nombre.starts_with("voices") && nombre.ends_with(".bin") {
            voces = Some(ruta);
        }
    }
    Some((onnx?, voces?))
}

fn candidatos_script() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(s) = std::env::var("EDIT_KOKORO_SCRIPT") {
        out.push(PathBuf::from(s));
    }
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
        }
    }
    for base in bases {
        let mut actual: Option<&Path> = Some(&base);
        for _ in 0..6 {
            let Some(dir) = actual else { break };
            out.push(dir.join("tools/kokoro/sintetizar.py"));
            actual = dir.parent();
        }
    }
    out
}

/// Localiza modelo + script sin ejecutar nada. `Err(motivo)`
/// nombra exactamente qué falta (para el recibo de fallback).
pub fn localizar_modelo() -> Result<ModeloKokoro, String> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for var in ["EDIT_KOKORO_DIR", "EDIT_VOICE_DIR"] {
        if let Ok(d) = std::env::var(var) {
            if !d.trim().is_empty() {
                dirs.push(PathBuf::from(d));
            }
        }
    }
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        bases.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            bases.push(dir.to_path_buf());
        }
    }
    for base in &bases {
        let mut actual: Option<&Path> = Some(base);
        for _ in 0..6 {
            let Some(dir) = actual else { break };
            for rel in ["assets/kokoro", "modelo/kokoro", "kokoro/modelo", "kokoro"] {
                dirs.push(dir.join(rel));
            }
            actual = dir.parent();
        }
    }
    dirs.extend(dirs_datos_usuario());
    let mut modelo: Option<(PathBuf, PathBuf, PathBuf)> = None;
    for dir in &dirs {
        if let Some((onnx, voces)) = buscar_en(dir) {
            modelo = Some((dir.clone(), onnx, voces));
            break;
        }
    }
    let Some((dir, onnx, voces)) = modelo else {
        return Err(
            "modelo Kokoro no instalado (buscado en EDIT_KOKORO_DIR/EDIT_VOICE_DIR, assets/kokoro junto al ejecutable y datos de usuario BY-MAUCHRYS/kokoro|edit/kokoro: faltan kokoro-v1.0.int8.onnx + voices-v1.0.bin, ~116MB Apache-2.0 que no viajan en el repo; manifiesto en tools/kokoro/manifiesto.json)"
                .into(),
        );
    };
    let script = candidatos_script()
        .into_iter()
        .find(|s| s.is_file())
        .ok_or_else(|| {
            "script tools/kokoro/sintetizar.py no localizado (EDIT_KOKORO_SCRIPT para apuntarlo)"
                .to_string()
        })?;
    let python = std::env::var("EDIT_KOKORO_PYTHON")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "python3".into());
    // Verificación del manifiesto: nombre conocido con hash
    // distinto no se ejecuta (fallback declarado con motivo);
    // nombre fuera del manifiesto se usa declarándolo.
    let v_onnx = verificar_contra_manifiesto(&onnx)?;
    let v_voces = verificar_contra_manifiesto(&voces)?;
    Ok(ModeloKokoro {
        dir,
        onnx,
        voces,
        script,
        python,
        verificado_manifiesto: v_onnx == Some(true) && v_voces == Some(true),
    })
}

/// Disponibilidad declarada sin sintetizar (dry-run / catálogo).
pub fn disponibilidad() -> serde_json::Value {
    match localizar_modelo() {
        Ok(m) => serde_json::json!({
            "backend": "kokoro",
            "modelo_dir": m.dir.display().to_string(),
            "verificado_manifiesto": m.verificado_manifiesto,
            "g2p_es": "edit-g2p-es propio mexicano es-MX (sin espeak-ng): R/rr pesada peso_rr=2 defecto, modismos mexas, emociones centradas",
            "catalogo_voces": douno_core::voz_catalogo::CATALOGO_VOCES.len(),
            "licencia_pesos": "Apache-2.0",
        }),
        Err(motivo) => serde_json::json!({
            "backend": "fallback_formantes",
            "motivo_fallback": motivo,
            "licencia_pesos": "Apache-2.0 (modelo no instalado)",
        }),
    }
}

/// Modo centrado que suena para un perfil: el resuelto al
/// pedir la emoción (neutra si no se pidió o no se conoce).
pub fn modo_de_perfil(perfil: &PerfilVozAbierto) -> &'static ModoEmocion {
    resolver_modo_emocion(&perfil.modo_emocion).1
}

/// Ajuste centrado del modo con la intensidad del perfil:
/// (mult. velocidad, semitonos extra, pausa frase s, pausa
/// cláusula s, alfa de estilo hacia la voz expresiva).
/// Pausas explícitas del perfil ganan a las del modo.
pub fn ajuste_modo(perfil: &PerfilVozAbierto) -> (f64, f64, f64, f64, f64) {
    let modo = modo_de_perfil(perfil);
    let i = perfil.intensidad;
    (
        1.0 + (modo.velocidad - 1.0) * i,
        modo.semitonos * i,
        perfil
            .pausa_frase_s
            .unwrap_or_else(|| (0.25 + (modo.pausa_frase_s - 0.25) * i).max(0.0)),
        perfil
            .pausa_clausula_s
            .unwrap_or_else(|| (0.10 + (modo.pausa_clausula_s - 0.10) * i).max(0.0)),
        (modo.peso_estilo * i).clamp(-1.0, 1.0),
    )
}

/// Mezcla final con el estilo del modo centrado: (1-alfa) de la
/// mezcla pedida + alfa hacia la voz expresiva del modo
/// (alfa <=0.10 a intensidad 1: la identidad manda).
pub fn mezcla_con_estilo(perfil: &PerfilVozAbierto) -> String {
    let modo = modo_de_perfil(perfil);
    let alfa = ajuste_modo(perfil).4;
    let Some(hacia) = modo.estilo_hacia else {
        return perfil.mezcla_spec();
    };
    if alfa.abs() < 1e-9 {
        return perfil.mezcla_spec();
    }
    let mut partes: Vec<(String, f64)> = perfil
        .mezcla
        .iter()
        .map(|(n, p)| (n.clone(), p * (1.0 - alfa)))
        .collect();
    if let Some(fila) = partes.iter_mut().find(|(n, _)| n == hacia) {
        fila.1 += alfa;
    } else {
        partes.push((hacia.to_string(), alfa));
    }
    partes
        .iter()
        .map(|(n, p)| format!("{n}:{p:.4}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Emoción libre -> (mult. velocidad, semitonos extra, ganancia,
/// emoción formante) del modo centrado resuelto. Desconocida =
/// neutra (1.0, 0.0); ningún tipo de emoción se rechaza.
pub fn ajuste_emocion(emocion: &str) -> (f64, f64, f32, Emocion) {
    let (_, modo, _) = resolver_modo_emocion(emocion);
    let formante = match modo.nombre {
        "intima" | "ternura" => Emocion::Intima,
        "dramatica" | "epica" | "suspenso" | "solemne" | "enojo" => {
            Emocion::Cinematografica
        }
        "alegria" | "energia" | "asombro" => Emocion::Energica,
        _ => Emocion::Neutra,
    };
    (modo.velocidad, modo.semitonos, 1.0, formante)
}

/// Desplaza el tono `semitonos` sin cambiar la duración:
/// remuestreo (cambia tono y duración) + WSOLA de vuelta a la
/// duración original. Determinista, sin dependencias.
pub fn desplazar_tono(muestras: &[f32], semitonos: f64) -> Vec<f32> {
    if muestras.len() < 2048 || semitonos.abs() < 0.01 {
        return muestras.to_vec();
    }
    let factor = 2f64.powf(semitonos / 12.0);
    // Remuestreo lineal: leer a paso `factor` sube el tono y
    // acorta (factor>1) o alarga (factor<1) la señal.
    let n_rem = ((muestras.len() as f64) / factor).max(1.0) as usize;
    let mut rem = vec![0.0f32; n_rem];
    for (i, s) in rem.iter_mut().enumerate() {
        let pos = i as f64 * factor;
        let j = pos.floor() as usize;
        let frac = (pos - j as f64) as f32;
        let a = muestras.get(j).copied().unwrap_or(0.0);
        let b = muestras.get(j + 1).copied().unwrap_or(a);
        *s = a + (b - a) * frac;
    }
    // WSOLA: estirar/comprimir `rem` hasta la duración original.
    let objetivo = muestras.len();
    let ventana = 1024usize;
    let salto_salida = ventana / 2;
    if rem.len() < ventana || objetivo < ventana {
        let mut out = rem;
        out.resize(objetivo, 0.0);
        return out;
    }
    let razon = objetivo as f64 / rem.len() as f64; // >1 estira
    let salto_entrada = (salto_salida as f64 / razon).max(1.0);
    let mut out = vec![0.0f32; objetivo + ventana];
    let mut peso = vec![0.0f32; objetivo + ventana];
    let mut pos_salida = 0usize;
    let mut pos_entrada = 0.0f64;
    while pos_salida + ventana <= out.len() && (pos_entrada as usize) + ventana <= rem.len() {
        // Alineación por correlación en ±ventana/4 (WSOLA).
        let centro = pos_entrada as usize;
        let mut mejor = centro;
        if pos_salida > 0 {
            let mut mejor_corr = f32::MIN;
            let desde = centro.saturating_sub(ventana / 4);
            let hasta = (centro + ventana / 4).min(rem.len().saturating_sub(ventana));
            let solape = ventana - salto_salida;
            let mut cand = desde;
            while cand <= hasta {
                let mut corr = 0.0f32;
                let mut i = 0;
                while i < solape {
                    corr += out[pos_salida + i] * rem[cand + i];
                    i += 8; // submuestreo: suficiente para alinear
                }
                if corr > mejor_corr {
                    mejor_corr = corr;
                    mejor = cand;
                }
                cand += 16;
            }
        }
        for i in 0..ventana {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / ventana as f32).cos();
            out[pos_salida + i] += rem[mejor + i] * w;
            peso[pos_salida + i] += w;
        }
        pos_salida += salto_salida;
        pos_entrada += salto_entrada;
        if pos_salida >= objetivo {
            break;
        }
    }
    let mut resultado: Vec<f32> = out[..objetivo]
        .iter()
        .zip(&peso[..objetivo])
        .map(|(s, w)| if *w > 1e-6 { s / w } else { *s })
        .collect();
    // Cola sin cubrir (razones extremas): repetir el último tramo
    // con fundido en vez de silencio seco, declarado por diseño.
    let cubierto = pos_salida.min(objetivo);
    if cubierto < objetivo && cubierto > 0 {
        for i in cubierto..objetivo {
            let origen = cubierto - 1 - (i - cubierto) % cubierto.max(1);
            let fundido = 1.0 - (i - cubierto) as f32 / (objetivo - cubierto).max(1) as f32;
            resultado[i] = resultado[origen] * fundido;
        }
    }
    resultado
}

fn huella_pcm16(muestras: &[f32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in muestras {
        let s = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        for b in s.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("fnv1a64:{h:016x}")
}

/// WAV PCM16 estéreo 48 kHz (contrato de ingesta del journal).
pub fn wav_estereo_48k(muestras: &[f32]) -> Vec<u8> {
    let datos_len = (muestras.len() * 4) as u32;
    let mut out = Vec::with_capacity(44 + datos_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + datos_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // estéreo
    out.extend_from_slice(&SR.to_le_bytes());
    out.extend_from_slice(&(SR * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&datos_len.to_le_bytes());
    for v in muestras {
        let s = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&s.to_le_bytes());
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Lee un WAV PCM16 (mono o estéreo) -> (mono f32, sr).
fn leer_wav_pcm16(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("salida Kokoro no es WAV RIFF".into());
    }
    let (mut canales, mut sr, mut datos): (u16, u32, Option<&[u8]>) = (1, 24_000, None);
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        let cuerpo = bytes
            .get(i + 8..(i + 8 + len).min(bytes.len()))
            .unwrap_or(&[]);
        match id {
            b"fmt " if cuerpo.len() >= 16 => {
                canales = u16::from_le_bytes(cuerpo[2..4].try_into().unwrap()).max(1);
                sr = u32::from_le_bytes(cuerpo[4..8].try_into().unwrap());
            }
            b"data" => datos = Some(cuerpo),
            _ => {}
        }
        i += 8 + len + (len % 2);
    }
    let datos = datos.ok_or("WAV Kokoro sin chunk data")?;
    let mut mono = Vec::with_capacity(datos.len() / 2 / canales as usize);
    for frame in datos.chunks_exact(2 * canales as usize) {
        let mut suma = 0.0f32;
        for c in 0..canales as usize {
            suma +=
                i16::from_le_bytes(frame[c * 2..c * 2 + 2].try_into().unwrap()) as f32 / 32767.0;
        }
        mono.push(suma / canales as f32);
    }
    if mono.is_empty() || sr == 0 {
        return Err("WAV Kokoro vacío".into());
    }
    Ok((mono, sr))
}

fn remuestrear(muestras: &[f32], sr_origen: u32, sr_destino: u32) -> Vec<f32> {
    if sr_origen == sr_destino {
        return muestras.to_vec();
    }
    let n =
        ((muestras.len() as u64 * u64::from(sr_destino)) / u64::from(sr_origen)).max(1) as usize;
    let paso = f64::from(sr_origen) / f64::from(sr_destino);
    (0..n)
        .map(|i| {
            let pos = i as f64 * paso;
            let j = pos.floor() as usize;
            let frac = (pos - j as f64) as f32;
            let a = muestras.get(j).copied().unwrap_or(0.0);
            let b = muestras.get(j + 1).copied().unwrap_or(a);
            a + (b - a) * frac
        })
        .collect()
}

/// Fallback declarado: vista previa por formantes con la F0 del
/// perfil, su velocidad, emoción mapeada y semitonos en la F0.
/// Temporización/sincronización reales; no es la voz Kokoro.
fn sintetizar_fallback(perfil: &PerfilVozAbierto, texto: &str, semilla: u64) -> Vec<f32> {
    let (mult_vel, st_extra, _, _, _) = ajuste_modo(perfil);
    let ganancia = 1.0f32;
    let emocion = ajuste_emocion(&perfil.modo_emocion).3;
    let controles = ControlesVoz {
        velocidad: (perfil.velocidad * mult_vel).clamp(0.5, 2.0) as f32,
        emocion,
        f0_base: (perfil.f0_base * 2f64.powf((perfil.semitonos + st_extra) / 12.0))
            .clamp(60.0, 400.0) as f32,
        ..Default::default()
    };
    let segmentos = prosodia(texto, &controles);
    let mut muestras = render_formante(&segmentos, semilla);
    for m in &mut muestras {
        *m *= ganancia;
    }
    // Normalización por RMS con techo: el resonador de formantes
    // puede dar un pico aislado enorme según F0 y la normalización
    // por pico aplastaría el resto a casi silencio.
    let nivel = rms(&muestras);
    if nivel > 1e-9 {
        let g = 0.12 / nivel;
        for m in &mut muestras {
            *m = (*m * g).clamp(-0.89, 0.89);
        }
    }
    muestras
}

fn sintetizar_kokoro(
    modelo: &ModeloKokoro,
    perfil: &PerfilVozAbierto,
    texto: &str,
) -> Result<(Vec<f32>, Vec<String>, &'static str), String> {
    let (mult_vel, st_extra, pausa_frase, pausa_clausula, alfa_estilo) = ajuste_modo(perfil);
    let ganancia = 1.0f32;
    let velocidad = (perfil.velocidad * mult_vel).clamp(0.5, 2.0);
    let temporal = std::env::temp_dir().join(format!(
        "edit-kokoro-{}-{}.wav",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    // Español: fonemas del G2P propio, espeak-ng no se carga.
    // Otro idioma: el script fonemiza con espeak-ng separado y
    // lo declara; aquí también queda nombrado en el recibo.
    let es_espanol = perfil.idioma.to_lowercase().starts_with("es");
    let peninsular = perfil.dialecto.contains("peninsular");
    // Modismos mexas: prosodia propia antes de fonemizar.
    let texto_prosodia = if es_espanol && perfil.modismos_mex && !peninsular {
        moldear_mexicano(texto)
    } else {
        texto.to_string()
    };
    let modo = modo_de_perfil(perfil);
    let fonemas = es_espanol.then(|| {
        moldear_fonemas(
            &texto_a_fonemas_es_peso(&texto_prosodia, peninsular, perfil.peso_rr),
            modo.silencios && perfil.intensidad > 0.0,
        )
    });
    let g2p = if es_espanol {
        "edit-g2p-es"
    } else {
        "espeak-ng-separado"
    };
    let mut comando = Command::new(&modelo.python);
    comando
        .arg(&modelo.script)
        .arg("--texto")
        .arg(texto)
        .arg("--mezcla")
        .arg(mezcla_con_estilo(perfil))
        .arg("--velocidad")
        .arg(format!("{velocidad:.4}"))
        .arg("--idioma")
        .arg(&perfil.idioma)
        .arg("--pausa-frase")
        .arg(format!("{pausa_frase:.3}"))
        .arg("--pausa-clausula")
        .arg(format!("{pausa_clausula:.3}"))
        .arg("--peso-rr")
        .arg(format!("{}", perfil.peso_rr))
        .arg("--modelo-dir")
        .arg(&modelo.dir)
        .arg("--salida")
        .arg(&temporal)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(f) = &fonemas {
        comando.arg("--fonemas").arg(f);
    }
    let mut hijo = comando.spawn().map_err(|e| {
        format!(
            "no se pudo ejecutar {} {}: {e}",
            modelo.python,
            modelo.script.display()
        )
    })?;
    // Timeout declarado: un puente colgado no cuelga el editor;
    // al vencer se mata el proceso y el fallback lo nombra.
    let timeout_s: u64 = std::env::var("EDIT_KOKORO_TIMEOUT_S")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(120);
    let inicio = Instant::now();
    let salida = loop {
        match hijo.try_wait() {
            Ok(Some(_)) => {
                break hijo
                    .wait_with_output()
                    .map_err(|e| format!("puente Kokoro sin salida legible: {e}"))?;
            }
            Ok(None) => {
                if inicio.elapsed() > Duration::from_secs(timeout_s) {
                    let _ = hijo.kill();
                    let _ = hijo.wait();
                    let _ = std::fs::remove_file(&temporal);
                    return Err(format!(
                        "puente Kokoro excedió el timeout de {timeout_s}s (EDIT_KOKORO_TIMEOUT_S) y fue detenido"
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("puente Kokoro ilegible: {e}")),
        }
    };
    let stdout = String::from_utf8_lossy(&salida.stdout).to_string();
    let stderr = String::from_utf8_lossy(&salida.stderr).to_string();
    if !salida.status.success() {
        let _ = std::fs::remove_file(&temporal);
        return Err(format!(
            "inferencia Kokoro falló ({}): {}",
            salida.status,
            stderr.trim().chars().take(400).collect::<String>()
        ));
    }
    let bytes = std::fs::read(&temporal).map_err(|e| format!("Kokoro no dejó WAV legible: {e}"))?;
    let _ = std::fs::remove_file(&temporal);
    let (mono, sr) = leer_wav_pcm16(&bytes)?;
    let mut muestras = remuestrear(&mono, sr, SR);
    let mut ajustes = Vec::new();
    if !modelo.verificado_manifiesto {
        ajustes.push(
            "modelo fuera del manifiesto empaquetado: usado sin verificar sha256 (declarado)"
                .into(),
        );
    }
    if es_espanol {
        ajustes.push(format!(
            "g2p propio edit-g2p-es{} sin espeak-ng; dialecto {}; peso_rr={} ({}); modismos_mex={}; texto_prosodia: {:?}; fonemas: {}",
            if peninsular {
                " peninsular (θ/ʎ)"
            } else {
                " mexicano (seseo/yeísmo/t dental/tj diptongo)"
            },
            perfil.dialecto,
            perfil.peso_rr,
            crate::g2p_kokoro::destino_rr(perfil.peso_rr),
            perfil.modismos_mex,
            texto_prosodia,
            fonemas.as_deref().unwrap_or_default()
        ));
        ajustes.push(format!(
            "emocion centrada: modo {} (pedida {:?}, intensidad {}, velocidad x{mult_vel:.3}, tono {st_extra:+.2} st, pausas frase {pausa_frase:.2}s/clausula {pausa_clausula:.2}s, estilo hacia {:?} alfa {alfa_estilo:.3}, silencios {})",
            modo.nombre,
            perfil.emocion,
            perfil.intensidad,
            modo.estilo_hacia,
            modo.silencios
        ));
    } else {
        ajustes.push(format!(
            "idioma {:?}: fonemizado con espeak-ng como herramienta separada (GPL, no empaquetada por EdiT)",
            perfil.idioma
        ));
    }
    // El script declara voces de la mezcla ausentes en el modelo
    // y sustituciones de idioma: se propagan al recibo.
    if let Ok(recibo) = serde_json::from_str::<serde_json::Value>(stdout.trim()) {
        for clave in ["voces_no_disponibles", "ajustes"] {
            if let Some(xs) = recibo.get(clave).and_then(|v| v.as_array()) {
                for x in xs {
                    if let Some(t) = x.as_str() {
                        ajustes.push(format!("kokoro: {t}"));
                    }
                }
            }
        }
    }
    let st_total = perfil.semitonos + st_extra;
    if st_total.abs() >= 0.01 {
        muestras = desplazar_tono(&muestras, st_total);
        ajustes.push(format!(
            "tono desplazado {st_total:+.2} semitonos sin cambiar duración (remuestreo+WSOLA)"
        ));
    }
    for m in &mut muestras {
        *m *= ganancia;
    }
    normalizar_pico(&mut muestras, 0.89);
    Ok((muestras, ajustes, g2p))
}

/// Sintetiza `texto` con el perfil abierto. Nunca rechaza por
/// tipo de voz: Kokoro si el modelo está, fallback formantes
/// declarado si no. Devuelve muestras mono 48 kHz + recibo.
pub fn sintetizar(perfil: &PerfilVozAbierto, texto: &str, semilla: u64) -> (Vec<f32>, ReciboVoz) {
    let texto = if texto.trim().is_empty() {
        "Hola."
    } else {
        texto
    };
    let mut ajustes = perfil.ajustes.clone();
    // Texto con prosodia de modismos mexas (también en fallback:
    // las pausas/énfasis se oyen en la referencia por formantes).
    let es_espanol = perfil.idioma.to_lowercase().starts_with("es");
    let texto_moldeado;
    let texto = if es_espanol && perfil.modismos_mex && !perfil.dialecto.contains("peninsular") {
        texto_moldeado = moldear_mexicano(texto);
        if texto_moldeado != texto {
            ajustes.push(format!(
                "modismos mexas moldeados: {texto:?} -> {texto_moldeado:?}"
            ));
        }
        texto_moldeado.as_str()
    } else {
        texto
    };
    ajustes.push(format!(
        "dialecto {}; peso_rr={} (R/rr {}); modo_emocion={} intensidad={}",
        perfil.dialecto,
        perfil.peso_rr,
        crate::g2p_kokoro::destino_rr(perfil.peso_rr),
        perfil.modo_emocion,
        perfil.intensidad
    ));
    let (muestras, backend, motivo, g2p, modelo_json) = match localizar_modelo() {
        Ok(modelo) => {
            let modelo_json = modelo.a_json();
            match sintetizar_kokoro(&modelo, perfil, texto) {
                Ok((muestras, ajustes_kokoro, g2p)) => {
                    ajustes.extend(ajustes_kokoro);
                    (muestras, "kokoro", None, g2p, modelo_json)
                }
                Err(motivo) => (
                    sintetizar_fallback(perfil, texto, semilla),
                    "fallback_formantes",
                    Some(motivo),
                    "formantes",
                    modelo_json,
                ),
            }
        }
        Err(motivo) => (
            sintetizar_fallback(perfil, texto, semilla),
            "fallback_formantes",
            Some(motivo.clone()),
            "formantes",
            serde_json::json!({"instalado": false, "motivo": motivo}),
        ),
    };
    let pico = muestras.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let declaracion = if backend == "kokoro" {
        format!(
            "voz Kokoro-82M int8 (pesos Apache-2.0) {} con mezcla {} a velocidad {} y {} semitonos; R/rr pesada peso_rr={} ({}), modismos_mex={}, emoción centrada {:?} (modo {}, intensidad {}) declarados",
            perfil.dialecto,
            mezcla_con_estilo(perfil),
            perfil.velocidad,
            perfil.semitonos,
            perfil.peso_rr,
            crate::g2p_kokoro::destino_rr(perfil.peso_rr),
            perfil.modismos_mex,
            perfil.emocion,
            perfil.modo_emocion,
            perfil.intensidad
        )
    } else {
        "fallback declarado por formantes de EdiT Voice: temporización y referencia de sincronización con F0/velocidad/emoción del perfil; NO es la voz Kokoro pedida (instala el modelo Apache-2.0 ~116MB en EDIT_KOKORO_DIR para que suene)".into()
    };
    let recibo = ReciboVoz {
        backend,
        licencia_pesos: "Apache-2.0",
        motivo_fallback: motivo,
        perfil: perfil.a_json(),
        ajustes,
        archivo: None,
        sr: SR,
        muestras: muestras.len() as u64,
        duracion_s: muestras.len() as f64 / f64::from(SR),
        rms: rms(&muestras),
        pico,
        huella_pcm16: huella_pcm16(&muestras),
        g2p,
        modelo: modelo_json,
        declaracion,
    };
    (muestras, recibo)
}

/// Sintetiza y escribe el WAV (sin sobrescribir) + devuelve el
/// recibo con `archivo`. Error solo por E/S del destino.
pub fn sintetizar_a_wav(
    perfil: &PerfilVozAbierto,
    texto: &str,
    semilla: u64,
    destino: &Path,
) -> Result<ReciboVoz, String> {
    let (muestras, mut recibo) = sintetizar(perfil, texto, semilla);
    if muestras.is_empty() || muestras.iter().any(|v| !v.is_finite()) {
        return Err("la síntesis de voz produjo audio vacío o no finito".into());
    }
    if let Some(padre) = destino.parent() {
        if !padre.as_os_str().is_empty() {
            std::fs::create_dir_all(padre)
                .map_err(|e| format!("no se crea {}: {e}", padre.display()))?;
        }
    }
    // Publicación sin sobrescribir: enlace duro desde temporal.
    let temporal = destino.with_extension(format!("tmp-{}.wav", std::process::id()));
    std::fs::write(&temporal, wav_estereo_48k(&muestras))
        .map_err(|e| format!("no se escribe {}: {e}", temporal.display()))?;
    let enlace = std::fs::hard_link(&temporal, destino);
    let _ = std::fs::remove_file(&temporal);
    enlace.map_err(|e| format!("no se crea {} (¿ya existe?): {e}", destino.display()))?;
    recibo.archivo = Some(destino.display().to_string());
    Ok(recibo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn perfil(v: serde_json::Value) -> PerfilVozAbierto {
        PerfilVozAbierto::desde_json(&v)
    }

    #[test]
    fn fallback_declarado_sin_modelo_y_voz_abierta() {
        // Sin depender del entorno: si hubiera modelo instalado,
        // backend kokoro también es válido; lo que se exige es
        // recibo honesto y audio real para una voz inventada.
        let p = perfil(json!({
            "catalogo_id": "voz-que-no-existe",
            "mezcla": {"inventada": 2, "ef_dora": 1},
            "emocion": "melancolía cósmica",
            "velocidad": 1.1, "semitonos": 3
        }));
        let (muestras, recibo) = sintetizar(&p, "Hola, esta es mi voz abierta.", 7);
        assert!(muestras.len() > SR as usize / 2);
        assert!(rms(&muestras) > 0.001);
        assert_eq!(recibo.perfil["catalogo_id"], json!("voz-que-no-existe"));
        if recibo.backend == "fallback_formantes" {
            assert!(recibo.motivo_fallback.is_some());
            assert!(recibo.declaracion.contains("NO es la voz Kokoro"));
        } else {
            assert_eq!(recibo.backend, "kokoro");
            assert!(recibo.motivo_fallback.is_none());
        }
    }

    #[test]
    fn semitonos_conservan_duracion_y_mueven_tono() {
        // Seno 200 Hz: +12 st debe sonar ~400 Hz con igual duración.
        let muestras: Vec<f32> = (0..SR as usize)
            .map(|i| (std::f32::consts::TAU * 200.0 * i as f32 / SR as f32).sin() * 0.5)
            .collect();
        let subida = desplazar_tono(&muestras, 12.0);
        assert_eq!(subida.len(), muestras.len());
        let cruces = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let (a, b) = (cruces(&muestras), cruces(&subida));
        assert!(b > a * 3 / 2, "cruces {a} -> {b} (esperado ~2x)");
        let bajada = desplazar_tono(&muestras, -12.0);
        assert_eq!(bajada.len(), muestras.len());
        assert!(cruces(&bajada) < a, "cruces {a} -> {}", cruces(&bajada));
    }

    #[test]
    fn emocion_libre_mapea_y_desconocida_es_neutra() {
        assert_eq!(ajuste_emocion("susurro íntimo").3, Emocion::Intima);
        assert_eq!(
            ajuste_emocion("tráiler cinematográfico").3,
            Emocion::Cinematografica
        );
        assert_eq!(ajuste_emocion("alegre y enérgica").3, Emocion::Energica);
        let (vel, st, _, em) = ajuste_emocion("emoción inventada xyz");
        assert_eq!((vel, st, em), (1.0, 0.0, Emocion::Neutra));
    }

    #[test]
    fn modo_centrado_estilo_y_pausas_sin_descentrar() {
        let p = perfil(json!({
            "catalogo_id": "luma-citlali", "emocion": "alegría"
        }));
        assert_eq!(p.peso_rr, 2.0);
        assert!(p.modismos_mex);
        let (mult, st, pf, pc, alfa) = ajuste_modo(&p);
        assert!((mult - 1.04).abs() < 1e-9 && (st - 0.6).abs() < 1e-9);
        assert!((pf - 0.20).abs() < 1e-9 && (pc - 0.08).abs() < 1e-9);
        assert!((alfa - 0.10).abs() < 1e-9, "identidad manda: alfa {alfa}");
        // Mezcla final: 0.9 de la pedida + 0.1 hacia af_heart.
        let spec = mezcla_con_estilo(&p);
        assert!(spec.contains("ef_dora:0.6750"), "{spec}");
        assert!(spec.contains("af_heart:0.3250"), "{spec}");
        // Sin emoción pedida: neutra, mezcla intacta.
        let q = perfil(json!({"catalogo_id": "douno-cuauhtemoc"}));
        assert_eq!(q.modo_emocion, "neutra");
        assert_eq!(mezcla_con_estilo(&q), q.mezcla_spec());
        // Pausa explícita gana al modo; intensidad escala.
        let r = perfil(json!({
            "emocion": "dramática", "intensidad": 2, "pausa_frase_s": 1.2
        }));
        let (_, _, pf, _, alfa) = ajuste_modo(&r);
        assert_eq!(pf, 1.2);
        assert!((alfa - 0.20).abs() < 1e-9);
        assert!(modo_de_perfil(&r).silencios);
    }

    #[test]
    fn manifiesto_rust_y_json_empaquetado_coinciden() {
        let ruta = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/kokoro/manifiesto.json");
        let texto = std::fs::read_to_string(&ruta)
            .unwrap_or_else(|e| panic!("manifiesto {}: {e}", ruta.display()));
        let json: serde_json::Value = serde_json::from_str(&texto).unwrap();
        let archivos = json["archivos"].as_array().unwrap();
        assert_eq!(archivos.len(), MANIFIESTO_KOKORO.len());
        for (nombre, bytes, sha) in MANIFIESTO_KOKORO {
            let fila = archivos
                .iter()
                .find(|a| a["nombre"] == json!(*nombre))
                .unwrap_or_else(|| panic!("{nombre} fuera del manifiesto.json"));
            assert_eq!(fila["bytes"].as_u64(), Some(*bytes), "{nombre}");
            assert_eq!(fila["sha256"].as_str(), Some(*sha), "{nombre}");
        }
        assert!(
            json["licencia_puente"]
                .as_str()
                .unwrap()
                .contains("espeak-ng GPL NO se empaqueta")
        );
    }

    #[test]
    fn verificar_manifiesto_rechaza_corrupto_y_declara_ajeno() {
        let dir = std::env::temp_dir().join(format!("edit-kokoro-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Nombre del manifiesto con contenido falso: no se ejecuta.
        let falso = dir.join("kokoro-v1.0.int8.onnx");
        std::fs::write(&falso, b"no soy el modelo").unwrap();
        let err = verificar_contra_manifiesto(&falso).unwrap_err();
        assert!(err.contains("no se ejecuta"), "{err}");
        // Nombre ajeno: fuera del manifiesto, declarado (None).
        let ajeno = dir.join("otro-modelo.onnx");
        std::fs::write(&ajeno, b"x").unwrap();
        assert_eq!(verificar_contra_manifiesto(&ajeno).unwrap(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirs_datos_usuario_cubren_plataformas() {
        // Sin depender del entorno del CI: al menos una ruta de
        // datos de usuario termina en kokoro si hay HOME/LOCALAPPDATA.
        let dirs = dirs_datos_usuario();
        if std::env::var_os("HOME").is_some() || std::env::var_os("LOCALAPPDATA").is_some() {
            assert!(dirs.iter().any(|d| d.ends_with("kokoro")), "{dirs:?}");
        }
    }

    /// Real, con modelo instalado: EDIT_KOKORO_DIR + EDIT_KOKORO_PYTHON
    /// apuntando al venv. Genera muestras comparativas graves/
    /// agudas en EDIT_VOZ_MUESTRAS_DIR si se declara.
    /// `cargo test -p douno-gen-audio kokoro_real -- --ignored --nocapture`
    #[test]
    #[ignore = "requiere modelo Kokoro instalado (EDIT_KOKORO_DIR)"]
    fn kokoro_real_g2p_propio_y_graves_agudas() {
        let modelo = localizar_modelo().expect("modelo Kokoro instalado");
        assert!(modelo.verificado_manifiesto, "sha256 del manifiesto");
        let texto = "Qué onda, órale, qué chido quedó el video. Rosa corre tras el perro por la terraza, pero Ricardo ríe en la tierra. Ándale, ahorita lo revisamos tantito y va que va.";
        for id in [
            "luma-clara",
            "douno-profundo",
            "douno-grave",
            "luma-grave",
            "luma-aguda",
            "luma-cristal",
            "douno-agudo",
            "luma-citlali",
            "luma-xochitl",
            "douno-rodrigo",
            "douno-cuauhtemoc",
        ] {
            let p = perfil(json!({"catalogo_id": id}));
            let (muestras, recibo) = sintetizar(&p, texto, 7);
            assert_eq!(
                recibo.backend, "kokoro",
                "{id}: {:?}",
                recibo.motivo_fallback
            );
            assert_eq!(recibo.g2p, "edit-g2p-es", "{id}");
            assert_eq!(p.peso_rr, 2.0, "{id} R/rr pesada por defecto");
            assert!(
                recibo.ajustes.iter().any(|a| a.contains("rɾ")),
                "{id} fonemas con rɾ pesada: {:?}",
                recibo.ajustes
            );
            assert!(
                recibo.ajustes.iter().any(|a| a.contains("¡qué onda!")),
                "{id} modismos moldeados: {:?}",
                recibo.ajustes
            );
            assert_eq!(recibo.modelo["verificado_manifiesto"], json!(true));
            assert!(rms(&muestras) > 0.01, "{id} rms {}", rms(&muestras));
            println!(
                "{id}: dur {:.2}s rms {:.4} semitonos {} ajustes {:?}",
                recibo.duracion_s, recibo.rms, p.semitonos, recibo.ajustes
            );
            if let Ok(dir) = std::env::var("EDIT_VOZ_MUESTRAS_DIR") {
                let destino = Path::new(&dir).join(format!("{id}.wav"));
                if destino.exists() {
                    std::fs::remove_file(&destino).unwrap();
                }
                sintetizar_a_wav(&p, texto, 7, &destino).unwrap();
            }
        }
    }

    #[test]
    fn wav_y_lectura_roundtrip() {
        let muestras: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let bytes = wav_estereo_48k(&muestras);
        let (mono, sr) = leer_wav_pcm16(&bytes).unwrap();
        assert_eq!(sr, SR);
        assert_eq!(mono.len(), muestras.len());
        assert!((mono[100] - muestras[100]).abs() < 0.001);
    }
}
