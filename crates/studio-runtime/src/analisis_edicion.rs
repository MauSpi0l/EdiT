//! Consumidor real en Studio de los crates que vivían huérfanos o
//! solo tras la CLI heredada (paquete A, base consol3 93a0196):
//!
//! - `douno-edit-analysis`: detección de escenas explicable
//!   (`scenes`), sincronía multicámara (`multicam`) y política de
//!   proxy/LOD (`proxy_lod`), con su contrato de propuesta/abstención.
//! - `douno-motion-analysis`: serie de movimiento y candidatos de
//!   escena de umbral fijo sobre los mismos cuadros grises; aquí no
//!   decide, corrobora (o no) cada corte propuesto y la discrepancia
//!   queda nombrada en el motivo, nunca oculta.
//! - `douno-rules`: la regla editorial del tono (`tones/*.toml`)
//!   fija la duración mínima de plano que la propuesta debe
//!   respetar; un corte que la viola no entra, con motivo.
//!
//! Superficie (mismo patrón que primitivas/rhythm): la vista previa
//! no publica nada y devuelve motivos medidos + `approval_sha256`;
//! el commit re-deriva la propuesta del estado actual del journal,
//! exige ese digest exacto y aplica los cortes como una sola
//! transacción `Assembly` deshacible. Si el journal avanzó, el
//! material cambió o la propuesta se abstiene, rechaza sin tocar
//! nada: ninguna sustitución silenciosa.
//!
//! Frontera declarada: el muestreo es el existente de
//! `douno_media_io::gray_frames` (96×54 a 5 fps), así que un corte
//! se localiza con resolución de 200 ms en la fuente y se redondea
//! al cuadro de secuencia más cercano; no se afirma precisión de
//! cuadro de cámara. `huella` e `imagen_codigo` de edit-analysis
//! siguen sin superficie en Studio (ver reporte del paquete): este
//! módulo conecta escenas/multicámara/proxy, no todo el crate.

use crate::{Result, commands, err, key};
use douno_core::project_v2::{Role, Source};
use douno_edit_analysis::multicam::{SyncConfig, sync_cameras};
use douno_edit_analysis::proposal::ProposalStatus;
use douno_edit_analysis::proxy_lod::{ProxyRequest, plan_proxy};
use douno_edit_analysis::scenes::{LumaFrame, SceneConfig, detect_scenes};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;

/// Cuadro gris del muestreo compartido (`gray_frames`, 5 fps).
const ANCHO_GRIS: usize = 96;
const ALTO_GRIS: usize = 54;
const MUESTRAS_POR_CUADRO_GRIS: i64 = 48_000 / 5;
/// Tope de cortes por transacción, como el commit de ritmo.
const MAX_CORTES: usize = 32;

fn regla_de_tono(tono: &str) -> Result<douno_rules::Rule> {
    let texto = match tono {
        "hype" => include_str!("../../../tones/hype.toml"),
        "tranquilo" => include_str!("../../../tones/tranquilo.toml"),
        "cine" => include_str!("../../../tones/cine.toml"),
        "prueba" => include_str!("../../../tones/prueba.toml"),
        _ => {
            return Err(err(format!(
                "tono desconocido: {tono} (hype|tranquilo|cine|prueba)"
            )));
        }
    };
    Ok(douno_rules::Rule::parse(texto)?)
}

/// Un corte propuesto ya mapeado a la secuencia, con su evidencia.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct CortePropuesto {
    /// Cuadro de secuencia donde se cortaría.
    pub frame: i64,
    /// Muestra de fuente del primer cuadro de la escena nueva.
    pub source_sample: i64,
    pub score: f64,
    pub histogram_distance: f64,
    pub mean_abs_diff: f64,
    /// Diferencia de movimiento (motion-analysis) en ese instante.
    pub motion_difference: f32,
    /// ¿El detector de umbral fijo también lo marca como escena?
    pub corroborado_por_movimiento: bool,
    pub confidence: f64,
    pub motivos: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct PropuestaEscenas {
    pub item: String,
    pub tono: String,
    pub min_shot_ms: u64,
    pub cuadros_grises: usize,
    pub cortes: Vec<CortePropuesto>,
    /// Cortes detectados que no entraron, con el motivo exacto.
    pub descartados: Vec<String>,
    pub abstencion: Option<String>,
}

