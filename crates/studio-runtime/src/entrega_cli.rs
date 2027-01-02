//! Superficie de producto de la entrega con preset: el comando
//! `corrientes-exportar` cierra el flujo guiado (importar → propuesta →
//! preview con motivos → commit por digest → exportar con QC) invocando
//! `douno_export::entrega::exportar_con_preset` sobre el montaje actual
//! del journal, sin pasar por la biblioteca a mano.
//!
//! Contrato, el mismo de la ruta interna:
//! - **Abstención previa con motivos y sin archivo** si el material no
//!   califica para el preset (upscale, fps distinto, sin audio limpio
//!   medible, sin subtítulos SRT/VTT…) o si el journal contiene algo que
//!   esta ruta no representa y que se perdería en silencio (títulos,
//!   efectos por clip, primitivas de clip, transiciones/puentes, capas
//!   de color no diagonales o parciales, look/fit cover, film finish,
//!   cámaras, escena, varias pistas de vídeo, huecos). Para eso sigue
//!   existiendo `sequence-render`, el compositor completo.
//! - La capa Iris journalada por el commit de corrientes (matriz
//!   diagonal de balance a secuencia completa) sí se aplica: viaja como
//!   grade diagonal en lineal (`grade_cube` decodifica BT.709, multiplica
//!   y recodifica), declarado en `notas`.
//! - El audio limpio sustituye a la mezcla del journal (diálogo y
//!   música): la ganancia la decide la normalización del preset sobre el
//!   audio medido, no la mezcla journalada; también declarado en `notas`.
//! - Subtítulos: si se declara «-» pero el journal trae pista
//!   `_edit_subtitulos_v1` no vacía, se genera el SRT temporal desde la
//!   pista en staging fuera del repo y se muxea como `mov_text`,
//!   declarado en `notas` y en el JSON con origen y digest de la pista
//!   (precisión de contenedor 1 ms y pérdidas declaradas). La pista
//!   aprobada se muxea siempre en esta ruta, exija o no el preset
//!   subtítulos —los del catálogo los exigen en QC—; un archivo externo
//!   explícito manda sobre la pista y también se declara. Sin pista ni
//!   archivo, la abstención de siempre.
//! - **QC fallido no publica**: el archivo se mide en staging y solo se
//!   publica si pasa chequeo a chequeo.
//!
//! La salida es JSON (como `corrientes-flujo`): estado
//! `publicado | abstencion | qc_fallido`, plan aplicado, QC chequeo a
//! chequeo, medición de la salida, motivos y notas. Sin IA: señal y
//! aritmética, proveedor FFmpeg declarado de `douno-export`.
use super::*;
use douno_core::project_v2::{Role, Source};
use douno_corrientes::presets::{InformeQc, PlanEntrega, PresetEntrega, SalidaMedida};
use douno_export::entrega::{AudioLimpio, ErrorEntrega, OpcionesEntrega, exportar_con_preset};
use std::collections::BTreeMap;

/// Ayuda en español del comando `corrientes-exportar` (CLI de studio).
pub const AYUDA_EXPORTAR: &str = "\
corrientes-exportar — exportar el montaje del journal con preset y QC

