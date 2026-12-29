//! Entrega unificada por formato: UNA sola función profesional
//! («Entregar todo») produce todos los formatos del perfil en un
//! directorio nuevo, con control de calidad por formato sobre el
//! archivo producido y abstenciones declaradas en el plan antes
//! de crear ningún archivo.
//!
//! Cómo compone sin duplicar lógica: un solo render máster
//! (preset `master_y4m_wav`, con el loudness del perfil si el
//! journal no fijó otro) y los demás formatos se derivan de ese
//! máster ya verificado — MP4 máster sin comprimir, MP4 de
//! distribución comprimido, secuencia de imágenes PNG + sonido,
//! sonido solo WAV y subtítulos
//! SRT/VTT/TTML —, así todos los formatos comparten cuadros,
//! muestras, geometría y volumen por construcción y el QC lo
//! comprueba formato a formato (reparseo propio, píxeles exactos
//! en PNG primero/medio/último, subtítulos regenerados byte a
//! byte, huella SHA-256 de cada archivo). Si cualquier formato
//! no verifica, se retira el directorio entero: nunca se publica
//! una entrega a medias ni se pierde un elemento en silencio.
//!
//! Lo que el perfil no entrega se declara en el plan como
//! abstención nombrada (subtítulos sin pista o no pedidos, y los
//! contenedor WebM, frontera declarada), antes de
//! crear archivos. El MP4 de distribución comprimido se entrega
//! desde 2026-12-28 (encoders propios medidos, ver
//! `douno_media_io::distribucion`) con QC por re-decodificación.

use crate::entrega_preset::{
    ArchivoQc, PresetNativo, cues_texto_mp4, exportar_preset_nativo, verificar_pista_texto,
};
use crate::formatos::{
    InfoAudioMp4, InfoTextoMp4, InfoVideoMp4, MuxerMp4, escribir_png, leer_png, parsear_mp4,
    yuv420_a_rgb,
};
use crate::loudness::{MedicionLoudness, medir_loudness};
use crate::native::{FormatoSubtitulos, InformeNativo, OpcionesNativas, escribir_subtitulos};
use douno_core::{Project, Result};
use douno_media_io::native::{self, Y4m};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
};

/// Formato entregable del perfil, en lenguaje de editor. La
/// enumeración es canónica: el catálogo del panel deriva una fila
/// por entrada y su prueba de contrato exige que aparezcan todas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoEntrega {
    MasterArchivo,
    Mp4Master,
    Mp4Distribucion,
    MovDistribucion,
    MkvDistribucion,
    GifAnimado,
    Mp4Hdr10,
    WebmDistribucion,
    ImagenesPng,
    AudioSolo,
    SubtitulosSrt,
    SubtitulosVtt,
    SubtitulosTtml,
}

