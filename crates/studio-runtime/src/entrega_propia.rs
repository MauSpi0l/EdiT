//! Superficie de producto de la entrega propia: el comando
//! `entrega-propia` lleva el montaje del journal al archivo final
//! con el motor nuestro de principio a fin —material de cámara
//! decodificado propio (HEVC/H.264/ProRes… en la tabla medida),
//! composición y mezcla propias, encoder propio y QC sobre el
//! archivo producido— sin pasar por la biblioteca a mano y sin
//! nombrar la plomería en la superficie.
//!
//! Contrato, el mismo del resto de entregas:
//! - El preset sale del argumento o del registro `entrega_nativa`
//!   journalado (incluida «Entregar todo»); si no hay ninguno, se
//!   abstiene nombrando el catálogo, no elige por la persona.
//! - Lo que esta ruta no representa del journal (título espacial,
//!   efectos por clip, huecos, varias pistas de vídeo, clips
//!   deshabilitados) es abstención con motivos y sin archivo,
//!   nunca pérdida en silencio; para eso sigue
//!   `sequence-render`, el compositor completo. Los títulos
//!   gráficos de pista se hornean con tipografía y keyframes.
//! - Las opciones journaladas (fundido, títulos de entrega,
//!   subtítulos, limpieza, volumen, capas motion/VFX/3D, preset)
//!   viajan por el puente `primitivas::opciones_nativas`, el
//!   mismo que prueban las E2E del editor.
//! - El sonido es el de los clips (diálogo/música del journal,
//!   audio embebido decodificado propio); sin pista de música
//!   declarada la base es silencio exacto y mezclan las voces.
//! - QC fallido no publica: la entrega verifica el archivo
//!   producido y retira la salida si no casa.
use super::*;
use douno_core::project_v2::{Role, Source};
use std::collections::BTreeMap;

/// Ayuda en español del comando `entrega-propia` (CLI de studio).
pub const AYUDA_ENTREGA_PROPIA: &str = "\
entrega-propia — entregar el montaje del journal con el motor propio

Uso:
  douno-studio entrega-propia JOURNAL [PRESET_ID] SALIDA
  douno-studio entrega-propia --presets
  douno-studio entrega-propia --help

  JOURNAL    journal del proyecto ya montado (importar, montar y,
             si se quiere, aprobar la entrega en el panel).
  PRESET_ID  preset de entrega (ver --presets); si se omite manda
             el journalado en el panel (incluido «Entregar todo»,
             que entrega todos los formatos en un directorio).
  SALIDA     destino nuevo (nunca sobrescribe); la extensión casa
             con el preset (.mp4, .mov, .mkv, .webm, .gif, .y4m
             o directorio para imágenes/Entregar todo).

De principio a fin con el motor nuestro: material de cámara
(HEVC, H.264, ProRes y demás formatos de la tabla medida) se
decodifica propio, el montaje se compone y mezcla propio
(fundidos, títulos, subtítulos, capas, limpieza y volumen
journalados) y el archivo se codifica propio con control de
calidad sobre lo producido (cuadros, muestras, volumen y huella).
Sin IA y sin red.

Abstención con motivos y sin archivo si el journal trae algo que
esta ruta no representa (título espacial, efectos por clip,
huecos, varias pistas de vídeo) o si el material está fuera de la
tabla medida; nunca se entrega otra cosa en silencio.
";

/// Catálogo de presets propios como JSON (comando `--presets`).
pub fn presets_json() -> Value {
    json!({
        "presets": douno_export::PresetNativo::TODOS.iter().map(|p| json!({
            "id": p.nombre(),
            "nombre": p.nombre_producto(),
            "descripcion": p.descripcion(),
        })).collect::<Vec<_>>(),
        "entrega_completa": {
            "id": "entregar_todo",
            "nombre": "Entregar todo",
            "descripcion": "todos los formatos del perfil en un directorio, cada uno verificado",
        },
    })
}

struct Revision {
    motivos: Vec<String>,
    timeline: douno_core::Project,
}