Uso:
  douno-studio corrientes-exportar JOURNAL PRESET_ID AUDIO_LIMPIO_O_- SUBTITULOS_O_- SALIDA_MP4 [OPCIONES_JSON]
  douno-studio corrientes-exportar --presets
  douno-studio corrientes-exportar --help

  JOURNAL         journal del proyecto ya importado y, en el flujo de
                  corrientes, ya aprobado con primitivas-aplicar-commit.
  PRESET_ID       preset de destino del catálogo (ver --presets):
                  horizontal-1080p30/24/25/60, horizontal-4k30/60,
                  vertical-1080x1920-30/60, vertical-720x1280-30/60,
                  cuadrado-1080-30/60. Ninguno inventa píxeles: si la
                  fuente no cubre la geometría, abstención con motivo.
  AUDIO_LIMPIO    audio ya limpio que sustituye a la mezcla del journal
                  (PCM f32le estéreo 48 kHz o contenedor decodificable);
                  «-» declara que no hay: abstención con motivo.
  SUBTITULOS      subtítulos SRT/WebVTT a muxear como mov_text. Con
                  «-», si el journal trae pista de subtítulos del
                  documento (_edit_subtitulos_v1) no vacía, se muxea
                  esa pista (SRT temporal en staging, declarado con
                  origen y digest en el JSON); la pista aprobada viaja
                  siempre en la entrega, la exija o no el preset. Sin
                  pista ni archivo: abstención con motivo (el QC del
                  preset exige subtítulos presentes). Un archivo
                  explícito manda sobre la pista, declarado en notas.
  SALIDA_MP4      destino nuevo .mp4 (nunca sobrescribe).
  OPCIONES_JSON   opcional: {\"draft\": bool, \"lut_cube\": ruta .cube,
                  \"grade\": grade BT.709, \"digest_aprobacion\": digest
                  del registro que aprobó la limpieza de audio}.

Qué hace, en orden:
  1. Califica     geometría de la fuente, loudness del audio limpio y
                  regla única de normalización contra el preset. Si no
                  califica —upscale, fps distinto, silencio, techo de
                  true-peak, sin audio o sin subtítulos— abstención con
                  motivos y NO se crea archivo.
  2. Renderiza    en staging: geometría/fps/bitrates del preset, audio
                  limpio con la ganancia del plan, grade/LUT validados
                  (incluida la capa Iris journalada por corrientes) y
                  subtítulos muxados.
  3. QC           mide el archivo producido (geometría y fps exactos,
                  duración a un fotograma, LUFS en tolerancia,
                  true-peak bajo techo, subtítulos presentes) y solo
                  publica en SALIDA_MP4 si pasa chequeo a chequeo. QC
                  fallido no publica nada.

La salida es JSON: estado (publicado | abstencion | qc_fallido), plan,
QC chequeo a chequeo, medición de la salida, motivos y notas. Si no se
publica, el comando sale con error además del JSON. Lo que esta ruta no
representa del journal (títulos, efectos por clip, transiciones, capas
de color no diagonales, varias pistas de vídeo…) produce abstención con
motivo en vez de perderse en silencio: para eso, sequence-render.
";

/// Opciones opcionales del comando (archivo JSON, campos cerrados).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpcionesCli {
    /// Solo acelera el encoder (ultrafast/crf 23); el QC es el del preset.
    #[serde(default)]
    pub draft: bool,
    /// LUT creativa `.cube` validada antes de renderizar.
    #[serde(default)]
    pub lut_cube: Option<PathBuf>,
    /// Grade/look BT.709 (se hornea a cubo 33³). Conflicta con la capa
    /// Iris journalada: una de las dos, declarado con motivo.
    #[serde(default)]
    pub grade: Option<douno_color::PreviewGrade>,
    /// Digest del registro journalado que aprobó la limpieza de audio.
    #[serde(default)]
    pub digest_aprobacion: Option<String>,
}

/// Catálogo de presets como JSON (comando `--presets`).
pub fn presets_json() -> Value {
    json!({
        "presets": douno_corrientes::presets::catalogo().iter().map(|p| json!({
            "id": p.id,
            "geometria": [p.ancho, p.alto],
            "fps": [p.fps.num, p.fps.den],
            "lufs_objetivo": p.objetivo_lufs,
            "tolerancia_lufs": p.tolerancia_lufs,
            "techo_dbtp": p.techo_dbtp,
            "bitrate_video_kbps": p.bitrate_video_kbps,
            "bitrate_audio_kbps": p.bitrate_audio_kbps,
            "codecs": [p.codec_video, p.codec_audio],
            "upscale_max": p.upscale_max,
            "digest": p.digest(),
        })).collect::<Vec<_>>(),
    })
}