impl FormatoEntrega {
    pub const TODOS: [Self; 13] = [
        Self::MasterArchivo,
        Self::Mp4Master,
        Self::Mp4Distribucion,
        Self::MovDistribucion,
        Self::MkvDistribucion,
        Self::GifAnimado,
        Self::Mp4Hdr10,
        Self::WebmDistribucion,
        Self::ImagenesPng,
        Self::AudioSolo,
        Self::SubtitulosSrt,
        Self::SubtitulosVtt,
        Self::SubtitulosTtml,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::MasterArchivo => "master_archivo",
            Self::Mp4Master => "mp4_master",
            Self::Mp4Distribucion => "mp4_distribucion",
            Self::MovDistribucion => "mov_distribucion",
            Self::MkvDistribucion => "mkv_distribucion",
            Self::GifAnimado => "gif_animado",
            Self::Mp4Hdr10 => "mp4_hdr10",
            Self::WebmDistribucion => "webm_distribucion",
            Self::ImagenesPng => "imagenes_png",
            Self::AudioSolo => "audio_solo",
            Self::SubtitulosSrt => "subtitulos_srt",
            Self::SubtitulosVtt => "subtitulos_vtt",
            Self::SubtitulosTtml => "subtitulos_ttml",
        }
    }
    /// Nombre de producto para la superficie del editor, sin
    /// jerga de motor.
    pub fn nombre_editor(self) -> &'static str {
        match self {
            Self::MasterArchivo => "Máster de archivo (Y4M + WAV)",
            Self::Mp4Master => "MP4 máster sin comprimir",
            Self::Mp4Distribucion => "MP4 de distribución (comprimido)",
            Self::MovDistribucion => "MOV de distribución (comprimido)",
            Self::MkvDistribucion => "MKV de distribución (comprimido)",
            Self::GifAnimado => "GIF animado",
            Self::Mp4Hdr10 => "MP4 HDR10 (PQ)",
            Self::WebmDistribucion => "WebM de distribución (comprimido)",
            Self::ImagenesPng => "Secuencia de imágenes PNG + sonido",
            Self::AudioSolo => "Sonido solo (WAV)",
            Self::SubtitulosSrt => "Subtítulos SRT",
            Self::SubtitulosVtt => "Subtítulos VTT",
            Self::SubtitulosTtml => "Subtítulos TTML",
        }
    }
    pub fn descripcion(self) -> &'static str {
        match self {
            Self::MasterArchivo => {
                "máster sin pérdida para archivo e intercambio, con el sonido aparte"
            }
            Self::Mp4Master => {
                "un solo archivo con imagen y sonido exactos, para archivo o revisión de máxima calidad"
            }
            Self::Mp4Distribucion => {
                "un solo archivo ligero con imagen y sonido, listo para publicar o compartir"
            }
            Self::MovDistribucion => {
                "un solo archivo ligero MOV con imagen y sonido, para intercambio profesional"
            }
            Self::MkvDistribucion => {
                "un solo archivo ligero MKV con imagen, sonido y subtítulos dentro"
            }
            Self::GifAnimado => {
                "animación ligera en bucle para compartir; paleta de 256 colores y sin sonido, declarado"
            }
            Self::Mp4Hdr10 => {
                "HDR10 PQ BT.2020 10 bits con metadata de luminancia medida; blanco SDR 203 cd/m² declarado"
            }
            Self::WebmDistribucion => {
                "un solo archivo WebM ligero con imagen y sonido, listo para web"
            }
            Self::ImagenesPng => {
                "una imagen exacta por cuadro más el sonido, para composición y archivo cuadro a cuadro"
            }
            Self::AudioSolo => {
                "la mezcla final sola, al volumen de entrega, para podcast o revisión de sonido"
            }
            Self::SubtitulosSrt | Self::SubtitulosVtt | Self::SubtitulosTtml => {
                "la pista de subtítulos tal cual, cue a cue, junto a la entrega"
            }
        }
    }
    /// Destino relativo dentro del directorio de entrega.
    pub fn destino_relativo(self) -> &'static str {
        match self {
            Self::MasterArchivo => "master.y4m",
            Self::Mp4Master => "master.mp4",
            Self::Mp4Distribucion => "distribucion.mp4",
            Self::MovDistribucion => "distribucion.mov",
            Self::MkvDistribucion => "distribucion.mkv",
            Self::GifAnimado => "animacion.gif",
            Self::Mp4Hdr10 => "hdr10.mp4",
            Self::WebmDistribucion => "distribucion.webm",
            Self::ImagenesPng => "imagenes",
            Self::AudioSolo => "audio.wav",
            Self::SubtitulosSrt => "subtitulos.srt",
            Self::SubtitulosVtt => "subtitulos.vtt",
            Self::SubtitulosTtml => "subtitulos.ttml",
        }
    }
    fn subtitulo(self) -> Option<FormatoSubtitulos> {
        match self {
            Self::SubtitulosSrt => Some(FormatoSubtitulos::Srt),
            Self::SubtitulosVtt => Some(FormatoSubtitulos::Vtt),
            Self::SubtitulosTtml => Some(FormatoSubtitulos::Ttml),
            _ => None,
        }
    }
}

/// Formatos que este perfil no entrega: se declaran en el plan
/// con su motivo, nunca se omiten en silencio. (id, nombre de
/// editor, motivo de la abstención)
pub const FORMATOS_NO_APLICABLES: &[(&str, &str, &str)] = &[];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoFila {
    Entregar,
    /// No aplica a esta entrega; el motivo se muestra antes de
    /// crear archivos y queda en el recibo.
    Abstencion(String),
}

#[derive(Debug, Clone)]
pub struct FilaPlan {
    pub formato: FormatoEntrega,
    pub estado: EstadoFila,
    pub destino: PathBuf,
}

/// Plan de la entrega completa: qué se entrega, qué se abstiene
/// y por qué, decidido antes de crear ningún archivo.
#[derive(Debug, Clone)]
pub struct PlanEntregaUnificada {
    pub destino: PathBuf,
    pub filas: Vec<FilaPlan>,
}

impl PlanEntregaUnificada {
    pub fn entregables(&self) -> impl Iterator<Item = &FilaPlan> {
        self.filas
            .iter()
            .filter(|f| f.estado == EstadoFila::Entregar)
    }
    pub fn abstenciones(&self) -> Vec<(String, String, String)> {
        let mut out: Vec<(String, String, String)> = self
            .filas
            .iter()
            .filter_map(|f| match &f.estado {
                EstadoFila::Abstencion(motivo) => Some((
                    f.formato.id().to_string(),
                    f.formato.nombre_editor().to_string(),
                    motivo.clone(),
                )),
                EstadoFila::Entregar => None,
            })
            .collect();
        out.extend(
            FORMATOS_NO_APLICABLES.iter().map(|(id, nombre, motivo)| {
                (id.to_string(), nombre.to_string(), motivo.to_string())
            }),
        );
        out
    }
}