/// Proyección del journal a la línea de tiempo de la entrega:
/// una pista de vídeo contigua, el sonido de diálogo/música como
/// pista de audio y fuentes verificadas del proyecto original.
/// Todo lo no representado es motivo, no descarte.
fn revisar(doc: &migration::Document, original: &Project) -> Result<Revision> {
    let mut motivos = Vec::new();
    let seq = &doc.sequence;
    let roles = roles::Roles::load(doc)?;
    if original.look != "neutral" {
        motivos.push(format!(
            "look del proyecto «{}» no representado en la entrega propia; usa sequence-render o vuelve a neutral",
            original.look
        ));
    }
    // Mezcla del escritorio journalada (paquete B): esta ruta mezcla
    // los clips sin los faders/buses/envelopes del mezclador, así
    // que con mezcla no-defecto se abstiene nombrándola en vez de
    // entregar otro sonido en silencio; el montaje completo
    // (sequence-render / Exportar MP4) sí la aplica, 5.1 incluido.
    // Los cues journalados sí viajan aquí (opciones_nativas).
    if crate::mezcla_cues::mezcla(doc)?.is_some() {
        motivos.push(
            "mezcla del escritorio journalada no representada en la entrega por preset (faders/buses/envelopes/5.1): usa el montaje completo, que la aplica, o restablece la mezcla"
                .into(),
        );
    }
    if original.fit == "cover" {
        motivos.push(
            "fit cover (recorte) no representado: esta ruta escala contain con pad; usa sequence-render"
                .into(),
        );
    }
    if !doc.effects.is_empty() {
        let dominios: Vec<&str> = doc.effects.values().map(|e| e.domain.as_str()).collect();
        motivos.push(format!(
            "efectos por clip journalados ({}) no representados en la entrega propia; usa sequence-render",
            dominios.join(", ")
        ));
    }
    // Títulos gráficos de pista: se hornean con su tipografía y
    // keyframes journalados (puente con proyecto). El espacial
    // (3D) aún no: abstención nombrada, nunca aplanado en silencio.
    for i in seq
        .tracks
        .iter()
        .filter(|t| t.role == Role::Graphics)
        .flat_map(|t| &t.items)
        .filter(|i| roles.enabled(&i.id, &Role::Graphics))
    {
        if commands::title_style(doc, &i.id)?
            .as_ref()
            .is_some_and(|s| s.spatial.is_some())
        {
            motivos.push(format!(
                "el título gráfico «{}» es espacial (3D) y la entrega propia aún no lo hornea; usa sequence-render",
                i.id
            ));
        }
    }

    let mut sources: BTreeMap<&str, &Shot> = BTreeMap::new();
    for s in &original.shots {
        sources.entry(s.sha256.as_str()).or_insert(s);
    }
    let mut assets: BTreeMap<String, douno_core::Asset> = BTreeMap::new();
    let mut registrar_asset = |assets: &mut BTreeMap<String, douno_core::Asset>,
                               id: &str,
                               motivos: &mut Vec<String>|
     -> bool {
        if assets.contains_key(id) {
            return true;
        }
        let Some(shot) = sources.get(id) else {
            motivos.push(format!("fuente {id} no verificada en el proyecto original"));
            return false;
        };
        assets.insert(
            id.to_string(),
            douno_core::Asset {
                id: id.to_string(),
                path: PathBuf::from(&shot.path),
                map: douno_core::ClipMap {
                    schema: douno_core::SCHEMA,
                    hash: id.to_string(),
                    analyzer: "entrega-propia".into(),
                    duration: shot.available.saturating_mul(SPF),
                    motion: vec![],
                    scene_candidates: vec![],
                    voice_candidates: vec![],
                    has_audio: shot.has_audio,
                },
            },
        );
        true
    };

    let pistas_video: Vec<&douno_core::project_v2::Track> = seq
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video && !t.items.is_empty())
        .collect();
    if pistas_video.len() != 1 {
        motivos.push(format!(
            "{} pista(s) de vídeo con clips: la entrega propia compone una sola pista (cortes y fundidos); la composición multicapa es de sequence-render",
            pistas_video.len()
        ));
    }
    let mut clips_video: Vec<douno_core::Clip> = Vec::new();
    if let Some(pista) = pistas_video.first() {
        let mut items: Vec<&douno_core::project_v2::Item> = pista.items.iter().collect();
        items.sort_by_key(|i| i.timeline.start.ticks);
        let mut esperado: i64 = 0;
        for (n, item) in items.iter().enumerate() {
            if !roles.enabled(&item.id, &Role::Video) {
                motivos.push(format!(
                    "clip {} deshabilitado por roles: esta ruta lo exportaría visible; habilítalo, quítalo o usa sequence-render",
                    item.id
                ));
            }
            if item.timeline.start.ticks != esperado {
                motivos.push(format!(
                    "hueco o solape en la pista de vídeo en el fotograma {} (se esperaba {esperado}): esta ruta no rellena en silencio",
                    item.timeline.start.ticks
                ));
            }
            esperado = item.timeline.end_exclusive.ticks;
            let Source::Media(id) = &item.source else {
                motivos.push(format!("clip {} sin fuente de medio verificable", item.id));
                continue;
            };
            if !registrar_asset(&mut assets, id, &mut motivos) {
                continue;
            }
            clips_video.push(douno_core::Clip {
                id: n as u64 + 1,
                asset_id: id.clone(),
                start_frame: item.timeline.start.ticks.try_into().unwrap_or(0),
                frames: (item.timeline.end_exclusive.ticks - item.timeline.start.ticks)
                    .try_into()
                    .unwrap_or(0),
                source_start: item.source_range.start.ticks.try_into().unwrap_or(0),
                locked: item.locked,
            });
        }
        if esperado != seq.frames {
            motivos.push(format!(
                "la pista de vídeo cubre {esperado} de {} fotogramas de la secuencia",
                seq.frames
            ));
        }
    }

    // Sonido del journal: diálogo (incluido el enlazado de cada
    // clip de vídeo) y música como pista de audio de la entrega.
    let mut clips_audio: Vec<douno_core::Clip> = Vec::new();
    for pista in seq
        .tracks
        .iter()
        .filter(|t| matches!(t.role, Role::Dialogue | Role::Music))
    {
        for item in &pista.items {
            if !roles.enabled(&item.id, &pista.role) {
                motivos.push(format!(
                    "clip de sonido {} deshabilitado por roles: esta ruta lo mezclaría audible; habilítalo, quítalo o usa sequence-render",
                    item.id
                ));
                continue;
            }
            let Source::Media(id) = &item.source else {
                motivos.push(format!(
                    "clip de sonido {} sin fuente de medio verificable",
                    item.id
                ));
                continue;
            };
            if !registrar_asset(&mut assets, id, &mut motivos) {
                continue;
            }
            clips_audio.push(douno_core::Clip {
                id: 10_000 + clips_audio.len() as u64 + 1,
                asset_id: id.clone(),
                start_frame: item.timeline.start.ticks.try_into().unwrap_or(0),
                frames: (item.timeline.end_exclusive.ticks - item.timeline.start.ticks)
                    .try_into()
                    .unwrap_or(0),
                source_start: item.source_range.start.ticks.try_into().unwrap_or(0),
                locked: item.locked,
            });
        }
    }

    let mut tracks = vec![douno_core::Track {
        id: 1,
        kind: douno_core::TrackKind::Video,
        clips: clips_video,
    }];
    if !clips_audio.is_empty() {
        tracks.push(douno_core::Track {
            id: 2,
            kind: douno_core::TrackKind::Audio,
            clips: clips_audio,
        });
    }
    let timeline = douno_core::Project {
        schema: douno_core::SCHEMA,
        seed: 0,
        tone: original.tone.clone(),
        profile: seq.profile.clone(),
        // Sin pista de música declarada: base de silencio exacto y
        // mezclan las voces de los clips (ver FuenteAudio::Silencio).
        music: PathBuf::new(),
        music_map: douno_core::MusicMap {
            schema: douno_core::SCHEMA,
            hash: String::new(),
            analyzer: "entrega-propia".into(),
            sample_rate: douno_core::SR,
            duration: 0,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: assets.into_values().collect(),
        tracks,
        commands: vec![],
        notes: vec![],
        // El timeline del journal no trae Project.params (el
        // proyecto studio lleva music_gain/normalize y las
        // primitivas del panel); params se consumen en el
        // proyecto core vía entregar_desde_params.
        params: Default::default(),
    };
    Ok(Revision { motivos, timeline })
}

