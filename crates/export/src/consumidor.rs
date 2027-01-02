//! Consumidor real de `Project.params` en preview/render/export.
//!
//! Hasta aquí los parámetros color/audio/motion/vfx/3d/export que
//! la shell HTML y la IA/MCP journalan vía `Command::SetParam`
//! vivían en el proyecto con undo exacto, pero ningún motor los
//! leía: cambiar exposición o gain no cambiaba ni un píxel ni una
//! muestra. Este módulo es el puente que faltaba: traduce cada
//! param de dominio de render a las opciones tipadas que el motor
//! nativo ya sabe ejecutar (`OpcionesNativas`: grade/LUT, balances
//! por tramo, loudness, mezcla gain/pan/mute/solo, opacidad,
//! grano, transiciones, retimes τ, cues, balance temperatura/tint
//! Bradford como matriz 3×3 en lineal, y geometría/fps de salida
//! como reescalado + retime declarados) y devuelve un recibo
//! honesto: qué se aplicó y qué abstiene nombrado porque hoy no
//! tiene consumidor. Buses genéricos con ruta real, limpieza
//! bool/texto a `LimpiezaNativa`, y Motion/VFX/3D desde params
//! con payload resoluble (JSON o campos tipados) a capas,
//! efectos y escenas reales. Nada se ignora en silencio: todo
//! param de render aparece en `aplicados` o en `abstenciones`.
//!
//! La misma traducción alimenta preview (`aplicar_preview_rgb8`),
//! render nativo (`render_con_params`) y entrega con preset +
//! QC (`entregar_desde_params`, el `ex.out` real): una sola
//! semántica, sin divergencia preview/export.

use crate::entrega_preset::{
    exportar_preset_nativo_con_bitrate, exportar_preset_nativo_con_revision,
};
use crate::loudness::ObjetivoLoudness;
use crate::native::{
    AjusteMezcla, BalanceTramo, ControlEntrega, CueNativo, EfectoNativo, FxClipConsumo, GranoConsumo,
    LimpiezaNativa, MatrizTramo,
    MezclaConsumo, OpacidadConsumo, OpcionesNativas, RetimeNativo, TransicionNativa,
};
use crate::{BitrateFijo, InformeEntregaNativa, InformeNativo, PresetNativo};
use douno_color::PreviewGrade;
use douno_core::{ParamValue, Project, Rational, Result, TrackKind};
use douno_linear_render::clip_fx::{self, Kind as FxKind};
use douno_linear_render::dissolve;
use douno_linear_render::keying::{KeyMode, Keyer};
use douno_linear_render::mask_fx::FeatherMask;
use douno_linear_render::retime::{Ramp, RateKey};
use douno_linear_render::scene3d::{
    Camara, Escena, Geometria, Luz, LuzTipo, Material, Objeto, Transform,
};
use douno_linear_render::vfx::{Roto, RotoKey};
use douno_motion_graphics as motion;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Recibo de consumo: la evidencia de qué params llegaron al
/// motor y cuáles abstienen con motivo nombrado.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ReciboConsumo {
    /// `clave -> detalle de dónde se aplicó`.
    pub aplicados: Vec<String>,
    /// `clave: motivo de abstención nombrado`.
    pub abstenciones: Vec<String>,
    /// Params de dominios que no son de render (intent, memoria,
    /// budget, sem…): viven en el proyecto, no en el cuadro.
    pub otros_params: usize,
}

impl ReciboConsumo {
    fn ok(&mut self, clave: &str, detalle: &str) {
        self.aplicados.push(format!("{clave} -> {detalle}"));
    }
    fn abst(&mut self, clave: &str, motivo: &str) {
        self.abstenciones.push(format!("{clave}: {motivo}"));
    }
    pub fn a_json(&self) -> serde_json::Value {
        serde_json::json!({
            "aplicados": self.aplicados,
            "abstenciones": self.abstenciones,
            "otros_params": self.otros_params,
        })
    }
}

/// Geometría/fps de salida pedidos por params de export. No es
/// una opción del cuadro: ajusta el perfil de salida del clon de
/// render (`aplicar_salida_export`) con reescalado y retime por
/// fronteras declarados, conservando duración y audio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SalidaExport {
    pub geometria: Option<(u32, u32)>,
    pub fps: Option<Rational>,
}

impl SalidaExport {
    pub fn vacia(&self) -> bool {
        self.geometria.is_none() && self.fps.is_none()
    }
    pub fn descripcion(&self) -> String {
        let geo = self
            .geometria
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "perfil".into());
        let fps = self
            .fps
            .map(|f| format!("{}/{}", f.num, f.den))
            .unwrap_or_else(|| "perfil".into());
        format!("geometría {geo}, fps {fps}")
    }
}

/// Resultado de consumir los params: opciones listas para el
/// motor nativo + preset/draft/bitrate/salida de entrega si los
/// params de export los fijaron + el recibo.
/// Trabajo de cola de entrega journalado (`export|proyecto|cola`):
/// nombre base dentro de `entregas/` + preset/draft propios. Lo
/// ejecuta la superficie (`ex.out` del puente) con `ColaEntrega`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrabajoColaParams {
    pub salida: String,
    pub preset: Option<PresetNativo>,
    pub draft: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct ConsumoParams {
    pub opciones: OpcionesNativas,
    pub preset: Option<PresetNativo>,
    pub draft: Option<bool>,
    pub bitrate: Option<BitrateFijo>,
    pub salida: SalidaExport,
    pub cola: Vec<TrabajoColaParams>,
    pub recibo: ReciboConsumo,
}

fn num(v: &ParamValue) -> Option<f64> {
    match v {
        ParamValue::Num { v } => Some(*v),
        _ => None,
    }
}
fn texto(v: &ParamValue) -> Option<&str> {
    match v {
        ParamValue::Text { v } => Some(v),
        _ => None,
    }
}
fn booleano(v: &ParamValue) -> Option<bool> {
    match v {
        ParamValue::Bool { v } => Some(*v),
        _ => None,
    }
}
fn nums3(v: &ParamValue) -> Option<[f32; 3]> {
    match v {
        ParamValue::Nums { v } if v.len() == 3 => Some([v[0] as f32, v[1] as f32, v[2] as f32]),
        _ => None,
    }
}

fn clip_de<'a>(p: &'a Project, id: u64) -> Option<(u64, &'a douno_core::Clip)> {
    p.tracks
        .iter()
        .find_map(|t| t.clips.iter().find(|c| c.id == id).map(|c| (t.id, c)))
}

fn id_destino(target: &str, prefijo: &str) -> Option<u64> {
    target.strip_prefix(prefijo)?.parse().ok()
}

/// Tipo de transición por nombre de superficie (es/en) a la
/// `Spec` del motor. Morphing abstiene: exige malla aprobada.
fn tipo_transicion(nombre: &str) -> Option<dissolve::Kind> {
    use dissolve::Kind::*;
    Some(match nombre.to_ascii_lowercase().as_str() {
        "disolucion" | "disolución" | "dissolve" | "crossfade" => Dissolve,
        "cortinilla" | "wipe" => Wipe,
        "empuje" | "push" => Push,
        "deslizamiento" | "slide" => Slide,
        "negro" | "black" | "dip_black" => Black,
        "tinta" | "ink" => Ink,
        "metabolas" | "metaballs" => Metaballs,
        "derretimiento" | "melt" => Melt,
        "niebla" | "fog" => Fog,
        "escarcha" | "frost" => Frost,
        "gotas" | "rain" => Rain,
        "papel" | "paper" => Paper,
        "quemado" | "burn" => Burn,
        "cristal" | "shatter" => Shatter,
        "caida" | "caída" | "drop" => Drop,
        "panal" | "hex" => Hex,
        "ceniza" | "dust" => Dust,
        "agujero" | "hole" => Hole,
        "eclipse" => Eclipse,
        "planeta" | "planet" => Planet,
        "bokeh" => Bokeh,
        "persiana" | "strips" => Strips,
        "cristal_pane" | "pane" => Pane,
        "onda" | "shock" => Shock,
        "tambor" | "drum" => Drum,
        "droste" => Droste,
        "slit" => Slit,
        "eco" | "echo" => Echo,
        "rampa" | "ramp" => Ramp,
        "flujo" | "flow" => Flow,
        "luma" | "luma_wipe" => LumaWipe,
        "geodesica" | "geodésica" | "geodesic" => Geodesic,
        "morphing" | "morph" => Morphing,
        _ => return None,
    })
}

fn preset_de_nombre(nombre: &str) -> Option<PresetNativo> {
    if let Ok(p) = PresetNativo::desde_nombre(nombre) {
        return Some(p);
    }
    // Alias de superficie declarados (la shell fijó "web-1080"
    // antes de que existiera consumidor; se mapea, no se finge).
    Some(match nombre.to_ascii_lowercase().as_str() {
        "web-1080" | "web" | "mp4" | "distribucion" | "distribución" => {
            PresetNativo::Mp4Distribucion
        }
        "master" | "y4m" | "archivo" => PresetNativo::MasterY4mWav,
        "mov" => PresetNativo::MovDistribucion,
        "mkv" => PresetNativo::MkvDistribucion,
        "webm" => PresetNativo::WebmDistribucion,
        "gif" => PresetNativo::GifAnimado,
        "hdr10" | "hdr" => PresetNativo::Mp4Hdr10,
        "hevc" => PresetNativo::Mp4Hevc,
        _ => return None,
    })
}

/// Temperatura/tint en curso de composición: llegan como params
/// separados (matiz ordena antes que temperatura en el BTreeMap)
/// y la matriz Bradford se calcula una vez con ambos.
#[derive(Default, Clone)]
struct TempParcial {
    kelvin: Option<(String, f64)>,
    /// (clave, valor slider -100..100); Duv = valor * 0.0002.
    tint: Option<(String, f64)>,
    inicio: u64,
    fin: u64,
}

/// Salida export en curso: resolucion fija el par; ancho/alto
/// explícitos mandan sobre el componente que nombran, en
/// cualquier orden de llegada.
#[derive(Default)]
struct SalidaParcial {
    resolucion: Option<(u32, u32)>,
    ancho: Option<u32>,
    alto: Option<u32>,
    fps: Option<Rational>,
}

#[derive(Default)]
struct CueParcial {
    start: Option<u64>,
    frames: Option<u64>,
    text: Option<String>,
    claves: Vec<String>,
}

/// Traduce `p.params` a opciones del motor nativo con recibo.
/// No toca disco salvo comprobar que una LUT `.cube` declarada
/// existe (si no, abstiene nombrada en vez de fallar a mitad).
pub fn consumir_params(p: &Project) -> ConsumoParams {
    let mut opciones = OpcionesNativas::default();
    let mut recibo = ReciboConsumo::default();
    let mut preset: Option<PresetNativo> = None;
    let mut draft: Option<bool> = None;
    let mut bitrate_video: Option<u32> = None;
    let mut bitrate_audio: Option<u32> = None;
    let mut grade = PreviewGrade::default();
    let mut hay_grade = false;
    let mut loudness_lufs: Option<f64> = None;
    let mut techo_dbtp: f64 = -1.0;
    let mut cues: BTreeMap<String, CueParcial> = BTreeMap::new();
    // transiciones por clip: (kind, frames, claves)
    let mut transiciones: BTreeMap<u64, (Option<String>, Option<u64>, Vec<String>)> =
        BTreeMap::new();
    // bypass de grano por clip (true = grano apagado)
    let mut limpieza = LimpiezaParams::default();
    let mut grano_bypass: BTreeMap<u64, bool> = BTreeMap::new();
    let mut grano_claves: BTreeMap<u64, String> = BTreeMap::new();
    let mut temp_global = TempParcial::default();
    let mut temp_clip: BTreeMap<u64, TempParcial> = BTreeMap::new();
    let mut salida_parcial = SalidaParcial::default();
    let mut cola: Vec<TrabajoColaParams> = Vec::new();
    // Capas motion / nodos VFX / pila fx / objetos 3D parciales:
    // se acumulan base + campos tipados y se resuelven al final.
    let mut coleccion = ColeccionParams::default();

    for (clave, valor) in &p.params {
        let mut it = clave.splitn(3, '|');
        let (dom, tgt, nom) = (
            it.next().unwrap_or(""),
            it.next().unwrap_or(""),
            it.next().unwrap_or(""),
        );
        match dom {
            "color" => consumir_color(
                p,
                clave,
                tgt,
                nom,
                valor,
                &mut grade,
                &mut hay_grade,
                &mut opciones,
                &mut temp_global,
                &mut temp_clip,
                &mut recibo,
            ),
            "audio" | "mezcla" => consumir_audio(
                clave,
                tgt,
                nom,
                valor,
                &mut opciones.mezcla,
                &mut limpieza,
                &mut loudness_lufs,
                &mut techo_dbtp,
                &mut recibo,
            ),
            "motion" | "vfx" => consumir_motion_vfx(
                p,
                clave,
                dom,
                tgt,
                nom,
                valor,
                &mut opciones,
                &mut coleccion,
                &mut recibo,
            ),
            "3d" => consumir_3d(clave, tgt, nom, valor, &mut coleccion, &mut recibo),
            "export" => consumir_export(
                p,
                clave,
                tgt,
                nom,
                valor,
                &mut preset,
                &mut draft,
                &mut bitrate_video,
                &mut bitrate_audio,
                &mut salida_parcial,
                &mut cola,
                &mut opciones,
                &mut recibo,
            ),
            "subtitulos" => {
                if tgt == "proyecto" && nom == "quemados" {
                    match booleano(valor) {
                        Some(b) => {
                            opciones.subtitulos_quemados = b;
                            recibo.ok(clave, "cues quemados en la entrega nativa");
                        }
                        None => recibo.abst(clave, "quemados debe ser bool"),
                    }
                } else if let Some(id) = tgt.strip_prefix("cue:") {
                    let cue = cues.entry(id.to_string()).or_default();
                    cue.claves.push(clave.clone());
                    match nom {
                        "start" => cue.start = num(valor).filter(|v| *v >= 0.0).map(|v| v as u64),
                        "frames" => cue.frames = num(valor).filter(|v| *v > 0.0).map(|v| v as u64),
                        "text" => cue.text = texto(valor).map(str::to_string),
                        _ => recibo.abst(clave, "campo de cue desconocido (start/frames/text)"),
                    }
                } else {
                    recibo.abst(
                        clave,
                        "destino de subtítulos desconocido (cue:<id>|proyecto)",
                    );
                }
            }
            "timeline" => consumir_timeline(
                p,
                clave,
                tgt,
                nom,
                valor,
                &mut opciones,
                &mut transiciones,
                &mut recibo,
            ),
            _ => recibo.otros_params += 1,
        }
    }

    // Balance temperatura/tint Bradford: matriz 3x3 en lineal
    // dentro del grade global (preview/cubo/compositor/export la
    // misma) y matriz por tramo para cada clip que lo pidió.
    if temp_global.kelvin.is_some() || temp_global.tint.is_some() {
        match matriz_de_temp(&temp_global) {
            Some((matriz, detalle)) => {
                grade.matriz = matriz;
                hay_grade = true;
                if let Some((clave, _)) = &temp_global.kelvin {
                    recibo.ok(clave, &detalle);
                }
                if let Some((clave, _)) = &temp_global.tint {
                    recibo.ok(clave, &detalle);
                }
            }
            None => {
                for (clave, _) in [&temp_global.kelvin, &temp_global.tint]
                    .into_iter()
                    .flatten()
                {
                    recibo.abst(clave, "temperatura/tint fuera del dominio Bradford");
                }
            }
        }
    }
    for (_, parcial) in temp_clip {
        match matriz_de_temp(&parcial) {
            Some((matriz, detalle)) => {
                opciones.matrices_tramo.push(MatrizTramo {
                    inicio: parcial.inicio,
                    fin: parcial.fin,
                    matriz,
                });
                if let Some((clave, _)) = &parcial.kelvin {
                    recibo.ok(clave, &format!("{detalle} (tramo del clip)"));
                }
                if let Some((clave, _)) = &parcial.tint {
                    recibo.ok(clave, &format!("{detalle} (tramo del clip)"));
                }
            }
            None => {
                for (clave, _) in [&parcial.kelvin, &parcial.tint].into_iter().flatten() {
                    recibo.abst(clave, "temperatura/tint fuera del dominio Bradford");
                }
            }
        }
    }
    opciones.matrices_tramo.sort_by_key(|m| m.inicio);
    // Geometría final: explícitos mandan; un solo componente
    // deriva el otro por el aspecto del perfil (ya validado al
    // consumir cada param).
    let salida = SalidaExport {
        geometria: match (
            salida_parcial.ancho,
            salida_parcial.alto,
            salida_parcial.resolucion,
        ) {
            (Some(w), Some(h), _) => Some((w, h)),
            (Some(w), None, Some((_, h))) => Some((w, h)),
            (None, Some(h), Some((w, _))) => Some((w, h)),
            (Some(w), None, None) => Some((w, alto_por_aspecto(p, w))),
            (None, Some(h), None) => Some((ancho_por_aspecto(p, h), h)),
            (None, None, r) => r,
        },
        fps: salida_parcial.fps,
    };
    if hay_grade {
        if grade.validate() {
            opciones.grade = Some(grade);
        } else {
            recibo.abst(
                "color|proyecto|grade",
                "grade compuesto fuera de cotas del motor; no se aplica color a medias",
            );
        }
    }
    opciones.limpieza = limpieza.resolver(&mut recibo);
    if let Some(lufs) = loudness_lufs {
        opciones.loudness = Some(ObjetivoLoudness::nuevo(lufs, techo_dbtp));
    }
    // Cues completos -> CueNativo (muestras a 48 kHz del perfil).
    for (id, cue) in cues {
        match (cue.start, cue.frames, cue.text) {
            (Some(s), Some(f), Some(t)) if !t.trim().is_empty() => {
                opciones.subtitulos.push(CueNativo {
                    inicio: p.profile.samples_at(s),
                    fin: p.profile.samples_at(s + f),
                    lineas: t.lines().map(str::to_string).collect(),
                });
                for c in &cue.claves {
                    recibo.ok(c, "cue de subtítulo en sidecars/quemado de la entrega");
                }
            }
            _ => {
                for c in &cue.claves {
                    recibo.abst(
                        c,
                        &format!("cue {id} incompleto: faltan start/frames/text válidos"),
                    );
                }
            }
        }
    }
    opciones.subtitulos.sort_by_key(|c| c.inicio);
    // Transiciones completas -> TransicionNativa en el corte de
    // entrada del clip.
    for (clip_id, (kind, frames, claves)) in transiciones {
        let motivo = |recibo: &mut ReciboConsumo, m: &str| {
            for c in &claves {
                recibo.abst(c, m);
            }
        };
        let (Some(kind), Some(frames)) = (kind, frames) else {
            motivo(
                &mut recibo,
                "transición incompleta: faltan transition/transition_frames",
            );
            continue;
        };
        let Some((_, clip)) = clip_de(p, clip_id) else {
            motivo(&mut recibo, "el clip de la transición ya no existe");
            continue;
        };
        if clip.start_frame == 0 {
            motivo(
                &mut recibo,
                "transición en el cuadro 0: no hay corte previo que componer",
            );
            continue;
        }
        let Some(tipo) = tipo_transicion(&kind) else {
            motivo(
                &mut recibo,
                &format!("tipo de transición desconocido: {kind}"),
            );
            continue;
        };
        if frames == 0 || frames > u64::from(u32::MAX) {
            motivo(&mut recibo, "transition_frames fuera de rango");
            continue;
        }
        opciones.transiciones.push(TransicionNativa {
            corte: clip.start_frame,
            spec: dissolve::Spec {
                kind: tipo,
                duration: frames as u32,
                ..Default::default()
            },
            morph: (tipo == dissolve::Kind::Morphing)
                .then(|| Box::new(douno_linear_render::morphing::Morph::defecto())),
        });
        for c in &claves {
            recibo.ok(c, "transición compuesta en el corte de entrada del clip");
        }
    }
    // Capas/nodos/fx/objetos acumulados -> opciones reales
    // (capas_motion/efectos/fx_clip/grano/escenas3d) con recibo.
    resolver_coleccion(p, coleccion, &mut opciones, &mut recibo);
    opciones.opacidad.keyframes.sort_by_key(|k| k.0);
    opciones.opacidad.keyframes.dedup_by_key(|k| k.0);

    let bitrate = match (bitrate_video, bitrate_audio) {
        (Some(v), Some(a)) => match (BitrateFijo {
            video_kbps: v,
            audio_kbps: a,
        })
        .validar()
        {
            Ok(b) => Some(b),
            Err(e) => {
                recibo.abst("export|proyecto|bitrate", &e.to_string());
                None
            }
        },
        (Some(_), None) | (None, Some(_)) => {
            recibo.abst(
                "export|proyecto|bitrate",
                "bitrate fijo exige video y audio (bitrate_video_kbps + bitrate_audio_kbps)",
            );
            None
        }
        (None, None) => None,
    };

    ConsumoParams {
        opciones,
        preset,
        draft,
        bitrate,
        salida,
        cola,
        recibo,
    }
}