/// Núcleo puro: cuadros grises 96×54 a 5 fps de la fuente completa
/// + geometría del item + regla editorial -> propuesta de cortes.
/// Sin journal ni disco; el llamador decide preview/commit.
#[allow(clippy::too_many_arguments)]
pub fn proponer_cortes(
    gris: &[u8],
    item: &str,
    tono: &str,
    regla: &douno_rules::Rule,
    item_start_frame: i64,
    item_end_frame: i64,
    source_start_sample: i64,
    fps_num: u32,
    fps_den: u32,
) -> Result<PropuestaEscenas> {
    if fps_num == 0 || fps_den == 0 || item_end_frame <= item_start_frame {
        return Err(err("geometría de item o fps inválidos"));
    }
    let tam = ANCHO_GRIS * ALTO_GRIS;
    if gris.is_empty() || !gris.len().is_multiple_of(tam) {
        return Err(err(format!(
            "muestreo gris inválido: {} bytes no son cuadros 96×54",
            gris.len()
        )));
    }
    let cuadros: Vec<LumaFrame<'_>> = gris
        .chunks_exact(tam)
        .map(|luma| LumaFrame {
            width: ANCHO_GRIS,
            height: ALTO_GRIS,
            luma,
        })
        .collect();
    // La regla manda: dos escenas aceptadas distan al menos
    // min_shot_ms; en el muestreo de 5 fps eso es ceil(ms/200).
    let min_escena = usize::try_from(regla.min_shot_ms.div_ceil(200))
        .unwrap_or(usize::MAX)
        .max(1);
    let config = SceneConfig {
        min_scene_frames: min_escena,
        ..SceneConfig::default()
    };
    let propuesta = detect_scenes(&cuadros, &config);
    let mut salida = PropuestaEscenas {
        item: item.into(),
        tono: tono.into(),
        min_shot_ms: regla.min_shot_ms,
        cuadros_grises: cuadros.len(),
        cortes: Vec::new(),
        descartados: Vec::new(),
        abstencion: None,
    };
    if propuesta.status == ProposalStatus::Abstained {
        salida.abstencion = Some(
            propuesta
                .abstention
                .map(|r| format!("{}: {}", r.code, r.detail))
                .unwrap_or_else(|| "abstención sin motivo".into()),
        );
        return Ok(salida);
    }
    let informe = propuesta
        .payload
        .ok_or_else(|| err("propuesta sin carga"))?;
    // Corroboración independiente sobre los mismos bytes.
    let (movimiento, escenas_movimiento) = douno_motion_analysis::analyze(gris);
    // Duración mínima de plano en cuadros de secuencia (techo).
    let min_frames = i64::try_from(
        (u128::from(regla.min_shot_ms) * u128::from(fps_num)).div_ceil(1000 * u128::from(fps_den)),
    )
    .unwrap_or(i64::MAX)
    .max(1);
    let mut ultimo = item_start_frame;
    for corte in &informe.cuts {
        let Some(c) = &corte.payload else {
            salida
                .descartados
                .push("corte abstenido por el detector".into());
            continue;
        };
        let source_sample = i64::try_from(c.frame_index)
            .unwrap_or(i64::MAX)
            .saturating_mul(MUESTRAS_POR_CUADRO_GRIS);
        // Muestra de fuente -> cuadro de secuencia, redondeo al
        // más cercano con aritmética racional exacta.
        let delta = i128::from(source_sample - source_start_sample);
        let num = delta * i128::from(fps_num);
        let den = 48_000i128 * i128::from(fps_den);
        let frame =
            item_start_frame + i64::try_from((num + den / 2).div_euclid(den)).unwrap_or(i64::MAX);
        if frame - ultimo < min_frames || item_end_frame - frame < min_frames {
            salida.descartados.push(format!(
                "cuadro {frame}: viola la duración mínima de plano de {} ms del tono {tono}",
                regla.min_shot_ms
            ));
            continue;
        }
        let motion_difference = movimiento
            .iter()
            .find(|m| m.sample == u64::try_from(source_sample).unwrap_or(u64::MAX))
            .map(|m| m.difference)
            .unwrap_or(0.0);
        let corroborado =
            escenas_movimiento.contains(&u64::try_from(source_sample).unwrap_or(u64::MAX));
        let mut motivos: Vec<String> = corte
            .reasons
            .iter()
            .map(|r| format!("{}: {}", r.code, r.detail))
            .collect();
        motivos.push(if corroborado {
            format!(
                "motion-analysis también lo marca escena (diferencia {motion_difference:.3} > 0.35)"
            )
        } else {
            format!(
                "motion-analysis NO lo marca escena (diferencia {motion_difference:.3} ≤ 0.35); \
                 entra por histograma+diferencia de edit-analysis, revísalo"
            )
        });
        ultimo = frame;
        salida.cortes.push(CortePropuesto {
            frame,
            source_sample,
            score: c.score,
            histogram_distance: c.histogram_distance,
            mean_abs_diff: c.mean_abs_diff,
            motion_difference,
            corroborado_por_movimiento: corroborado,
            confidence: corte.confidence,
            motivos,
        });
        if salida.cortes.len() >= MAX_CORTES {
            salida.descartados.push(format!(
                "tope de {MAX_CORTES} cortes por transacción; el resto se propone tras aplicar estos"
            ));
            break;
        }
    }
    Ok(salida)
}