/// Entrega el montaje actual del journal con el motor propio.
/// `preset_id`: preset del catálogo, `entregar_todo`, o `None`
/// para mandar lo journalado en el panel. Devuelve el JSON de
/// salida (`publicado | abstencion`); `Err` solo en errores
/// operativos o de entrada. Nunca crea el archivo si no publica.
pub fn entregar(journal: &Path, preset_id: Option<&str>, salida: &Path) -> Result<Value> {
    if salida.exists() {
        return Err(err(format!(
            "la salida ya existe y no se sobrescribe: {}",
            salida.display()
        )));
    }
    let (doc, original, status) = commands::render_snapshot(journal)?;
    let revision = revisar(&doc, &original)?;
    let cuadros: u64 = doc.sequence.frames.try_into().unwrap_or(0);

    enum Destino {
        Preset(douno_export::PresetNativo),
        Todo,
    }
    let destino = match preset_id {
        Some("entregar_todo") => Destino::Todo,
        Some(id) => Destino::Preset(douno_export::PresetNativo::desde_nombre(id)?),
        None if primitivas::entrega_unificada_journalada(&doc)? => Destino::Todo,
        None => match primitivas::preset_entrega_nativa(&doc)? {
            Some(nombre) => Destino::Preset(douno_export::PresetNativo::desde_nombre(&nombre)?),
            None => {
                return Ok(json!({
                    "estado": "abstencion",
                    "publicado": false,
                    "motivos_abstencion": [
                        "ningún preset elegido ni journalado en el panel: elige uno del catálogo (entrega-propia --presets) o aprueba la entrega en el panel; no se elige por ti"
                    ],
                    "revision": status.revision,
                    "document_sha256": status.document_sha256,
                }));
            }
        },
    };

    if !revision.motivos.is_empty() {
        return Ok(json!({
            "estado": "abstencion",
            "publicado": false,
            "motivos_abstencion": revision.motivos,
            "revision": status.revision,
            "document_sha256": status.document_sha256,
        }));
    }

    // Opciones tras la abstención: un motivo declarado no debe
    // convertirse en error operativo al componer opciones.
    let opciones = primitivas::opciones_nativas_con_proyecto(&doc, cuadros, None, &original)?;
    let subtitulos_cues = opciones.subtitulos.len();
    let timeline = &revision.timeline;
    let resultado = match destino {
        Destino::Preset(preset) => {
            let informe =
                douno_export::exportar_preset_nativo(timeline, salida, false, &opciones, preset)?;
            json!({
                "preset": preset.nombre(),
                "nombre": preset.nombre_producto(),
                "cuadros": informe.qc.cuadros,
                "muestras": informe.qc.muestras,
                "geometria": [informe.qc.ancho, informe.qc.alto],
                "fps": [informe.qc.fps_num, informe.qc.fps_den],
                "duracion_s": informe.qc.duracion_s,
                "lufs_integrado": informe.qc.medicion.integrada_lufs,
                "true_peak_dbtp": informe.qc.medicion.true_peak_dbtp,
                "titulos_quemados": informe.informe.titulos_quemados,
                "capas_motion": informe.informe.capas_motion,
                "transiciones": informe.informe.transiciones,
                "detalle_qc": informe.qc.detalle,
                "archivos": informe.archivos.iter().map(|a| json!({
                    "ruta": a.path.display().to_string(),
                    "bytes": a.bytes,
                    "sha256": a.sha256,
                })).collect::<Vec<_>>(),
            })
        }
        Destino::Todo => {
            let informe = douno_export::entregar_todo(timeline, salida, false, &opciones)?;
            json!({
                "preset": "entregar_todo",
                "nombre": "Entregar todo",
                "formatos": informe.filas.iter().map(|f| json!({
                    "formato": f.formato.id(),
                    "nombre": f.formato.nombre_editor(),
                    "cuadros": f.cuadros,
                    "muestras": f.muestras,
                    "archivos": f.archivos.iter().map(|a| json!({
                        "ruta": a.path.display().to_string(),
                        "bytes": a.bytes,
                        "sha256": a.sha256,
                    })).collect::<Vec<_>>(),
                    "detalle": f.detalle,
                })).collect::<Vec<_>>(),
                "recibo_sha256": informe.recibo.sha256,
            })
        }
    };
    let mut salida_json = json!({
        "estado": "publicado",
        "publicado": true,
        "salida": salida.display().to_string(),
        "revision": status.revision,
        "document_sha256": status.document_sha256,
        "subtitulos_cues": subtitulos_cues,
    });
    if let Some(recibo) = &opciones.recibo_params {
        salida_json["consumo_params"] = recibo.a_json();
    }
    if let (Some(destino), Some(origen)) = (salida_json.as_object_mut(), resultado.as_object()) {
        for (k, v) in origen {
            destino.insert(k.clone(), v.clone());
        }
    }
    Ok(salida_json)
}