fn preset_json(p: &PresetEntrega) -> Value {
    json!({
        "id": p.id,
        "digest": p.digest(),
        "geometria": [p.ancho, p.alto],
        "fps": [p.fps.num, p.fps.den],
        "lufs_objetivo": p.objetivo_lufs,
        "tolerancia_lufs": p.tolerancia_lufs,
        "techo_dbtp": p.techo_dbtp,
    })
}

fn plan_json(plan: &PlanEntrega) -> Value {
    json!({
        "ganancia_db": plan.normalizacion.gain_db,
        "lufs_predicho": plan.normalizacion.predicted_lufs,
        "true_peak_predicho_dbtp": plan.normalizacion.predicted_true_peak_dbtp,
        "limitado_por_true_peak": plan.normalizacion.limited_by_true_peak,
        "escala": plan.escala,
        "bitrate_video_kbps": plan.bitrate_video_kbps,
        "bitrate_audio_kbps": plan.bitrate_audio_kbps,
    })
}

fn qc_json(qc: &InformeQc) -> Value {
    json!({
        "pasa": qc.pasa_todo(),
        "chequeos": qc.chequeos.iter().map(|c| json!({
            "nombre": c.nombre,
            "esperado": c.esperado,
            "medido": c.medido,
            "pasa": c.pasa,
        })).collect::<Vec<_>>(),
        "resumen": qc.resumen(),
    })
}

fn salida_medida_json(s: &SalidaMedida) -> Value {
    json!({
        "ancho": s.ancho,
        "alto": s.alto,
        "fps": [s.fps.num, s.fps.den],
        "duracion_s": s.duracion_s,
        "duracion_esperada_s": s.duracion_esperada_s,
        "lufs_integrado": s.lufs_integrado,
        "true_peak_dbtp": s.true_peak_dbtp,
        "subtitulos_presentes": s.subtitulos_presentes,
    })
}

/// Lo que el journal trae y esta ruta no representa, más el grade Iris
/// representable y las notas declaradas. Nada se descarta en silencio:
/// cada pérdida potencial es un motivo de abstención o una nota.
struct RevisionJournal {
    motivos: Vec<String>,
    notas: Vec<String>,
    grade: Option<douno_color::PreviewGrade>,
    timeline: douno_core::Project,
}

