//! Importación EDL CMX 3600 al journal, con informe de fidelidad.
//!
//! El lector ya existía (`douno_timeline::edl`, con su informe de
//! fidelidad) y EdiT ya exportaba EDL (`exchange`), pero nada
//! cableaba la importación a la superficie: un EDL no podía entrar
//! al montaje. Esto sigue el patrón ya probado de OTIO
//! (`otio::read`): se produce una [`commands::Action`] revisable
//! (vista previa de impacto, commit y deshacer exacto por el
//! journal), sin leer medios externos ni registrar nada por la
//! espalda de la persona.
//!
//! Reglas honestas, sin pérdida silenciosa:
//! - El EDL no declara su tasa: la declara quien importa y debe ser
//!   la de la secuencia; otra tasa se abstiene nombrándola (no se
//!   remuestrea el montaje en silencio).
//! - Cada reel debe casar con un material ya registrado en el
//!   proyecto (por huella en `FROM CLIP NAME` —lo que escribe el
//!   exportador propio—, por `SOURCE FILE`, por nombre de clip o
//!   por reel contra el nombre del archivo). Sin casa o con casa
//!   ambigua: abstención nombrando los reels; primero se importa el
//!   material, luego el montaje.
//! - Disolución entre clips contiguos de la misma pista de vídeo se
//!   conserva como transición del journal (`SetTransition`, misma
//!   duración; la curva no viaja en CMX y queda nombrada). Con el
//!   marcador saliente de duración cero que emite el exportador
//!   propio se invierte su geometría exacta (margen centrado).
//! - Wipe/key/transición desconocida, efecto M2, línea de
//!   fabricante, canal de audio sin equivalente o redondeo de
//!   muestra son pérdidas nombradas en el informe: sin aceptación
//!   explícita (`aceptar_perdidas`) no se produce petición alguna.
//! - Velocidad implícita (fuente ≠ registro), solapes en un canal
//!   y más de 64 operaciones (límite de transacción del journal)
//!   se abstienen siempre: no hay aproximación que valga.

use super::*;
use commands::{Action, Edit, View};
use douno_core::Rational;
use douno_timeline::edl::{
    EdlChannel, EdlDocument, EdlEvent, EdlTransition, FidelityKind, parse_edl_bytes,
};
use std::collections::BTreeMap;

/// Nota del informe de importación, en lenguaje de editor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NotaEdl {
    pub tipo: String,
    pub evento: Option<u32>,
    pub linea: Option<usize>,
    pub detalle: String,
    /// `true` si algo del EDL no sobrevive a la importación.
    pub perdida: bool,
}

/// Resultado de preparar la importación: la acción revisable del
/// journal y el informe completo que la acompaña.
#[derive(Clone, Debug, Serialize)]
pub struct ImportacionEdl {
    #[serde(skip)]
    pub accion: Action,
    pub titulo: Option<String>,
    pub fps: [u32; 2],
    pub eventos: usize,
    pub operaciones: usize,
    pub informe: Vec<NotaEdl>,
}

impl ImportacionEdl {
    pub fn perdidas(&self) -> impl Iterator<Item = &NotaEdl> {
        self.informe.iter().filter(|n| n.perdida)
    }
    pub fn es_sin_perdida(&self) -> bool {
        self.perdidas().next().is_none()
    }
}

fn nombre_tipo(kind: FidelityKind) -> &'static str {
    match kind {
        FidelityKind::DissolveNotInClipModel => "disolucion_como_corte",
        FidelityKind::WipeNotInClipModel => "wipe_como_corte",
        FidelityKind::KeyNotInClipModel => "key_como_corte",
        FidelityKind::UnknownTransition => "transicion_desconocida",
        FidelityKind::UnsupportedLine => "linea_no_interpretada",
        FidelityKind::MotionEffect => "efecto_de_movimiento",
        FidelityKind::EffectComment => "comentario_de_efecto",
        FidelityKind::CommentWithoutEvent => "comentario_sin_evento",
        FidelityKind::BlackSlugAsGap => "negro_como_hueco",
        FidelityKind::RecordOriginNormalized => "origen_normalizado",
        FidelityKind::SourceSampleRounding => "redondeo_de_muestra",
        FidelityKind::SpeedMismatch => "velocidad_implicita",
        FidelityKind::EventNumbering => "numeracion_de_eventos",
        FidelityKind::ChannelExpansion => "canal_compuesto_expandido",
        FidelityKind::DissolveOutgoingMarker => "marcador_saliente",
        FidelityKind::TransitionLongerThanClip => "transicion_mas_larga_que_el_clip",
    }
}