/// Matriz Bradford de un parcial temperatura/tint + detalle de
/// recibo. Sin temperatura, el tint actúa sobre el locus de
/// 6500 K (declarado); sin tint, Duv = 0 sobre el locus.
fn matriz_de_temp(parcial: &TempParcial) -> Option<([[f32; 3]; 3], String)> {
    let kelvin = parcial.kelvin.as_ref().map_or(6500.0, |(_, k)| *k);
    let tint = parcial.tint.as_ref().map_or(0.0, |(_, t)| *t);
    let duv = tint * 0.0002;
    let matriz = douno_color::ciencia::matriz_balance_temperatura(kelvin, duv)?;
    let xy = douno_color::ciencia::xy_planckian(kelvin, duv)?;
    Some((
        matriz,
        format!(
            "balance Bradford {kelvin:.0} K tint {tint:+.0} (Duv {duv:+.4}, blanco xy {:.4}/{:.4})              -> D65, matriz 3x3 en lineal en preview/render/export",
            xy[0], xy[1]
        ),
    ))
}

/// Dimensión de salida válida: entera en [16, max], ajustada a par
/// hacia abajo si viene impar (4:2:0), declarado por el llamador.
fn dimension_salida(v: f64, max: u32) -> Option<u32> {
    if !v.is_finite() || v.fract() != 0.0 || v < 16.0 || v > f64::from(max) {
        return None;
    }
    Some((v as u32) & !1)
}

fn alto_por_aspecto(p: &Project, ancho: u32) -> u32 {
    let h = (f64::from(ancho) * f64::from(p.profile.height) / f64::from(p.profile.width.max(1)))
        .round() as u32;
    (h & !1).clamp(16, 4320)
}
fn ancho_por_aspecto(p: &Project, alto: u32) -> u32 {
    let w = (f64::from(alto) * f64::from(p.profile.width) / f64::from(p.profile.height.max(1)))
        .round() as u32;
    (w & !1).clamp(16, 7680)
}

/// `resolucion`: "1280x720" | "720p" (alto + aspecto del perfil) |
/// "4k"/"8k" | [ancho, alto] | num = alto con aspecto del perfil.
fn parse_resolucion(p: &Project, valor: &ParamValue) -> Option<(u32, u32)> {
    let par = |w: f64, h: f64| Some((dimension_salida(w, 7680)?, dimension_salida(h, 4320)?));
    match valor {
        ParamValue::Nums { v } if v.len() == 2 => par(v[0], v[1]),
        ParamValue::Num { v } => {
            let h = dimension_salida(*v, 4320)?;
            Some((ancho_por_aspecto(p, h), h))
        }
        ParamValue::Text { v } => {
            let t = v.trim().to_ascii_lowercase();
            match t.as_str() {
                "4k" | "uhd" => return Some((3840, 2160)),
                "8k" => return Some((7680, 4320)),
                "fhd" => return Some((1920, 1080)),
                "hd" => return Some((1280, 720)),
                _ => {}
            }
            if let Some(alto) = t.strip_suffix('p') {
                let h = dimension_salida(alto.parse().ok()?, 4320)?;
                return Some((ancho_por_aspecto(p, h), h));
            }
            let (w, h) = t.split_once(['x', '×', '*'])?;
            par(w.trim().parse().ok()?, h.trim().parse().ok()?)
        }
        _ => None,
    }
}

/// Cadencias que el perfil de salida admite (las mismas de
/// `OutputProfile::validate`): el retime las produce todas; otra
/// cadencia abstiene nombrada con la lista, no se aproxima.
const FPS_SALIDA: [(u32, u32); 8] = [
    (24000, 1001),
    (24, 1),
    (25, 1),
    (30000, 1001),
    (30, 1),
    (50, 1),
    (60000, 1001),
    (60, 1),
];