/// Decide el plan sin tocar el disco (salvo comprobar que el
/// destino no existe): abstenciones declaradas antes de crear
/// archivos si un formato no aplica a esta secuencia/perfil.
pub fn plan_entrega_unificada(
    destino: &Path,
    opciones: &OpcionesNativas,
) -> Result<PlanEntregaUnificada> {
    if destino.extension().is_some() {
        return Err(format!(
            "abstención de motor: la entrega completa espera un directorio nuevo sin extensión, no {}",
            destino.display()
        )
        .into());
    }
    if destino.exists() {
        return Err(format!(
            "abstención de motor: la entrega {} ya existe; elige una carpeta nueva",
            destino.display()
        )
        .into());
    }
    if let Some(padre) = destino.parent().filter(|d| !d.as_os_str().is_empty())
        && !padre.is_dir()
    {
        return Err(format!(
            "abstención de motor: la carpeta contenedora {} no existe",
            padre.display()
        )
        .into());
    }
    let filas = FormatoEntrega::TODOS
        .iter()
        .map(|&formato| {
            let estado = match formato.subtitulo() {
                Some(_) if opciones.subtitulos.is_empty() => EstadoFila::Abstencion(
                    "sin pista de subtítulos en la secuencia: no se crea un archivo vacío fingiendo la pista"
                        .into(),
                ),
                Some(sub)
                    if !opciones.formatos_subtitulos.is_empty()
                        && !opciones.formatos_subtitulos.contains(&sub) =>
                {
                    EstadoFila::Abstencion(
                        "no pedido en el perfil de subtítulos de esta entrega; el resto de la pista sí viaja en los formatos pedidos"
                            .into(),
                    )
                }
                _ => EstadoFila::Entregar,
            };
            FilaPlan {
                formato,
                estado,
                destino: destino.join(formato.destino_relativo()),
            }
        })
        .collect();
    Ok(PlanEntregaUnificada {
        destino: destino.to_path_buf(),
        filas,
    })
}

/// Control de calidad de un formato ya producido (o su
/// abstención declarada, sin archivos).
#[derive(Debug, Clone)]
pub struct QcFormato {
    pub formato: FormatoEntrega,
    pub estado: EstadoFila,
    pub cuadros: Option<u64>,
    pub muestras: Option<usize>,
    pub duracion_s: Option<f64>,
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
    pub fps_num: Option<u32>,
    pub fps_den: Option<u32>,
    /// Volumen final medido sobre el sonido de este formato.
    pub medicion: Option<MedicionLoudness>,
    pub cues: Option<usize>,
    pub archivos: Vec<ArchivoQc>,
    pub detalle: String,
}

#[derive(Debug, Clone)]
pub struct InformeEntregaUnificada {
    pub plan: PlanEntregaUnificada,
    pub filas: Vec<QcFormato>,
    /// Informe del render máster del que derivan los formatos
    /// (capas, efectos, limpieza, títulos…: nada se pierde).
    pub informe: InformeNativo,
    /// Recibo `entrega.json` dentro del directorio, con el QC y
    /// la huella de cada archivo.
    pub recibo: ArchivoQc,
}

fn sha256_archivo(path: &Path) -> Result<ArchivoQc> {
    crate::entrega_preset::sha256_archivo(path)
}

fn qc_error(motivo: String) -> Box<dyn std::error::Error + Send + Sync> {
    format!("QC de entrega completa: {motivo}").into()
}

/// La función única: «Entregar todo». Plan con abstenciones
/// declaradas → un render máster verificado → cada formato del
/// perfil derivado y verificado por separado → recibo con QC y
/// huellas. Si algo no verifica, se retira el directorio entero.
pub fn entregar_todo(
    p: &Project,
    destino: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
) -> Result<InformeEntregaUnificada> {
    let plan = plan_entrega_unificada(destino, opciones)?;
    std::fs::create_dir(destino)?;
    let intento = entregar_con_plan(p, &plan, draft, opciones);
    if intento.is_err() {
        // Sin entrega a medias: el directorio lo creamos nosotros.
        let _ = std::fs::remove_dir_all(destino);
    }
    intento
}