fn nombre_archivo(ruta: &str) -> &str {
    ruta.rsplit(['/', '\\']).next().unwrap_or(ruta)
}

fn sin_extension(nombre: &str) -> &str {
    nombre.rsplit_once('.').map_or(nombre, |(base, _)| base)
}

/// Casa un evento con un material registrado. Devuelve la huella
/// del asset o el motivo de abstención (sin casa / ambigua).
fn casar_material(v: &View, e: &EdlEvent) -> std::result::Result<String, String> {
    let assets = &v.document.sequence.assets;
    // 1. Huella exacta: lo que escribe el exportador propio en
    //    FROM CLIP NAME, o un reel que ya es la huella.
    for candidato in [e.clip_name.as_deref(), Some(e.reel.as_str())]
        .into_iter()
        .flatten()
    {
        if assets.contains_key(candidato) {
            return Ok(candidato.to_string());
        }
    }
    // 2. Nombre de archivo (SOURCE FILE, nombre de clip o reel)
    //    contra el nombre del material registrado, con o sin
    //    extensión. Si dos materiales comparten nombre, ambigua.
    let nombres: Vec<&str> = [
        e.source_file.as_deref(),
        e.clip_name.as_deref(),
        Some(e.reel.as_str()),
    ]
    .into_iter()
    .flatten()
    .map(nombre_archivo)
    .collect();
    let mut casas: Vec<&String> = Vec::new();
    for (huella, asset) in assets {
        let archivo = nombre_archivo(&asset.path);
        if nombres
            .iter()
            .any(|n| *n == archivo || sin_extension(n) == sin_extension(archivo))
            && !casas.contains(&huella)
        {
            casas.push(huella);
        }
    }
    match casas.len() {
        1 => Ok(casas[0].clone()),
        0 => Err(format!(
            "reel {} sin material registrado que case (importa primero el material)",
            e.reel
        )),
        _ => Err(format!(
            "reel {} casa con {} materiales de igual nombre; renombra o registra uno solo",
            e.reel,
            casas.len()
        )),
    }
}

struct ClipColocado {
    id: String,
    canal: EdlChannel,
    inicio: i64,
    fin: i64,
    /// Inicio de fuente en muestras y duración, para comprobar los
    /// márgenes que una disolución necesita del material.
    fuente: i64,
    duracion: i64,
    huella: String,
}