struct Contexto {
    revision: u64,
    document_sha256: String,
    propuesta: PropuestaEscenas,
    /// Huella del material analizado: si el archivo cambia entre
    /// preview y commit, el digest de aprobación deja de valer.
    source_sha256: String,
}

fn contexto(journal: &Path, item_id: &str, tono: &str) -> Result<Contexto> {
    let regla = regla_de_tono(tono)?;
    let view = commands::view(journal)?;
    let doc = &view.document;
    let (track, item) = doc
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video)
        .find_map(|t| t.items.iter().find(|i| i.id == item_id).map(|i| (t, i)))
        .ok_or_else(|| {
            err(format!(
                "item de vídeo no encontrado en el journal: {item_id}"
            ))
        })?;
    if item.locked {
        return Err(err(format!(
            "item bloqueado, no se propone cortarlo: {item_id}"
        )));
    }
    let Source::Media(asset_id) = &item.source else {
        return Err(err("solo se analizan items de material, no composiciones"));
    };
    let asset = doc
        .sequence
        .assets
        .get(asset_id)
        .ok_or_else(|| err("asset del item fuera de la biblioteca verificada"))?;
    let _ = track;
    let ruta = Path::new(&asset.path);
    let source_sha256 = douno_media_io::hash(ruta)?;
    if &source_sha256 != asset_id {
        return Err(err(
            "el material en disco no coincide con la huella registrada en el journal; \
             no se analiza un sustituto en silencio",
        ));
    }
    let gris = douno_media_io::gray_frames(ruta)?;
    let propuesta = proponer_cortes(
        &gris,
        item_id,
        tono,
        &regla,
        item.timeline.start.ticks,
        item.timeline.end_exclusive.ticks,
        item.source_range.start.ticks,
        doc.sequence.profile.fps.num,
        doc.sequence.profile.fps.den,
    )?;
    Ok(Contexto {
        revision: view.status.revision,
        document_sha256: view.status.document_sha256,
        propuesta,
        source_sha256,
    })
}