fn revisar_journal(doc: &migration::Document, original: &Project) -> Result<RevisionJournal> {
    let mut motivos: Vec<String> = Vec::new();
    let mut notas: Vec<String> = vec![
        "el audio limpio sustituye a la mezcla del journal (diálogo y música no entran en esta ruta); la ganancia la decide la normalización del preset sobre el audio medido".into(),
    ];
    let seq = &doc.sequence;
    let frames: u64 = seq.frames.try_into().unwrap_or(0);
    let roles = roles::Roles::load(doc)?;

    if original.look != "neutral" {
        motivos.push(format!(
            "look del proyecto «{}» no representado en la ruta con preset; usa sequence-render o vuelve a neutral",
            original.look
        ));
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
            "efectos por clip journalados ({}) no representados en la ruta con preset; usa sequence-render",
            dominios.join(", ")
        ));
    }
    for registro in primitivas::read(doc)?.into_iter().filter(|r| r.enabled) {
        match registro.clase.as_str() {
            // Procedencia: su efecto ya vive en cortes, capa Iris, mezcla
            // y pista de subtítulos (que esta ruta muxea, ver exportar).
            "corrientes" | "style_reference" | "audio_cleanup" | "subtitle_track" => {}
            clase => motivos.push(format!(
                "primitiva «{clase}» journalada no representada en la ruta con preset; usa sequence-render"
            )),
        }
    }
    if !transitions::plan(doc)?.bridges.is_empty() {
        motivos.push(
            "transiciones/puentes journalados no representados en la ruta con preset (cortes duros); usa sequence-render"
                .into(),
        );
    }
    if timeline_color::film(doc)? != timeline_color::FilmFinish::default() {
        motivos.push(
            "film finish journalado no representado en la ruta con preset; usa sequence-render"
                .into(),
        );
    }
    if !timeline_color::cameras(doc)?.is_empty() {
        motivos.push("grupos de cámara journalados no representados en la ruta con preset; usa sequence-render".into());
    }
    if timeline_color::scene(doc)?.is_some() {
        motivos.push("programa de escena journalado no representado en la ruta con preset; usa sequence-render".into());
    }
    if let Some(mezcla) = primitivas::mezcla(doc)? {
        notas.push(format!(
            "mezcla journalada del plan (ganancia {:+.2} dB, origen {}) no se suma: manda la normalización del preset sobre el audio limpio medido",
            mezcla.gain_db, mezcla.origen
        ));
    }

    // Capas de color: solo la diagonal a secuencia completa (Iris) se
    // aplica, como grade en lineal; cualquier otra cosa se abstiene.
    let mut balance = [1.0f32; 3];
    let mut hay_iris = false;
    for capa in timeline_color::read(doc)? {
        if !capa.enabled {
            continue;
        }
        let diagonal = douno_linear_render::color_program::VisualGrade {
            matrix_ppm: capa.grade.matrix_ppm,
            ..Default::default()
        };
        let es_diagonal = capa.grade == diagonal
            && capa.grade.matrix_ppm[0][1] == 0
            && capa.grade.matrix_ppm[0][2] == 0
            && capa.grade.matrix_ppm[1][0] == 0
            && capa.grade.matrix_ppm[1][2] == 0
            && capa.grade.matrix_ppm[2][0] == 0
            && capa.grade.matrix_ppm[2][1] == 0;
        if capa.start != 0 || capa.end != frames || !es_diagonal {
            motivos.push(format!(
                "capa de color «{}» no representable en la ruta con preset (solo balance diagonal a secuencia completa, como la capa Iris de corrientes); usa sequence-render",
                capa.name
            ));
            continue;
        }
        hay_iris = true;
        for (i, b) in balance.iter_mut().enumerate() {
            *b *= capa.grade.matrix_ppm[i][i] as f32 / 1_000_000.0;
        }
    }
    let grade = if hay_iris {
        if balance
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=8.0).contains(v))
        {
            motivos.push(format!(
                "balance Iris journalado fuera de cotas del grade de entrega: {balance:?}"
            ));
            None
        } else {
            notas.push(format!(
                "capa Iris journalada aplicada como grade diagonal en lineal (balance {balance:?}, cubo 33³)"
            ));
            Some(douno_color::PreviewGrade {
                input: douno_color::Transfer::Bt709,
                grade: douno_color::Grade {
                    balance,
                    ..Default::default()
                },
                ..Default::default()
            })
        }
    } else {
        None
    };

    // Títulos habilitados no se hornean en esta ruta.
    let titulos = seq
        .tracks
        .iter()
        .filter(|t| t.role == Role::Graphics)
        .flat_map(|t| &t.items)
        .filter(|i| roles.enabled(&i.id, &Role::Graphics))
        .count();
    if titulos > 0 {
        motivos.push(format!(
            "{titulos} título(s) gráfico(s) habilitado(s) no se hornean en la ruta con preset; quítalos, deshabilítalos o usa sequence-render"
        ));
    }

    // Proyección timeline: una pista de vídeo, cobertura contigua y
    // fuentes verificadas del proyecto original (como sequence).
    let pistas_video: Vec<&douno_core::project_v2::Track> = seq
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video && !t.items.is_empty())
        .collect();
    if pistas_video.len() != 1 {
        motivos.push(format!(
            "{} pista(s) de vídeo con clips: la ruta con preset compone una sola pista (cortes); la composición multicapa es de sequence-render",
            pistas_video.len()
        ));
    }
    let mut sources: BTreeMap<&str, &Shot> = BTreeMap::new();
    for s in &original.shots {
        sources.entry(s.sha256.as_str()).or_insert(s);
    }
    let mut assets: BTreeMap<String, douno_core::Asset> = BTreeMap::new();
    let mut clips: Vec<douno_core::Clip> = Vec::new();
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
            let Some(shot) = sources.get(id.as_str()) else {
                motivos.push(format!(
                    "fuente del clip {} no verificada en el proyecto original",
                    item.id
                ));
                continue;
            };
            assets
                .entry(id.clone())
                .or_insert_with(|| douno_core::Asset {
                    id: id.clone(),
                    path: PathBuf::from(&shot.path),
                    map: douno_core::ClipMap {
                        schema: douno_core::SCHEMA,
                        hash: id.clone(),
                        analyzer: "entrega-cli".into(),
                        duration: shot.available.saturating_mul(SPF),
                        motion: vec![],
                        scene_candidates: vec![],
                        voice_candidates: vec![],
                        has_audio: shot.has_audio,
                    },
                });
            clips.push(douno_core::Clip {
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
    let timeline = douno_core::Project {
        schema: douno_core::SCHEMA,
        seed: 0,
        tone: original.tone.clone(),
        profile: seq.profile.clone(),
        music: PathBuf::new(),
        music_map: douno_core::MusicMap {
            schema: douno_core::SCHEMA,
            hash: String::new(),
            analyzer: "entrega-cli".into(),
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
        tracks: vec![douno_core::Track {
            id: 1,
            kind: douno_core::TrackKind::Video,
            clips,
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    };
    Ok(RevisionJournal {
        motivos,
        notas,
        grade,
        timeline,
    })
}

/// Exporta el montaje actual del journal con el preset indicado.
/// Devuelve el JSON de salida en los tres estados (`publicado`,
/// `abstencion`, `qc_fallido`); `Err` solo en errores operativos o de
/// entrada (preset desconocido, salida existente o no `.mp4`, journal
/// ilegible, proveedor). Nunca crea el archivo si no publica.
pub fn exportar(
    journal: &Path,
    preset_id: &str,
    audio_limpio: Option<&Path>,
    subtitulos: Option<&Path>,
    salida: &Path,
    opciones: &Value,
) -> Result<Value> {
    let opciones: OpcionesCli = serde_json::from_value(opciones.clone())
        .map_err(|e| err(format!("opciones de corrientes-exportar inválidas: {e}")))?;
    let Some(preset) = douno_corrientes::presets::buscar(preset_id) else {
        let ids: Vec<String> = douno_corrientes::presets::catalogo()
            .iter()
            .map(|p| p.id.clone())
            .collect();
        return Err(err(format!(
            "preset «{preset_id}» desconocido; catálogo: {} (corrientes-exportar --presets)",
            ids.join(", ")
        )));
    };
    if !salida
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err(err(
            "la entrega con preset publica MP4; elige una ruta .mp4",
        ));
    }
    if salida.exists() {
        return Err(err(format!(
            "la salida ya existe y no se sobrescribe: {}",
            salida.display()
        )));
    }

    let (doc, original, status) = commands::render_snapshot(journal)?;
    let revision = revisar_journal(&doc, &original)?;
    let mut motivos = revision.motivos;
    let mut notas = revision.notas;

    // Subtítulos efectivos: archivo externo explícito, o la pista del
    // documento cuando se declara «-». La pista aprobada se muxea
    // siempre en esta ruta (la exija o no el preset; los del catálogo
    // la exigen en QC): SRT temporal en staging fuera del repo, con
    // origen, digest, precisión de contenedor y pérdidas declaradas.
    // Sin pista ni archivo, la abstención de siempre queda intacta.
    struct StagingSubtitulos(PathBuf);
    impl Drop for StagingSubtitulos {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let pista = primitivas::pista_subtitulos(&doc)?;
    let mut subtitulos_path: Option<PathBuf> = subtitulos.map(Path::to_path_buf);
    let mut subtitulos_info = json!({ "origen": "ninguno" });
    let mut _staging_subtitulos: Option<StagingSubtitulos> = None;
    match (subtitulos, &pista) {
        (None, Some(guardada)) if !guardada.pista.cues.is_empty() => {
            match primitivas::srt_de_pista_para_entrega(&guardada.pista) {
                Ok((texto, perdidas, error_max)) => {
                    let dir = env::temp_dir().join(format!("edit-entrega-subs-{}", nonce()));
                    fs::create_dir(&dir)?;
                    let path = dir.join("subtitulos-pista.srt");
                    fs::write(&path, &texto)?;
                    let srt_sha256 = hash(&path)?;
                    notas.push(format!(
                        "subtítulos muxados desde la pista del documento (_edit_subtitulos_v1, origen {}, digest {}, {} cues) como mov_text; SRT temporal en staging fuera del repo, precisión de contenedor 1 ms (error máximo {error_max} muestras a 48 kHz); la pista aprobada viaja siempre en la entrega",
                        guardada.origen,
                        guardada.digest,
                        guardada.pista.cues.len()
                    ));
                    for perdida in &perdidas {
                        notas.push(format!("pista de subtítulos: {perdida}"));
                    }
                    subtitulos_info = json!({
                        "origen": "pista_documento",
                        "registro": guardada.origen,
                        "digest": guardada.digest,
                        "cues": guardada.pista.cues.len(),
                        "formato_temporal": "srt",
                        "precision_contenedor_ms": 1,
                        "error_max_muestras_48k": error_max,
                        "srt_sha256": srt_sha256,
                        "perdidas_declaradas": perdidas,
                    });
                    subtitulos_path = Some(path);
                    _staging_subtitulos = Some(StagingSubtitulos(dir));
                }
                Err(e) => motivos.push(format!(
                    "pista de subtítulos del documento no muxable en la entrega: {e}"
                )),
            }
        }
        (None, Some(guardada)) => {
            notas.push(format!(
                "la pista de subtítulos del documento (origen {}, digest {}) está vacía (0 cues): no muxea nada",
                guardada.origen, guardada.digest
            ));
            subtitulos_info = json!({
                "origen": "pista_documento_vacia",
                "registro": guardada.origen,
                "digest": guardada.digest,
                "cues": 0,
            });
        }
        (Some(path), Some(guardada)) if !guardada.pista.cues.is_empty() => {
            notas.push(format!(
                "subtítulos externos {} mandan sobre la pista del documento (origen {}, digest {}, {} cues), que no se muxea: esta ruta lleva una sola pista mov_text",
                path.display(),
                guardada.origen,
                guardada.digest,
                guardada.pista.cues.len()
            ));
            subtitulos_info = json!({
                "origen": "archivo_externo",
                "ruta": path.display().to_string(),
                "pista_documento_no_muxada": {
                    "registro": guardada.origen,
                    "digest": guardada.digest,
                    "cues": guardada.pista.cues.len(),
                },
            });
        }
        (Some(path), _) => {
            subtitulos_info = json!({
                "origen": "archivo_externo",
                "ruta": path.display().to_string(),
            });
        }
        (None, None) => {}
    }

    // Motivos previos de la propia entrega, para que la abstención sea
    // completa aunque el journal ya traiga los suyos (la ruta interna
    // repite estas comprobaciones antes de medir nada).
    let fps = doc.sequence.profile.fps;
    if fps.num as u64 * preset.fps.den as u64 != preset.fps.num as u64 * fps.den as u64 {
        motivos.push(format!(
            "fps del proyecto {}/{} distinto del preset {}/{}: convertir la cadencia cambiaría la duración del montaje, no se hace en silencio",
            fps.num, fps.den, preset.fps.num, preset.fps.den
        ));
    }
    match audio_limpio {
        None => motivos.push(
            "sin audio limpio medible (limpieza aprobada; se produce con primitivas-limpieza-escribir): el objetivo LUFS del preset no se puede garantizar sobre la mezcla sin medir, no se adivina ganancia"
                .into(),
        ),
        Some(path) if !path.is_file() => {
            motivos.push(format!("audio limpio no encontrado: {}", path.display()))
        }
        _ => {}
    }
    if opciones
        .digest_aprobacion
        .as_deref()
        .is_some_and(|d| d.trim().is_empty())
    {
        motivos.push("digest de aprobación de la limpieza vacío".into());
    }
    match subtitulos_path.as_deref() {
        None => motivos.push(
            "sin subtítulos: el QC del preset exige subtítulos presentes en la entrega".into(),
        ),
        Some(path) => {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !path.is_file() {
                motivos.push(format!("subtítulos no encontrados: {}", path.display()));
            } else if ext == "ttml" || ext == "xml" {
                motivos.push(
                    "subtítulos TTML: el proveedor FFmpeg no tiene demuxer TTML en esta máquina; convierte a SRT/WebVTT en vez de fingir el mux"
                        .into(),
                );
            } else if ext != "srt" && ext != "vtt" {
                motivos.push(format!(
                    "subtítulos .{ext} no soportados por esta ruta (srt/vtt -> mov_text)"
                ));
            }
        }
    }
    if opciones.grade.is_some() && revision.grade.is_some() {
        motivos.push(
            "grade en opciones y capa Iris journalada a la vez: elige una (quita el grade de opciones para aplicar la Iris aprobada)"
                .into(),
        );
    }
    if opciones.draft {
        notas.push("draft: encoder ultrafast/crf 23; el QC sigue siendo el del preset".into());
    }

    let base = json!({
        "comando": "corrientes-exportar",
        "journal": journal.display().to_string(),
        "revision": status.revision,
        "document_sha256": status.document_sha256,
        "preset": preset_json(&preset),
        "salida": salida.display().to_string(),
        "audio_digest_aprobacion": opciones.digest_aprobacion,
        "subtitulos": subtitulos_info,
        "notas": notas,
    });
    let con_estado = |estado: &str,
                      publicado: bool,
                      motivos: Vec<String>,
                      plan: Value,
                      qc: Value,
                      medida: Value|
     -> Value {
        let mut v = base.clone();
        v["estado"] = json!(estado);
        v["publicado"] = json!(publicado);
        v["motivos_abstencion"] = json!(motivos);
        v["plan"] = plan;
        v["qc"] = qc;
        v["salida_medida"] = medida;
        v
    };

    if !motivos.is_empty() {
        return Ok(con_estado(
            "abstencion",
            false,
            motivos,
            Value::Null,
            Value::Null,
            Value::Null,
        ));
    }

    let opciones_entrega = OpcionesEntrega {
        preset,
        audio_limpio: audio_limpio.map(|path| AudioLimpio {
            path: path.to_path_buf(),
            digest_aprobacion: opciones.digest_aprobacion.clone(),
        }),
        lut_cube: opciones.lut_cube.clone(),
        grade: opciones.grade.clone().or(revision.grade),
        subtitulos: subtitulos_path,
        draft: opciones.draft,
    };
    match exportar_con_preset(&revision.timeline, salida, &opciones_entrega) {
        Ok(informe) => Ok(con_estado(
            "publicado",
            true,
            vec![],
            plan_json(&informe.plan),
            qc_json(&informe.qc),
            salida_medida_json(&informe.salida),
        )),
        Err(ErrorEntrega::Abstencion(motivos)) => Ok(con_estado(
            "abstencion",
            false,
            motivos,
            Value::Null,
            Value::Null,
            Value::Null,
        )),
        Err(ErrorEntrega::QcFallido(fallo)) => Ok(con_estado(
            "qc_fallido",
            false,
            vec!["QC del archivo producido falló chequeo a chequeo; no se publicó nada".into()],
            plan_json(&fallo.plan),
            qc_json(&fallo.qc),
            salida_medida_json(&fallo.salida),
        )),
        Err(ErrorEntrega::Otro(e)) => Err(err(format!("entrega falló: {e}"))),
    }
}