/// `fps`: num (23.976/29.97/59.94 mapean a su racional NTSC),
/// "30000/1001" o [num, den].
fn parse_fps(valor: &ParamValue) -> Option<Rational> {
    let de_num = |v: f64| {
        if !(1.0..=240.0).contains(&v) {
            return None;
        }
        if let Some(r) = FPS_SALIDA
            .iter()
            .find(|(n, d)| (v - f64::from(*n) / f64::from(*d)).abs() < 0.01)
            .map(|(n, d)| Rational { num: *n, den: *d })
        {
            return Some(r);
        }
        // Cualquier cadencia 1..240: racionaliza a milésimas
        // (48 -> 48/1, 47.952 -> 47952/1000 reducido).
        let r = Rational {
            num: (v * 1000.0).round() as u32,
            den: 1000,
        }
        .reduced();
        (r.num > 0).then_some(r)
    };
    match valor {
        ParamValue::Num { v } => de_num(*v),
        ParamValue::Nums { v } if v.len() == 2 => {
            let (n, d) = (v[0], v[1]);
            if n.fract() != 0.0 || d.fract() != 0.0 || n <= 0.0 || d <= 0.0 {
                return None;
            }
            let r = Rational {
                num: n as u32,
                den: d as u32,
            }
            .reduced();
            ((1..=240).contains(&(r.num / r.den.max(1)))).then_some(r)
        }
        ParamValue::Text { v } => {
            let t = v.trim();
            if let Some((n, d)) = t.split_once('/') {
                let r = Rational {
                    num: n.trim().parse().ok()?,
                    den: d.trim().parse().ok()?,
                }
                .reduced();
                ((1..=240).contains(&(r.num / r.den.max(1)))).then_some(r)
            } else {
                de_num(t.parse().ok()?)
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn consumir_color(
    p: &Project,
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    grade: &mut PreviewGrade,
    hay_grade: &mut bool,
    opciones: &mut OpcionesNativas,
    temp_global: &mut TempParcial,
    temp_clip: &mut BTreeMap<u64, TempParcial>,
    recibo: &mut ReciboConsumo,
) {
    if tgt == "proyecto" {
        match nom {
            "exposicion" | "exposure" | "ev" => match num(valor) {
                Some(v) => {
                    grade.grade.exposure_ev = v as f32;
                    *hay_grade = true;
                    recibo.ok(
                        clave,
                        "grade global (exposición EV) en preview/render/export",
                    );
                }
                None => recibo.abst(clave, "exposición debe ser num"),
            },
            "contraste" | "contrast" => match num(valor) {
                Some(v) => {
                    grade.grade.contrast = v as f32;
                    *hay_grade = true;
                    recibo.ok(clave, "grade global (contraste)");
                }
                None => recibo.abst(clave, "contraste debe ser num"),
            },
            "saturacion" | "saturation" => match num(valor) {
                Some(v) => {
                    grade.grade.saturation = v as f32;
                    *hay_grade = true;
                    recibo.ok(clave, "grade global (saturación)");
                }
                None => recibo.abst(clave, "saturación debe ser num"),
            },
            "pivot" | "pivote" => match num(valor).filter(|v| (0.0..=1.0).contains(v)) {
                Some(v) => {
                    grade.grade.pivot = v as f32;
                    *hay_grade = true;
                    recibo.ok(clave, "grade global (pivote)");
                }
                None => recibo.abst(clave, "pivote debe ser num en [0,1]"),
            },
            "balance" => match nums3(valor) {
                Some(v) => {
                    grade.grade.balance = v;
                    *hay_grade = true;
                    recibo.ok(clave, "grade global (balance RGB diagonal)");
                }
                None => recibo.abst(clave, "balance debe ser [r,g,b]"),
            },
            "lift" => match nums3(valor) {
                Some(v) => {
                    grade.lift = v;
                    *hay_grade = true;
                    recibo.ok(clave, "rueda lift del grade global");
                }
                None => recibo.abst(clave, "lift debe ser [r,g,b]"),
            },
            "gamma" => match nums3(valor) {
                Some(v) => {
                    grade.gamma = v;
                    *hay_grade = true;
                    recibo.ok(clave, "rueda gamma del grade global");
                }
                None => recibo.abst(clave, "gamma debe ser [r,g,b]"),
            },
            "gain" => match nums3(valor) {
                Some(v) => {
                    grade.gain = v;
                    *hay_grade = true;
                    recibo.ok(clave, "rueda gain del grade global");
                }
                None => recibo.abst(clave, "gain debe ser [r,g,b]"),
            },
            "curva" | "curve" => match valor {
                ParamValue::Nums { v } if v.len() >= 4 && v.len() % 2 == 0 => {
                    grade.curve = v
                        .chunks_exact(2)
                        .map(|c| [c[0] as f32, c[1] as f32])
                        .collect();
                    *hay_grade = true;
                    recibo.ok(clave, "curva tonal del grade global");
                }
                _ => recibo.abst(clave, "curva debe ser [x0,y0,x1,y1,...] con >=2 puntos"),
            },
            "lut" => match texto(valor) {
                Some(ruta) if Path::new(ruta).is_file() => {
                    opciones.lut_cube = Some(PathBuf::from(ruta));
                    recibo.ok(clave, "LUT creativa .cube tras el grade");
                }
                Some(ruta) => recibo.abst(
                    clave,
                    &format!("LUT {ruta} no existe como archivo; no se inventa"),
                ),
                None => recibo.abst(clave, "lut debe ser ruta .cube (texto)"),
            },
            "temperatura" | "temperature" => {
                match num(valor).filter(|v| (1000.0..=20000.0).contains(v)) {
                    Some(v) => temp_global.kelvin = Some((clave.to_string(), v)),
                    None => recibo.abst(clave, "temperatura debe ser num en [1000,20000] K"),
                }
            }
            "tint" | "matiz" | "tinte" => match num(valor).filter(|v| (-100.0..=100.0).contains(v))
            {
                Some(v) => temp_global.tint = Some((clave.to_string(), v)),
                None => recibo.abst(clave, "tint debe ser num en [-100,100] (Duv = tint*0.0002)"),
            },
            _ => recibo.abst(clave, "sin consumidor de color global con ese nombre"),
        }
    } else if let Some(id) = id_destino(tgt, "clip:") {
        let Some((_, clip)) = clip_de(p, id) else {
            recibo.abst(clave, "el clip destino ya no existe");
            return;
        };
        let (inicio, fin) = (clip.start_frame, clip.start_frame + clip.frames);
        match nom {
            "exposicion" | "exposure" | "ev" => match num(valor) {
                Some(v) => {
                    let g = 2f32.powf(v as f32);
                    opciones.balances_tramo.push(BalanceTramo {
                        inicio,
                        fin,
                        ganancias: [g, g, g],
                    });
                    recibo.ok(clave, "balance diagonal por tramo del clip (2^EV)");
                }
                None => recibo.abst(clave, "exposición debe ser num"),
            },
            "balance" => match nums3(valor) {
                Some(v) => {
                    opciones.balances_tramo.push(BalanceTramo {
                        inicio,
                        fin,
                        ganancias: v,
                    });
                    recibo.ok(clave, "balance RGB por tramo del clip");
                }
                None => recibo.abst(clave, "balance debe ser [r,g,b]"),
            },
            "temperatura" | "temperature" => {
                match num(valor).filter(|v| (1000.0..=20000.0).contains(v)) {
                    Some(v) => {
                        let e = temp_clip.entry(id).or_default();
                        e.inicio = inicio;
                        e.fin = fin;
                        e.kelvin = Some((clave.to_string(), v));
                    }
                    None => recibo.abst(clave, "temperatura debe ser num en [1000,20000] K"),
                }
            }
            "tint" | "matiz" | "tinte" => match num(valor).filter(|v| (-100.0..=100.0).contains(v))
            {
                Some(v) => {
                    let e = temp_clip.entry(id).or_default();
                    e.inicio = inicio;
                    e.fin = fin;
                    e.tint = Some((clave.to_string(), v));
                }
                None => recibo.abst(clave, "tint debe ser num en [-100,100] (Duv = tint*0.0002)"),
            },
            _ => recibo.abst(
                clave,
                "sin consumidor por clip: el grade completo es global y por tramo \
                 hay balance diagonal (exposicion/balance) y matriz Bradford \
                 (temperatura/tint)",
            ),
        }
    } else {
        recibo.abst(clave, "destino de color sin consumidor (proyecto|clip:N)");
    }
}

/// Limpieza pedida desde params, resuelta al final: el preset
/// bool/texto es la base y las etapas sueltas
/// (declick/dehum/deesser/dsp/reduccion/perfil) la ajustan sin
/// importar el orden alfabético de las claves.
#[derive(Default)]
struct LimpiezaParams {
    /// `None` = sin param; `Some(None)` = limpieza=false;
    /// `Some(Some(_))` = preset bool/texto.
    base: Option<Option<LimpiezaNativa>>,
    declick: Option<bool>,
    dehum: Option<Option<douno_audio_analysis::cleanup::Dehum>>,
    deesser: Option<bool>,
    dsp: Option<bool>,
    /// (dB, clave): el recibo se difiere a la resolución, porque
    /// sin perfil de ruido la etapa abstiene nombrada.
    reduccion: Option<(f64, String)>,
    perfil: Option<Vec<[f32; 2]>>,
}

impl LimpiezaParams {
    fn resolver(self, recibo: &mut ReciboConsumo) -> Option<LimpiezaNativa> {
        if self.base.is_none()
            && self.declick.is_none()
            && self.dehum.is_none()
            && self.deesser.is_none()
            && self.dsp.is_none()
            && self.reduccion.is_none()
            && self.perfil.is_none()
        {
            return None;
        }
        let mut l = self.base.flatten().unwrap_or_default();
        if let Some(b) = self.declick {
            l.declick = b.then(douno_audio_analysis::cleanup::Declick::default);
        }
        if let Some(d) = self.dehum {
            l.dehum = d;
        }
        if let Some(b) = self.deesser {
            l.deesser = b.then(douno_audio_analysis::cleanup::Deesser::default);
        }
        if let Some(b) = self.dsp {
            l.dsp = if b {
                let mut dsp = douno_audio_analysis::audio_dsp::Settings::dialogue_preset();
                dsp.dialogue.quiet_db = 10.0;
                dsp
            } else {
                Default::default()
            };
        }
        if let Some(perfil) = self.perfil {
            l.perfil_ruido = Some(perfil);
        }
        if let Some((db, clave)) = self.reduccion {
            if l.perfil_ruido.is_some() {
                l.reduccion_ruido_db = Some(db);
                recibo.ok(
                    &clave,
                    "reducción espectral con el perfil de solo ruido declarado",
                );
            } else {
                recibo.abst(
                    &clave,
                    "la reducción espectral exige perfil_ruido (ruta WAV de solo ruido \
                     0,25–10 s a 48 kHz); no se inventa el perfil",
                );
            }
        }
        // Sin ninguna etapa activa (limpieza=false o todo apagado
        // por etapas) no hay cadena que aplicar.
        if l.declick.is_none()
            && l.dehum.is_none()
            && l.deesser.is_none()
            && l.reduccion_ruido_db.is_none()
            && !l.dsp.active()
        {
            return None;
        }
        Some(l)
    }
}

/// Preset de limpieza por nombre o lista de etapas separada por
/// comas (`declick,dehum,deesser,dsp,espectral`). `espectral`
/// fija la reducción a 12 dB y sigue exigiendo `perfil_ruido`.
fn limpieza_de_texto(
    nombre: &str,
    clave: &str,
    limpieza: &mut LimpiezaParams,
) -> Option<Option<LimpiezaNativa>> {
    let n = nombre.trim().to_lowercase();
    Some(match n.as_str() {
        "dialogo" | "diálogo" | "dialogue" | "voz" | "completa" | "full" | "fuerte" | "defecto"
        | "default" | "si" | "sí" | "on" => Some(LimpiezaNativa::perfil_defecto()),
        "suave" | "ligera" | "light" => Some(LimpiezaNativa::perfil_suave()),
        "no" | "off" | "ninguna" | "apagada" => None,
        _ if n.contains(',')
            || matches!(
                n.as_str(),
                "declick" | "dehum" | "deesser" | "dsp" | "espectral"
            ) =>
        {
            let mut l = LimpiezaNativa::default();
            for etapa in n.split(',').map(str::trim) {
                match etapa {
                    "declick" => {
                        l.declick = Some(douno_audio_analysis::cleanup::Declick::default())
                    }
                    "dehum" => {
                        l.dehum = Some(douno_audio_analysis::cleanup::Dehum {
                            auto: true,
                            ..Default::default()
                        })
                    }
                    "deesser" => {
                        l.deesser = Some(douno_audio_analysis::cleanup::Deesser::default())
                    }
                    "dsp" => {
                        let mut dsp = douno_audio_analysis::audio_dsp::Settings::dialogue_preset();
                        dsp.dialogue.quiet_db = 10.0;
                        l.dsp = dsp;
                    }
                    "espectral" => {
                        limpieza.reduccion = Some((12.0, clave.to_string()));
                    }
                    _ => return None,
                }
            }
            Some(l)
        }
        _ => return None,
    })
}

/// Nombre de bus normalizado (minúsculas, sin espacios de borde):
/// `bus:Reverb` y `bus=reverb` son el mismo bus.
fn nombre_bus(nombre: &str) -> String {
    nombre.trim().to_lowercase()
}
fn es_bus_canonico(nombre: &str) -> bool {
    matches!(
        nombre,
        "voz" | "voice" | "dialogo" | "musica" | "música" | "music" | "master"
    )
}

#[allow(clippy::too_many_arguments)]
fn consumir_audio(
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    mezcla: &mut MezclaConsumo,
    limpieza: &mut LimpiezaParams,
    loudness_lufs: &mut Option<f64>,
    techo_dbtp: &mut f64,
    recibo: &mut ReciboConsumo,
) {
    // Loudness/techo son del proyecto sea cual sea el dominio.
    match nom {
        "lufs" | "loudness_lufs" => {
            return match num(valor) {
                Some(v) => {
                    *loudness_lufs = Some(v);
                    recibo.ok(clave, "normalización loudness BS.1770 de la mezcla final");
                }
                None => recibo.abst(clave, "lufs debe ser num"),
            };
        }
        "techo_dbtp" => {
            return match num(valor).filter(|v| (-24.0..=0.0).contains(v)) {
                Some(v) => {
                    *techo_dbtp = v;
                    recibo.ok(clave, "techo true-peak de la normalización loudness");
                }
                None => recibo.abst(clave, "techo_dbtp debe ser num en [-24,0]"),
            };
        }
        _ => {}
    }
    // Limpieza de la mezcla final: bool/texto y etapas sueltas.
    // Por fuente no existe cadena en el motor (las voces se suman
    // con gain/pan): eso abstiene nombrado, no se aplica a todo.
    if matches!(
        nom,
        "limpieza"
            | "cleanup"
            | "declick"
            | "dehum"
            | "deesser"
            | "dsp"
            | "reduccion_ruido_db"
            | "reduccion_db"
            | "noise_reduction_db"
            | "perfil_ruido"
            | "noise_profile"
    ) {
        if tgt != "proyecto" && tgt != "bus:master" {
            recibo.abst(
                clave,
                "la limpieza es de la mezcla final (audio|proyecto|limpieza); \
                 por clip/pista/bus no hay cadena en el motor",
            );
            return;
        }
        match nom {
            "limpieza" | "cleanup" => match valor {
                ParamValue::Bool { v: true } => {
                    limpieza.base = Some(Some(LimpiezaNativa::perfil_defecto()));
                    recibo.ok(
                        clave,
                        "limpieza de mezcla final, perfil por defecto medido: declick \
                         (umbrales del material) + dehum auto 50/60 Hz + deesser + DSP \
                         diálogo; sin reducción espectral (exige perfil_ruido) ni \
                         loudness (param lufs)",
                    );
                }
                ParamValue::Bool { v: false } => {
                    limpieza.base = Some(None);
                    recibo.ok(clave, "limpieza desactivada (las etapas sueltas mandan)");
                }
                ParamValue::Text { v } => match limpieza_de_texto(v, clave, limpieza) {
                    Some(base) => {
                        let detalle = if base.is_some() {
                            "limpieza de mezcla final según preset/etapas declaradas \
                             (dehum auto medido; espectral exige perfil_ruido)"
                        } else {
                            "limpieza desactivada (las etapas sueltas mandan)"
                        };
                        limpieza.base = Some(base);
                        recibo.ok(clave, detalle);
                    }
                    None => recibo.abst(
                        clave,
                        "limpieza texto desconocido (dialogo|suave|completa|off o \
                         etapas declick,dehum,deesser,dsp,espectral)",
                    ),
                },
                _ => recibo.abst(clave, "limpieza debe ser bool o texto (preset/etapas)"),
            },
            "declick" | "deesser" | "dsp" => match booleano(valor) {
                Some(b) => {
                    match nom {
                        "declick" => limpieza.declick = Some(b),
                        "deesser" => limpieza.deesser = Some(b),
                        _ => limpieza.dsp = Some(b),
                    }
                    recibo.ok(clave, "etapa de limpieza de la mezcla final");
                }
                None => recibo.abst(clave, "la etapa de limpieza debe ser bool"),
            },
            "dehum" => {
                let resuelto = match valor {
                    ParamValue::Bool { v: true } => {
                        Some(Some(douno_audio_analysis::cleanup::Dehum {
                            auto: true,
                            ..Default::default()
                        }))
                    }
                    ParamValue::Bool { v: false } => Some(None),
                    ParamValue::Text { v } if v.trim().eq_ignore_ascii_case("auto") => {
                        Some(Some(douno_audio_analysis::cleanup::Dehum {
                            auto: true,
                            ..Default::default()
                        }))
                    }
                    ParamValue::Text { v } => v
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|hz| *hz == 50.0 || *hz == 60.0)
                        .map(|hz| {
                            Some(douno_audio_analysis::cleanup::Dehum {
                                mains_hz: hz,
                                auto: false,
                                ..Default::default()
                            })
                        }),
                    ParamValue::Num { v } if *v == 50.0 || *v == 60.0 => {
                        Some(Some(douno_audio_analysis::cleanup::Dehum {
                            mains_hz: *v,
                            auto: false,
                            ..Default::default()
                        }))
                    }
                    _ => None,
                };
                match resuelto {
                    Some(d) => {
                        limpieza.dehum = Some(d);
                        recibo.ok(clave, "de-hum de la mezcla final (auto mide 50/60 Hz)");
                    }
                    None => recibo.abst(clave, "dehum debe ser bool, \"auto\", 50 o 60"),
                }
            }
            "reduccion_ruido_db" | "reduccion_db" | "noise_reduction_db" => {
                match num(valor).filter(|v| (0.0..=24.0).contains(v)) {
                    Some(db) => {
                        // Recibo diferido: sin perfil_ruido abstiene.
                        limpieza.reduccion = Some((db, clave.to_string()));
                    }
                    None => recibo.abst(clave, "reduccion_ruido_db debe ser num en [0,24]"),
                }
            }
            _ => match texto(valor) {
                // perfil_ruido: WAV de solo ruido 48 kHz, 0,25–10 s.
                Some(ruta) => match douno_media_io::native::read_wav48(Path::new(ruta)) {
                    Ok(pcm) if (12_000..=480_000).contains(&pcm.frames()) => {
                        let canales = pcm.channels.max(1) as usize;
                        limpieza.perfil = Some(
                            (0..pcm.frames())
                                .map(|i| {
                                    let l = f32::from(pcm.data[i * canales]) / 32768.0;
                                    let r = if canales > 1 {
                                        f32::from(pcm.data[i * canales + 1]) / 32768.0
                                    } else {
                                        l
                                    };
                                    [l, r]
                                })
                                .collect(),
                        );
                        recibo.ok(clave, "perfil de solo ruido declarado (se aplica con reduccion_ruido_db o limpieza=espectral)");
                    }
                    Ok(pcm) => recibo.abst(
                        clave,
                        &format!(
                            "perfil_ruido de {} muestras fuera de la cota 0,25–10 s a 48 kHz",
                            pcm.frames()
                        ),
                    ),
                    Err(e) => recibo.abst(
                        clave,
                        &format!("perfil_ruido {ruta} ilegible como WAV 48 kHz: {e}"),
                    ),
                },
                None => recibo.abst(clave, "perfil_ruido debe ser ruta WAV (texto)"),
            },
        }
        return;
    }
    // Asignación de bus: la fuente se enruta a bus:<nombre> y el
    // ajuste de ese bus se compone sobre ella. En proyecto, la
    // asignación declara el bus de mezcla completa.
    if matches!(nom, "bus" | "ruta" | "asignacion" | "asignación") {
        let Some(nombre) = texto(valor).map(nombre_bus) else {
            recibo.abst(
                clave,
                "bus debe ser el nombre del bus (texto); vacío = sin bus",
            );
            return;
        };
        if let Some(id) = id_destino(tgt, "clip:") {
            if nombre.is_empty() {
                mezcla.ruta_clip.remove(&id);
                recibo.ok(clave, "clip sin bus genérico (ruta directa a la mezcla)");
            } else {
                mezcla.ruta_clip.insert(id, nombre.clone());
                recibo.ok(
                    clave,
                    &format!(
                        "clip enrutado a bus:{nombre}: su gain/pan/mute/solo se compone \
                         sobre el clip{}",
                        if matches!(nombre.as_str(), "voz" | "voice" | "dialogo" | "master") {
                            " (ruta que ya lleva la cadena, sin doble conteo)"
                        } else {
                            ""
                        }
                    ),
                );
            }
        } else if let Some(id) = id_destino(tgt, "track:") {
            if nombre.is_empty() {
                mezcla.ruta_track.remove(&id);
                recibo.ok(clave, "pista sin bus genérico (ruta directa a la mezcla)");
            } else {
                mezcla.ruta_track.insert(id, nombre.clone());
                recibo.ok(
                    clave,
                    &format!(
                        "pista enrutada a bus:{nombre}: su gain/pan/mute/solo se compone \
                         sobre sus clips (la ruta del clip manda){}",
                        if matches!(nombre.as_str(), "voz" | "voice" | "dialogo" | "master") {
                            " (ruta que ya lleva la cadena, sin doble conteo)"
                        } else {
                            ""
                        }
                    ),
                );
            }
        } else if tgt == "musica" || tgt == "música" || tgt == "music" {
            if nombre.is_empty() {
                mezcla.ruta_musica = None;
                recibo.ok(clave, "música sin bus genérico (ruta directa a la mezcla)");
            } else {
                mezcla.ruta_musica = Some(nombre.clone());
                recibo.ok(
                    clave,
                    &format!(
                        "música enrutada a bus:{nombre}: su gain/pan/mute/solo se compone \
                         sobre la música{}",
                        if matches!(nombre.as_str(), "musica" | "música" | "music" | "master") {
                            " (ruta que ya lleva la cadena, sin doble conteo)"
                        } else {
                            ""
                        }
                    ),
                );
            }
        } else if tgt == "proyecto" {
            if nombre.is_empty() || es_bus_canonico(&nombre) {
                recibo.ok(
                    clave,
                    "la mezcla completa ya pasa por master; un bus canónico no añade etapa",
                );
            } else {
                mezcla.buses_mezcla_completa.insert(nombre.clone());
                recibo.ok(
                    clave,
                    &format!(
                        "bus:{nombre} declarado de mezcla completa: su gain/pan/mute se \
                         compone sobre voces+música antes del master"
                    ),
                );
            }
        } else if tgt.starts_with("bus:") {
            recibo.abst(
                clave,
                "bus a bus no existe en la mezcla nativa: enruta fuentes \
                 (clip/track/musica bus=<nombre>) o declara mezcla completa \
                 (proyecto bus=<nombre> o bus:<nombre> alcance=mezcla)",
            );
        } else {
            recibo.abst(
                clave,
                "asignación de bus sin consumidor para ese destino \
                 (clip:N|track:N|musica|proyecto)",
            );
        }
        return;
    }
    // Alcance de un bus genérico: fuentes enrutadas (defecto) o
    // mezcla completa declarada.
    if matches!(nom, "alcance" | "mezcla_completa") {
        let Some(nombre) = tgt.strip_prefix("bus:").map(nombre_bus) else {
            recibo.abst(clave, "alcance solo tiene consumidor en bus:<nombre>");
            return;
        };
        if nombre.is_empty() || es_bus_canonico(&nombre) {
            recibo.abst(
                clave,
                "alcance solo para bus genérico: voz/musica/master ya tienen ruta fija",
            );
            return;
        }
        let completa = match nom {
            "mezcla_completa" => booleano(valor),
            _ => match texto(valor).map(|v| v.trim().to_lowercase()).as_deref() {
                Some("mezcla" | "completa" | "mezcla_completa" | "master" | "todo") => Some(true),
                Some("fuentes" | "asignadas" | "enrutadas") => Some(false),
                _ => None,
            },
        };
        match completa {
            Some(true) => {
                mezcla.buses_mezcla_completa.insert(nombre.clone());
                recibo.ok(
                    clave,
                    &format!(
                        "bus:{nombre} de mezcla completa: gain/pan/mute sobre \
                         voces+música antes del master (su solo no silencia nada)"
                    ),
                );
            }
            Some(false) => {
                mezcla.buses_mezcla_completa.remove(&nombre);
                recibo.ok(
                    clave,
                    &format!("bus:{nombre} solo sobre fuentes enrutadas (bus={nombre})"),
                );
            }
            None => recibo.abst(
                clave,
                "alcance debe ser \"mezcla\" o \"fuentes\" (mezcla_completa bool)",
            ),
        }
        return;
    }
    let ajuste: &mut AjusteMezcla = if tgt == "proyecto" || tgt == "bus:master" {
        &mut mezcla.master
    } else if matches!(
        tgt,
        "bus:voz" | "bus:voice" | "bus:dialogo" | "voz" | "voces"
    ) {
        &mut mezcla.voces
    } else if matches!(
        tgt,
        "bus:musica" | "bus:música" | "bus:music" | "musica" | "música" | "music"
    ) {
        &mut mezcla.musica
    } else if let Some(id) = id_destino(tgt, "clip:") {
        mezcla.por_clip.entry(id).or_default()
    } else if let Some(id) = id_destino(tgt, "track:") {
        mezcla.por_track.entry(id).or_default()
    } else if let Some(nombre) = tgt.strip_prefix("bus:").map(nombre_bus) {
        if nombre.is_empty() {
            recibo.abst(clave, "bus: sin nombre; usa bus:<nombre>");
            return;
        }
        mezcla.buses.entry(nombre).or_default()
    } else {
        recibo.abst(
            clave,
            "destino de audio sin consumidor (proyecto|clip:N|track:N|musica|\
             bus:voz|bus:musica|bus:<nombre>)",
        );
        return;
    };
    let es_bus_generico = tgt.starts_with("bus:")
        && !matches!(
            tgt,
            "bus:master"
                | "bus:voz"
                | "bus:voice"
                | "bus:dialogo"
                | "bus:musica"
                | "bus:música"
                | "bus:music"
        );
    let detalle_bus = if es_bus_generico {
        " del bus (sobre fuentes enrutadas con bus=<nombre> o mezcla completa \
         declarada; sin ruta ni alcance no toca muestras)"
    } else {
        " de mezcla (antes de limpieza/loudness)"
    };
    match nom {
        "gain_db" | "ganancia_db" | "volumen_db" => match num(valor) {
            Some(v) => {
                ajuste.gain_db = v;
                recibo.ok(clave, &format!("ganancia{detalle_bus}"));
            }
            None => recibo.abst(clave, "gain_db debe ser num"),
        },
        "pan" | "paneo" => match num(valor) {
            Some(v) => {
                ajuste.pan = v.clamp(-1.0, 1.0);
                recibo.ok(clave, &format!("paneo balance{detalle_bus}"));
            }
            None => recibo.abst(clave, "pan debe ser num en [-1,1]"),
        },
        "surround" | "trasero" | "frente_atras" => match num(valor).filter(|v| (-1.0..=1.0).contains(v)) {
            Some(v) => {
                ajuste.surround = v;
                recibo.ok(clave, &format!("colocación 5.1 frente(-1)/atrás(+1){detalle_bus}; en layout 5.1 manda mezcla de buses real, en estéreo no toca muestras"));
            }
            None => recibo.abst(clave, "surround debe ser num en [-1,1] (-1 frente, +1 atrás)"),
        },
        "centro" | "center" => match num(valor).filter(|v| (0.0..=1.0).contains(v)) {
            Some(v) => {
                ajuste.centro = v;
                recibo.ok(clave, &format!("ganancia al canal central 5.1 desde suma mono{detalle_bus}"));
            }
            None => recibo.abst(clave, "centro debe ser num en [0,1]"),
        },
        "lfe" | "sub" | "subgrave" => match num(valor).filter(|v| (0.0..=1.0).contains(v)) {
            Some(v) => {
                ajuste.lfe = v;
                recibo.ok(clave, &format!("ganancia al LFE 5.1 desde suma mono sin filtrar{detalle_bus}"));
            }
            None => recibo.abst(clave, "lfe debe ser num en [0,1]"),
        },
        "mute" => match booleano(valor) {
            Some(b) => {
                ajuste.mute = b;
                recibo.ok(clave, &format!("mute{detalle_bus} (gana a solo)"));
            }
            None => recibo.abst(clave, "mute debe ser bool"),
        },
        "solo" => match booleano(valor) {
            Some(b) => {
                ajuste.solo = b;
                if tgt == "proyecto" || tgt == "bus:master" {
                    recibo.ok(
                        clave,
                        "solo en master: contiene toda la mezcla, no silencia nada \
                         (usa mute para silenciar)",
                    );
                } else {
                    recibo.ok(
                        clave,
                        &format!("solo{detalle_bus} (las demás fuentes callan)"),
                    );
                }
            }
            None => recibo.abst(clave, "solo debe ser bool"),
        },
        _ => recibo.abst(
            clave,
            "sin consumidor de mezcla con ese nombre \
             (gain_db/pan/surround/centro/lfe/mute/solo/bus/alcance/limpieza/lufs)",
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn consumir_motion_vfx(
    p: &Project,
    clave: &str,
    dom: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    opciones: &mut OpcionesNativas,
    coleccion: &mut ColeccionParams,
    recibo: &mut ReciboConsumo,
) {
    // Precomposición Motion journalada: motion|proyecto|precomp:<id>
    // = JSON de Scene del motor (capas + precomps anidadas propias).
    if dom == "motion" && tgt == "proyecto" {
        if let Some(id) = nom.strip_prefix("precomp:").filter(|i| !i.is_empty() && i.len() <= 128) {
            let resultado = texto(valor)
                .ok_or_else(|| "precomp debe ser texto JSON de Scene".to_string())
                .and_then(|t| {
                    serde_json::from_str::<motion::Scene>(t)
                        .map_err(|e| format!("precomp JSON de Scene inválida: {e}"))
                })
                .and_then(|escena| escena.validate().map(|()| escena)
                    .map_err(|e| format!("precomp inválida para el motor motion: {e}")));
            coleccion.precomps.insert(id.to_string(), (clave.to_string(), resultado));
            return;
        }
    }
    // Grafo VFX nodal tipado journalado: vfx|proyecto|grafo =
    // {"nodos":[{id,operacion:{op:...},entradas:[...]}],"salida":id}.
    // Solo entrada externa «imagen» (el cuadro) tiene insumo real en
    // preview/export; profundidad/normal/trayectoria abstienen.
    if dom == "vfx" && tgt == "proyecto" && nom == "grafo" {
        use douno_nucleos::vfx_nodal::{GrafoVfx, OperacionVfx, TipoPuerto};
        let resultado = json_de(valor)
            .ok_or_else(|| "grafo VFX debe ser texto JSON {nodos,salida}".to_string())
            .and_then(|j| GrafoVfx::desde_json(&j));
        match resultado {
            Ok((grafo, salida)) => {
                let sin_insumo: Vec<String> = grafo.nodos.iter().filter_map(|n| match &n.operacion {
                    OperacionVfx::Entrada { nombre, tipo }
                        if !(nombre == "imagen" && *tipo == TipoPuerto::Imagen) =>
                    {
                        Some(format!("{nombre}:{tipo:?}"))
                    }
                    _ => None,
                }).collect();
                if !sin_insumo.is_empty() {
                    recibo.abst(clave, &format!(
                        "grafo VFX pide entradas sin insumo real en el cuadro: {};                          solo «imagen» se alimenta (profundidad/normal no se inventan)",
                        sin_insumo.join(", ")
                    ));
                } else {
                    let n = grafo.nodos.len();
                    opciones.grafo_vfx = Some((grafo, salida.clone()));
                    recibo.ok(clave, &format!(
                        "grafo VFX nodal tipado de {n} nodo(s), salida «{salida}»,                          ejecutado por canal RGB lineal en preview/render/export"
                    ));
                }
            }
            Err(e) => recibo.abst(clave, &e),
        }
        return;
    }
    // Destino-entidad: motion|layer:<id>|tipo, vfx|node:<id>|cantidad.
    if let Some(id) = tgt.strip_prefix("layer:") {
        let nom2 = if matches!(nom, "layer" | "valor" | "value") {
            format!("layer:{id}")
        } else {
            format!("layer:{id}:{nom}")
        };
        coleccion.acumular_capa(clave, "proyecto", &nom2, valor);
        return;
    }
    if let Some(id) = tgt.strip_prefix("node:") {
        let nom2 = if matches!(nom, "node" | "valor" | "value") {
            format!("node:{id}")
        } else {
            format!("node:{id}:{nom}")
        };
        coleccion.acumular_nodo(clave, "proyecto", &nom2, valor);
        return;
    }
    // Keyframes de opacidad: kf:opacity@frame / kf:opacidad@frame.
    if let Some(resto) = nom.strip_prefix("kf:") {
        let Some((prop, at)) = resto.rsplit_once('@') else {
            recibo.abst(clave, "keyframe sin @frame");
            return;
        };
        if prop != "opacity" && prop != "opacidad" {
            recibo.abst(
                clave,
                "keyframe de transform/opacidad: destino layer:<id> (kf:x|y|ancho|alto|rotacion|opacidad@frame); en proyecto/clip solo opacidad global",
            );
            return;
        }
        let (Ok(at), Some(v)) = (at.parse::<u64>(), num(valor)) else {
            recibo.abst(clave, "keyframe de opacidad exige frame y valor num 0..1");
            return;
        };
        let base = if tgt == "proyecto" {
            Some(0)
        } else if let Some(id) = id_destino(tgt, "clip:") {
            clip_de(p, id).map(|(_, c)| c.start_frame)
        } else {
            None
        };
        match base {
            Some(base) => {
                opciones
                    .opacidad
                    .keyframes
                    .push((base + at, (v as f32).clamp(0.0, 1.0)));
                recibo.ok(clave, "keyframe de opacidad (interpolación lineal)");
            }
            None => recibo.abst(clave, "destino del keyframe no existe (proyecto|clip:N)"),
        }
        return;
    }
    match nom {
        "opacidad" | "opacity" => {
            let Some(v) = num(valor) else {
                recibo.abst(clave, "opacidad debe ser num 0..1");
                return;
            };
            let v = (v as f32).clamp(0.0, 1.0);
            if tgt == "proyecto" {
                opciones.opacidad.global = Some(v);
                recibo.ok(clave, "opacidad global sobre negro limitado");
            } else if let Some(id) = id_destino(tgt, "clip:") {
                match clip_de(p, id) {
                    Some((_, c)) => {
                        opciones
                            .opacidad
                            .tramos
                            .push((c.start_frame, c.start_frame + c.frames, v));
                        recibo.ok(clave, "opacidad por tramo del clip");
                    }
                    None => recibo.abst(clave, "el clip destino ya no existe"),
                }
            } else {
                recibo.abst(clave, "opacidad sin consumidor para ese destino");
            }
        }
        _ if nom.starts_with("fx:") && dom == "vfx" => {
            coleccion.acumular_fx(clave, tgt, nom, valor);
        }
        _ if nom.starts_with("layer:") => {
            coleccion.acumular_capa(clave, tgt, nom, valor);
        }
        _ if nom.starts_with("node:") => {
            coleccion.acumular_nodo(clave, tgt, nom, valor);
        }
        _ => recibo.abst(
            clave,
            "sin consumidor motion/vfx con ese nombre (opacidad, kf:opacity@f, \
             fx:<nombre>, layer:<id>[:campo], node:<id>[:campo], \
             motion precomp:<id>, vfx grafo)",
        ),
    }
    let _ = OpacidadConsumo::default();
    let _ = MezclaConsumo::default();
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 { let r = a % b; a = b; b = r; }
    a.max(1)
}

/// Parsea PTS VFR racionales en segundos: JSON `[[num,den],...]`,
/// `["num/den",...]`, `[muestras48k,...]` o lista de texto
/// `0,1/24,1/12`. `None` si la forma no casa.
fn parse_vfr_racional(v: &str) -> Option<Vec<(u64, u64)>> {
    let t = v.trim();
    if let Ok(j) = serde_json::from_str::<serde_json::Value>(t) {
        let lista = j.as_array()?;
        let mut salida = Vec::with_capacity(lista.len());
        for item in lista {
            match item {
                serde_json::Value::Number(n) => salida.push((n.as_u64()?, 48_000)),
                serde_json::Value::String(txt) => salida.push(parse_racional_txt(txt)?),
                serde_json::Value::Array(par) if par.len() == 2 => {
                    salida.push((par[0].as_u64()?, par[1].as_u64()?));
                }
                _ => return None,
            }
        }
        return Some(salida);
    }
    t.split(',').map(|x| parse_racional_txt(x.trim())).collect()
}

fn parse_racional_txt(t: &str) -> Option<(u64, u64)> {
    match t.split_once('/') {
        Some((n, d)) => Some((n.trim().parse().ok()?, d.trim().parse().ok()?)),
        None => Some((t.parse().ok()?, 1)),
    }
}

/// Cuadro que se presenta en la muestra 48 kHz `muestra` según
/// los PTS VFR: el último PTS ≤ muestra (preview = export, el
/// mismo mapeo que muxa la entrega). `None` antes del primero.
pub fn cuadro_vfr_en_muestra(pts: &[u64], muestra: u64) -> Option<usize> {
    match pts.binary_search(&muestra) {
        Ok(i) => Some(i),
        Err(0) => None,
        Err(i) => Some(i - 1),
    }
}

/// Cuadro de preview en un instante (muestras 48 kHz) con la
/// semántica de la entrega: VFR journalado manda su mapeo
/// exacto; sin VFR, la cadencia racional del perfil. Preview y
/// export presentan el mismo cuadro en el mismo instante.
pub fn cuadro_preview_en_muestra(p: &Project, muestra: u64) -> u64 {
    let consumo = consumir_params(p);
    if let Some(pts) = &consumo.opciones.pts_vfr {
        return cuadro_vfr_en_muestra(pts, muestra).unwrap_or(0) as u64;
    }
    let fps = p.profile.fps;
    (u128::from(muestra) * u128::from(fps.num.max(1))
        / (48_000u128 * u128::from(fps.den.max(1)))) as u64
}

#[allow(clippy::too_many_arguments)]
fn consumir_export(
    p: &Project,
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    preset: &mut Option<PresetNativo>,
    draft: &mut Option<bool>,
    bitrate_video: &mut Option<u32>,
    bitrate_audio: &mut Option<u32>,
    salida: &mut SalidaParcial,
    cola: &mut Vec<TrabajoColaParams>,
    opciones: &mut OpcionesNativas,
    recibo: &mut ReciboConsumo,
) {
    if tgt != "proyecto" {
        recibo.abst(clave, "params de export solo tienen consumidor en proyecto");
        return;
    }
    match nom {
        "preset" => match texto(valor).and_then(preset_de_nombre) {
            Some(p) => {
                *preset = Some(p);
                recibo.ok(clave, &format!("preset de entrega {}", p.nombre()));
            }
            None => recibo.abst(
                clave,
                "preset desconocido (master_y4m_wav, mp4_distribucion, mov/mkv/webm/gif, \
                 mp4_hdr10, mp4_hevc… o alias web-1080)",
            ),
        },
        "formato" | "format" => match texto(valor).and_then(preset_de_nombre) {
            Some(p) if preset.is_none() => {
                *preset = Some(p);
                recibo.ok(clave, &format!("formato de entrega {}", p.nombre()));
            }
            Some(_) => recibo.abst(
                clave,
                "formato en conflicto con preset ya fijado; manda preset",
            ),
            None => recibo.abst(clave, "formato desconocido (mp4/mov/mkv/webm/gif/y4m)"),
        },
        "draft" | "borrador" => match booleano(valor) {
            Some(b) => {
                *draft = Some(b);
                recibo.ok(clave, "calidad borrador de la entrega");
            }
            None => recibo.abst(clave, "draft debe ser bool"),
        },
        "bitrate_video_kbps" => match num(valor).filter(|v| *v > 0.0) {
            Some(v) => {
                *bitrate_video = Some(v as u32);
                recibo.ok(clave, "bitrate fijo de imagen (QC ±10% declarado)");
            }
            None => recibo.abst(clave, "bitrate_video_kbps debe ser num >0"),
        },
        "bitrate_audio_kbps" => match num(valor).filter(|v| *v > 0.0) {
            Some(v) => {
                *bitrate_audio = Some(v as u32);
                recibo.ok(clave, "bitrate fijo de sonido (QC ±10% declarado)");
            }
            None => recibo.abst(clave, "bitrate_audio_kbps debe ser num >0"),
        },
        "fundido_cruzado_cuadros" | "crossfade_frames" => match num(valor).filter(|v| *v >= 0.0) {
            Some(v) => {
                opciones.fundido_cruzado_cuadros = v as u64;
                recibo.ok(clave, "fundido cruzado de entrega en cada corte");
            }
            None => recibo.abst(clave, "fundido debe ser num >=0 (cuadros)"),
        },
        "resolucion" | "resolución" | "resolution" => match parse_resolucion(p, valor) {
            Some((w, h)) => {
                salida.resolucion = Some((w, h));
                recibo.ok(
                    clave,
                    &format!(
                        "geometría de salida {w}x{h} (reescalado declarado; \
                         draft reduce sobre ella; ancho/alto explícitos mandan)"
                    ),
                );
            }
            None => recibo.abst(
                clave,
                "resolucion debe ser \"WxH\", \"720p\", \"4k\", [ancho,alto] o alto num; \
                 dimensiones pares en [16,7680]x[16,4320]",
            ),
        },
        "ancho" | "width" => match num(valor).and_then(|v| dimension_salida(v, 7680)) {
            Some(w) => {
                salida.ancho = Some(w);
                recibo.ok(
                    clave,
                    &format!(
                        "ancho de salida {w} (alto por aspecto del perfil o el alto pedido; \
                         reescalado declarado)"
                    ),
                );
            }
            None => recibo.abst(clave, "ancho debe ser num entero en [16,7680]"),
        },
        "alto" | "height" => match num(valor).and_then(|v| dimension_salida(v, 4320)) {
            Some(h) => {
                salida.alto = Some(h);
                recibo.ok(
                    clave,
                    &format!(
                        "alto de salida {h} (ancho por aspecto del perfil o el ancho pedido; \
                         reescalado declarado)"
                    ),
                );
            }
            None => recibo.abst(clave, "alto debe ser num entero en [16,4320]"),
        },
        "fps" => match parse_fps(valor) {
            Some(f) => {
                salida.fps = Some(f);
                recibo.ok(
                    clave,
                    &format!(
                        "fps de salida {}/{} (retime por fronteras al perfil de salida; \
                         duración y audio conservados)",
                        f.num, f.den
                    ),
                );
            }
            None => recibo.abst(
                clave,
                "fps debe ser cadencia 1..240 (num, \"num/den\" o [num,den])",
            ),
        },
        "canales" | "layout" | "canales_salida" => {
            let canales = match valor {
                ParamValue::Num { v } if *v == 6.0 => Some(6),
                ParamValue::Num { v } if *v == 2.0 => Some(2),
                ParamValue::Text { v } => match norm_nombre(v).as_str() {
                    "5.1" | "51" | "surround" => Some(6),
                    "stereo" | "estereo" => Some(2),
                    _ => None,
                },
                _ => None,
            };
            match canales {
                Some(6) => {
                    opciones.canales_salida = 6;
                    recibo.ok(clave, "layout 5.1 (L R C LFE Ls Rs): con surround/centro/lfe de fuentes/buses es mezcla de buses real, sin colocación upmix declarado; master_y4m_wav/png_wav/mp4_pcm lo llevan entero, comprimidos AAC/Opus abstienen nombrados");
                }
                Some(_) => {
                    opciones.canales_salida = 2;
                    recibo.ok(clave, "layout estéreo de entrega");
                }
                None => recibo.abst(clave, "canales debe ser 2/estereo o 6/5.1 (mono y 7.1 sin ruta de entrega medida)"),
            }
        }
        "vfr" | "pts_vfr" => {
            // PTS racionales exactos: nums = muestras 48 kHz;
            // texto JSON [[num,den],...] o ["num/den",...] en
            // segundos, o lista "0,1/24,1/12". La conversión a
            // muestras debe ser exacta: si un racional no cae
            // en la rejilla 48 kHz se abstiene nombrando el
            // índice, nunca se resamplea en silencio.
            let racional: Option<Vec<(u64, u64)>> = match valor {
                ParamValue::Nums { v } => v.iter().map(|x| {
                    (x.is_finite() && *x >= 0.0 && x.fract() == 0.0 && *x <= 4.8e10)
                        .then_some((*x as u64, 48_000u64))
                }).collect(),
                ParamValue::Text { v } => parse_vfr_racional(v),
                _ => None,
            };
            let convertido = racional.and_then(|lista| {
                let mut pts = Vec::with_capacity(lista.len());
                let mut reducidos = Vec::with_capacity(lista.len());
                for (i, (num, den)) in lista.iter().enumerate() {
                    if *den == 0 || num.checked_mul(48_000).is_none_or(|n| n % den != 0) {
                        return Some(Err(format!(
                            "vfr: PTS {i} = {num}/{den} s no cae exacto en muestras 48 kHz; no se resamplea en silencio (ajusta el racional o la base)"
                        )));
                    }
                    pts.push(num * 48_000 / den);
                    let g = gcd_u64(*num, *den);
                    reducidos.push((num / g, den / g));
                }
                Some(Ok((pts, reducidos)))
            });
            match convertido {
                Some(Ok((pts, reducidos))) if pts.len() >= 2 && pts.len() <= 1_000_000
                    && pts[0] == 0 && pts.windows(2).all(|w| w[1] > w[0]) => {
                    let n = pts.len();
                    opciones.pts_vfr = Some(pts);
                    opciones.pts_vfr_racional = Some(reducidos);
                    recibo.ok(clave, &format!(
                        "VFR: {n} PTS racionales exactos (muestras 48 kHz sin resampleo); distribución muxa duraciones variables (sin B-frames) y máster lleva sidecar .vfr.json; QC re-decodifica/reparsea y preview usa el mismo mapeo"
                    ));
                }
                Some(Err(motivo)) => recibo.abst(clave, &motivo),
                _ => recibo.abst(clave, "vfr debe ser nums (muestras 48 kHz), JSON [[num,den]]/[\"num/den\"] en segundos o lista \"0,1/24,...\", primero 0 y estrictamente crecientes, uno por cuadro"),
            }
        }
        "cola" => {
            let trabajos = texto(valor)
                .and_then(|t| serde_json::from_str::<serde_json::Value>(t.trim()).ok())
                .and_then(|j| j.as_array().cloned());
            match trabajos {
                Some(lista) if !lista.is_empty() && lista.len() <= 32 => {
                    let mut parseados: Vec<TrabajoColaParams> = Vec::new();
                    let mut error: Option<String> = None;
                    for t in &lista {
                        let salida = t.get("out").or_else(|| t.get("salida"))
                            .and_then(|v| v.as_str()).unwrap_or("");
                        let base_ok = !salida.is_empty() && salida.len() <= 128
                            && !salida.contains(['/', '\\']) && salida != "." && salida != ".."
                            && !salida.starts_with('.');
                        if !base_ok {
                            error = Some(format!("cola: salida {salida:?} debe ser nombre base dentro de entregas/"));
                            break;
                        }
                        if parseados.iter().any(|x: &TrabajoColaParams| x.salida == salida) {
                            error = Some(format!("cola: salida duplicada {salida:?}"));
                            break;
                        }
                        let preset = match t.get("preset").and_then(|v| v.as_str()) {
                            Some(nombre) => match preset_de_nombre(nombre) {
                                Some(p) => Some(p),
                                None => { error = Some(format!("cola: preset desconocido {nombre:?}")); break; }
                            },
                            None => None,
                        };
                        let draft = t.get("draft").and_then(|v| v.as_bool());
                        parseados.push(TrabajoColaParams { salida: salida.to_string(), preset, draft });
                    }
                    match error {
                        Some(e) => recibo.abst(clave, &e),
                        None => {
                            let n = parseados.len();
                            *cola = parseados;
                            recibo.ok(clave, &format!(
                                "cola de entrega journalada de {n} trabajo(s); ex.out la ejecuta en serie con ColaEntrega y manifiesto recuperable"
                            ));
                        }
                    }
                }
                _ => recibo.abst(clave, "cola debe ser texto JSON [{out,preset?,draft?}] de 1..32 trabajos"),
            }
        }
        _ => recibo.abst(clave, "sin consumidor de export con ese nombre (preset/formato/draft/bitrate/resolucion/fps/canales/vfr/cola)"),
    }
}

/// Rampa τ journalada de un clip desde params: `speed` constante o
/// `speed_ramp` curva `Nums [frame,rate,frame,rate..]` (frame local
/// al clip, primera clave en 0, rates -8..8 con freeze/reverse).
/// Una sola semántica para export y para el visor del puente
/// (preview=export): si ambas claves coexisten o la curva es
/// inválida, error nombrado — nunca se elige una en silencio.
/// `Ok(None)` = sin retime journalado.
pub fn rampa_clip(p: &Project, clip_id: u64) -> std::result::Result<Option<Ramp>, String> {
    let speed = p.params.get(&format!("timeline|clip:{clip_id}|speed"));
    let velocidad = p.params.get(&format!("timeline|clip:{clip_id}|velocidad"));
    if speed.is_some() && velocidad.is_some() {
        return Err(format!(
            "clip {clip_id}: speed y velocidad coexisten; borra una (no se elige en silencio)"
        ));
    }
    let constante = speed.or(velocidad);
    let curva = p.params.get(&format!("timeline|clip:{clip_id}|speed_ramp"));
    match (constante, curva) {
        (Some(_), Some(_)) => Err(format!(
            "clip {clip_id}: speed y speed_ramp coexisten; borra una (no se elige en silencio)"
        )),
        (Some(v), None) => match num(v) {
            Some(v) if v != 0.0 && v.abs() <= 8.0 => Ok(Some(Ramp {
                keys: vec![RateKey { frame: 0, rate: v }],
            })),
            _ => Err(format!("clip {clip_id}: velocidad fuera de la rampa τ del motor (-8..8, sin 0)")),
        },
        (None, Some(v)) => {
            let ParamValue::Nums { v } = v else {
                return Err(format!("clip {clip_id}: speed_ramp debe ser nums [frame,rate..]"));
            };
            if v.len() < 2 || v.len() % 2 != 0 || v.len() > 512 {
                return Err(format!(
                    "clip {clip_id}: speed_ramp requiere pares [frame,rate] (1..256 claves)"
                ));
            }
            let mut keys = Vec::with_capacity(v.len() / 2);
            for par in v.chunks_exact(2) {
                if !par[0].is_finite() || par[0] < 0.0 || par[0].fract() != 0.0 || par[0] > 432_000.0 {
                    return Err(format!("clip {clip_id}: frame de speed_ramp invalido: {}", par[0]));
                }
                keys.push(RateKey { frame: par[0] as u64, rate: par[1] });
            }
            let ramp = Ramp { keys };
            ramp.validate()
                .map_err(|e| format!("clip {clip_id}: speed_ramp invalida: {e}"))?;
            Ok(Some(ramp))
        }
        (None, None) => Ok(None),
    }
}

/// Muestra fuente (48 kHz) que el visor/export deben mostrar en el
/// frame local `local` del clip, consumiendo su rampa τ journalada.
/// Es el mismo muestreo del motor (`retime::sample`); sin rampa,
/// lineal exacto. Error nombrado si τ sale de la fuente.
pub fn muestra_visor(p: &Project, clip: &douno_core::Clip, local: u64) -> std::result::Result<u64, String> {
    let ramp = rampa_clip(p, clip.id)?;
    douno_linear_render::retime::sample(&p.profile, clip, ramp.as_ref(), local)
        .map_err(|e| format!("retime τ del clip {} fuera de fuente en frame local {local}: {e}", clip.id))
}

fn consumir_timeline(
    p: &Project,
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    opciones: &mut OpcionesNativas,
    transiciones: &mut BTreeMap<u64, (Option<String>, Option<u64>, Vec<String>)>,
    recibo: &mut ReciboConsumo,
) {
    if nom.starts_with("marker:") {
        recibo.ok(
            clave,
            "marcador de timeline (superficie/estado, no altera el cuadro)",
        );
        return;
    }
    if let Some(id) = id_destino(tgt, "track:") {
        match nom {
            "name" | "nombre" => {
                if p.tracks.iter().any(|t| t.id == id) && texto(valor).is_some() {
                    recibo.ok(clave, "nombre de pista (superficie/estado del proyecto)");
                } else {
                    recibo.abst(clave, "la pista destino no existe o el nombre no es texto");
                }
            }
            "mute" | "solo" => match booleano(valor) {
                Some(b) => {
                    let a = opciones.mezcla.por_track.entry(id).or_default();
                    if nom == "mute" {
                        a.mute = b;
                    } else {
                        a.solo = b;
                    }
                    recibo.ok(clave, "mute/solo de pista en la mezcla");
                }
                None => recibo.abst(clave, "mute/solo debe ser bool"),
            },
            _ => recibo.abst(clave, "sin consumidor timeline de pista con ese nombre"),
        }
        return;
    }
    let Some(id) = id_destino(tgt, "clip:") else {
        recibo.abst(
            clave,
            "destino timeline sin consumidor (clip:N|track:N|proyecto)",
        );
        return;
    };
    match nom {
        "transition" => {
            let e = transiciones.entry(id).or_default();
            e.0 = texto(valor).map(str::to_string);
            e.2.push(clave.to_string());
        }
        "transition_frames" => {
            let e = transiciones.entry(id).or_default();
            e.1 = num(valor).filter(|v| *v > 0.0).map(|v| v as u64);
            e.2.push(clave.to_string());
        }
        "speed" | "velocidad" | "speed_ramp" => {
            // Una sola entrada de retime por clip: si speed y
            // speed_ramp coexisten, rampa_clip abstiene nombrando
            // ambas; la segunda clave no duplica el retime.
            match (clip_de(p, id), rampa_clip(p, id)) {
                (None, _) => recibo.abst(clave, "el clip destino ya no existe"),
                (Some(_), Err(e)) => recibo.abst(clave, &e),
                (Some((_, c)), Ok(Some(ramp))) => {
                    // El motor casa el retime por inicio de segmento:
                    // misma rampa en el mismo inicio (segunda clave
                    // del clip, o V+A enlazados) es una sola entrada;
                    // rampa distinta en el mismo inicio abstiene
                    // nombrada, nunca recibo ok sin aplicar.
                    match opciones.retimes.iter().find(|r| r.inicio == c.start_frame) {
                        None => {
                            opciones.retimes.push(RetimeNativo { inicio: c.start_frame, ramp });
                            recibo.ok(
                                clave,
                                "retime τ del segmento, constante o curva speed_ramp (el render valida fuente/segmento; audio WSOLA por velocidad media)",
                            );
                        }
                        Some(prev)
                            if prev.ramp.keys.len() == ramp.keys.len()
                                && prev.ramp.keys.iter().zip(&ramp.keys).all(|(a, b)| {
                                    a.frame == b.frame && a.rate.to_bits() == b.rate.to_bits()
                                }) =>
                        {
                            recibo.ok(clave, "retime τ ya registrado para este inicio con la misma rampa");
                        }
                        Some(_) => recibo.abst(
                            clave,
                            "otro clip con el mismo inicio ya tiene retime τ distinto; el motor casa por inicio de segmento",
                        ),
                    }
                }
                (Some(_), Ok(None)) => recibo.abst(clave, "sin rampa τ resoluble"),
            }
        }
        _ => recibo.abst(clave, "sin consumidor timeline de clip con ese nombre"),
    }
}

/// Aplica la geometría/fps de salida pedidos al clon de render:
/// perfil de salida ajustado (el motor reescala la fuente a esa
/// geometría, draft reduce sobre ella) y, si el fps difiere,
/// retime por fronteras de clip/opción a la nueva cadencia
/// (redondeo al cuadro más cercano, monótono por pista: ningún
/// clip se pierde ni se solapa; `source_start`, cues y títulos en
/// muestras no se tocan, así duración y audio se conservan).
/// El clon es solo de render: no se journala ni sustituye al
/// proyecto. Sin salida pedida devuelve clones intactos.
pub fn aplicar_salida_export(p: &Project, consumo: &ConsumoParams) -> (Project, OpcionesNativas) {
    let mut proyecto = p.clone();
    let mut opciones = consumo.opciones.clone();
    if let Some((w, h)) = consumo.salida.geometria {
        proyecto.profile.width = w;
        proyecto.profile.height = h;
    }
    let Some(fps_out) = consumo.salida.fps else {
        return (proyecto, opciones);
    };
    let fps_in = p.profile.fps;
    if fps_out.reduced() == fps_in.reduced() {
        proyecto.profile.fps = fps_out;
        return (proyecto, opciones);
    }
    // Razón exacta salida/entrada reducida; mapa de frontera con
    // redondeo al más cercano en aritmética entera.
    let (mut rn, mut rd) = (
        u64::from(fps_out.num) * u64::from(fps_in.den),
        u64::from(fps_out.den) * u64::from(fps_in.num),
    );
    let g = {
        let (mut a, mut b) = (rn, rd);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    };
    rn /= g;
    rd /= g;
    let mapa = |f: u64| -> u64 {
        ((u128::from(f) * u128::from(rn) * 2 + u128::from(rd)) / (2 * u128::from(rd))) as u64
    };
    proyecto.profile.fps = fps_out;
    let duraciones: BTreeMap<&str, u64> = p
        .assets
        .iter()
        .map(|a| (a.id.as_str(), a.map.duration))
        .collect();
    for track in proyecto.tracks.iter_mut() {
        let mut orden: Vec<usize> = (0..track.clips.len()).collect();
        orden.sort_by_key(|&i| track.clips[i].start_frame);
        let mut fin_previo = 0u64;
        for i in orden {
            let clip = &mut track.clips[i];
            let inicio = mapa(clip.start_frame).max(fin_previo);
            let mut fin = mapa(clip.start_frame + clip.frames).max(inicio + 1);
            // El redondeo no puede prometer fuente que el asset no
            // tiene: recorta el último cuadro de salida si sobra.
            if let Some(&duracion) = duraciones.get(clip.asset_id.as_str()) {
                while fin > inicio + 1
                    && clip.source_start
                        + (proyecto.profile.samples_at(fin) - proyecto.profile.samples_at(inicio))
                        > duracion
                {
                    fin -= 1;
                }
            }
            clip.start_frame = inicio;
            clip.frames = fin - inicio;
            fin_previo = fin;
        }
    }
    // Opciones consumidas de params con cuadros de timeline: el
    // mismo mapa. Cues/títulos van en muestras y no se tocan.
    let tramo = |inicio: &mut u64, fin: &mut u64| {
        *inicio = mapa(*inicio);
        *fin = mapa(*fin).max(*inicio + 1);
    };
    for b in opciones.balances_tramo.iter_mut() {
        tramo(&mut b.inicio, &mut b.fin);
    }
    for m in opciones.matrices_tramo.iter_mut() {
        tramo(&mut m.inicio, &mut m.fin);
    }
    for g in opciones.grano.iter_mut() {
        tramo(&mut g.inicio, &mut g.fin);
    }
    for (inicio, fin, _) in opciones.opacidad.tramos.iter_mut() {
        tramo(inicio, fin);
    }
    for (frame, _) in opciones.opacidad.keyframes.iter_mut() {
        *frame = mapa(*frame);
    }
    opciones.opacidad.keyframes.sort_by_key(|k| k.0);
    opciones.opacidad.keyframes.dedup_by_key(|k| k.0);
    for t in opciones.transiciones.iter_mut() {
        t.corte = mapa(t.corte).max(1);
        t.spec.duration = (mapa(u64::from(t.spec.duration)).max(1)) as u32;
    }
    for r in opciones.retimes.iter_mut() {
        r.inicio = mapa(r.inicio);
        for k in r.ramp.keys.iter_mut() {
            k.frame = mapa(k.frame);
        }
    }
    opciones.fundido_cruzado_cuadros = mapa(opciones.fundido_cruzado_cuadros);
    (proyecto, opciones)
}

/// Preview: aplica a un cuadro RGB8 el mismo grade + opacidad
/// que el export compondría (una sola semántica). Devuelve el
/// recibo de consumo para que la superficie declare qué se ve y
/// qué abstiene. `frame` es el cuadro de timeline (keyframes).
pub fn aplicar_preview_rgb8(p: &Project, rgb: &mut [u8], frame: u64) -> Result<ReciboConsumo> {
    let consumo = consumir_params(p);
    if let Some(grade) = &consumo.opciones.grade {
        if !grade.apply_rgb8(rgb) {
            return Err("preview: grade fuera de cotas o cuadro RGB8 inválido".into());
        }
    }
    // Matriz temperatura/tint por clip activa en este cuadro, en
    // el mismo orden que el render (tras el grade global).
    for m in &consumo.opciones.matrices_tramo {
        if m.inicio <= frame && frame < m.fin {
            let tramo = PreviewGrade {
                matriz: m.matriz,
                ..PreviewGrade::default()
            };
            if !tramo.apply_rgb8(rgb) {
                return Err("preview: matriz de tramo fuera de cotas".into());
            }
        }
    }
    // Grafo VFX + Motion (con precomps) + escenas 3D: el mismo
    // consumo que export, sobre el cuadro RGB8 del perfil. Si el
    // cuadro no es del perfil y hay algo que componer, abstención
    // nombrada en vez de preview parcial silencioso.
    let opciones = &consumo.opciones;
    let hay_composicion = opciones.grafo_vfx.is_some()
        || !opciones.capas_motion.is_empty()
        || opciones.escenas3d.iter().any(|e| e.start <= frame && frame < e.end);
    if hay_composicion {
        let (w, h) = (p.profile.width as usize, p.profile.height as usize);
        if w == 0 || h == 0 || rgb.len() != w * h * 3 {
            return Err(format!(
                "preview: grafo/motion/3D exigen el cuadro del perfil {w}x{h} RGB8 ({} bytes), no {}",
                w * h * 3, rgb.len()
            ).into());
        }
        let mut lineal: Vec<[f32; 3]> = rgb.chunks_exact(3)
            .map(|px| [srgb_a_lineal(f32::from(px[0]) / 255.0),
                       srgb_a_lineal(f32::from(px[1]) / 255.0),
                       srgb_a_lineal(f32::from(px[2]) / 255.0)])
            .collect();
        if let Some((grafo, salida)) = &opciones.grafo_vfx {
            use douno_nucleos::video::Plano;
            use douno_nucleos::vfx_nodal::ValorVfx;
            for canal in 0..3 {
                let plano = Plano { ancho: w, alto: h,
                    datos: lineal.iter().map(|px| px[canal]).collect() };
                let resultados = grafo.ejecutar(&[("imagen".to_string(), ValorVfx::Imagen(plano))])
                    .map_err(|e| format!("preview: grafo VFX: {e}"))?;
                let Some((_, ValorVfx::Imagen(salida_plano))) =
                    resultados.iter().find(|(id, _)| id == salida)
                else {
                    return Err(format!("preview: grafo VFX sin salida imagen «{salida}»").into());
                };
                for (px, v) in lineal.iter_mut().zip(&salida_plano.datos) {
                    px[canal] = *v;
                }
            }
        }
        if !opciones.capas_motion.is_empty() {
            let escena = motion::Scene {
                layers: opciones.capas_motion.clone(),
                shutter: 0.0,
                temporal_samples: 1,
                precomposiciones: opciones.precomposiciones.iter()
                    .map(|(id, s)| (id.clone(), Box::new(s.clone()))).collect(),
                precomp_de: opciones.precomp_de.clone(),
                ..Default::default()
            };
            escena.validate().map_err(|e| format!("preview: escena motion inválida: {e}"))?;
            let preparada = escena.prepare(frame);
            for y in 0..h {
                for x in 0..w {
                    let bg = lineal[y * w + x];
                    let out = preparada.pixel(x, y, w, h, [bg[0], bg[1], bg[2], 1.0]);
                    lineal[y * w + x] = [out[0], out[1], out[2]];
                }
            }
        }
        for escena in opciones.escenas3d.iter().filter(|e| e.start <= frame && frame < e.end) {
            let (render, _, _) = escena.render(frame, w, h, &|| false)?;
            for (px, s) in lineal.iter_mut().zip(&render) {
                if s.a > 0.0 {
                    for i in 0..3 {
                        px[i] = s.rgb[i] + px[i] * (1.0 - s.a);
                    }
                }
            }
        }
        for (px, destino) in lineal.iter().zip(rgb.chunks_exact_mut(3)) {
            for i in 0..3 {
                destino[i] = (lineal_a_srgb(px[i]) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    let o = consumo.opciones.opacidad.en(frame);
    if o < 1.0 {
        for v in rgb.iter_mut() {
            *v = (f32::from(*v) * o).round().clamp(0.0, 255.0) as u8;
        }
    }
    Ok(consumo.recibo)
}

/// Render nativo Y4M+WAV consumiendo los params del proyecto.
pub fn render_con_params(
    p: &Project,
    out: &Path,
    draft: bool,
) -> Result<(InformeNativo, ReciboConsumo)> {
    let consumo = consumir_params(p);
    let (proyecto, opciones) = aplicar_salida_export(p, &consumo);
    let informe = crate::render_nativo_con(&proyecto, out, draft, &opciones)?;
    Ok((informe, consumo.recibo))
}

/// Entrega real (`ex.out`): preset/draft/bitrate de params (o
/// override explícito, que manda), render con params consumidos,
/// QC del preset y recibo JSON junto a la salida
/// (`<salida>.recibo.json`, create_new: nunca sobrescribe).
/// Sin preset en params se elige por extensión, declarado en el
/// recibo; extensión sin ruta conocida abstiene antes de crear.
pub fn entregar_desde_params(
    p: &Project,
    out: &Path,
    draft_override: Option<bool>,
    preset_override: Option<PresetNativo>,
    revision: u64,
) -> Result<(InformeEntregaNativa, ReciboConsumo, PathBuf)> {
    entregar_desde_params_con_control(p, out, draft_override, preset_override, revision, None)
}

/// Como `entregar_desde_params` con control de la cola:
/// cancelación segura entre cuadros y progreso real.
pub fn entregar_desde_params_con_control(
    p: &Project,
    out: &Path,
    draft_override: Option<bool>,
    preset_override: Option<PresetNativo>,
    revision: u64,
    control: Option<ControlEntrega>,
) -> Result<(InformeEntregaNativa, ReciboConsumo, PathBuf)> {
    let consumo = consumir_params(p);
    let mut recibo = consumo.recibo.clone();
    let preset = match preset_override.or(consumo.preset) {
        Some(p) => p,
        None => {
            let ext = out
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let elegido = preset_de_nombre(&ext).ok_or_else(|| {
                format!(
                    "abstención de entrega: extensión {ext:?} sin preset conocido; \
                     fija export|proyecto|preset o usa .y4m/.mp4/.mov/.mkv/.webm/.gif"
                )
            })?;
            recibo.ok(
                "export|proyecto|preset",
                &format!("sin preset en params: {} por extensión", elegido.nombre()),
            );
            elegido
        }
    };
    let draft = draft_override.or(consumo.draft).unwrap_or(false);
    let recibo_path = out.with_extension(format!(
        "{}.recibo.json",
        out.extension().and_then(|e| e.to_str()).unwrap_or("out")
    ));
    if recibo_path.exists() {
        return Err(format!(
            "el recibo {} ya existe; elige otra salida (nada se sobrescribe)",
            recibo_path.display()
        )
        .into());
    }
    let (proyecto, mut opciones) = aplicar_salida_export(p, &consumo);
    opciones.control = control;
    let informe = if let Some(bitrate) = consumo.bitrate {
        exportar_preset_nativo_con_bitrate(&proyecto, out, draft, &opciones, preset, Some(bitrate))?
    } else {
        exportar_preset_nativo_con_revision(revision, &proyecto, out, draft, &opciones, preset)?
    };
    let qc = &informe.qc;
    let documento = serde_json::json!({
        "entrega": {
            "preset": preset.nombre(),
            "preset_producto": preset.nombre_producto(),
            "draft": draft,
            "revision": revision,
            "salida": out.display().to_string(),
            "salida_pedida": consumo.salida.descripcion(),
        },
        "consumo_params": recibo.a_json(),
        "qc": {
            "cuadros": qc.cuadros,
            "muestras": qc.muestras,
            "duracion_s": qc.duracion_s,
            "ancho": qc.ancho,
            "alto": qc.alto,
            "fps": [qc.fps_num, qc.fps_den],
            "loudness_lufs": qc.medicion.integrada_lufs,
            "true_peak_dbtp": qc.medicion.true_peak_dbtp,
            "senal": qc.senal.a_json(),
            "senal_resumen": qc.senal.resumen(),
            "senal_redecodificada": qc.senal_redecodificada.as_ref().map(|s| s.a_json()),
            "senal_redecodificada_resumen": qc.senal_redecodificada.as_ref().map(|s| s.resumen()),
            "canales_audio": qc.canales_audio,
            "niveles_canales_db": qc.niveles_canales_db,
            "mezcla51": qc.mezcla51,
            "pts_vfr": qc.pts_vfr,
            "pts_vfr_racional": opciones.pts_vfr_racional,
            "detalle": qc.detalle,
        },
        "archivos": informe.archivos.iter().map(|a| serde_json::json!({
            "path": a.path.display().to_string(),
            "bytes": a.bytes,
            "sha256": a.sha256,
        })).collect::<Vec<_>>(),
        "informe": {
            "color": informe.informe.color,
            "transiciones": informe.informe.transiciones,
            "capas_motion": informe.informe.capas_motion,
            "efectos_vfx": informe.informe.efectos_vfx,
            "escenas3d": informe.informe.escenas3d,
            "canales_audio": informe.informe.canales_audio,
            "nodos_vfx": informe.informe.nodos_vfx,
            "retimes": informe.informe.retimes,
            "sidecars_subtitulos": informe.informe.sidecars_subtitulos.iter()
                .map(|s| s.display().to_string()).collect::<Vec<_>>(),
        },
    });
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&recibo_path)?;
    use std::io::Write;
    f.write_all(serde_json::to_string_pretty(&documento)?.as_bytes())?;
    f.sync_all()?;
    Ok((informe, recibo, recibo_path))
}

/// Cola de entrega con caller de superficie: ejecuta los
/// trabajos journalados (`export|proyecto|cola`) — o la lista
/// explícita de la llamada `ex.out` — en serie con `ColaEntrega`
/// dentro de `dir_entregas`, manifiesto recuperable
/// `cola-entrega.json`, sin sobrescribir salidas ni recibos.
/// Cancelación segura también dentro de un trabajo (entre
/// cuadros) vía la variante con control; la síncrona no cancela.
pub fn entregar_cola_desde_params(
    p: &Project,
    dir_entregas: &Path,
    revision: u64,
    trabajos_override: Option<Vec<TrabajoColaParams>>,
) -> Result<(crate::cola_entrega::InformeCola, ReciboConsumo)> {
    let cancelar = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let progreso = std::sync::Arc::new(std::sync::Mutex::new(
        crate::cola_entrega::ProgresoCola::default()));
    entregar_cola_desde_params_con_control(
        p, dir_entregas, revision, trabajos_override, cancelar, progreso)
}

/// Cola con caller de superficie vivo: bandera de cancelación
/// (también intra-trabajo, entre cuadros) y progreso compartido
/// en cuadros que la UI/MCP sondea mientras la cola corre.
pub fn entregar_cola_desde_params_con_control(
    p: &Project,
    dir_entregas: &Path,
    revision: u64,
    trabajos_override: Option<Vec<TrabajoColaParams>>,
    cancelar: std::sync::Arc<std::sync::atomic::AtomicBool>,
    progreso: std::sync::Arc<std::sync::Mutex<crate::cola_entrega::ProgresoCola>>,
) -> Result<(crate::cola_entrega::InformeCola, ReciboConsumo)> {
    let consumo = consumir_params(p);
    let lista = trabajos_override.unwrap_or_else(|| consumo.cola.clone());
    if lista.is_empty() {
        return Err(
            "abstención de entrega: cola vacía; fija export|proyecto|cola o pasa cola en ex.out"
                .into(),
        );
    }
    if lista.len() > 32 {
        return Err("abstención de entrega: cola mayor que 32 trabajos".into());
    }
    std::fs::create_dir_all(dir_entregas)?;
    let mut trabajos = Vec::with_capacity(lista.len());
    for (i, t) in lista.iter().enumerate() {
        if t.salida.is_empty() || t.salida.contains(['/', '\\']) || t.salida.starts_with('.') {
            return Err(format!(
                "abstención de entrega: salida de cola {:?} debe ser nombre base dentro de entregas/",
                t.salida
            ).into());
        }
        let preset = match t.preset.or(consumo.preset) {
            Some(p) => p,
            None => {
                let ext = Path::new(&t.salida).extension()
                    .and_then(|e| e.to_str()).unwrap_or("");
                preset_de_nombre(ext).ok_or_else(|| format!(
                    "abstención de entrega: trabajo {} sin preset y extensión {ext:?} sin ruta conocida",
                    t.salida
                ))?
            }
        };
        trabajos.push(crate::cola_entrega::TrabajoEntrega {
            id: format!("cola-{i}-{}", t.salida),
            preset,
            salida: dir_entregas.join(&t.salida),
            draft: t.draft.or(consumo.draft).unwrap_or(false),
        });
    }
    let cola = crate::cola_entrega::ColaEntrega::nueva(
        trabajos,
        dir_entregas.join("cola-entrega.json"),
    );
    let informe = cola.ejecutar_compartido(p, revision, cancelar, progreso)?;
    Ok((informe, consumo.recibo))
}

// ---------------------------------------------------------------
// Motion layer: / VFX node:/fx: / 3D obj: desde params.
// Payload resoluble: texto JSON, tipo/primitiva como texto, o
// campos tipados `<entidad>:<id>:<campo>`. Se acumula base +
// campos y se resuelve a tipos reales del motor; lo no
// resoluble abstiene nombrado con alternativa (sin fingir).
// ---------------------------------------------------------------

const CAMPOS_CAPA: &[&str] = &[
    "tipo", "kind", "type", "color", "color2", "opacidad", "opacity", "x", "y", "ancho",
    "width", "alto", "height", "texto", "text", "inicio", "start", "fin", "end", "duracion",
    "frames", "rotacion", "rotation", "blend", "fusion", "radio", "radius", "grosor",
    "densidad", "angulo", "angle", "cantidad", "precomp", "desplazamiento_tiempo",
    "escala_tiempo",
];
const CAMPOS_EFECTO: &[&str] = &[
    "tipo", "kind", "type", "cantidad", "amount", "valor", "value", "color", "pluma",
    "feather", "x", "y", "ancho", "width", "alto", "height", "umbral", "threshold",
    "suavidad", "softness", "invertir", "invert", "radio", "radius", "inicio", "start",
    "fin", "end", "duracion", "frames", "bypass",
];
const CAMPOS_OBJETO: &[&str] = &[
    "primitiva", "primitive", "tipo", "kind", "type", "material", "color", "pos", "posicion",
    "position", "escala", "scale", "rotacion", "rotation", "inicio", "start", "fin", "end",
    "duracion", "frames", "opacidad", "opacity", "radio", "radius", "alto", "height",
    "tamano", "size", "metalness", "metalico", "roughness", "rugosidad", "emisivo",
    "emissive", "seleccion", "selection", "modificadores", "modifiers",
];

/// Minúsculas sin acentos, `-`/espacio -> `_`: los nombres de
/// superficie (es/en) casan con el catálogo sin adivinar.
fn norm_nombre(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' | 'ì' => 'i',
            'ó' | 'ò' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ñ' => 'n',
            '-' | ' ' => '_',
            otro => otro,
        })
        .collect()
}

fn hash_id(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn f64_de(v: &ParamValue) -> Option<f64> {
    num(v).or_else(|| texto(v).and_then(|t| t.trim().parse().ok()))
}
fn bool_de(v: &ParamValue) -> Option<bool> {
    booleano(v).or_else(|| match texto(v).map(norm_nombre).as_deref() {
        Some("true" | "si" | "1" | "on") => Some(true),
        Some("false" | "no" | "0" | "off") => Some(false),
        _ => None,
    })
}
fn nums_de(v: &ParamValue) -> Option<Vec<f64>> {
    match v {
        ParamValue::Nums { v } => Some(v.clone()),
        ParamValue::Num { v } => Some(vec![*v]),
        ParamValue::Text { v } => {
            let t = v.trim().trim_start_matches('[').trim_end_matches(']');
            if t.is_empty() {
                return None;
            }
            t.split([',', ';', ' '])
                .filter(|x| !x.trim().is_empty())
                .map(|x| x.trim().parse::<f64>().ok())
                .collect()
        }
        ParamValue::Bool { .. } => None,
    }
}
fn nums3_de(v: &ParamValue) -> Option<[f64; 3]> {
    let n = nums_de(v)?;
    (n.len() == 3).then(|| [n[0], n[1], n[2]])
}
fn json_de(v: &ParamValue) -> Option<serde_json::Value> {
    let t = texto(v)?.trim();
    t.starts_with('{')
        .then(|| serde_json::from_str(t).ok())
        .flatten()
}
fn param_de_json(v: &serde_json::Value) -> Option<ParamValue> {
    match v {
        serde_json::Value::Bool(b) => Some(ParamValue::Bool { v: *b }),
        serde_json::Value::Number(n) => n.as_f64().map(|x| ParamValue::Num { v: x }),
        serde_json::Value::String(t) => Some(ParamValue::Text { v: t.clone() }),
        serde_json::Value::Array(xs) => xs
            .iter()
            .map(|x| x.as_f64())
            .collect::<Option<Vec<_>>>()
            .map(|v| ParamValue::Nums { v }),
        _ => None,
    }
}

/// sRGB 0..1 -> luz lineal (la escena motion/3D trabaja en lineal).
fn srgb_a_lineal(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn lineal_a_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Color nombrado en luz lineal (primarios y paleta de superficie).
fn color_nombrado(nombre: &str) -> Option<[f32; 3]> {
    Some(match norm_nombre(nombre).as_str() {
        "rojo" | "red" => [1.0, 0.0, 0.0],
        "verde" | "green" => [0.0, 1.0, 0.0],
        "azul" | "blue" => [0.0, 0.0, 1.0],
        "blanco" | "white" => [1.0, 1.0, 1.0],
        "negro" | "black" => [0.0, 0.0, 0.0],
        "amarillo" | "yellow" => [1.0, 1.0, 0.0],
        "cian" | "cyan" => [0.0, 1.0, 1.0],
        "magenta" | "rosa" | "pink" => [1.0, 0.0, 1.0],
        "naranja" | "orange" => [1.0, 0.25, 0.0],
        "gris" | "gray" | "grey" => [0.2, 0.2, 0.2],
        "coral" => [1.0, 0.15, 0.08],
        "lima" | "lime" => [0.35, 1.0, 0.05],
        "violeta" | "morado" | "purple" | "lila" => [0.3, 0.1, 0.8],
        "dorado" | "oro" | "gold" => [0.8, 0.5, 0.1],
        "plata" | "silver" => [0.6, 0.6, 0.65],
        "cobre" | "copper" => [0.6, 0.25, 0.12],
        "marron" | "cafe" | "brown" => [0.15, 0.07, 0.03],
        _ => return None,
    })
}

/// Color lineal desde param: [r,g,b] 0..1 lineal (o 0..255 sRGB
/// si algún canal >1), `#rrggbb` sRGB, o nombre.
fn color_lineal_de(v: &ParamValue) -> Option<[f32; 3]> {
    if let Some(t) = texto(v) {
        let t = t.trim();
        if let Some(hex) = t.strip_prefix('#') {
            if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                let canal = |i: usize| {
                    u8::from_str_radix(&hex[i..i + 2], 16).ok().map(|x| {
                        srgb_a_lineal(f32::from(x) / 255.0)
                    })
                };
                return Some([canal(0)?, canal(2)?, canal(4)?]);
            }
            return None;
        }
        if let Some(c) = color_nombrado(t) {
            return Some(c);
        }
    }
    let n = nums3_de(v)?;
    if n.iter().any(|x| *x > 1.0) {
        if n.iter().any(|x| !(0.0..=255.0).contains(x)) {
            return None;
        }
        Some(n.map(|x| srgb_a_lineal(x as f32 / 255.0)))
    } else if n.iter().all(|x| (0.0..=1.0).contains(x)) {
        Some(n.map(|x| x as f32))
    } else {
        None
    }
}

/// Color sRGB u8 (keyer/clip_fx) desde el mismo payload.
fn color_srgb_de(v: &ParamValue) -> Option<[u8; 3]> {
    let lineal = color_lineal_de(v)?;
    Some(lineal.map(|c| (lineal_a_srgb(c) * 255.0).round().clamp(0.0, 255.0) as u8))
}

/// `layer:<id>` o `layer:<id>:<campo>` -> (id, campo?).
fn referencia(nom: &str, prefijo: &str, campos: &[&str]) -> Option<(String, Option<String>)> {
    let resto = nom.strip_prefix(prefijo)?;
    if resto.is_empty() {
        return None;
    }
    if let Some((id, campo)) = resto.rsplit_once(':') {
        let campo_norm = norm_nombre(campo);
        if !id.is_empty() && campos.contains(&campo_norm.as_str()) {
            return Some((id.to_string(), Some(campo_norm)));
        }
    }
    Some((resto.to_string(), None))
}

fn duracion_proyecto(p: &Project) -> u64 {
    let fin = |solo_video: bool| {
        p.tracks
            .iter()
            .filter(|t| !solo_video || t.kind == TrackKind::Video)
            .flat_map(|t| &t.clips)
            .map(|c| c.start_frame + c.frames)
            .max()
            .unwrap_or(0)
    };
    let video = fin(true);
    if video > 0 { video } else { fin(false) }
}

/// Rango [inicio, fin) de una entidad: base por destino
/// (proyecto = toda la línea, clip:N, track:N) con override
/// inicio/fin/duración absolutos. Fuera de la línea abstiene:
/// no se recorta en silencio.
fn rango_resuelto(
    p: &Project,
    tgt: &str,
    inicio: Option<u64>,
    fin: Option<u64>,
    duracion: Option<u64>,
) -> std::result::Result<(u64, u64), String> {
    let total = duracion_proyecto(p);
    if total == 0 {
        return Err("sin línea de tiempo: no hay clips donde componer".into());
    }
    let (mut ini, mut fin_base) = if tgt == "proyecto" {
        (0, total)
    } else if let Some(id) = id_destino(tgt, "clip:") {
        let (_, c) = clip_de(p, id).ok_or("el clip destino ya no existe")?;
        (c.start_frame, c.start_frame + c.frames)
    } else if let Some(id) = id_destino(tgt, "track:") {
        let track = p
            .tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or("la pista destino ya no existe")?;
        let ini = track.clips.iter().map(|c| c.start_frame).min();
        let fin = track.clips.iter().map(|c| c.start_frame + c.frames).max();
        match (ini, fin) {
            (Some(i), Some(f)) => (i, f),
            _ => return Err("la pista destino no tiene clips".into()),
        }
    } else {
        return Err(format!(
            "destino sin consumidor para esta entidad: {tgt} (proyecto|clip:N|track:N)"
        ));
    };
    if let Some(i) = inicio {
        ini = i;
    }
    if let Some(f) = fin {
        fin_base = f;
    } else if let Some(d) = duracion {
        fin_base = ini.saturating_add(d);
    }
    if ini >= fin_base || fin_base > total {
        return Err(format!(
            "rango [{ini}, {fin_base}) fuera de la línea de tiempo ({total} cuadros); \
             ajusta inicio/fin, no se recorta en silencio"
        ));
    }
    Ok((ini, fin_base))
}

fn ok_claves(recibo: &mut ReciboConsumo, claves: &[String], detalle: &str) {
    for c in claves {
        recibo.ok(c, detalle);
    }
}
fn abst_claves(recibo: &mut ReciboConsumo, claves: &[String], motivo: &str) {
    for c in claves {
        recibo.abst(c, motivo);
    }
}
fn abst_errores(recibo: &mut ReciboConsumo, errores: &[(String, String)]) {
    for (c, m) in errores {
        recibo.abst(c, m);
    }
}

#[derive(Default)]
struct ColeccionParams {
    precomps: BTreeMap<String, (String, std::result::Result<motion::Scene, String>)>,
    capas: BTreeMap<String, CapaParcial>,
    nodos: BTreeMap<String, EfectoParcial>,
    fxs: BTreeMap<String, EfectoParcial>,
    objetos: BTreeMap<String, ObjetoParcial>,
}

#[derive(Default)]
struct CapaParcial {
    tgt: String,
    id: String,
    claves: Vec<String>,
    errores: Vec<(String, String)>,
    tipo: Option<String>,
    color: Option<[f32; 3]>,
    color2: Option<[f32; 3]>,
    opacidad: Option<f32>,
    x: Option<f32>,
    y: Option<f32>,
    ancho: Option<f32>,
    alto: Option<f32>,
    texto: Option<String>,
    inicio: Option<u64>,
    fin: Option<u64>,
    duracion: Option<u64>,
    rotacion: Option<f32>,
    blend: Option<String>,
    radio: Option<f32>,
    grosor: Option<f32>,
    densidad: Option<f32>,
    angulo: Option<f32>,
    kfs: Vec<(String, u64, f32, [f32; 4])>,
    precomp: Option<String>,
    precomp_clave: Option<String>,
    desplazamiento_tiempo: Option<i64>,
    escala_tiempo: Option<f32>,
    capa_json: Option<motion::Layer>,
    capas_json: Vec<motion::Layer>,
    desactivada: bool,
}

#[derive(Default)]
struct EfectoParcial {
    tgt: String,
    id: String,
    claves: Vec<String>,
    errores: Vec<(String, String)>,
    tipo: Option<String>,
    cantidad: Option<f32>,
    color: Option<[u8; 3]>,
    pluma: Option<f32>,
    x: Option<f32>,
    y: Option<f32>,
    ancho: Option<f32>,
    alto: Option<f32>,
    umbral: Option<f32>,
    suavidad: Option<f32>,
    invertir: Option<bool>,
    radio: Option<f32>,
    inicio: Option<u64>,
    fin: Option<u64>,
    duracion: Option<u64>,
    desactivado: bool,
    bypass: Option<bool>,
    /// Base o campo (no solo bypass): bypass suelto no crea efecto.
    tiene_base: bool,
}

#[derive(Default)]
struct ObjetoParcial {
    tgt: String,
    id: String,
    claves: Vec<String>,
    errores: Vec<(String, String)>,
    primitiva: Option<String>,
    material: Option<String>,
    base: Option<[f32; 3]>,
    metalness: Option<f32>,
    roughness: Option<f32>,
    opacidad: Option<f32>,
    emisivo: Option<[f32; 3]>,
    pos: Option<[f64; 3]>,
    escala: Option<[f64; 3]>,
    rotacion: Option<[f64; 3]>,
    radio: Option<f64>,
    alto: Option<f64>,
    tamano: Option<Vec<f64>>,
    inicio: Option<u64>,
    fin: Option<u64>,
    duracion: Option<u64>,
    desactivado: bool,
    seleccion: Option<douno_linear_render::malla_edicion::SeleccionMalla>,
    modificadores: Vec<douno_linear_render::malla_edicion::Modificador>,
}

impl ColeccionParams {
    fn acumular_capa(&mut self, clave: &str, tgt: &str, nom: &str, valor: &ParamValue) {
        // layer:<id>:kf:<prop>@<frame>: keyframe animado de la capa.
        if let Some((base, kf)) = nom.split_once(":kf:") {
            if let Some(id) = base.strip_prefix("layer:").filter(|i| !i.is_empty()) {
                let e = self.capas.entry(format!("{tgt}\u{1}{id}")).or_insert_with(|| CapaParcial {
                    tgt: tgt.to_string(), id: id.to_string(), ..Default::default()
                });
                e.claves.push(clave.to_string());
                e.aplicar_campo(clave, &format!("kf:{kf}"), valor);
                return;
            }
        }
        let Some((id, campo)) = referencia(nom, "layer:", CAMPOS_CAPA) else {
            return;
        };
        let e = self
            .capas
            .entry(format!("{tgt}\u{1}{id}"))
            .or_insert_with(|| CapaParcial {
                tgt: tgt.to_string(),
                id: id.clone(),
                ..Default::default()
            });
        e.claves.push(clave.to_string());
        match campo {
            Some(c) => e.aplicar_campo(clave, &c, valor),
            None => e.aplicar_base(clave, valor),
        }
    }
    fn acumular_nodo(&mut self, clave: &str, tgt: &str, nom: &str, valor: &ParamValue) {
        let Some((id, campo)) = referencia(nom, "node:", CAMPOS_EFECTO) else {
            return;
        };
        let e = self
            .nodos
            .entry(format!("{tgt}\u{1}{id}"))
            .or_insert_with(|| EfectoParcial {
                tgt: tgt.to_string(),
                id: id.clone(),
                ..Default::default()
            });
        e.claves.push(clave.to_string());
        match campo {
            Some(c) => e.aplicar_campo(clave, &c, valor),
            None => e.aplicar_base_nodo(clave, valor),
        }
    }
    fn acumular_fx(&mut self, clave: &str, tgt: &str, nom: &str, valor: &ParamValue) {
        let Some((nombre, campo)) = referencia(nom, "fx:", CAMPOS_EFECTO) else {
            return;
        };
        let e = self
            .fxs
            .entry(format!("{tgt}\u{1}{}", norm_nombre(&nombre)))
            .or_insert_with(|| EfectoParcial {
                tgt: tgt.to_string(),
                id: nombre.clone(),
                tipo: Some(norm_nombre(&nombre)),
                ..Default::default()
            });
        e.claves.push(clave.to_string());
        match campo {
            Some(c) => e.aplicar_campo(clave, &c, valor),
            None => e.aplicar_base_fx(clave, valor),
        }
    }
    fn acumular_objeto(&mut self, clave: &str, tgt: &str, nom: &str, valor: &ParamValue) {
        let Some((id, campo)) = referencia(nom, "obj:", CAMPOS_OBJETO) else {
            return;
        };
        let e = self
            .objetos
            .entry(format!("{tgt}\u{1}{id}"))
            .or_insert_with(|| ObjetoParcial {
                tgt: tgt.to_string(),
                id: id.clone(),
                ..Default::default()
            });
        e.claves.push(clave.to_string());
        match campo {
            Some(c) => e.aplicar_campo(clave, &c, valor),
            None => e.aplicar_base(clave, valor),
        }
    }
}

/// `3d|tgt|obj:<id>[:campo]`, `3d|obj:<id>|<campo>` o abstención
/// nombrada para el resto de params 3D (cámara/luz sin consumidor
/// desde params: viven en la escena del panel).
fn consumir_3d(
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    coleccion: &mut ColeccionParams,
    recibo: &mut ReciboConsumo,
) {
    if let Some(id) = tgt.strip_prefix("obj:") {
        let nom2 = if matches!(nom, "obj" | "valor" | "value") {
            format!("obj:{id}")
        } else {
            format!("obj:{id}:{nom}")
        };
        coleccion.acumular_objeto(clave, "proyecto", &nom2, valor);
    } else if nom.starts_with("obj:") {
        coleccion.acumular_objeto(clave, tgt, nom, valor);
    } else {
        recibo.abst(
            clave,
            "sin consumidor 3D con ese nombre (obj:<id> primitiva/material/pos/escala; \
             cámara/luz se fijan en la escena del panel 3D)",
        );
    }
}

fn cuadro_de(v: &ParamValue) -> Option<u64> {
    f64_de(v).filter(|x| *x >= 0.0 && x.fract() == 0.0).map(|x| x as u64)
}

impl CapaParcial {
    fn error(&mut self, clave: &str, motivo: String) {
        self.errores.push((clave.to_string(), motivo));
    }
    fn aplicar_base(&mut self, clave: &str, valor: &ParamValue) {
        if let Some(json) = json_de(valor) {
            self.aplicar_json(clave, &json);
            return;
        }
        match valor {
            ParamValue::Bool { v } => self.desactivada = !v,
            ParamValue::Num { v } => self.opacidad = Some(*v as f32),
            ParamValue::Nums { .. } => match color_lineal_de(valor) {
                Some(c) => self.color = Some(c),
                None => self.error(clave, "layer [r,g,b] debe ser color 0..1 o 0..255".into()),
            },
            ParamValue::Text { v } => {
                let n = norm_nombre(v);
                if es_tipo_capa(&n) {
                    self.tipo = Some(n);
                } else if !v.trim().is_empty() {
                    // Texto libre = capa de texto con ese contenido.
                    self.tipo = Some("texto".into());
                    self.texto = Some(v.trim().to_string());
                } else {
                    self.error(clave, "layer texto vacío: falta tipo o texto".into());
                }
            }
        }
    }
    fn aplicar_json(&mut self, clave: &str, json: &serde_json::Value) {
        // Layer completa del motor (shape+paint) o escena {layers}.
        if json.get("shape").is_some() && json.get("paint").is_some() {
            match serde_json::from_value::<motion::Layer>(json.clone()) {
                Ok(capa) => self.capa_json = Some(capa),
                Err(e) => self.error(clave, format!("layer JSON del motor inválida: {e}")),
            }
            return;
        }
        if let Some(capas) = json.get("layers").and_then(|v| v.as_array()) {
            for capa in capas {
                match serde_json::from_value::<motion::Layer>(capa.clone()) {
                    Ok(c) => self.capas_json.push(c),
                    Err(e) => self.error(clave, format!("layer JSON del motor inválida: {e}")),
                }
            }
            return;
        }
        let Some(obj) = json.as_object() else {
            self.error(clave, "layer JSON debe ser objeto de campos".into());
            return;
        };
        for (k, v) in obj {
            let campo = norm_nombre(k);
            match param_de_json(v) {
                Some(pv) => self.aplicar_campo(clave, &campo, &pv),
                None => self.error(
                    clave,
                    format!("campo layer {k} no es num|str|bool|[nums]"),
                ),
            }
        }
    }
    fn aplicar_campo(&mut self, clave: &str, campo: &str, valor: &ParamValue) {
        let num_campo = |e: &mut Self| -> Option<f32> {
            match f64_de(valor) {
                Some(v) if v.is_finite() => Some(v as f32),
                _ => {
                    e.error(clave, format!("campo layer {campo} debe ser num"));
                    None
                }
            }
        };
        if let Some(resto) = campo.strip_prefix("kf:") {
            let prop_ok = |p: &str| matches!(p, "x"|"y"|"ancho"|"width"|"alto"|"height"|"rotacion"|"rotation"|"opacidad"|"opacity");
            match resto.rsplit_once('@') {
                Some((prop, at)) if prop_ok(prop) => {
                    // Valor num (ease lineal declarado) o nums
                    // [valor,x1,y1,x2,y2]: curva Bézier del editor
                    // de curvas, la misma que evalúa el render.
                    let parseado = nums_de(valor).and_then(|n| match n.len() {
                        1 => Some((n[0], [0.0f32, 0.0, 1.0, 1.0])),
                        5 if (0.0..=1.0).contains(&n[1]) && (0.0..=1.0).contains(&n[3])
                            && n.iter().all(|v| v.is_finite()) =>
                        {
                            Some((n[0], [n[1] as f32, n[2] as f32, n[3] as f32, n[4] as f32]))
                        }
                        _ => None,
                    });
                    match (at.parse::<u64>(), parseado) {
                        (Ok(frame), Some((v, bezier))) if v.is_finite() => {
                            let prop = match prop { "width" => "ancho", "height" => "alto",
                                "rotation" => "rotacion", "opacity" => "opacidad", p => p };
                            self.kfs.push((prop.to_string(), frame, v as f32, bezier));
                        }
                        _ => self.error(clave, "kf layer exige @frame y valor num o [valor,x1,y1,x2,y2] Bézier".into()),
                    }
                }
                _ => self.error(clave, "kf layer: kf:<x|y|ancho|alto|rotacion|opacidad>@<frame>".into()),
            }
            return;
        }
        match campo {
            "tipo" | "kind" | "type" => match texto(valor) {
                Some(t) => self.tipo = Some(norm_nombre(t)),
                None => self.error(clave, "layer tipo debe ser texto".into()),
            },
            "color" => match color_lineal_de(valor) {
                Some(c) => self.color = Some(c),
                None => self.error(clave, "layer color debe ser [r,g,b], #rrggbb o nombre".into()),
            },
            "color2" => match color_lineal_de(valor) {
                Some(c) => self.color2 = Some(c),
                None => self.error(clave, "layer color2 debe ser [r,g,b], #rrggbb o nombre".into()),
            },
            "opacidad" | "opacity" | "cantidad" => self.opacidad = num_campo(self),
            "x" => self.x = num_campo(self),
            "y" => self.y = num_campo(self),
            "ancho" | "width" => self.ancho = num_campo(self),
            "alto" | "height" => self.alto = num_campo(self),
            "rotacion" | "rotation" => self.rotacion = num_campo(self),
            "radio" | "radius" => self.radio = num_campo(self),
            "grosor" => self.grosor = num_campo(self),
            "densidad" => self.densidad = num_campo(self),
            "angulo" | "angle" => self.angulo = num_campo(self),
            "texto" | "text" => match texto(valor) {
                Some(t) if !t.trim().is_empty() => self.texto = Some(t.to_string()),
                _ => self.error(clave, "layer texto debe ser texto no vacío".into()),
            },
            "precomp" => match texto(valor).filter(|t| !t.trim().is_empty()) {
                Some(t) => {
                    self.precomp = Some(t.trim().to_string());
                    self.precomp_clave = Some(clave.to_string());
                }
                None => self.error(clave, "layer precomp debe ser el id de una precomposición definida".into()),
            },
            "desplazamiento_tiempo" => match f64_de(valor)
                .filter(|v| v.fract() == 0.0 && v.abs() <= 1_000_000.0) {
                Some(v) => self.desplazamiento_tiempo = Some(v as i64),
                None => self.error(clave, "desplazamiento_tiempo debe ser cuadros enteros".into()),
            },
            "escala_tiempo" => match f64_de(valor)
                .filter(|v| *v != 0.0 && v.abs() <= 16.0) {
                Some(v) => self.escala_tiempo = Some(v as f32),
                None => self.error(clave, "escala_tiempo fuera de [-16,16] sin 0".into()),
            },
            "blend" | "fusion" => match texto(valor) {
                Some(t) => self.blend = Some(norm_nombre(t)),
                None => self.error(clave, "layer blend debe ser texto".into()),
            },
            "inicio" | "start" => match cuadro_de(valor) {
                Some(v) => self.inicio = Some(v),
                None => self.error(clave, "layer inicio debe ser cuadro >=0".into()),
            },
            "fin" | "end" => match cuadro_de(valor) {
                Some(v) => self.fin = Some(v),
                None => self.error(clave, "layer fin debe ser cuadro >=0".into()),
            },
            "duracion" | "frames" => match cuadro_de(valor).filter(|v| *v > 0) {
                Some(v) => self.duracion = Some(v),
                None => self.error(clave, "layer duracion debe ser cuadros >0".into()),
            },
            otro => self.error(
                clave,
                format!("campo layer desconocido: {otro} (tipo/color/opacidad/x/y/ancho/alto/texto/inicio/fin)"),
            ),
        }
    }
}

fn es_tipo_capa(n: &str) -> bool {
    matches!(
        n,
        "solido" | "solid" | "rectangulo" | "rect" | "caja" | "plate" | "fondo" | "elipse"
            | "ellipse" | "circulo" | "circle" | "ovalo" | "linea" | "line" | "texto" | "text"
            | "titulo" | "title" | "humo" | "smoke" | "degradado" | "gradiente" | "gradient"
            | "triangulo" | "triangle" | "poligono" | "polygon" | "precomp" | "composicion"
    )
}

impl EfectoParcial {
    fn error(&mut self, clave: &str, motivo: String) {
        self.errores.push((clave.to_string(), motivo));
    }
    fn aplicar_base_nodo(&mut self, clave: &str, valor: &ParamValue) {
        self.tiene_base = true;
        if let Some(json) = json_de(valor) {
            self.aplicar_json(clave, &json);
            return;
        }
        match valor {
            ParamValue::Bool { v } => self.desactivado = !v,
            ParamValue::Num { v } => self.cantidad = Some(*v as f32),
            ParamValue::Text { v } if !v.trim().is_empty() => {
                self.tipo = Some(norm_nombre(v))
            }
            _ => self.error(clave, "node exige tipo (texto), cantidad (num) o JSON".into()),
        }
    }
    fn aplicar_base_fx(&mut self, clave: &str, valor: &ParamValue) {
        self.tiene_base = true;
        if let Some(json) = json_de(valor) {
            self.aplicar_json(clave, &json);
            return;
        }
        match valor {
            // Bool: cantidad por defecto declarada del motor.
            ParamValue::Bool { v } => self.desactivado = !v,
            ParamValue::Num { v } => self.cantidad = Some(*v as f32),
            ParamValue::Nums { .. } => match color_srgb_de(valor) {
                Some(c) => self.color = Some(c),
                None => self.error(clave, "fx [r,g,b] debe ser color 0..1 o 0..255".into()),
            },
            ParamValue::Text { v } => match color_srgb_de(valor) {
                Some(c) => self.color = Some(c),
                None => self.error(
                    clave,
                    format!("fx texto no resoluble: {v:?} (cantidad num, color o JSON)"),
                ),
            },
        }
    }
    fn aplicar_json(&mut self, clave: &str, json: &serde_json::Value) {
        let Some(obj) = json.as_object() else {
            self.error(clave, "efecto JSON debe ser objeto de campos".into());
            return;
        };
        for (k, v) in obj {
            let campo = norm_nombre(k);
            match param_de_json(v) {
                Some(pv) => self.aplicar_campo(clave, &campo, &pv),
                None => self.error(clave, format!("campo efecto {k} no es num|str|bool|[nums]")),
            }
        }
    }
    fn aplicar_campo(&mut self, clave: &str, campo: &str, valor: &ParamValue) {
        if campo != "bypass" {
            self.tiene_base = true;
        }
        let num_campo = |e: &mut Self| -> Option<f32> {
            match f64_de(valor) {
                Some(v) if v.is_finite() => Some(v as f32),
                _ => {
                    e.error(clave, format!("campo efecto {campo} debe ser num"));
                    None
                }
            }
        };
        match campo {
            "tipo" | "kind" | "type" => match texto(valor) {
                Some(t) => self.tipo = Some(norm_nombre(t)),
                None => self.error(clave, "efecto tipo debe ser texto".into()),
            },
            "cantidad" | "amount" | "valor" | "value" => self.cantidad = num_campo(self),
            "color" => match color_srgb_de(valor) {
                Some(c) => self.color = Some(c),
                None => self.error(clave, "efecto color debe ser [r,g,b], #rrggbb o nombre".into()),
            },
            "pluma" | "feather" => self.pluma = num_campo(self),
            "x" => self.x = num_campo(self),
            "y" => self.y = num_campo(self),
            "ancho" | "width" => self.ancho = num_campo(self),
            "alto" | "height" => self.alto = num_campo(self),
            "umbral" | "threshold" => self.umbral = num_campo(self),
            "suavidad" | "softness" => self.suavidad = num_campo(self),
            "radio" | "radius" => self.radio = num_campo(self),
            "invertir" | "invert" => match bool_de(valor) {
                Some(b) => self.invertir = Some(b),
                None => self.error(clave, "efecto invertir debe ser bool".into()),
            },
            "bypass" => match bool_de(valor) {
                Some(b) => self.bypass = Some(b),
                None => self.error(clave, "bypass debe ser bool".into()),
            },
            "inicio" | "start" => match cuadro_de(valor) {
                Some(v) => self.inicio = Some(v),
                None => self.error(clave, "efecto inicio debe ser cuadro >=0".into()),
            },
            "fin" | "end" => match cuadro_de(valor) {
                Some(v) => self.fin = Some(v),
                None => self.error(clave, "efecto fin debe ser cuadro >=0".into()),
            },
            "duracion" | "frames" => match cuadro_de(valor).filter(|v| *v > 0) {
                Some(v) => self.duracion = Some(v),
                None => self.error(clave, "efecto duracion debe ser cuadros >0".into()),
            },
            otro => self.error(
                clave,
                format!("campo efecto desconocido: {otro} (tipo/cantidad/color/pluma/inicio/fin)"),
            ),
        }
    }
}

impl ObjetoParcial {
    fn error(&mut self, clave: &str, motivo: String) {
        self.errores.push((clave.to_string(), motivo));
    }
    fn aplicar_base(&mut self, clave: &str, valor: &ParamValue) {
        if let Some(json) = json_de(valor) {
            self.aplicar_json(clave, &json);
            return;
        }
        match valor {
            ParamValue::Bool { v } => self.desactivado = !v,
            ParamValue::Text { v } if !v.trim().is_empty() => {
                self.primitiva = Some(norm_nombre(v))
            }
            _ => self.error(
                clave,
                "obj exige primitiva (texto), JSON o campos tipados".into(),
            ),
        }
    }
    fn aplicar_json(&mut self, clave: &str, json: &serde_json::Value) {
        let Some(obj) = json.as_object() else {
            self.error(clave, "obj JSON debe ser objeto de campos".into());
            return;
        };
        for (k, v) in obj {
            let campo = norm_nombre(k);
            if campo == "material" {
                if let Some(m) = v.as_object() {
                    for (mk, mv) in m {
                        let mcampo = norm_nombre(mk);
                        match param_de_json(mv) {
                            Some(pv) => self.aplicar_campo_material(clave, &mcampo, &pv),
                            None => self.error(
                                clave,
                                format!("campo material {mk} no es num|str|bool|[nums]"),
                            ),
                        }
                    }
                    continue;
                }
            }
            if matches!(campo.as_str(), "seleccion" | "selection" | "modificadores" | "modifiers") {
                self.aplicar_campo(clave, &campo, &ParamValue::Text { v: v.to_string() });
                continue;
            }
            match param_de_json(v) {
                Some(pv) => self.aplicar_campo(clave, &campo, &pv),
                None => self.error(clave, format!("campo obj {k} no es num|str|bool|[nums]")),
            }
        }
    }
    fn aplicar_campo_material(&mut self, clave: &str, campo: &str, valor: &ParamValue) {
        match campo {
            "base" | "color" => match color_lineal_de(valor) {
                Some(c) => self.base = Some(c),
                None => self.error(clave, "material base debe ser [r,g,b], #rrggbb o nombre".into()),
            },
            "metalness" | "metalico" => self.metalness = f64_de(valor).map(|v| v as f32),
            "roughness" | "rugosidad" => self.roughness = f64_de(valor).map(|v| v as f32),
            "opacidad" | "opacity" => self.opacidad = f64_de(valor).map(|v| v as f32),
            "emisivo" | "emissive" => match color_lineal_de(valor) {
                Some(c) => self.emisivo = Some(c),
                None => self.error(clave, "material emisivo debe ser color".into()),
            },
            otro => self.error(clave, format!("campo material desconocido: {otro}")),
        }
    }
    fn aplicar_campo(&mut self, clave: &str, campo: &str, valor: &ParamValue) {
        match campo {
            "primitiva" | "primitive" | "tipo" | "kind" | "type" => match texto(valor) {
                Some(t) => self.primitiva = Some(norm_nombre(t)),
                None => self.error(clave, "obj primitiva debe ser texto".into()),
            },
            "material" => match texto(valor) {
                Some(t) => self.material = Some(norm_nombre(t)),
                None => match color_lineal_de(valor) {
                    Some(c) => self.base = Some(c),
                    None => self.error(
                        clave,
                        "obj material debe ser nombre (mate/metal/cristal/oro…) o color".into(),
                    ),
                },
            },
            "color" => match color_lineal_de(valor) {
                Some(c) => self.base = Some(c),
                None => self.error(clave, "obj color debe ser [r,g,b], #rrggbb o nombre".into()),
            },
            "pos" | "posicion" | "position" => match nums3_de(valor) {
                Some(v) => self.pos = Some(v),
                None => self.error(clave, "obj pos debe ser [x,y,z]".into()),
            },
            "escala" | "scale" => match nums_de(valor) {
                Some(n) if n.len() == 1 => self.escala = Some([n[0]; 3]),
                Some(n) if n.len() == 3 => self.escala = Some([n[0], n[1], n[2]]),
                _ => self.error(clave, "obj escala debe ser num o [x,y,z]".into()),
            },
            "rotacion" | "rotation" => match nums3_de(valor) {
                Some(v) => self.rotacion = Some(v),
                None => self.error(clave, "obj rotacion debe ser [x,y,z] grados".into()),
            },
            "radio" | "radius" => self.radio = f64_de(valor),
            "alto" | "height" => self.alto = f64_de(valor),
            "tamano" | "size" => self.tamano = nums_de(valor),
            "opacidad" | "opacity" => self.opacidad = f64_de(valor).map(|v| v as f32),
            "metalness" | "metalico" => self.metalness = f64_de(valor).map(|v| v as f32),
            "roughness" | "rugosidad" => self.roughness = f64_de(valor).map(|v| v as f32),
            "emisivo" | "emissive" => match color_lineal_de(valor) {
                Some(c) => self.emisivo = Some(c),
                None => self.error(clave, "obj emisivo debe ser color".into()),
            },
            "seleccion" | "selection" => {
                use douno_linear_render::malla_edicion::SeleccionMalla;
                let parseada = match valor {
                    ParamValue::Text { v } => serde_json::from_str::<SeleccionMalla>(v.trim())
                        .map_err(|e| format!("selección JSON inválida: {e}")),
                    ParamValue::Nums { v } => v.iter().map(|x| {
                        (x.is_finite() && *x >= 0.0 && x.fract() == 0.0).then_some(*x as usize)
                    }).collect::<Option<Vec<_>>>()
                        .map(|vertices| SeleccionMalla { vertices, caras: vec![] })
                        .ok_or_else(|| "selección nums deben ser índices de vértice".to_string()),
                    _ => Err("selección debe ser JSON {vertices,caras} o nums de vértices".into()),
                };
                match parseada {
                    Ok(sel) => self.seleccion = Some(sel),
                    Err(e) => self.error(clave, e),
                }
            }
            "modificadores" | "modifiers" => {
                use douno_linear_render::malla_edicion::Modificador;
                match texto(valor)
                    .ok_or_else(|| "modificadores debe ser texto JSON [..]".to_string())
                    .and_then(|t| serde_json::from_str::<Vec<Modificador>>(t.trim())
                        .map_err(|e| format!("modificadores JSON inválidos: {e}")))
                {
                    Ok(pila) if pila.len() <= 32 => self.modificadores = pila,
                    Ok(_) => self.error(clave, "modificadores: pila mayor que 32".into()),
                    Err(e) => self.error(clave, e),
                }
            }
            "inicio" | "start" => match cuadro_de(valor) {
                Some(v) => self.inicio = Some(v),
                None => self.error(clave, "obj inicio debe ser cuadro >=0".into()),
            },
            "fin" | "end" => match cuadro_de(valor) {
                Some(v) => self.fin = Some(v),
                None => self.error(clave, "obj fin debe ser cuadro >=0".into()),
            },
            "duracion" | "frames" => match cuadro_de(valor).filter(|v| *v > 0) {
                Some(v) => self.duracion = Some(v),
                None => self.error(clave, "obj duracion debe ser cuadros >0".into()),
            },
            otro => self.error(
                clave,
                format!("campo obj desconocido: {otro} (primitiva/material/pos/escala/color/inicio/fin)"),
            ),
        }
    }
}

fn blend_de(nombre: &str) -> Option<motion::Blend> {
    use motion::Blend::*;
    Some(match nombre {
        "normal" => Normal,
        "multiplicar" | "multiply" => Multiply,
        "pantalla" | "screen" => Screen,
        "superponer" | "overlay" => Overlay,
        "sumar" | "add" => Add,
        "diferencia" | "difference" => Difference,
        "oscurecer" | "darken" => Darken,
        "aclarar" | "lighten" => Lighten,
        "tono" | "hue" => Hue,
        "saturacion" | "saturation" => Saturation,
        "color" => Color,
        "luminosidad" | "luminosity" => Luminosity,
        _ => return None,
    })
}

/// Capa parcial -> capas motion reales. `Err(motivo)` abstiene
/// todas sus claves; los defaults usados van en el detalle.
fn resolver_capa(
    p: &Project,
    e: &CapaParcial,
) -> std::result::Result<Vec<motion::Layer>, String> {
    if e.desactivada {
        return Ok(vec![]);
    }
    let total = duracion_proyecto(p);
    if !e.capas_json.is_empty() || e.capa_json.is_some() {
        let mut capas = e.capas_json.clone();
        if let Some(c) = &e.capa_json {
            capas.push(c.clone());
        }
        for capa in &mut capas {
            if capa.id.is_empty() {
                capa.id = e.id.clone();
            }
            if let Some(i) = e.inicio {
                capa.start = i;
            }
            if let Some(f) = e.fin {
                capa.end = f;
            }
            if capa.start >= capa.end || capa.end > total {
                return Err(format!(
                    "capa JSON {} con rango [{}, {}) fuera de la línea ({total} cuadros)",
                    capa.id, capa.start, capa.end
                ));
            }
        }
        motion::Scene {
            layers: capas.clone(),
            shutter: 0.0,
            temporal_samples: 1,
            ..Default::default()
        }
        .validate()
        .map_err(|err| format!("capa JSON inválida para el motor motion: {err}"))?;
        return Ok(capas);
    }
    let (inicio, fin) = rango_resuelto(p, &e.tgt, e.inicio, e.fin, e.duracion)?;
    let tipo = e
        .tipo
        .clone()
        .unwrap_or_else(|| if e.texto.is_some() { "texto".into() } else { "solido".into() });
    let opacidad = e.opacidad.unwrap_or(1.0).clamp(0.0, 1.0);
    let color = e.color.unwrap_or([1.0, 1.0, 1.0]);
    let blend = match &e.blend {
        Some(b) => blend_de(b).ok_or_else(|| {
            format!("blend desconocido: {b} (normal/multiplicar/pantalla/superponer/sumar…)")
        })?,
        None => motion::Blend::Normal,
    };
    let x = e.x.unwrap_or(0.0);
    let y = e.y.unwrap_or(0.0);
    // Keyframes kf:<prop>@<frame> -> Scalar animado (frame local a la capa).
    let escalar = |prop: &str, base: f32| -> motion::Scalar {
        let mut ks: Vec<(u64, f32, [f32; 4])> = e.kfs.iter()
            .filter(|(p, _, _, _)| p == prop).map(|(_, f, v, b)| (*f, *v, *b)).collect();
        if ks.is_empty() { return motion::Scalar::Constant(base); }
        ks.sort_by_key(|(f, _, _)| *f);
        ks.dedup_by_key(|(f, _, _)| *f);
        motion::Scalar::Animated(ks.into_iter()
            .map(|(frame, value, bezier)| motion::Key { frame, value, bezier })
            .collect())
    };
    if !(-4.0..=4.0).contains(&x) || !(-4.0..=4.0).contains(&y) {
        return Err("layer x/y fuera de [-4,4] (unidades de alto de lienzo)".into());
    }
    if tipo == "texto" || tipo == "text" || tipo == "titulo" || tipo == "title" {
        let texto = e.texto.clone().unwrap_or_else(|| e.id.clone());
        let alto = match (e.alto, e.ancho) {
            (Some(a), _) => a,
            (None, Some(ancho)) => {
                ancho / (motion::mapa::AVANCE_PUB * texto.chars().count().max(1) as f32)
            }
            (None, None) => 0.12,
        };
        if !(0.001..=2.0).contains(&alto) {
            return Err("layer texto alto fuera de [0.001,2] (unidades de alto)".into());
        }
        let capa = motion::mapa::capa_texto(
            &e.id,
            &texto,
            escalar("x", x),
            escalar("y", y),
            alto,
            color,
            e.grosor.unwrap_or(0.008).clamp(0.0001, 0.04),
            inicio,
            fin,
            escalar("opacidad", opacidad),
            blend,
        )
        .map_err(|err| format!("capa de texto no resoluble: {err}"))?;
        return Ok(vec![capa]);
    }
    if (tipo == "precomp" || tipo == "composicion") && e.precomp.is_none() {
        return Err(
            "precomp sin referencia: define motion|proyecto|precomp:<id> (Scene JSON) \
             y layer:<id>:precomp = <id>; no se finge como sólido"
                .into(),
        );
    }
    let (ancho_def, alto_def) = match tipo.as_str() {
        "elipse" | "ellipse" | "circulo" | "circle" | "ovalo" | "triangulo" | "triangle"
        | "poligono" | "polygon" => (0.5, 0.5),
        "linea" | "line" => (0.8, 0.02),
        _ => (0.8, 0.45),
    };
    let ancho = e.ancho.unwrap_or(ancho_def);
    let alto = e.alto.unwrap_or(alto_def);
    if !(0.001..=8.0).contains(&ancho) || !(0.001..=8.0).contains(&alto) {
        return Err("layer ancho/alto fuera de [0.001,8] (unidades de alto de lienzo)".into());
    }
    let shape = match tipo.as_str() {
        "solido" | "solid" | "rectangulo" | "rect" | "caja" | "plate" | "fondo" | "humo"
        | "smoke" | "degradado" | "gradiente" | "gradient" => motion::Shape::RoundedRect {
            radius: e.radio.unwrap_or(0.05).clamp(0.0, 0.5),
        },
        "elipse" | "ellipse" | "circulo" | "circle" | "ovalo" => motion::Shape::Ellipse,
        "linea" | "line" => motion::Shape::Line {
            width: e.grosor.unwrap_or(alto).clamp(0.001, 1.0),
        },
        "triangulo" | "triangle" | "poligono" | "polygon" => motion::Shape::Polygon {
            points: vec![[0.0, -0.5], [0.5, 0.5], [-0.5, 0.5]],
        },
        // Contenedora de precomp: su shape no se pinta (prepare
        // expande la subescena); sin referencia válida se apaga
        // abajo en resolver_coleccion, nunca finge un sólido.
        "precomp" | "composicion" => motion::Shape::RoundedRect { radius: 0.0 },
        otro => {
            return Err(format!(
                "tipo de capa desconocido: {otro} (solido/elipse/linea/texto/humo/degradado/triangulo)"
            ))
        }
    };
    let paint = match tipo.as_str() {
        "humo" | "smoke" => motion::Paint::Humo {
            rgb: color,
            densidad: e.densidad.or(e.opacidad).unwrap_or(0.7).clamp(0.05, 1.0),
            semilla: (p.seed ^ hash_id(&e.id)) as u32,
        },
        "degradado" | "gradiente" | "gradient" => motion::Paint::Linear {
            from: color,
            to: e.color2.unwrap_or([1.0, 1.0, 1.0]),
            angle: e.angulo.unwrap_or(0.0),
        },
        _ => motion::Paint::Solid { rgb: color },
    };
    let capa = motion::Layer {
        id: e.id.clone(),
        start: inicio,
        end: fin,
        shape,
        paint,
        x: escalar("x", x),
        y: escalar("y", y),
        width: escalar("ancho", ancho),
        height: escalar("alto", alto),
        rotation: escalar("rotacion", e.rotacion.unwrap_or(0.0)),
        opacity: escalar("opacidad", opacidad),
        blend,
    };
    motion::Scene {
        layers: vec![capa.clone()],
        shutter: 0.0,
        temporal_samples: 1,
            ..Default::default()
    }
    .validate()
    .map_err(|err| format!("capa inválida para el motor motion: {err}"))?;
    Ok(vec![capa])
}

enum DestinoEfecto {
    Efecto(EfectoNativo),
    Grano(GranoConsumo),
    Pila(FxClipConsumo),
}

/// Tipo de pila `clip_fx` por nombre de superficie (es/en), el
/// menú real del editor (38 tipos; grano y datamosh aparte).
fn kind_pila(tipo: &str) -> Option<FxKind> {
    use FxKind::*;
    Some(match tipo {
        "desenfoque" | "blur" => Blur,
        "nitidez" | "sharpen" | "enfoque" => Sharpen,
        "vineta" | "vignette" => Vignette,
        "resplandor" | "bloom" | "brillo" => Bloom,
        "sombra" | "shadow" => Shadow,
        "contorno" | "outline" => Outline,
        "pixelado" | "mosaico" | "mosaic" => Mosaic,
        "espejo" | "mirror" => Mirror,
        "caleidoscopio" | "kaleido" => Kaleido,
        "aberracion" | "aberration" | "cromatica" => Aberration,
        "miniatura" | "tilt" => Tilt,
        "barril" | "barrel" => Barrel,
        "destello" | "flare" => Flare,
        "rayos" | "rays" => Rays,
        "fuga" | "leak" | "fuga_de_luz" => Leak,
        "lluvia" | "rain" => Rain,
        "nieve" | "snow" => Snow,
        "ceniza" | "ash" => Ash,
        "ondas" | "onda" | "wave" => Wave,
        "calor" | "heat" => Heat,
        "desplazamiento" | "displace" => Displace,
        "remolino" | "swirl" => Swirl,
        "pellizco" | "pinch" => Pinch,
        "vitral" | "glass" | "cristal" => Glass,
        "glitch" => Glitch,
        "vhs" => Vhs,
        "crt" => Crt,
        "oleo" | "oil" => Oil,
        "acuarela" | "watercolor" => Watercolor,
        "comic" => Comic,
        "lapiz" | "sketch" | "dibujo" => Sketch,
        "ascii" | "trama" => Ascii,
        "neon" => Neon,
        "solido" | "solid" | "color_solido" => Solid,
        "degradado" | "gradiente" | "gradient" => Gradient,
        "barras" | "bars" => Bars,
        _ => return None,
    })
}

/// Nodo/fx parcial -> efecto real. Cantidad ausente = cantidad
/// por defecto declarada del motor para ese tipo.
fn resolver_efecto(
    p: &Project,
    e: &EfectoParcial,
) -> std::result::Result<(DestinoEfecto, String), String> {
    let tipo = e.tipo.clone().ok_or(
        "nodo sin tipo: falta node:<id>:tipo (keying/mascara/grano/desenfoque/vineta…)",
    )?;
    let (inicio, fin) = rango_resuelto(p, &e.tgt, e.inicio, e.fin, e.duracion)?;
    let cantidad = e.cantidad.map(|c| c.clamp(0.0, 1.0));
    match tipo.as_str() {
        "grano" | "grain" => {
            let c = cantidad.unwrap_or(0.3);
            Ok((
                DestinoEfecto::Grano(GranoConsumo {
                    cantidad: c,
                    semilla: p.seed ^ hash_id(&format!("{}:{}", e.tgt, e.id)),
                    inicio,
                    fin,
                }),
                format!("grano determinista cantidad {c:.2} en [{inicio}, {fin})"),
            ))
        }
        "keying" | "croma" | "chroma" | "chroma_key" | "pantalla_verde" | "pantalla_azul" => {
            let mut keyer = Keyer::default();
            if tipo == "pantalla_azul" {
                keyer.mode = KeyMode::Chroma { key: [0, 0, 255] };
            }
            if let Some(c) = e.color {
                keyer.mode = KeyMode::Chroma { key: c };
            }
            // cantidad 0.5 = umbral calibrado del motor (180‰).
            keyer.threshold = match e.umbral {
                Some(u) => (u.clamp(0.0, 1.0) * 1000.0).round() as u16,
                None => (cantidad.unwrap_or(0.5) * 360.0).round() as u16,
            };
            if let Some(s) = e.suavidad {
                keyer.softness = (s.clamp(0.0, 1.0) * 1000.0).round() as u16;
            }
            if let Some(pluma) = e.pluma {
                keyer.feather_px = pluma.round().clamp(0.0, 8.0) as u8;
            }
            keyer.invert = e.invertir.unwrap_or(false);
            if !keyer.valid() {
                return Err("keying fuera de cotas del motor".into());
            }
            Ok((
                DestinoEfecto::Efecto(EfectoNativo {
                    inicio,
                    fin,
                    keyer: Some(keyer),
                    mascara: None,
                    mascara_trackeada: None,
                }),
                format!(
                    "keying croma umbral {}‰ en [{inicio}, {fin}) sobre negro declarado",
                    keyer.threshold
                ),
            ))
        }
        "luma" | "luma_key" | "clave_luma" => {
            let alto = (cantidad.unwrap_or(0.5) * 1000.0).round() as u16;
            let bajo = e
                .umbral
                .map(|u| (u.clamp(0.0, 1.0) * 1000.0).round() as u16)
                .unwrap_or(0)
                .min(alto);
            let keyer = Keyer {
                mode: KeyMode::Luma { low: bajo, high: alto },
                softness: e
                    .suavidad
                    .map(|s| (s.clamp(0.0, 1.0) * 1000.0).round() as u16)
                    .unwrap_or(100),
                invert: e.invertir.unwrap_or(false),
                ..Keyer::default()
            };
            Ok((
                DestinoEfecto::Efecto(EfectoNativo {
                    inicio,
                    fin,
                    keyer: Some(keyer),
                    mascara: None,
                    mascara_trackeada: None,
                }),
                format!("keying luma banda [{bajo}, {alto}]‰ en [{inicio}, {fin})"),
            ))
        }
        "mascara" | "mask" | "rotoscopia" | "roto" | "pluma" => {
            let x = e.x.unwrap_or(0.0);
            let y = e.y.unwrap_or(0.0);
            let ancho = e.ancho.or(cantidad).unwrap_or(0.5);
            let alto = e.alto.unwrap_or(1.0);
            if !(0.0..=2.0).contains(&ancho) || !(0.0..=2.0).contains(&alto) || ancho == 0.0 || alto == 0.0 {
                return Err("máscara ancho/alto fuera de (0,2] (fracción del cuadro)".into());
            }
            let opacidad = if e.ancho.is_some() {
                cantidad.map(|c| (c * 1000.0).round() as u16).unwrap_or(1000)
            } else {
                1000
            };
            let mascara = FeatherMask {
                shape: Roto {
                    keys: vec![RotoKey {
                        frame: 0,
                        points: vec![
                            [x, y],
                            [x + ancho, y],
                            [x + ancho, y + alto],
                            [x, y + alto],
                        ],
                    }],
                    feather: 0.0,
                    invert: e.invertir.unwrap_or(false),
                },
                feather_milli_px: e
                    .pluma
                    .map(|pl| (pl.clamp(0.0, 256.0) * 1000.0).round() as u32)
                    .unwrap_or(0),
                expand_milli_px: 0,
                opacity: opacidad,
            };
            if !mascara.valid() {
                return Err("máscara fuera de cotas del motor (rectángulo/pluma/opacidad)".into());
            }
            Ok((
                DestinoEfecto::Efecto(EfectoNativo {
                    inicio,
                    fin,
                    keyer: None,
                    mascara: Some(mascara),
                    mascara_trackeada: None,
                }),
                format!(
                    "máscara rect [{x:.2},{y:.2} {ancho:.2}x{alto:.2}] en [{inicio}, {fin}) sobre negro declarado"
                ),
            ))
        }
        "datamosh" | "mosh" => Err(
            "datamosh exige el historial temporal de la fuente del puente; desde params \
             no se simula: usa otro fx de la pila o el datamosh del editor"
                .into(),
        ),
        otro => {
            let Some(kind) = kind_pila(otro) else {
                return Err(format!(
                    "tipo de nodo/efecto desconocido: {otro} (keying/luma/mascara/grano o pila: \
                     desenfoque/nitidez/vineta/resplandor/pixelado/espejo/glitch/vhs/neon…)"
                ));
            };
            if e.invertir == Some(true) {
                return Err(format!("invertir no aplica al efecto de pila {otro}"));
            }
            let mut fx = clip_fx::Fx {
                kind,
                ..Default::default()
            };
            if let Some(c) = cantidad {
                fx.mix = (c * 1000.0).round() as u16;
                fx.amount = (c * 1000.0).round() as i16;
                fx.radius = (4.0 + c * 20.0).round() as u16;
            }
            if let Some(r) = e.radio {
                fx.radius = if r <= 1.0 {
                    (r.clamp(0.0, 1.0) * 1000.0).round() as u16
                } else {
                    r.round().clamp(0.0, 250.0) as u16
                };
            }
            if let Some(c) = e.color {
                fx.color = c;
            }
            fx.seed = (p.seed ^ hash_id(&format!("{}:{}", e.tgt, e.id))) as u32;
            if !fx.valid() {
                return Err(format!("efecto de pila {otro} fuera de cotas del motor"));
            }
            Ok((
                DestinoEfecto::Pila(FxClipConsumo { inicio, fin, fx }),
                format!(
                    "efecto de pila {otro} mezcla {}‰ en [{inicio}, {fin}) (mismo clip_fx del editor)",
                    fx.mix
                ),
            ))
        }
    }
}

fn aplicar_material_nombre(m: &mut Material, nombre: &str) -> std::result::Result<(), String> {
    match nombre {
        "mate" | "matt" | "plastico" | "plastic" => {
            m.metalness = 0.0;
            m.roughness = 0.6;
        }
        "metal" | "metalico" | "metallic" => {
            m.metalness = 0.9;
            m.roughness = 0.3;
        }
        "brillante" | "glossy" | "pulido" => {
            m.metalness = 0.1;
            m.roughness = 0.12;
        }
        "rugoso" | "rough" | "piedra" => {
            m.metalness = 0.0;
            m.roughness = 0.95;
        }
        "cristal" | "vidrio" | "glass" | "transparente" => {
            m.metalness = 0.0;
            m.roughness = 0.08;
            m.opacidad = 0.35;
        }
        "emisivo" | "neon" | "luminoso" => {
            m.emisivo = m.base;
            m.roughness = 0.4;
        }
        "oro" | "gold" => {
            m.base = [0.8, 0.5, 0.1];
            m.metalness = 1.0;
            m.roughness = 0.25;
        }
        "plata" | "silver" => {
            m.base = [0.6, 0.6, 0.65];
            m.metalness = 1.0;
            m.roughness = 0.2;
        }
        "cobre" | "copper" => {
            m.base = [0.6, 0.25, 0.12];
            m.metalness = 1.0;
            m.roughness = 0.3;
        }
        "ceramica" => {
            m.metalness = 0.0;
            m.roughness = 0.35;
        }
        "madera" | "wood" => {
            m.base = [0.15, 0.07, 0.03];
            m.metalness = 0.0;
            m.roughness = 0.8;
        }
        otro => {
            return Err(format!(
                "material desconocido: {otro} (mate/metal/brillante/cristal/emisivo/oro/plata/cobre/ceramica/madera o color)"
            ))
        }
    }
    Ok(())
}

/// Objeto parcial -> objeto 3D real + rango de su escena.
fn resolver_objeto(
    p: &Project,
    e: &ObjetoParcial,
) -> std::result::Result<Option<(Objeto, (u64, u64), String)>, String> {
    if e.desactivado {
        return Ok(None);
    }
    let primitiva = e.primitiva.clone().ok_or(
        "objeto 3D sin primitiva: falta obj:<id>:primitiva (cubo/esfera/cilindro/cono/toro/plano)",
    )?;
    let (inicio, fin) = rango_resuelto(p, &e.tgt, e.inicio, e.fin, e.duracion)?;
    let geometria = match primitiva.as_str() {
        "cubo" | "cube" | "caja" | "box" => Geometria::Cubo {
            tamano: match &e.tamano {
                Some(t) if t.len() == 3 => [t[0], t[1], t[2]],
                Some(t) if t.len() == 1 => [t[0]; 3],
                _ => [1.0; 3],
            },
            subdiv: 1,
        },
        "esfera" | "sphere" | "bola" | "ball" => Geometria::Esfera {
            radio: e.radio.unwrap_or(0.8),
            segmentos: 32,
            anillos: 16,
        },
        "cilindro" | "cylinder" => Geometria::Cilindro {
            radio: e.radio.unwrap_or(0.6),
            alto: e.alto.unwrap_or(1.2),
            segmentos: 32,
            tapas: true,
        },
        "cono" | "cone" => Geometria::Cono {
            radio: e.radio.unwrap_or(0.7),
            alto: e.alto.unwrap_or(1.2),
            segmentos: 32,
            tapa: true,
        },
        "toro" | "torus" | "anillo" | "dona" => Geometria::Toro {
            mayor: e.radio.unwrap_or(0.7),
            menor: 0.25,
            segmentos: 32,
            anillos: 16,
        },
        "plano" | "plane" | "suelo" => Geometria::Plano {
            tamano: match &e.tamano {
                Some(t) if t.len() >= 2 => [t[0], t[1]],
                Some(t) if t.len() == 1 => [t[0]; 2],
                _ => [2.0, 2.0],
            },
            subdiv: 1,
        },
        "mesh" | "malla" => {
            return Err(
                "mesh sin geometría no se inventa: declara primitiva \
                 (cubo/esfera/cilindro/cono/toro/plano) o importa la malla en el panel 3D"
                    .into(),
            )
        }
        otro => {
            return Err(format!(
                "primitiva 3D desconocida: {otro} (cubo/esfera/cilindro/cono/toro/plano)"
            ))
        }
    };
    let mut material = Material::default();
    if let Some(base) = e.base {
        material.base = base;
    }
    if let Some(nombre) = &e.material {
        aplicar_material_nombre(&mut material, nombre)?;
        // El color explícito manda sobre el del material nombrado.
        if let Some(base) = e.base {
            material.base = base;
            if nombre == "emisivo" || nombre == "neon" || nombre == "luminoso" {
                material.emisivo = base;
            }
        }
    }
    if let Some(v) = e.metalness {
        material.metalness = v.clamp(0.0, 1.0);
    }
    if let Some(v) = e.roughness {
        material.roughness = v.clamp(0.0, 1.0);
    }
    if let Some(v) = e.opacidad {
        material.opacidad = v.clamp(0.0, 1.0);
    }
    if let Some(v) = e.emisivo {
        material.emisivo = v;
    }
    // Selección + pila de modificadores: la primitiva se convierte
    // a malla (misma teselación del render) y la pila se aplica no
    // destructiva sobre ella; el objeto resultante es Malla real
    // que preview/export/glTF consumen igual.
    let mut geometria = geometria;
    let mut detalle_malla = String::new();
    if e.seleccion.is_some() || !e.modificadores.is_empty() {
        use douno_linear_render::malla_edicion::{aplicar_modificadores, Modificador};
        geometria = geometria.a_malla();
        if let Some(sel) = &e.seleccion {
            sel.validar(&geometria)
                .map_err(|err| format!("selección del objeto {}: {err}", e.id))?;
            detalle_malla = format!(
                "; selección {} vértice(s)/{} cara(s) validada",
                sel.vertices.len(), sel.caras.len()
            );
        }
        if !e.modificadores.is_empty() {
            let mut pila = e.modificadores.clone();
            for m in pila.iter_mut() {
                if let Modificador::Bisel { vertices, .. } = m {
                    if vertices.is_empty() {
                        match &e.seleccion {
                            Some(sel) if !sel.vertices.is_empty() => *vertices = sel.vertices.clone(),
                            _ => return Err("bisel sin vértices ni selección de vértices".into()),
                        }
                    }
                }
            }
            let nombres: Vec<&str> = pila.iter().map(|m| m.nombre()).collect();
            geometria = aplicar_modificadores(&geometria, &pila)
                .map_err(|err| format!("modificadores del objeto {}: {err}", e.id))?;
            detalle_malla.push_str(&format!(
                "; modificadores [{}] -> {} triángulos",
                nombres.join("+"), geometria.triangulos()
            ));
        }
    }
    let escala = e.escala.unwrap_or([1.0; 3]);
    if escala.iter().any(|s| *s == 0.0 || !s.is_finite()) {
        return Err("obj escala debe ser no nula y finita".into());
    }
    let objeto = Objeto {
        id: e.id.clone(),
        nombre: String::new(),
        padre: None,
        geometria: Some(geometria),
        material,
        transform: Transform {
            pos: e.pos.unwrap_or([0.0; 3]),
            rot_deg: e.rotacion.unwrap_or([0.0; 3]),
            scale: escala,
        },
        claves: vec![],
        visible: true,
        proyecta_sombra: false,
        recibe_sombra: false,
    };
    Ok(Some((
        objeto,
        (inicio, fin),
        format!(
            "objeto 3D {primitiva} pos {:?} escala {:?} en escena [{inicio}, {fin}){detalle_malla}",
            e.pos.unwrap_or([0.0; 3]),
            escala
        ),
    )))
}

/// Resuelve la colección acumulada a opciones reales con recibo:
/// cada clave aplicada o abstiene nombrada, ninguna en silencio.
fn resolver_coleccion(
    p: &Project,
    coleccion: ColeccionParams,
    opciones: &mut OpcionesNativas,
    recibo: &mut ReciboConsumo,
) {
    // Precomposiciones definidas (Scene JSON validada): entran en
    // opciones aunque ninguna capa las instancie todavía (declarado).
    for (id, (clave, resultado)) in &coleccion.precomps {
        match resultado {
            Ok(escena) => {
                opciones.precomposiciones.insert(id.clone(), escena.clone());
                recibo.ok(clave, &format!(
                    "precomposición «{id}» de {} capa(s) definida para instanciar con layer:<id>:precomp",
                    escena.layers.len()
                ));
            }
            Err(motivo) => recibo.abst(clave, motivo),
        }
    }
    // Capas motion (ids únicos en la escena: sufijo por destino).
    let mut ids_capa: std::collections::BTreeSet<String> = opciones
        .capas_motion
        .iter()
        .map(|c| c.id.clone())
        .collect();
    for (_, e) in &coleccion.capas {
        abst_errores(recibo, &e.errores);
        if e.desactivada {
            ok_claves(recibo, &e.claves, "capa motion desactivada: no se compone");
            continue;
        }
        match resolver_capa(p, e) {
            Ok(capas) => {
                let detalle = format!(
                    "capa motion {} -> {} capa(s) en capas_motion",
                    e.id,
                    capas.len()
                );
                let mut ids_puestas: Vec<String> = Vec::new();
                for mut capa in capas {
                    if !ids_capa.insert(capa.id.clone()) {
                        capa.id = format!("{}@{}", capa.id, e.tgt);
                        ids_capa.insert(capa.id.clone());
                    }
                    ids_puestas.push(capa.id.clone());
                    opciones.capas_motion.push(capa);
                }
                // Instancia de precomp: referencia real o abstención
                // de esa clave (la capa contenedora no pinta su shape).
                let claves_sin_precomp: Vec<String> = e.claves.iter()
                    .filter(|c| Some(c.as_str()) != e.precomp_clave.as_deref())
                    .cloned().collect();
                ok_claves(recibo, &claves_sin_precomp, &detalle);
                if let (Some(precomp), Some(clave)) = (&e.precomp, &e.precomp_clave) {
                    if opciones.precomposiciones.contains_key(precomp) {
                        for id in &ids_puestas {
                            opciones.precomp_de.insert(id.clone(), motion::PrecompRef {
                                id: precomp.clone(),
                                desplazamiento: e.desplazamiento_tiempo.unwrap_or(0),
                                escala_tiempo: e.escala_tiempo.unwrap_or(1.0),
                            });
                        }
                        recibo.ok(clave, &format!(
                            "capa {} instancia la precomposición «{precomp}» (tiempo local desplazado/escalado) en preview/render/export",
                            e.id
                        ));
                    } else {
                        // Sin contenido real la contenedora no pinta
                        // su shape: opacidad 0 declarada en el recibo.
                        for capa in opciones.capas_motion.iter_mut() {
                            if ids_puestas.contains(&capa.id) {
                                capa.opacity = motion::Scalar::Constant(0.0);
                            }
                        }
                        recibo.abst(clave, &format!(
                            "precomposición «{precomp}» no definida o inválida: define motion|proyecto|precomp:{precomp}; contenedora sin pintar"
                        ));
                    }
                }
            }
            Err(motivo) => abst_claves(recibo, &e.claves, &motivo),
        }
    }
    // Nodos VFX y pila fx (bypass/desactivado = declarado, no compone).
    for (_, e) in coleccion.nodos.iter().chain(coleccion.fxs.iter()) {
        abst_errores(recibo, &e.errores);
        if e.desactivado || e.bypass == Some(true) || !e.tiene_base {
            ok_claves(
                recibo,
                &e.claves,
                "efecto en bypass/desactivado o sin declarar: no se compone",
            );
            continue;
        }
        match resolver_efecto(p, e) {
            Ok((destino, detalle)) => {
                match destino {
                    DestinoEfecto::Efecto(ef) => opciones.efectos.push(ef),
                    DestinoEfecto::Grano(g) => opciones.grano.push(g),
                    DestinoEfecto::Pila(f) => opciones.fx_clip.push(f),
                }
                ok_claves(recibo, &e.claves, &detalle);
            }
            Err(motivo) => abst_claves(recibo, &e.claves, &motivo),
        }
    }
    // Objetos 3D agrupados por rango en escenas reales (cámara y
    // luz por defecto declaradas: sol direccional + ambiente).
    let mut grupos: BTreeMap<(u64, u64), Vec<(&ObjetoParcial, Objeto, String)>> =
        BTreeMap::new();
    for (_, e) in &coleccion.objetos {
        abst_errores(recibo, &e.errores);
        if e.desactivado {
            ok_claves(recibo, &e.claves, "objeto 3D desactivado: no se compone");
            continue;
        }
        match resolver_objeto(p, e) {
            Ok(Some((objeto, rango, detalle))) => {
                grupos.entry(rango).or_default().push((e, objeto, detalle));
            }
            Ok(None) => ok_claves(recibo, &e.claves, "objeto 3D desactivado: no se compone"),
            Err(motivo) => abst_claves(recibo, &e.claves, &motivo),
        }
    }
    for (i, ((inicio, fin), objetos)) in grupos.into_iter().enumerate() {
        if i >= 8 {
            for (e, _, _) in &objetos {
                abst_claves(
                    recibo,
                    &e.claves,
                    "presupuesto de escenas 3D simultáneas del motor: 8 rangos",
                );
            }
            continue;
        }
        let escena = Escena {
            start: inicio,
            end: fin,
            camara: Camara::default(),
            luces: vec![
                Luz {
                    id: "sol".into(),
                    tipo: LuzTipo::Direccional {
                        dir: [-0.5, -1.0, -0.4],
                        color: [1.0; 3],
                        intensidad: 1.2,
                        sombra: false,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                },
                Luz {
                    id: "ambiente".into(),
                    tipo: LuzTipo::Ambiente {
                        color: [1.0; 3],
                        intensidad: 0.35,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                },
            ],
            objetos: objetos.iter().map(|(_, o, _)| o.clone()).collect(),
            fondo: None,
            muestras: 1,
            res_sombra: 0,
            opacidad: 1.0,
        };
        match escena.validar() {
            Ok(()) => {
                opciones.escenas3d.push(escena);
                for (e, _, detalle) in &objetos {
                    ok_claves(recibo, &e.claves, detalle);
                }
            }
            Err(err) => {
                for (e, _, _) in &objetos {
                    abst_claves(
                        recibo,
                        &e.claves,
                        &format!("escena 3D inválida para el motor: {err}"),
                    );
                }
            }
        }
    }
}