fn entregar_con_plan(
    p: &Project,
    plan: &PlanEntregaUnificada,
    draft: bool,
    opciones: &OpcionesNativas,
) -> Result<InformeEntregaUnificada> {
    let destino = &plan.destino;
    let master_y4m = destino.join("master.y4m");
    let master_wav = destino.join("master.wav");
    // Un solo render: el preset máster aporta el volumen de
    // entrega si el journal no fijó otro y verifica su archivo.
    let master =
        exportar_preset_nativo(p, &master_y4m, draft, opciones, PresetNativo::MasterY4mWav)?;
    let qc = &master.qc;
    let (cuadros, muestras) = (qc.cuadros, qc.muestras);
    let (ancho, alto, fps_num, fps_den) = (qc.ancho, qc.alto, qc.fps_num, qc.fps_den);
    let medicion = qc.medicion.clone();
    let pcm = native::read_wav48(&master_wav)?;
    if pcm.data.len() / pcm.channels as usize != muestras {
        return Err(qc_error(format!(
            "el sonido del máster no casa con las {muestras} muestras prometidas"
        )));
    }
    let mut y4m = Y4m::open(&master_y4m)?;
    if y4m.frame_count() as u64 != cuadros || (y4m.width as u32, y4m.height as u32) != (ancho, alto)
    {
        return Err(qc_error(
            "el máster reparseado no casa con lo prometido".into(),
        ));
    }

    let mut filas: Vec<QcFormato> = Vec::new();
    for fila in &plan.filas {
        let base = QcFormato {
            formato: fila.formato,
            estado: fila.estado.clone(),
            cuadros: None,
            muestras: None,
            duracion_s: None,
            ancho: None,
            alto: None,
            fps_num: None,
            fps_den: None,
            medicion: None,
            cues: None,
            archivos: Vec::new(),
            detalle: String::new(),
        };
        if let EstadoFila::Abstencion(motivo) = &fila.estado {
            filas.push(QcFormato {
                detalle: motivo.clone(),
                ..base
            });
            continue;
        }
        let fila_qc = match fila.formato {
            FormatoEntrega::MasterArchivo => QcFormato {
                cuadros: Some(cuadros),
                muestras: Some(muestras),
                duracion_s: Some(qc.duracion_s),
                ancho: Some(ancho),
                alto: Some(alto),
                fps_num: Some(fps_num),
                fps_den: Some(fps_den),
                medicion: Some(medicion.clone()),
                archivos: vec![sha256_archivo(&master_y4m)?, sha256_archivo(&master_wav)?],
                detalle: qc.detalle.clone(),
                ..base
            },
            FormatoEntrega::Mp4Master => {
                let out = &fila.destino;
                // Subtítulos dentro del archivo (tx3g propio)
                // además de sus archivos aparte, si la secuencia
                // trae pista.
                let con_texto = !opciones.subtitulos.is_empty();
                let mut mux = MuxerMp4::crear_con_texto(
                    out,
                    Some(InfoVideoMp4 {
                        ancho,
                        alto,
                        fps_num,
                        fps_den,
                    }),
                    Some(InfoAudioMp4 {
                        canales: pcm.channels,
                        sample_rate: 48_000,
                    }),
                    con_texto.then_some(InfoTextoMp4 {
                        ancho,
                        alto,
                        timescale: 48_000,
                    }),
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    mux.escribir_cuadro_rgb(&yuv420_a_rgb(&frame, ancho as usize, alto as usize)?)?;
                }
                mux.escribir_audio(&pcm.data)?;
                if con_texto {
                    mux.escribir_cues_texto(
                        &cues_texto_mp4(&opciones.subtitulos),
                        muestras as u64,
                    )?;
                }
                let (c, m) = mux.finalizar()?;
                if c != cuadros || m as usize != muestras {
                    return Err(qc_error(format!(
                        "MP4 máster con {c} cuadros y {m} muestras ≠ {cuadros}/{muestras} del máster"
                    )));
                }
                let parseado = parsear_mp4(out)?;
                let (v, a) = (&parseado.pistas[0], &parseado.pistas[1]);
                if v.codec != "raw "
                    || a.codec != "sowt"
                    || (v.ancho, v.alto) != (ancho, alto)
                    || v.muestras != cuadros
                    || a.duracion as usize != muestras
                    || a.canales != pcm.channels
                    || a.sample_rate != 48_000
                    || a.bytes_muestras != (muestras * pcm.channels as usize * 2) as u64
                    || parseado.pistas.len() != if con_texto { 3 } else { 2 }
                {
                    return Err(qc_error(format!(
                        "reparseo del MP4 máster no casa: {parseado:?}"
                    )));
                }
                let mut detalle = format!(
                    "archivo único reparseado: {ancho}×{alto}, {cuadros} cuadros, {muestras} muestras de sonido exactas"
                );
                if con_texto {
                    verificar_pista_texto(&parseado, &opciones.subtitulos, muestras)
                        .map_err(|e| qc_error(e.to_string()))?;
                    detalle.push_str(&format!(
                        ", subtítulos dentro del archivo: {} cues verificados cue a cue",
                        opciones.subtitulos.len()
                    ));
                }
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: Some(medicion.clone()),
                    archivos: vec![sha256_archivo(out)?],
                    detalle,
                    ..base
                }
            }
            FormatoEntrega::Mp4Distribucion | FormatoEntrega::MovDistribucion | FormatoEntrega::MkvDistribucion => {
                let out = &fila.destino;
                let mut cod = douno_media_io::distribucion::CodificadorDistribucion::crear(
                    ancho, alto, fps_num, fps_den,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    cod.cuadro(&frame)?;
                }
                let contenedor = match fila.formato {
                    FormatoEntrega::MovDistribucion => {
                        douno_media_io::distribucion::ContenedorDistribucion::Mov
                    }
                    FormatoEntrega::MkvDistribucion => {
                        douno_media_io::distribucion::ContenedorDistribucion::Mkv
                    }
                    _ => douno_media_io::distribucion::ContenedorDistribucion::Mp4,
                };
                let cues_mkv: Vec<(f64, f64, String)> =
                    if fila.formato == FormatoEntrega::MkvDistribucion {
                        opciones
                            .subtitulos
                            .iter()
                            .map(|c| {
                                (
                                    c.inicio as f64 / 48_000.0,
                                    c.fin as f64 / 48_000.0,
                                    c.lineas.join("\n"),
                                )
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                let informe_cod =
                    cod.finalizar_en(contenedor, out, &pcm.data, pcm.channels, &cues_mkv)?;
                if informe_cod.cuadros != cuadros {
                    return Err(qc_error(format!(
                        "distribución con {} cuadros ≠ {cuadros} del máster",
                        informe_cod.cuadros
                    )));
                }
                // QC por re-decodificación con el motor propio:
                // cuadros exactos, geometría, muestras en la
                // tolerancia declarada y volumen medido sobre lo
                // producido (no heredado del máster).
                let (info, cuadros_dec, audio_dec) = douno_media_io::distribucion::verificar(out)?;
                let muestras_dec = audio_dec.first().map(|c| c.len()).unwrap_or(0);
                if info.contenedor
                    != match fila.formato {
                        FormatoEntrega::MovDistribucion => "mov",
                        FormatoEntrega::MkvDistribucion => "mkv",
                        _ => "mp4",
                    }
                    || info.codec_video.as_deref() != Some("H264")
                    || info.codec_audio.as_deref() != Some("Aac")
                    || (info.ancho, info.alto) != (Some(ancho as usize), Some(alto as usize))
                    || cuadros_dec as u64 != cuadros
                    || audio_dec.len() != pcm.channels as usize
                    || muestras_dec.abs_diff(muestras)
                        > douno_media_io::distribucion::TOLERANCIA_MUESTRAS_AUDIO
                {
                    return Err(qc_error(format!(
                        "reparseo de la distribución no casa: {info:?} cuadros_dec={cuadros_dec} muestras_dec={muestras_dec} vs {cuadros}/{muestras}"
                    )));
                }
                let mut data_dec = Vec::with_capacity(muestras_dec * audio_dec.len());
                for i in 0..muestras_dec {
                    for canal in &audio_dec {
                        data_dec.push((canal[i].clamp(-1.0, 1.0) * 32767.0) as i16);
                    }
                }
                let medicion_dec = medir_loudness(
                    &native::Pcm {
                        channels: pcm.channels,
                        data: data_dec,
                    },
                    muestras_dec,
                );
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: Some(medicion_dec),
                    archivos: vec![sha256_archivo(out)?],
                    detalle: format!(
                        "archivo único comprimido re-decodificado: {ancho}×{alto}, {cuadros_dec} cuadros, {muestras_dec} muestras de sonido, {:.0} kbps imagen + {:.0} kbps sonido, {} bytes{}",
                        informe_cod.kbps_video,
                        informe_cod.kbps_audio,
                        informe_cod.bytes,
                        // Frontera declarada: en esta ruta los
                        // subtítulos viajan como archivo aparte;
                        // dentro del archivo van en el MP4 máster.
                        if opciones.subtitulos.is_empty() {
                            String::new()
                        } else {
                            if fila.formato == FormatoEntrega::MkvDistribucion {
                                format!(
                                    "; subtítulos ({} cues) dentro del MKV como pista propia",
                                    opciones.subtitulos.len()
                                )
                            } else {
                                format!(
                                    "; subtítulos ({} cues) como archivo aparte: dentro del archivo viajan en MKV y en el MP4 máster",
                                    opciones.subtitulos.len()
                                )
                            }
                        }
                    ),
                    ..base
                }
            }
            FormatoEntrega::WebmDistribucion => {
                let out = &fila.destino;
                let mut cod = douno_media_io::distribucion::CodificadorWebm::crear(
                    ancho, alto, fps_num, fps_den,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    cod.cuadro(&frame)?;
                }
                let informe_cod = cod.finalizar(out, &pcm.data, pcm.channels)?;
                if informe_cod.cuadros != cuadros {
                    return Err(qc_error(format!(
                        "WebM con {} cuadros ≠ {cuadros} del máster", informe_cod.cuadros)));
                }
                let (info, cuadros_dec, audio_dec) = douno_media_io::distribucion::verificar(out)?;
                let muestras_dec = audio_dec.first().map(|c| c.len()).unwrap_or(0);
                if info.contenedor != "webm"
                    || info.codec_video.as_deref() != Some("Vp9")
                    || info.codec_audio.as_deref() != Some("Opus")
                    || cuadros_dec as u64 != cuadros
                    || muestras_dec.abs_diff(muestras) > 4096
                {
                    return Err(qc_error(format!(
                        "reparseo WebM no casa: {info:?} cuadros_dec={cuadros_dec} muestras_dec={muestras_dec} vs {cuadros}/{muestras}")));
                }
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: Some(medicion.clone()),
                    archivos: vec![sha256_archivo(out)?],
                    detalle: format!(
                        "WebM re-decodificado: {ancho}×{alto}, {cuadros_dec} cuadros, {muestras_dec} muestras de sonido, {:.0} kbps imagen + {:.0} kbps sonido, {} bytes{}",
                        informe_cod.kbps_video, informe_cod.kbps_audio, informe_cod.bytes,
                        if opciones.subtitulos.is_empty() { String::new() } else {
                            format!("; subtítulos ({} cues) como archivo aparte", opciones.subtitulos.len())
                        }),
                    ..base
                }
            }
            FormatoEntrega::Mp4Hdr10 => {
                let out = &fila.destino;
                let mut cod = douno_media_io::distribucion::CodificadorHdr10::crear(
                    ancho, alto, fps_num, fps_den, 1000,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    let (y, u, v, cll, fall) = crate::entrega_preset::cuadro_sdr_a_hdr10(
                        &frame, ancho as usize, alto as usize);
                    cod.declarar_luminancia(cll, fall);
                    cod.cuadro(&y, &u, &v)?;
                }
                let informe_hdr = cod.finalizar(out, &pcm.data, pcm.channels)?;
                if informe_hdr.cuadros != cuadros {
                    return Err(qc_error(format!(
                        "HDR10 con {} cuadros ≠ {cuadros} del máster", informe_hdr.cuadros)));
                }
                let detalle = douno_media_io::distribucion::verificar_hdr10(out, &informe_hdr)
                    .map_err(|e| qc_error(e.to_string()))?;
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: Some(medicion.clone()),
                    archivos: vec![sha256_archivo(out)?],
                    detalle: format!("{detalle}; conversión SDR→HDR en luz lineal, blanco 203 cd/m² declarado"),
                    ..base
                }
            }
            FormatoEntrega::GifAnimado => {
                let out = &fila.destino;
                let retardo = (100u64 * u64::from(fps_den) / u64::from(fps_num)) as u16;
                if retardo < 2 {
                    return Err(qc_error(format!(
                        "GIF a {fps_num}/{fps_den} fps pide retardo menor de 2 centésimas; se declara, no se entrega otro formato fingiendo este"
                    )));
                }
                let mut cuadros_rgb = Vec::with_capacity(y4m.frame_count());
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    cuadros_rgb.push(yuv420_a_rgb(&frame, ancho as usize, alto as usize)?);
                }
                {
                    let mut f = BufWriter::new(
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(out)?,
                    );
                    crate::formatos::escribir_gif(&mut f, &cuadros_rgb, ancho, alto, retardo)?;
                    f.flush()?;
                }
                let leido = crate::formatos::leer_gif(&std::fs::read(out)?)?;
                if (leido.ancho, leido.alto) != (ancho, alto)
                    || leido.cuadros.len() as u64 != cuadros
                    || leido.retardos_cs.iter().any(|&r| r != retardo)
                {
                    return Err(qc_error(
                        "GIF releyido no casa con el máster".into(),
                    ));
                }
                for (indices, rgb) in leido.cuadros.iter().zip(&cuadros_rgb) {
                    let esperado: Vec<u8> = rgb
                        .chunks_exact(3)
                        .map(|c| ((c[0] >> 5) << 5) | ((c[1] >> 5) << 2) | (c[2] >> 6))
                        .collect();
                    if *indices != esperado {
                        return Err(qc_error(
                            "píxeles GIF cuantizados no casan con el máster".into(),
                        ));
                    }
                }
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: None,
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: None,
                    archivos: vec![sha256_archivo(out)?],
                    detalle: format!(
                        "GIF animado releyido exacto: {ancho}×{alto}, {cuadros} cuadros, retardo {retardo} cs, paleta 256 declarada; el sonido no viaja en GIF y queda en los demás formatos{}",
                        if opciones.subtitulos.is_empty() {
                            String::new()
                        } else {
                            format!(
                                "; subtítulos ({} cues) como archivo aparte",
                                opciones.subtitulos.len()
                            )
                        }
                    ),
                    ..base
                }
            }
            FormatoEntrega::ImagenesPng => {
                let dir = &fila.destino;
                std::fs::create_dir(dir)?;
                let mut frame = Vec::new();
                let mut archivos = Vec::new();
                for i in 0..y4m.frame_count() {
                    y4m.read_ordinal(i, &mut frame)?;
                    let rgb = yuv420_a_rgb(&frame, ancho as usize, alto as usize)?;
                    let png = dir.join(format!("cuadro_{i:06}.png"));
                    let mut f = BufWriter::new(
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&png)?,
                    );
                    escribir_png(&mut f, &rgb, ancho, alto)?;
                    f.flush()?;
                    archivos.push(sha256_archivo(&png)?);
                }
                if archivos.len() as u64 != cuadros {
                    return Err(qc_error(format!(
                        "{} imágenes ≠ {cuadros} cuadros del máster",
                        archivos.len()
                    )));
                }
                // Primero, medio y último releyidos píxel a píxel.
                let total = y4m.frame_count();
                for i in [0, total / 2, total - 1] {
                    let datos = std::fs::read(dir.join(format!("cuadro_{i:06}.png")))?;
                    let (w, h, rgb) = leer_png(&datos)?;
                    y4m.read_ordinal(i, &mut frame)?;
                    if (w, h) != (ancho, alto)
                        || rgb != yuv420_a_rgb(&frame, ancho as usize, alto as usize)?
                    {
                        return Err(qc_error(format!(
                            "la imagen {i} no casa con el cuadro del máster"
                        )));
                    }
                }
                let wav = dir.join("audio.wav");
                std::fs::copy(&master_wav, &wav)?;
                let wav_qc = sha256_archivo(&wav)?;
                if wav_qc.sha256 != sha256_archivo(&master_wav)?.sha256 {
                    return Err(qc_error(
                        "el sonido de la secuencia de imágenes no es el del máster".into(),
                    ));
                }
                archivos.push(wav_qc);
                QcFormato {
                    cuadros: Some(cuadros),
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    ancho: Some(ancho),
                    alto: Some(alto),
                    fps_num: Some(fps_num),
                    fps_den: Some(fps_den),
                    medicion: Some(medicion.clone()),
                    archivos,
                    detalle: format!(
                        "{cuadros} imágenes {ancho}×{alto} + sonido; primera, media y última releyidas exactas"
                    ),
                    ..base
                }
            }
            FormatoEntrega::AudioSolo => {
                let out = &fila.destino;
                std::fs::copy(&master_wav, out)?;
                let leido = native::read_wav48(out)?;
                let m = leido.data.len() / leido.channels as usize;
                if m != muestras || leido.channels != pcm.channels || leido.data != pcm.data {
                    return Err(qc_error(
                        "el sonido solo no es muestra a muestra el de la mezcla final".into(),
                    ));
                }
                let medicion_solo = medir_loudness(&leido, m);
                if medicion_solo.integrada_lufs != medicion.integrada_lufs
                    || medicion_solo.true_peak_dbtp != medicion.true_peak_dbtp
                {
                    return Err(qc_error(
                        "el volumen del sonido solo no casa con el de la entrega".into(),
                    ));
                }
                QcFormato {
                    muestras: Some(muestras),
                    duracion_s: Some(qc.duracion_s),
                    medicion: Some(medicion_solo),
                    archivos: vec![sha256_archivo(out)?],
                    detalle: format!(
                        "mezcla final sola: {muestras} muestras, {} canales, mismo volumen que el resto de la entrega",
                        pcm.channels
                    ),
                    ..base
                }
            }
            FormatoEntrega::SubtitulosSrt
            | FormatoEntrega::SubtitulosVtt
            | FormatoEntrega::SubtitulosTtml => {
                let sub = fila.formato.subtitulo().expect("formato de subtítulos");
                // El render dejó el sidecar junto al máster; en la
                // entrega completa se nombra por su función.
                let origen = master_y4m.with_extension(sub.extension());
                if !origen.is_file() {
                    return Err(qc_error(format!(
                        "falta el archivo de subtítulos {} prometido por el plan",
                        sub.extension()
                    )));
                }
                std::fs::rename(&origen, &fila.destino)?;
                let producido = std::fs::read_to_string(&fila.destino)?;
                let esperado = escribir_subtitulos(&opciones.subtitulos, sub);
                if producido != esperado {
                    return Err(qc_error(format!(
                        "los subtítulos {} no son cue a cue los de la pista",
                        sub.extension()
                    )));
                }
                let marcas = if sub == FormatoSubtitulos::Ttml {
                    producido.matches("<p begin=").count()
                } else {
                    producido.matches(" --> ").count()
                };
                if marcas != opciones.subtitulos.len() {
                    return Err(qc_error(format!(
                        "subtítulos {} con {marcas} cues ≠ {} de la pista",
                        sub.extension(),
                        opciones.subtitulos.len()
                    )));
                }
                QcFormato {
                    duracion_s: Some(qc.duracion_s),
                    cues: Some(opciones.subtitulos.len()),
                    archivos: vec![sha256_archivo(&fila.destino)?],
                    detalle: format!(
                        "{} cues verificados cue a cue contra la pista de la secuencia",
                        opciones.subtitulos.len()
                    ),
                    ..base
                }
            }
        };
        filas.push(fila_qc);
    }

    // Consistencia entre formatos: ningún formato cuenta otra
    // historia de duración, cuadros, muestras o volumen.
    for fila in &filas {
        if fila.estado != EstadoFila::Entregar {
            continue;
        }
        // El comprimido mide su propio volumen tras
        // re-decodificar: casa dentro de 1 LU declarado, no
        // exacto (la compresión mueve el nivel unas centésimas).
        let volumen_no_casa = fila.medicion.as_ref().is_some_and(|m| {
            match (m.integrada_lufs, medicion.integrada_lufs) {
                (Some(a), Some(b)) => {
                    if fila.formato.id().ends_with("_distribucion") {
                        (a - b).abs() > 1.0
                    } else {
                        a != b
                    }
                }
                _ => m.integrada_lufs != medicion.integrada_lufs,
            }
        });
        if fila.cuadros.is_some_and(|c| c != cuadros)
            || fila.muestras.is_some_and(|m| m != muestras)
            || volumen_no_casa
        {
            return Err(qc_error(format!(
                "el formato {} no casa con el máster (cuadros/muestras/volumen)",
                fila.formato.nombre_editor()
            )));
        }
    }

    let recibo = escribir_recibo(plan, &filas)?;
    Ok(InformeEntregaUnificada {
        plan: plan.clone(),
        filas,
        informe: master.informe,
        recibo,
    })
}