fn request_de(ctx: &Contexto) -> Result<commands::Request> {
    let cuts: Vec<i64> = ctx.propuesta.cortes.iter().map(|c| c.frame).collect();
    let op = commands::Edit::Assembly {
        prefix: format!("escenas-{}", ctx.revision),
        cuts,
        remove: Vec::new(),
    };
    let id = key(&(ctx.revision, &op, &ctx.source_sha256))?;
    Ok(commands::Request {
        expected_revision: ctx.revision,
        request_id: format!("escenas:{}", &id[..24]),
        change: commands::Action::Edit { ops: vec![op] },
    })
}

/// Vista previa: no publica nada. `approval_sha256` solo existe si
/// hay cortes aplicables; con abstención o cero cortes se dice por
/// qué y no hay nada que aprobar.
pub fn preview_escenas(journal: &Path, item_id: &str, tono: &str) -> Result<Value> {
    let ctx = contexto(journal, item_id, tono)?;
    let mut salida = json!({
        "revision": ctx.revision,
        "document_sha256": ctx.document_sha256,
        "source_sha256": ctx.source_sha256,
        "propuesta": ctx.propuesta,
        "review_required": true,
        "resolucion": "muestreo 96×54 a 5 fps: corte localizado a ±200 ms en la fuente, redondeado al cuadro de secuencia",
    });
    if ctx.propuesta.abstencion.is_none() && !ctx.propuesta.cortes.is_empty() {
        let request = request_de(&ctx)?;
        let impact = commands::preview_impact(journal, &request)?;
        salida["approval_sha256"] = json!(key(&(&request, &impact.receipt, &ctx.source_sha256))?);
        salida["impact"] = serde_json::to_value(&impact)?;
    }
    Ok(salida)
}

/// Commit: re-deriva todo del journal y del material actuales y
/// exige el digest aprobado; una sola transacción deshacible.
pub fn commit_escenas(journal: &Path, item_id: &str, tono: &str, approval: &str) -> Result<Value> {
    let preview = preview_escenas(journal, item_id, tono)?;
    if preview["approval_sha256"].as_str() != Some(approval) {
        return Err(err(
            "la propuesta cambió desde la vista previa (journal, material o cortes); \
             revisa los motivos y aprueba el digest nuevo",
        ));
    }
    let ctx = contexto(journal, item_id, tono)?;
    let request = request_de(&ctx)?;
    let receipt = commands::commit(journal, request)?;
    Ok(json!({
        "receipt": receipt,
        "cortes_aplicados": ctx.propuesta.cortes.iter().map(|c| c.frame).collect::<Vec<_>>(),
        "deshacer": "una sola transacción del journal: undo la revierte entera",
    }))
}

/// Sincronía multicámara: audio mono 48 kHz de cada cámara contra
/// la referencia, una propuesta/abstención por cámara. No aplica
/// desplazamiento alguno: devuelve offsets medidos para revisar.
pub fn multicam(referencia: &Path, camaras: &[&Path]) -> Result<Value> {
    if camaras.is_empty() || camaras.len() > 16 {
        return Err(err(
            "multicámara: entre 1 y 16 cámaras contra la referencia",
        ));
    }
    let ref_pcm = douno_media_io::audio(referencia)?;
    let mut pcms = Vec::with_capacity(camaras.len());
    for camara in camaras {
        pcms.push(douno_media_io::audio(camara)?);
    }
    let refs: Vec<&[f32]> = pcms.iter().map(Vec::as_slice).collect();
    let propuestas = sync_cameras(&ref_pcm, &refs, &SyncConfig::default());
    Ok(json!({
        "referencia": referencia.display().to_string(),
        "convencion": "offset_samples = índice en la cámara − índice en la referencia para el mismo evento; positivo = la cámara va tarde y se adelanta ese tanto en la línea de tiempo",
        "camaras": camaras.iter().zip(&propuestas).map(|(ruta, p)| json!({
            "ruta": ruta.display().to_string(),
            "propuesta": p,
        })).collect::<Vec<_>>(),
    }))
}

