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
//! grano, transiciones, retimes τ, cues) y devuelve un recibo
//! honesto: qué se aplicó y qué abstiene nombrado porque hoy no
//! tiene consumidor (temperatura, capas motion sin payload,
//! objetos 3D sin geometría, buses sin ruta…). Nada se ignora en
//! silencio: todo param de render aparece en `aplicados` o en
//! `abstenciones`; los dominios que no son de render
//! (intent/memoria/budget/…) se cuentan en `otros_params`.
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
    AjusteMezcla, BalanceTramo, CueNativo, GranoConsumo, MezclaConsumo, OpacidadConsumo,
    OpcionesNativas, RetimeNativo, TransicionNativa,
};
use crate::{BitrateFijo, InformeEntregaNativa, InformeNativo, PresetNativo};
use douno_color::PreviewGrade;
use douno_core::{ParamValue, Project, Result};
use douno_linear_render::dissolve;
use douno_linear_render::retime::{Ramp, RateKey};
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

/// Resultado de consumir los params: opciones listas para el
/// motor nativo + preset/draft/bitrate de entrega si los params
/// de export los fijaron + el recibo.
#[derive(Debug, Clone)]
pub struct ConsumoParams {
    pub opciones: OpcionesNativas,
    pub preset: Option<PresetNativo>,
    pub draft: Option<bool>,
    pub bitrate: Option<BitrateFijo>,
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
    let mut grano_bypass: BTreeMap<u64, bool> = BTreeMap::new();
    let mut grano_claves: BTreeMap<u64, String> = BTreeMap::new();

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
                &mut recibo,
            ),
            "audio" | "mezcla" => consumir_audio(
                clave,
                tgt,
                nom,
                valor,
                &mut opciones.mezcla,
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
                &mut grano_bypass,
                &mut grano_claves,
                &mut recibo,
            ),
            "3d" => recibo.abst(
                clave,
                "sin consumidor desde params: el objeto 3D no trae geometría/material; \
                 las escenas se resuelven del journal del panel 3D (escenas3d)",
            ),
            "export" => consumir_export(
                clave,
                tgt,
                nom,
                valor,
                &mut preset,
                &mut draft,
                &mut bitrate_video,
                &mut bitrate_audio,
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
        if kind.eq_ignore_ascii_case("morphing") {
            motivo(
                &mut recibo,
                "morphing exige malla aprobada del journal; desde params no se disuelve en silencio",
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
            morph: None,
        });
        for c in &claves {
            recibo.ok(c, "transición compuesta en el corte de entrada del clip");
        }
    }
    // Bypass apaga el grano del clip (declarado en el recibo).
    if !grano_bypass.is_empty() {
        opciones.grano.retain(|g| {
            !grano_bypass.iter().any(|(clip_id, byp)| {
                *byp && clip_de(p, *clip_id).is_some_and(|(_, c)| {
                    c.start_frame == g.inicio && c.start_frame + c.frames == g.fin
                })
            })
        });
        for (clip_id, byp) in &grano_bypass {
            if let Some(clave) = grano_claves.get(clip_id) {
                if *byp {
                    recibo.ok(
                        &format!("vfx|clip:{clip_id}|fx:grano:bypass"),
                        "grano del clip en bypass: no se compone",
                    );
                    let _ = clave;
                }
            }
        }
    }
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
        recibo,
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
            "temperatura" | "temperature" => recibo.abst(
                clave,
                "sin consumidor: balance por temperatura (Bradford) no cableado a params; \
                 usa balance/lift/gamma/gain o una LUT",
            ),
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
            _ => recibo.abst(
                clave,
                "sin consumidor por clip: el grade completo es global y por tramo \
                 solo hay balance diagonal (exposicion/balance)",
            ),
        }
    } else {
        recibo.abst(clave, "destino de color sin consumidor (proyecto|clip:N)");
    }
}