/// Prepara la importación de un EDL ya leído. `at` es el fotograma
/// de la secuencia donde empieza el montaje importado (el origen de
/// registro del EDL se normaliza y se nombra). Sin aceptación
/// explícita, cualquier pérdida nombrada aborta sin petición.
pub fn importar(
    v: &View,
    doc: &EdlDocument,
    at: i64,
    aceptar_perdidas: bool,
) -> Result<ImportacionEdl> {
    let seq = &v.document.sequence;
    if doc.fps.reduced() != seq.profile.fps.reduced() {
        return Err(err(format!(
            "el EDL se declaró a {}/{} y la secuencia va a {}/{}: \
             importa en una secuencia de esa tasa, no se remuestrea el montaje en silencio",
            doc.fps.num, doc.fps.den, seq.profile.fps.num, seq.profile.fps.den
        )));
    }
    if at < 0 || at > seq.frames {
        return Err(err("el punto de importación queda fuera de la secuencia"));
    }
    let mut informe: Vec<NotaEdl> = doc
        .report
        .issues
        .iter()
        .map(|i| NotaEdl {
            tipo: nombre_tipo(i.kind).into(),
            evento: i.event,
            linea: i.line,
            detalle: i.detail.clone(),
            perdida: i.kind.is_loss(),
        })
        .collect();
    let nota = |informe: &mut Vec<NotaEdl>,
                tipo: &str,
                e: Option<&EdlEvent>,
                detalle: String,
                perdida: bool| {
        informe.push(NotaEdl {
            tipo: tipo.into(),
            evento: e.map(|e| e.number),
            linea: e.map(|e| e.line),
            detalle,
            perdida,
        });
    };

    // Geometría de disolución con marcador (inverso exacto del
    // exportador propio): el registro del entrante empieza un
    // margen antes del corte y el del saliente acaba un margen
    // antes; los clips del journal quedan contiguos y los márgenes
    // salen del material fuente, como exige el modelo de
    // transiciones. Sin marcador, la geometría es la del registro.
    let mut pre_margen = vec![0i64; doc.events.len()];
    let mut cola_margen = vec![0i64; doc.events.len()];
    for (i, e) in doc.events.iter().enumerate() {
        if let EdlTransition::Dissolve { frames } = e.transition
            && i > 0
            && doc.events[i - 1].is_zero_marker()
            && doc.events[i - 1].record_in == e.record_in
        {
            let margen = (frames / 2) as i64;
            pre_margen[i] = margen;
            if let Some(previo) = (0..i).rev().find(|&j| {
                !doc.events[j].is_zero_marker()
                    && doc.events[j].channels.contains(&EdlChannel::Video)
            }) {
                cola_margen[previo] = margen;
            }
        }
    }
    // Validación previa completa: si algo no puede entrar, no se
    // entrega media timeline (mismo criterio que el lector).
    let mut sin_casa: Vec<String> = Vec::new();
    let mut materiales: BTreeMap<usize, String> = BTreeMap::new();
    for (i, e) in doc.events.iter().enumerate() {
        if e.is_zero_marker() || e.is_black_slug() {
            continue;
        }
        // Con disolución y marcador, el registro incluye el margen
        // de entrada: fuente + margen = registro (inverso del
        // exportador). Sin eso, fuente ≠ registro es velocidad
        // implícita y se abstiene.
        if e.source_frames() + pre_margen[i] as u64 != e.record_frames() {
            return Err(err(format!(
                "evento {} (línea {}): fuente {} fotogramas ≠ registro {} fotogramas; \
                 la velocidad implícita no se aproxima",
                e.number,
                e.line,
                e.source_frames(),
                e.record_frames()
            )));
        }
        match casar_material(v, e) {
            Ok(huella) => {
                materiales.insert(i, huella);
            }
            Err(motivo) => {
                if !sin_casa.contains(&motivo) {
                    sin_casa.push(motivo);
                }
            }
        }
    }
    if !sin_casa.is_empty() {
        return Err(err(sin_casa.join("; ")));
    }
    let origen = doc
        .events
        .iter()
        .filter(|e| !e.is_zero_marker())
        .map(|e| e.record_in)
        .min()
        .ok_or("EDL sin eventos convertibles")?;
    if origen > 0 {
        nota(
            &mut informe,
            "origen_normalizado",
            None,
            format!("origen de registro {origen} fotogramas restado al importar"),
            false,
        );
    }

    // Pistas nuevas por canal, con nombre que no colisiona.
    let mut canales: Vec<EdlChannel> = Vec::new();
    for e in &doc.events {
        if e.is_zero_marker() || e.is_black_slug() {
            continue;
        }
        for ch in &e.channels {
            if !canales.contains(ch) {
                canales.push(*ch);
            }
        }
    }
    canales.sort();
    let mut ops: Vec<Edit> = Vec::new();
    let mut pista_de: BTreeMap<EdlChannel, String> = BTreeMap::new();
    for ch in &canales {
        let base = match ch {
            EdlChannel::Video => format!("EDL-V-{}", v.status.revision),
            EdlChannel::Audio(n) => format!("EDL-A{n}-{}", v.status.revision),
        };
        let mut nombre = base.clone();
        let mut sufijo = 2;
        while seq.tracks.iter().any(|t| t.id == nombre) || pista_de.values().any(|p| p == &nombre) {
            nombre = format!("{base}-{sufijo}");
            sufijo += 1;
        }
        ops.push(match ch {
            EdlChannel::Video => Edit::AddVideoTrack { id: nombre.clone() },
            EdlChannel::Audio(_) => Edit::AddDialogueTrack { id: nombre.clone() },
        });
        pista_de.insert(*ch, nombre);
    }

    let muestras = |fotogramas: u64| -> (i64, bool) {
        // Frontera absoluta a muestras 48 kHz, suelo explícito
        // (misma convención que OutputProfile::samples_at).
        let num = fotogramas as u128 * 48_000 * doc.fps.den as u128;
        let den = doc.fps.num as u128;
        ((num / den) as i64, !num.is_multiple_of(den))
    };
    let mut colocados: Vec<ClipColocado> = Vec::new();
    let mut redondeo_nombrado = false;
    let mut transiciones: Vec<Edit> = Vec::new();

    for (i, e) in doc.events.iter().enumerate() {
        if e.is_zero_marker() {
            // Solo vale absorbido por la disolución entrante
            // siguiente; si no, el lector ya lo nombra y aquí se
            // abstiene: un marcador suelto movería cortes.
            let absorbido = doc.events.get(i + 1).is_some_and(|n| {
                matches!(n.transition, EdlTransition::Dissolve { .. }) && n.record_in == e.record_in
            });
            if !absorbido {
                return Err(err(format!(
                    "evento {} (línea {}): marcador de duración cero sin disolución entrante que lo absorba",
                    e.number, e.line
                )));
            }
            nota(
                &mut informe,
                "marcador_saliente",
                Some(e),
                format!(
                    "marcador saliente del reel {} absorbido por la disolución",
                    e.reel
                ),
                false,
            );
            continue;
        }
        let inicio = at + (e.record_in - origen) as i64;
        let duracion = e.record_frames() as i64;
        if e.is_black_slug() {
            nota(
                &mut informe,
                "negro_como_hueco",
                Some(e),
                format!("slug negro de {duracion} fotogramas como hueco"),
                false,
            );
            continue;
        }
        let huella = materiales[&i].clone();
        let (fuente, redondea) = muestras(e.source_in);
        if redondea && !redondeo_nombrado {
            redondeo_nombrado = true;
            nota(
                &mut informe,
                "redondeo_de_muestra",
                Some(e),
                "inicio de fuente redondeado al suelo de la frontera absoluta a esta tasa".into(),
                true,
            );
        }
        let es_audio_suelto = super::media_ingestion::is_audio(&v.document, &huella)?;
        let tiene_video = e.channels.contains(&EdlChannel::Video);
        let audios: Vec<u8> = e
            .channels
            .iter()
            .filter_map(|ch| match ch {
                EdlChannel::Audio(n) => Some(*n),
                EdlChannel::Video => None,
            })
            .collect();
        let id = format!("edl-{}-{}", v.status.revision, i);
        // Geometría del clip: registro ajustado por los márgenes
        // de disolución con marcador (ver pre_margen/cola_margen).
        let inicio_clip = inicio + pre_margen[i];
        let duracion_clip = duracion - pre_margen[i] + cola_margen[i];
        let fuente_clip = fuente + muestras(pre_margen[i] as u64).0;
        if let EdlTransition::Dissolve { frames } = e.transition {
            let previo = colocados
                .iter()
                .rev()
                .find(|c| c.canal == EdlChannel::Video)
                .map(|c| (c.id.clone(), c.fin, c.fuente, c.duracion, c.huella.clone()));
            // Márgenes que el modelo de transiciones toma del
            // material: cabeza del entrante y cola del saliente.
            let spec = douno_linear_render::dissolve::Spec {
                duration: frames,
                ..Default::default()
            };
            let (cola, cabeza) = spec.handles();
            let disponible_previo = previo.as_ref().and_then(|(_, _, f, d, h)| {
                seq.assets
                    .get(h)
                    .and_then(|a| a.available_samples)
                    .map(|total| total - (f + muestras(*d as u64).0))
            });
            let margenes_ok = fuente_clip >= muestras(cabeza).0
                && disponible_previo.is_some_and(|resto| resto >= muestras(cola).0);
            match previo {
                Some((id_previo, fin_previo, ..))
                    if tiene_video
                        && frames > 0
                        && (frames as i64) <= duracion_clip
                        && fin_previo == inicio_clip
                        && margenes_ok =>
                {
                    nota(
                        &mut informe,
                        "disolucion_conservada",
                        Some(e),
                        format!(
                            "disolución de {frames} fotogramas conservada como transición \
                             centrada en el corte; la curva no viaja en CMX y se aplica la suave propia"
                        ),
                        false,
                    );
                    transiciones.push(Edit::SetTransition {
                        a: id_previo,
                        b: id.clone(),
                        spec: Some(spec),
                        morph: None,
                    });
                }
                Some((_, fin_previo, ..))
                    if tiene_video && fin_previo == inicio_clip && !margenes_ok =>
                {
                    nota(
                        &mut informe,
                        "disolucion_como_corte",
                        Some(e),
                        format!(
                            "disolución de {frames} fotogramas queda como corte: \
                             falta material fuente de margen a un lado del corte"
                        ),
                        true,
                    );
                }
                _ => nota(
                    &mut informe,
                    "disolucion_como_corte",
                    Some(e),
                    format!(
                        "disolución de {frames} fotogramas queda como corte: \
                         sin clip de vídeo anterior contiguo o más larga que el clip"
                    ),
                    true,
                ),
            }
        }
        match &e.transition {
            EdlTransition::Cut | EdlTransition::Dissolve { .. } => {}
            EdlTransition::Wipe { pattern, frames } => nota(
                &mut informe,
                "wipe_como_corte",
                Some(e),
                format!("wipe {pattern} de {frames} fotogramas queda como corte"),
                true,
            ),
            EdlTransition::Key { frames } => nota(
                &mut informe,
                "key_como_corte",
                Some(e),
                format!("key de {frames} fotogramas queda como corte"),
                true,
            ),
            EdlTransition::Other { token, .. } => nota(
                &mut informe,
                "transicion_desconocida",
                Some(e),
                format!("transición «{token}» queda como corte"),
                true,
            ),
        }
        if duracion_clip <= 0 {
            return Err(err(format!(
                "evento {} (línea {}): la disolución consume el clip entero",
                e.number, e.line
            )));
        }
        if tiene_video {
            if es_audio_suelto {
                return Err(err(format!(
                    "evento {} (línea {}): el reel {} casa con un material solo de audio \
                     pero el evento pide vídeo",
                    e.number, e.line, e.reel
                )));
            }
            let dialogo = match audios.as_slice() {
                [] => None,
                [n] => Some(pista_de[&EdlChannel::Audio(*n)].clone()),
                [n, resto @ ..] => {
                    nota(
                        &mut informe,
                        "canal_sin_equivalente",
                        Some(e),
                        format!(
                            "canales de audio {} quedan fuera: un clip enlaza un solo diálogo",
                            resto
                                .iter()
                                .map(|r| format!("A{r}"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        true,
                    );
                    Some(pista_de[&EdlChannel::Audio(*n)].clone())
                }
            };
            ops.push(Edit::InsertMedia {
                id: id.clone(),
                asset: huella.clone(),
                video_track: pista_de[&EdlChannel::Video].clone(),
                dialogue_track: dialogo,
                start_frame: inicio_clip,
                frames: duracion_clip,
                source_start: fuente_clip,
            });
            colocados.push(ClipColocado {
                id,
                canal: EdlChannel::Video,
                inicio: inicio_clip,
                fin: inicio_clip + duracion_clip,
                fuente: fuente_clip,
                duracion: duracion_clip,
                huella: huella.clone(),
            });
        } else if es_audio_suelto {
            for n in &audios {
                let id_audio = if audios.len() == 1 {
                    id.clone()
                } else {
                    format!("{id}-a{n}")
                };
                ops.push(Edit::InsertAudio {
                    id: id_audio.clone(),
                    asset: huella.clone(),
                    track: pista_de[&EdlChannel::Audio(*n)].clone(),
                    start_frame: inicio_clip,
                    frames: duracion_clip,
                    source_start: fuente_clip,
                });
                colocados.push(ClipColocado {
                    id: id_audio,
                    canal: EdlChannel::Audio(*n),
                    inicio: inicio_clip,
                    fin: inicio_clip + duracion_clip,
                    fuente: fuente_clip,
                    duracion: duracion_clip,
                    huella: huella.clone(),
                });
            }
        } else {
            nota(
                &mut informe,
                "canal_sin_equivalente",
                Some(e),
                format!(
                    "evento solo de audio del reel {} queda fuera: el material registrado \
                     es de vídeo y su sonido solo entra enlazado a su imagen",
                    e.reel
                ),
                true,
            );
        }
    }
    // Solapes por canal: abstención, nunca reordenar en silencio.
    for ch in &canales {
        let mut en_canal: Vec<&ClipColocado> =
            colocados.iter().filter(|c| c.canal == *ch).collect();
        en_canal.sort_by_key(|c| c.inicio);
        for par in en_canal.windows(2) {
            if par[1].inicio < par[0].fin {
                return Err(err(format!(
                    "solape en el canal {ch:?}: un clip empieza en {} antes de que acabe el anterior en {}",
                    par[1].inicio, par[0].fin
                )));
            }
        }
    }
    if colocados.is_empty() {
        return Err(err(
            "EDL sin clips importables (solo negros o canales sin equivalente)",
        ));
    }
    // Las transiciones van tras los clips que enlazan; el orden de
    // inserción por pista ya es el de registro, que es lo que
    // SetTransition exige (vecinos en la pista).
    ops.extend(transiciones);
    if ops.len() > 64 {
        return Err(err(format!(
            "la importación pide {} operaciones y una transacción del journal admite 64: \
             importa el EDL por tramos",
            ops.len()
        )));
    }
    let importacion = ImportacionEdl {
        operaciones: ops.len(),
        accion: Action::Edit { ops },
        titulo: doc.title.clone(),
        fps: [doc.fps.num, doc.fps.den],
        eventos: doc.events.len(),
        informe,
    };
    if !aceptar_perdidas && !importacion.es_sin_perdida() {
        let detalle: Vec<String> = importacion
            .perdidas()
            .map(|n| format!("evento {}: {}", n.evento.unwrap_or(0), n.detalle))
            .collect();
        return Err(err(format!(
            "importación con pérdidas no aceptadas ({}): {}",
            detalle.len(),
            detalle.join("; ")
        )));
    }
    // La acción debe aplicar entera sobre el documento actual; si
    // no, se abstiene aquí y no a mitad del commit.
    commands::apply(
        &v.document,
        match &importacion.accion {
            Action::Edit { ops } => ops,
            _ => unreachable!(),
        },
    )?;
    Ok(importacion)
}

/// Lee un archivo EDL (acotado por el lector) y prepara su
/// importación a la tasa declarada por quien importa.
pub fn leer(
    v: &View,
    path: &Path,
    fps: Rational,
    at: i64,
    aceptar_perdidas: bool,
) -> Result<ImportacionEdl> {
    let mut buf = Vec::new();
    File::open(path)?
        .take(douno_timeline::edl::MAX_EDL_BYTES as u64 + 1)
        .read_to_end(&mut buf)?;
    let doc = parse_edl_bytes(&buf, fps).map_err(|e| err(e.to_string()))?;
    importar(v, &doc, at, aceptar_perdidas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vista_con_material() -> (PathBuf, View, String) {
        // Journal real con un material de vídeo registrado a mano
        // en el documento base (sin medios externos): la huella es
        // la clave del asset, como en el exportador propio.
        let dir = std::env::temp_dir().join(format!(
            "edit-edl-import-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("journal");
        commands::create(&journal, "test").unwrap();
        let huella = "a".repeat(64);
        // Registrar el asset vía RegisterMedia exige medios reales;
        // para la prueba de superficie basta el documento con el
        // asset ya presente, como tras una ingesta.
        let mut v = commands::view(&journal).unwrap();
        v.document.sequence.assets.insert(
            huella.clone(),
            douno_core::project_v2::Asset {
                path: "/material/plano_a.mov".into(),
                audio: true,
                available_samples: Some(48_000 * 600),
            },
        );
        (dir, v, huella)
    }

    #[test]
    fn cortes_y_disonucion_entran_al_journal_con_informe() {
        let (dir, v, huella) = vista_con_material();
        let edl = format!(
            "TITLE: CORTE\r\nFCM: NON-DROP FRAME\r\n\r\n\
             001  R0000001 V     C        00:00:10:00 00:00:13:15 01:00:00:00 01:00:03:15\r\n\
             * FROM CLIP NAME: {huella}\r\n\
             002  R0000001 V     C        00:00:13:15 00:00:13:15 01:00:03:15 01:00:03:15\r\n\
             003  R0000001 V     D 030   00:00:19:15 00:00:23:15 01:00:03:15 01:00:08:00\r\n\
             * FROM CLIP NAME: {huella}\r\n"
        );
        // Secuencia "test" va a 30 fps.
        let doc = parse_edl_bytes(edl.as_bytes(), Rational::FPS_30).unwrap();
        let imp = importar(&v, &doc, 0, false).unwrap();
        assert!(imp.es_sin_perdida(), "{:?}", imp.informe);
        let Action::Edit { ops } = &imp.accion else {
            panic!("acción de edición")
        };
        // Pista nueva + 2 clips + transición.
        assert_eq!(ops.len(), 4);
        assert!(matches!(ops[3], Edit::SetTransition { .. }));
        // Geometría inversa del exportador: clips contiguos
        // 0..120 y 120..240, márgenes del material fuente.
        let geometria: Vec<(i64, i64)> = ops
            .iter()
            .filter_map(|op| match op {
                Edit::InsertMedia {
                    start_frame,
                    frames,
                    ..
                } => Some((*start_frame, *frames)),
                _ => None,
            })
            .collect();
        assert_eq!(geometria, [(0, 120), (120, 120)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn perdidas_sin_aceptar_abstienen_y_aceptadas_se_nombran() {
        let (dir, v, huella) = vista_con_material();
        let edl = format!(
            "TITLE: WIPE\r\nFCM: NON-DROP FRAME\r\n\r\n\
             001  R0000001 V     C        00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\r\n\
             * FROM CLIP NAME: {huella}\r\n\
             002  R0000001 V     W001 015 00:00:02:00 00:00:04:00 00:00:02:00 00:00:04:00\r\n\
             * FROM CLIP NAME: {huella}\r\n"
        );
        let doc = parse_edl_bytes(edl.as_bytes(), Rational::FPS_30).unwrap();
        let err = importar(&v, &doc, 0, false).unwrap_err().to_string();
        assert!(err.contains("wipe"), "{err}");
        let imp = importar(&v, &doc, 0, true).unwrap();
        assert_eq!(imp.perdidas().count(), 1);
        assert_eq!(imp.perdidas().next().unwrap().tipo, "wipe_como_corte");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reel_sin_material_y_tasa_distinta_abstienen_nombrando() {
        let (dir, v, _huella) = vista_con_material();
        let edl = "TITLE: X\r\nFCM: NON-DROP FRAME\r\n\r\n\
                   001  OTROREEL V     C        00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\r\n";
        let doc = parse_edl_bytes(edl.as_bytes(), Rational::FPS_30).unwrap();
        let err = importar(&v, &doc, 0, true).unwrap_err().to_string();
        assert!(err.contains("OTROREEL"), "{err}");
        let doc25 = parse_edl_bytes(edl.as_bytes(), Rational::FPS_25).unwrap();
        let err = importar(&v, &doc25, 0, true).unwrap_err().to_string();
        assert!(err.contains("25/1"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