/// Política de proxy/LOD con costes medidos por el llamador: el
/// plan o la abstención con estimaciones, nunca sobre presupuesto
/// en silencio.
pub fn proxy(request: &ProxyRequest) -> Value {
    json!({ "propuesta": plan_proxy(request) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn regla(min_shot_ms: u64) -> douno_rules::Rule {
        douno_rules::Rule {
            name: "prueba".into(),
            min_shot_ms,
            beats_per_cut: 4,
            fallback_ms: 3500,
            motion_weight: 0.7,
            pre_roll_beats: 4,
            seed: 42,
        }
    }

    /// Gris sintético: `segmentos` de luma constante, cada uno de
    /// `cuadros` cuadros muestreados (5 fps).
    fn gris(segmentos: &[(u8, usize)]) -> Vec<u8> {
        let mut out = Vec::new();
        for &(luma, cuadros) in segmentos {
            out.extend(std::iter::repeat_n(luma, cuadros * ANCHO_GRIS * ALTO_GRIS));
        }
        out
    }

    #[test]
    fn corte_detectado_corroborado_y_mapeado_a_secuencia() {
        // 3 s oscuros + 3 s claros a 5 fps; item 0..180 a 30 fps.
        let bytes = gris(&[(20, 15), (220, 15)]);
        let p = proponer_cortes(&bytes, "v1", "cine", &regla(1600), 0, 180, 0, 30, 1).unwrap();
        assert!(p.abstencion.is_none(), "{:?}", p.abstencion);
        assert_eq!(p.cortes.len(), 1, "{:?}", p.descartados);
        let c = &p.cortes[0];
        // Muestra 15 a 5 fps = 3 s de fuente = cuadro 90 a 30 fps.
        assert_eq!(c.source_sample, 15 * 9600);
        assert_eq!(c.frame, 90);
        assert!(c.corroborado_por_movimiento);
        assert!(
            c.motivos
                .iter()
                .any(|m| m.contains("motion-analysis también"))
        );
    }

    #[test]
    fn regla_editorial_descarta_cortes_demasiado_seguidos() {
        // Cambios a los 3 s y 6 s (cuadros 90 y 180); el item acaba
        // en 200, así que el segundo dejaría un plano de 20 cuadros
        // < 1600 ms del tono y se descarta nombrando la regla. (La
        // supresión del detector ya separa escenas por min_shot;
        // este filtro protege además los bordes del item.)
        let bytes = gris(&[(20, 15), (220, 15), (20, 15)]);
        let p = proponer_cortes(&bytes, "v1", "cine", &regla(1600), 0, 200, 0, 30, 1).unwrap();
        assert_eq!(p.cortes.len(), 1, "{:?}", p.cortes);
        assert_eq!(p.cortes[0].frame, 90);
        assert!(
            p.descartados.iter().any(|d| d.contains("duración mínima")),
            "{:?}",
            p.descartados
        );
    }

    #[test]
    fn sin_cambios_no_hay_cortes_ni_abstencion() {
        let bytes = gris(&[(128, 30)]);
        let p = proponer_cortes(&bytes, "v1", "cine", &regla(1600), 0, 180, 0, 30, 1).unwrap();
        assert!(p.abstencion.is_none());
        assert!(p.cortes.is_empty());
    }

    #[test]
    fn muestreo_invalido_rechaza() {
        assert!(proponer_cortes(&[0u8; 10], "v1", "cine", &regla(1600), 0, 180, 0, 30, 1).is_err());
        assert!(proponer_cortes(&[], "v1", "cine", &regla(1600), 0, 180, 0, 30, 1).is_err());
    }

    #[test]
    fn proxy_sobre_presupuesto_abstiene_con_estimaciones() {
        let v = proxy(&ProxyRequest {
            source_width: 3840,
            source_height: 2160,
            frames: 10_000,
            disk_budget_bytes: 1024,
            preview_max_side: 1280,
            bytes_per_pixel: 0.5,
            decode_ms_per_megapixel: 10.0,
            target_frame_ms: 33.3,
        });
        assert_eq!(v["propuesta"]["status"], "abstained");
        assert!(v["propuesta"]["abstention"]["code"].is_string());
    }

    /// Integración journal real: material Y4M sintético registrado
    /// e insertado, preview con digest, commit que corta en el
    /// cambio de escena, digest alterado que rechaza y undo que
    /// revierte la transacción entera.
    #[test]
    fn preview_commit_y_undo_en_journal_real() {
        let dir = std::env::temp_dir().join(format!(
            "edit-analisis-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        // La identidad importada exige ruta canónica (como la que
        // produce `media_ingestion::prepare`): en Windows el temporal
        // trae nombre corto y `canonicalize` lo expande con prefijo
        // verbatim, así que registrar la ruta cruda se rechaza.
        let dir = std::fs::canonicalize(&dir).unwrap();
        // Y4M 96×54 a 30 fps, 180 cuadros: mitad oscura, mitad clara.
        let video = dir.join("plano.y4m");
        {
            let mut f = std::fs::File::create(&video).unwrap();
            f.write_all(b"YUV4MPEG2 W96 H54 F30:1 Ip A1:1 C420jpeg\n")
                .unwrap();
            for i in 0..180 {
                f.write_all(b"FRAME\n").unwrap();
                f.write_all(&vec![if i < 90 { 20 } else { 220 }; 96 * 54])
                    .unwrap();
                f.write_all(&vec![128; 48 * 27 * 2]).unwrap();
            }
        }
        let huella = douno_media_io::hash(&video).unwrap();
        let journal = dir.join("journal");
        commands::create(&journal, "test").unwrap();
        let aplicar = |ops: Vec<commands::Edit>| {
            let revision = commands::view(&journal).unwrap().status.revision;
            commands::commit(
                &journal,
                commands::Request {
                    expected_revision: revision,
                    request_id: format!("analisis-test-{revision}"),
                    change: commands::Action::Edit { ops },
                },
            )
            .unwrap()
        };
        aplicar(vec![commands::Edit::RegisterMedia {
            media: crate::media_ingestion::Record {
                assumed_709: true, // Y4M sintético sin etiquetas: se declara Rec.709
                kind: crate::media_ingestion::Kind::Video,
                source_path: video.display().to_string(),
                source_sha256: huella.clone(),
                media_path: video.display().to_string(),
                media_sha256: huella.clone(),
                frames: 180,
                has_audio: false,
            },
        }]);
        aplicar(vec![commands::Edit::InsertMedia {
            id: "plano".into(),
            asset: huella,
            video_track: "V1".into(),
            dialogue_track: None,
            start_frame: 0,
            frames: 180,
            source_start: 0,
        }]);
        let preview = preview_escenas(&journal, "plano", "cine").unwrap();
        let cortes = preview["propuesta"]["cortes"].as_array().unwrap();
        assert_eq!(cortes.len(), 1, "{preview}");
        assert_eq!(cortes[0]["frame"], 90);
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        // Digest alterado: rechaza sin publicar.
        let revision_antes = commands::view(&journal).unwrap().status.revision;
        assert!(commit_escenas(&journal, "plano", "cine", &"0".repeat(64)).is_err());
        assert_eq!(
            commands::view(&journal).unwrap().status.revision,
            revision_antes
        );
        // Commit aprobado: el item queda cortado en dos.
        let hecho = commit_escenas(&journal, "plano", "cine", &approval).unwrap();
        assert_eq!(hecho["cortes_aplicados"], json!([90]));
        let view = commands::view(&journal).unwrap();
        let items: Vec<_> = view
            .document
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].timeline.end_exclusive.ticks, 90);
        assert_eq!(items[1].timeline.start.ticks, 90);
        // Undo revierte la transacción entera.
        let revision = view.status.revision;
        commands::commit(
            &journal,
            commands::Request {
                expected_revision: revision,
                request_id: "analisis-test-undo".into(),
                change: commands::Action::Undo,
            },
        )
        .unwrap();
        let view = commands::view(&journal).unwrap();
        let n = view
            .document
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .count();
        assert_eq!(n, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