#[allow(clippy::too_many_arguments)]
fn consumir_audio(
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    mezcla: &mut MezclaConsumo,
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
        "limpieza" | "cleanup" => {
            return recibo.abst(
                clave,
                "sin consumidor desde params: la limpieza exige etapas/perfil de ruido \
                 del journal (LimpiezaNativa), no un bool",
            );
        }
        _ => {}
    }
    let ajuste: &mut AjusteMezcla = if tgt == "proyecto" || tgt == "bus:master" {
        &mut mezcla.master
    } else if tgt == "bus:voz" || tgt == "bus:voice" || tgt == "bus:dialogo" {
        &mut mezcla.voces
    } else if tgt == "bus:musica" || tgt == "bus:música" || tgt == "bus:music" {
        &mut mezcla.musica
    } else if let Some(id) = id_destino(tgt, "clip:") {
        mezcla.por_clip.entry(id).or_default()
    } else if let Some(id) = id_destino(tgt, "track:") {
        mezcla.por_track.entry(id).or_default()
    } else if tgt.starts_with("bus:") {
        recibo.abst(
            clave,
            "bus sin ruta en la mezcla nativa (rutas reales: bus:voz, bus:musica, bus:master)",
        );
        return;
    } else {
        recibo.abst(
            clave,
            "destino de audio sin consumidor (proyecto|clip:N|track:N|bus:voz|bus:musica)",
        );
        return;
    };
    match nom {
        "gain_db" | "ganancia_db" | "volumen_db" => match num(valor) {
            Some(v) => {
                ajuste.gain_db = v;
                recibo.ok(clave, "ganancia de mezcla (antes de limpieza/loudness)");
            }
            None => recibo.abst(clave, "gain_db debe ser num"),
        },
        "pan" | "paneo" => match num(valor) {
            Some(v) => {
                ajuste.pan = v.clamp(-1.0, 1.0);
                recibo.ok(clave, "paneo balance de mezcla");
            }
            None => recibo.abst(clave, "pan debe ser num en [-1,1]"),
        },
        "mute" => match booleano(valor) {
            Some(b) => {
                ajuste.mute = b;
                recibo.ok(clave, "mute de mezcla (gana a solo)");
            }
            None => recibo.abst(clave, "mute debe ser bool"),
        },
        "solo" => match booleano(valor) {
            Some(b) if tgt != "proyecto" && tgt != "bus:master" => {
                ajuste.solo = b;
                recibo.ok(clave, "solo de mezcla (las demás fuentes callan)");
            }
            Some(_) => recibo.abst(clave, "solo en master no tiene sentido; usa mute"),
            None => recibo.abst(clave, "solo debe ser bool"),
        },
        _ => recibo.abst(
            clave,
            "sin consumidor de mezcla con ese nombre (gain_db/pan/mute/solo/lufs)",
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
    grano_bypass: &mut BTreeMap<u64, bool>,
    grano_claves: &mut BTreeMap<u64, String>,
    recibo: &mut ReciboConsumo,
) {
    // Keyframes de opacidad: kf:opacity@frame / kf:opacidad@frame.
    if let Some(resto) = nom.strip_prefix("kf:") {
        let Some((prop, at)) = resto.rsplit_once('@') else {
            recibo.abst(clave, "keyframe sin @frame");
            return;
        };
        if prop != "opacity" && prop != "opacidad" {
            recibo.abst(
                clave,
                "sin consumidor: solo keyframes de opacidad llegan al render nativo",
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
            let fx = &nom[3..];
            let Some(id) = id_destino(tgt, "clip:") else {
                recibo.abst(clave, "efecto de pila exige destino clip:N");
                return;
            };
            if let Some(nombre) = fx.strip_suffix(":bypass") {
                if nombre == "grano" || nombre == "grain" {
                    match booleano(valor) {
                        Some(b) => {
                            grano_bypass.insert(id, b);
                            if !b {
                                recibo.ok(clave, "grano del clip activo (sin bypass)");
                            }
                        }
                        None => recibo.abst(clave, "bypass debe ser bool"),
                    }
                } else {
                    recibo.abst(clave, "bypass de efecto sin consumidor desde params");
                }
                return;
            }
            if fx == "grano" || fx == "grain" {
                match (clip_de(p, id), num(valor)) {
                    (Some((_, c)), Some(v)) => {
                        opciones.grano.push(GranoConsumo {
                            cantidad: (v as f32).clamp(0.0, 1.0),
                            semilla: p.seed ^ id.wrapping_mul(0x9E37_79B9),
                            inicio: c.start_frame,
                            fin: c.start_frame + c.frames,
                        });
                        grano_claves.insert(id, clave.to_string());
                        recibo.ok(clave, "grano determinista por cuadro sobre la luma");
                    }
                    (None, _) => recibo.abst(clave, "el clip destino ya no existe"),
                    (_, None) => recibo.abst(
                        clave,
                        "fx:grano exige cantidad num 0..1 (un bool no dice cuánto grano)",
                    ),
                }
            } else {
                recibo.abst(
                    clave,
                    "efecto sin consumidor desde params (consumible: fx:grano; \
                     keying/máscara llegan por el journal del panel VFX)",
                );
            }
        }
        _ if nom.starts_with("layer:") => recibo.abst(
            clave,
            "sin consumidor: la capa motion no trae payload resoluble en params; \
             las capas se resuelven del journal del panel Motion",
        ),
        _ if nom.starts_with("node:") => recibo.abst(
            clave,
            "sin consumidor: el nodo VFX no trae grafo evaluable en params; \
             el grafo se resuelve del journal del panel VFX",
        ),
        _ => recibo.abst(
            clave,
            "sin consumidor motion/vfx con ese nombre (opacidad, kf:opacity@f, fx:grano)",
        ),
    }
    let _ = OpacidadConsumo::default();
    let _ = MezclaConsumo::default();
}

#[allow(clippy::too_many_arguments)]
fn consumir_export(
    clave: &str,
    tgt: &str,
    nom: &str,
    valor: &ParamValue,
    preset: &mut Option<PresetNativo>,
    draft: &mut Option<bool>,
    bitrate_video: &mut Option<u32>,
    bitrate_audio: &mut Option<u32>,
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
        "resolucion" | "resolución" | "ancho" | "alto" | "width" | "height" | "fps" => recibo
            .abst(
                clave,
                "sin consumidor: la resolución/fps los manda el perfil del proyecto; \
                 draft reduce a la mitad declarada, no se reescala en silencio",
            ),
        _ => recibo.abst(clave, "sin consumidor de export con ese nombre"),
    }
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
        "speed" | "velocidad" => match num(valor) {
            Some(v) if v != 0.0 && v.abs() <= 8.0 => match clip_de(p, id) {
                Some((_, c)) => {
                    opciones.retimes.push(RetimeNativo {
                        inicio: c.start_frame,
                        ramp: Ramp {
                            keys: vec![RateKey { frame: 0, rate: v }],
                        },
                    });
                    recibo.ok(
                        clave,
                        "retime τ del segmento (el render valida fuente/segmento)",
                    );
                }
                None => recibo.abst(clave, "el clip destino ya no existe"),
            },
            Some(_) => recibo.abst(
                clave,
                "velocidad fuera de la rampa τ del motor (-8..8, sin 0)",
            ),
            None => recibo.abst(clave, "speed debe ser num"),
        },
        _ => recibo.abst(clave, "sin consumidor timeline de clip con ese nombre"),
    }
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
    let informe = crate::render_nativo_con(p, out, draft, &consumo.opciones)?;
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
    let informe = if let Some(bitrate) = consumo.bitrate {
        exportar_preset_nativo_con_bitrate(p, out, draft, &consumo.opciones, preset, Some(bitrate))?
    } else {
        exportar_preset_nativo_con_revision(revision, p, out, draft, &consumo.opciones, preset)?
    };
    let qc = &informe.qc;
    let documento = serde_json::json!({
        "entrega": {
            "preset": preset.nombre(),
            "preset_producto": preset.nombre_producto(),
            "draft": draft,
            "revision": revision,
            "salida": out.display().to_string(),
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