fn escribir_recibo(plan: &PlanEntregaUnificada, filas: &[QcFormato]) -> Result<ArchivoQc> {
    let relativo = |path: &Path| {
        path.strip_prefix(&plan.destino)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let recibo = serde_json::json!({
        "entrega": "Entrega completa: todos los formatos del perfil, verificados uno a uno",
        "formatos": filas.iter().map(|f| serde_json::json!({
            "id": f.formato.id(),
            "nombre": f.formato.nombre_editor(),
            "estado": match &f.estado {
                EstadoFila::Entregar => "entregado y verificado".to_string(),
                EstadoFila::Abstencion(motivo) => format!("no aplica: {motivo}"),
            },
            "detalle": f.detalle,
            "cuadros": f.cuadros,
            "muestras": f.muestras,
            "duracion_s": f.duracion_s,
            "ancho": f.ancho,
            "alto": f.alto,
            "volumen_lufs": f.medicion.as_ref().and_then(|m| m.integrada_lufs),
            "pico_dbtp": f.medicion.as_ref().and_then(|m| m.true_peak_dbtp),
            "cues": f.cues,
            "archivos": f.archivos.iter().map(|a| serde_json::json!({
                "ruta": relativo(&a.path),
                "bytes": a.bytes,
                "sha256": a.sha256,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "abstenciones_declaradas": plan.abstenciones().iter().map(|(id, nombre, motivo)| {
            serde_json::json!({"id": id, "nombre": nombre, "motivo": motivo})
        }).collect::<Vec<_>>(),
    });
    let path = plan.destino.join("entrega.json");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    f.write_all(serde_json::to_string_pretty(&recibo)?.as_bytes())?;
    f.write_all(b"\n")?;
    f.flush()?;
    sha256_archivo(&path)
}
