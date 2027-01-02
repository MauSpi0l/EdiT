//! Formulario del catálogo «Todo lo que puedes hacer» (paquete C).
//!
//! Antes, el botón «Usar» de cada operación solo la dejaba
//! seleccionada y decía el siguiente paso: no abría formulario ni
//! aplicaba nada. Este módulo es el consumidor que faltaba:
//!
//! - Cada fila del catálogo (`superficie_importar::catalogo_accionable`,
//!   derivada de `panel::catalogo`) tiene un formulario tipado con
//!   valores por defecto en lenguaje de editor (inicio, duración,
//!   texto, valor, color, opción, archivo), sin JSON a la vista.
//! - Al pulsar «Aplicar», las clases viables construyen la operación
//!   real del journal con los constructores que ya existen
//!   (`panel::op_*`, `primitivas::op_*`, controles nativos…): entra
//!   como una edición deshacible con motivos, igual que por CLI.
//! - El resto se abstiene nombrando el insumo exacto que falta
//!   (evidencia medida, clip vecino, muestra señalada en el cuadro,
//!   corpus de voz…), nunca aplica otra cosa en silencio ni finge
//!   que el formulario basta.
//!
//! La clasificación es exhaustiva sobre el catálogo vivo: la prueba
//! `clasificacion_cubre_todo_el_catalogo` exige una entrada por fila
//! y ninguna sobrante, así una operación nueva sin formulario rompe
//! la prueba en vez de quedar huérfana.

use super::*;
use std::path::PathBuf;

/// Qué hace el formulario de una clase al pulsar «Aplicar».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViaCatalogo {
    /// Construye la operación del journal desde el formulario.
    AplicaJournal,
    /// Construye la operación si el formulario trae el archivo que
    /// la clase necesita; sin archivo se abstiene nombrándolo.
    AplicaConArchivo,
    /// El formulario no basta: se abstiene nombrando el insumo que
    /// falta y dónde se consigue dentro del editor.
    AbstieneNombrada,
}

/// Contexto del montaje que el formulario conoce sin preguntar:
/// duración de la secuencia, cursor, clip seleccionado y journal
/// abierto (para el informe de fidelidad del EDL).
#[derive(Clone, Debug, Default)]
pub struct ContextoCatalogo {
    pub frames_secuencia: u64,
    pub cursor: u64,
    pub clip_seleccionado: Option<String>,
    pub journal: Option<PathBuf>,
    pub fps_num: u32,
    pub fps_den: u32,
}

/// Formulario tipado de una operación del catálogo. Los campos que
/// una clase no usa quedan con su valor por defecto y la GUI no los
/// pinta (ver `campos_de`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormularioCatalogo {
    pub clase: String,
    pub inicio: u64,
    pub duracion: u64,
    pub texto: String,
    pub texto_largo: String,
    pub valor: f64,
    pub color: [u8; 3],
    pub opcion: String,
    pub ruta: String,
    pub interruptor: bool,
}

/// Campo que la GUI pinta para una clase, en lenguaje de editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CampoFormulario {
    Inicio,
    Duracion,
    Texto(&'static str),
    TextoLargo(&'static str),
    Valor(&'static str),
    Color,
    Opcion(&'static str, &'static [&'static str]),
    Ruta(&'static str),
    Interruptor(&'static str),
}

/// Resultado de pulsar «Aplicar» en el formulario.
#[derive(Debug)]
pub enum ResultadoCatalogo {
    /// Edición real para el journal (preview + commit del llamador).
    Aplicar(commands::Action),
    /// Abstención nombrada: qué falta y dónde se consigue.
    Abstencion { clase: String, motivo: String },
}

/// Vía de cada clase del catálogo. Exhaustiva a propósito: el
/// `match` sin comodín obliga a clasificar cualquier clase nueva.
pub fn via_de(clase: &str) -> Option<ViaCatalogo> {
    use ViaCatalogo::*;
    Some(match clase {
        // Viables desde el formulario: constructor journal real.
        "solid" | "humo_titulo" | "motion_template" | "expression" | "estilo_animado"
        | "color_profesional" | "plantilla_escena" | "motion_mapa" | "motion_anuncio"
        | "composicion_html" | "video_3d" | "scene3d" | "forma_rapida" | "grafo_creativo"
        | "subtitle_track" | "audio_cleanup" | "motor" | "entrega_nativa" | "web_relieve"
        | "plugin_wasm" | "imagen_web" | "comp_espacial" => AplicaJournal,
        // Viables con el archivo que la clase consume.
        "splats" | "raw_frontera" | "interop" | "intercambio_timeline" => AplicaConArchivo,
        // El formulario no basta: falta evidencia, vecindad, muestra
        // señalada, plan medido o un consumidor que no es journal.
        "corrientes"
        | "style_reference"
        | "keying"
        | "feather_mask"
        | "tracked_mask"
        | "tracking"
        | "stabilization"
        | "transition"
        | "freeze_reverse"
        | "title_keyframes"
        | "blend_clip"
        | "adjustment_layer"
        | "film_finish"
        | "camera_groups"
        | "cuentagotas"
        | "morphing"
        | "ingenieria_compositiva"
        | "tipografia_cinetica"
        | "nodal"
        | "multicamara"
        | "pila_efectos"
        | "gen_audio"
        | "edit_voice"
        | "medicion"
        | "mezcla"
        | "planar_warp" => AbstieneNombrada,
        _ => return None,
    })
}

/// Motivo exacto de abstención de las clases que el formulario no
/// puede aplicar: el insumo que falta y dónde se consigue en EdiT.
pub fn motivo_abstencion(clase: &str) -> Option<&'static str> {
    Some(match clase {
        "corrientes" => {
            "las corrientes se aplican desde su propuesta medida sobre tu material (Montaje · propuesta completa con excepciones por impacto); el formulario no puede inventar esa medición"
        }
        "style_reference" => {
            "hace falta un vídeo de referencia medible: impórtalo como referencia y el perfil de estilo se extrae de su señal, no de este formulario"
        }
        "keying" => {
            "el recorte por color se ajusta sobre el clip seleccionado en Movimiento · Fusión (color de pantalla, umbral y suavidad viendo el cuadro); desde el catálogo no se aplica a ciegas"
        }
        "feather_mask" => {
            "la máscara se dibuja sobre el cuadro del clip en Movimiento · Máscaras Bézier; el formulario no conoce la forma que quieres recortar"
        }
        "tracked_mask" => {
            "hace falta marcar el sujeto en el cuadro y medir su evidencia cuadro a cuadro (seguimiento del clip); sin esa evidencia no se inventa la posición"
        }
        "tracking" => {
            "marca primero el punto en el visor del clip: el seguimiento necesita esa semilla y su evidencia medida"
        }
        "stabilization" => {
            "la estabilización se calcula sobre el clip seleccionado en Movimiento · Estabilización, midiendo el temblor real; no hay un valor de formulario que la sustituya"
        }
        "transition" => {
            "elige el corte entre dos planos vecinos en la línea de tiempo: la transición se ata a esa frontera concreta"
        }
        "freeze_reverse" => {
            "la curva de velocidad se edita sobre el clip seleccionado (congelar/invertir en su tiempo propio); el catálogo no conoce el clip ni su diálogo vinculado"
        }
        "title_keyframes" => {
            "selecciona primero el título en Gráficos: sus claves viven en la duración de ese título concreto"
        }
        "blend_clip" => {
            "el modo de fusión se elige en Movimiento · Fusión del clip seleccionado y entra con «Aplicar al clip»; desde el catálogo no se cambia un clip sin verlo"
        }
        "adjustment_layer" => {
            "las capas de ajuste se crean y reordenan en Color · Capas sobre el tramo elegido; el formulario no conoce el tramo ni su máscara"
        }
        "film_finish" => {
            "el acabado de película se ajusta en Color viendo el cuadro (grano, brillo y halo con semilla); no se aplica un acabado sin verlo"
        }
        "camera_groups" => {
            "igualar cámaras necesita agrupar las fuentes reales de cada cámara en Color · Grupos; el formulario no conoce tus fuentes"
        }
        "cuentagotas" => {
            "señala primero el punto en el cuadro (Color · cuentagotas): la muestra debe medirse del píxel real, no teclearse"
        }
        "morphing" => {
            "el morphing necesita dos clips contiguos y la correspondencia de puntos entre sus formas; elige el corte y marca los puntos en su panel"
        }
        "ingenieria_compositiva" => {
            "esta fila agrupa voz medida, grafo tipado y flujo autorizado: cada parte entra por su superficie (Sonido · transcribir/alinear, Conexiones, importar flujo) con su evidencia"
        }
        "tipografia_cinetica" => {
            "la tipografía cinética se compone sobre el título seleccionado en Gráficos, palabra a palabra; selecciona primero el texto"
        }
        "nodal" => {
            "la composición nodal se abre en la vista nodal del editor (Proyecto · Composición nodal) y reconstruye desde el material con su recibo"
        }
        "multicamara" => {
            "la multicámara necesita ángulos sincronizados por sonido: alinea primero las pistas en Proyecto · Multicámara"
        }
        "pila_efectos" => {
            "la pila se monta sobre el clip seleccionado en Efectos (orden, plantillas e inventario antes de aplicar); el catálogo no conoce el clip"
        }
        "gen_audio" => {
            "la banda sonora y el Foley se generan en Controles · Sonido y entran como archivo en su pista editable; no es una operación del journal que este formulario pueda firmar"
        }
        "edit_voice" => {
            "EdiT Voice/Kokoro mexicano se genera en Controles · Sonido (texto, voz del catálogo de 57 —Citlali/Xóchitl/Rodrigo/Cuauhtémoc— o mezcla libre, emoción centrada, peso de R/rr y modismos mexas) y por au.voice journalado; desde este formulario no se firma el WAV"
        }
        "medicion" => {
            "la medición se lee en el inspector y en Color · Señal sobre tu material real; no hay nada que aplicar"
        }
        "mezcla" => {
            "la ganancia de mezcla la fija el plan aprobado de corrientes/estilo o el mezclador de Audio; el formulario no puede firmar un plan que no existe"
        }
        "planar_warp" => {
            "la perspectiva plana vive en la vista nodal y en Controles · Efectos, enlazable al grafo creativo; no es una clase del journal"
        }
        _ => return None,
    })
}

const OPCIONES_BLEND: &[&str] = &[
    "normal",
    "multiply",
    "screen",
    "overlay",
    "add",
    "difference",
    "darken",
    "lighten",
    "hue",
    "saturation",
    "color",
    "luminosity",
];
const OPCIONES_FORMA: &[&str] = &[
    "estrella",
    "corazon",
    "engranaje",
    "flecha",
    "gota",
    "helice",
    "piramide",
    "prisma",
];
const OPCIONES_MOTOR: &[&str] = &["auto", "nativo", "ffmpeg", "craft"];
const OPCIONES_PRESET: &[&str] = &[
    "mp4_distribucion",
    "mp4_pcm",
    "master_y4m_wav",
    "png_wav",
    "mov_distribucion",
    "mkv_distribucion",
    "webm_distribucion",
    "gif_animado",
    "mp4_hdr10",
    "mp4_hevc",
    "mp4_hevc10",
    "mp4_hlg",
    "entregar_todo",
];

/// Campos que la GUI pinta para el formulario de una clase.
pub fn campos_de(clase: &str) -> &'static [CampoFormulario] {
    use CampoFormulario::*;
    match clase {
        "solid" => &[
            Inicio,
            Duracion,
            Color,
            Opcion("Fusión", OPCIONES_BLEND),
            Valor("Opacidad %"),
        ],
        "humo_titulo" => &[
            Inicio,
            Duracion,
            Texto("Título que envuelve"),
            Color,
            Valor("Densidad %"),
        ],
        "motion_template" => &[Inicio, Duracion, Texto("Nombre de la plantilla"), Color],
        "expression" => &[
            Inicio,
            Duracion,
            Texto("Fórmula (ej. 0.5+0.5*sin(pi*t))"),
            Color,
        ],
        "estilo_animado" => &[
            Inicio,
            Duracion,
            Texto("Elemento"),
            Color,
            Valor("Pulso BPM (0 = sin pulso)"),
        ],
        "color_profesional" => &[Valor("Exposición EV")],
        "plantilla_escena" => &[Inicio, Duracion, Texto("Nombre de la escena"), Color],
        "motion_mapa" => &[Inicio, Texto("Destino"), TextoLargo("Lema")],
        "motion_anuncio" => &[Inicio, Texto("Marca"), TextoLargo("Lema")],
        "composicion_html" => &[Inicio, TextoLargo("Composición (HTML declarativo)")],
        "video_3d" => &[Inicio, Texto("Etiqueta del producto"), Color],
        "scene3d" => &[Inicio, Duracion],
        "forma_rapida" => &[
            Inicio,
            Duracion,
            Opcion("Forma", OPCIONES_FORMA),
            Color,
            Valor("Giro en Y (grados)"),
        ],
        "grafo_creativo" => &[Inicio, Duracion, Valor("Ganancia del enlace")],
        "subtitle_track" => &[TextoLargo("Subtítulos SRT")],
        "audio_cleanup" => &[],
        "motor" => &[Opcion("Cómo se procesa tu material", OPCIONES_MOTOR)],
        "entrega_nativa" => &[
            Opcion("Preset de entrega", OPCIONES_PRESET),
            Interruptor("Subtítulos quemados en pantalla"),
            Valor("Fundido entre planos (cuadros)"),
        ],
        "web_relieve" => &[
            Inicio,
            Duracion,
            TextoLargo("Composición (HTML declarativo)"),
        ],
        "plugin_wasm" => &[
            Inicio,
            Duracion,
            Ruta("Archivo del efecto (vacío = ejemplo incluido)"),
        ],
        "imagen_web" => &[Inicio, Duracion, TextoLargo("SVG editable (capas con id: fondo, acento…; vacío = plantilla)")],
        "comp_espacial" => &[Inicio, Duracion, Texto("Objetivo de la composición")],
        "splats" => &[Inicio, Duracion, Ruta("Foto PPM (P6)")],
        "raw_frontera" => &[Ruta("Foto RAW (CR2/CR3, NEF, ARW, RAF, RW2, DNG)")],
        "interop" => &[Inicio, Duracion, Ruta("Modelo OBJ, glTF o .blend")],
        "intercambio_timeline" => &[
            Inicio,
            Ruta("Archivo EDL (CMX 3600)"),
            Interruptor("Acepto lo que no entra (tras ver el informe)"),
        ],
        _ => &[Inicio, Duracion],
    }
}

/// Formulario con valores por defecto sensatos para una clase,
/// anclado al cursor y acotado a la secuencia cuando se conoce.
pub fn formulario_para(clase: &str, ctx: &ContextoCatalogo) -> FormularioCatalogo {
    let duracion = 90;
    let inicio = if ctx.frames_secuencia > duracion {
        ctx.cursor.min(ctx.frames_secuencia - duracion)
    } else {
        0
    };
    let mut f = FormularioCatalogo {
        clase: clase.to_string(),
        inicio,
        duracion,
        texto: String::new(),
        texto_largo: String::new(),
        valor: 0.0,
        color: [166, 160, 244],
        opcion: String::new(),
        ruta: String::new(),
        interruptor: false,
    };
    match clase {
        "solid" => {
            f.opcion = "screen".into();
            f.valor = 60.0;
        }
        "humo_titulo" => {
            f.texto = "Título".into();
            f.valor = 70.0;
        }
        "motion_template" => f.texto = "Mi plantilla".into(),
        "expression" => f.texto = "0.5 + 0.5*sin(pi*t)".into(),
        "estilo_animado" => f.texto = "Elemento".into(),
        "color_profesional" => f.valor = 0.5,
        "plantilla_escena" => f.texto = "Mi escena".into(),
        "motion_mapa" => {
            f.texto = "Casa de Karen".into();
            f.texto_largo = "Never miss a turn".into();
        }
        "motion_anuncio" => {
            f.texto = "EdiT".into();
            f.texto_largo = "Tu producto, en movimiento".into();
        }
        "composicion_html" | "web_relieve" => {
            f.texto_largo = controles_nativos::PLANTILLA_RELIEVE.into();
        }
        "video_3d" => f.texto = "EdiT".into(),
        "forma_rapida" => {
            f.opcion = "estrella".into();
            f.valor = 180.0;
        }
        "grafo_creativo" => f.valor = 1.0,
        "subtitle_track" => {
            f.texto_largo =
                "1\n00:00:01,000 --> 00:00:03,000\nHola\n\n2\n00:00:03,500 --> 00:00:05,000\nEsto es EdiT\n"
                    .into();
        }
        "imagen_web" => {
            f.texto_largo = imagen_web::PLANTILLA_SVG.into();
        }
        "motor" => f.opcion = "auto".into(),
        "entrega_nativa" => f.opcion = "mp4_distribucion".into(),
        _ => {}
    }
    f
}

fn rgb_milli(color: [u8; 3]) -> [u16; 3] {
    color.map(|c| (c as u32 * 1000 / 255) as u16)
}

fn rango(f: &FormularioCatalogo, ctx: &ContextoCatalogo) -> Result<(u64, u64)> {
    if f.duracion == 0 {
        return Err(err("la duración debe ser al menos 1 cuadro"));
    }
    let fin = f
        .inicio
        .checked_add(f.duracion)
        .ok_or_else(|| err("el tramo sale de la secuencia"))?;
    if ctx.frames_secuencia > 0 && fin > ctx.frames_secuencia {
        return Err(err(format!(
            "el tramo {}..{} sale de la secuencia ({} cuadros): acorta la duración o mueve el inicio",
            f.inicio, fin, ctx.frames_secuencia
        )));
    }
    Ok((f.inicio, fin))
}

fn id_pieza(clase: &str, f: &FormularioCatalogo) -> String {
    // Identidad estable por clase+tramo+texto: reaplicar el mismo
    // formulario sustituye su pieza, no duplica en silencio.
    format!(
        "catalogo:{clase}:{}-{}:{}",
        f.inicio,
        f.duracion,
        f.texto.chars().take(24).collect::<String>()
    )
}

/// Aplica el formulario: operación real del journal o abstención
/// nombrada. Los errores de validación de cada constructor también
/// llegan como abstención con su motivo, nunca como pánico.
pub fn aplicar_formulario(f: &FormularioCatalogo, ctx: &ContextoCatalogo) -> ResultadoCatalogo {
    let clase = f.clase.as_str();
    let abstencion = |motivo: String| ResultadoCatalogo::Abstencion {
        clase: clase.to_string(),
        motivo,
    };
    match via_de(clase) {
        None => return abstencion(format!("«{clase}» no está en el catálogo del editor")),
        Some(ViaCatalogo::AbstieneNombrada) => {
            return abstencion(
                motivo_abstencion(clase)
                    .unwrap_or("esta operación no se aplica desde el formulario")
                    .to_string(),
            );
        }
        Some(_) => {}
    }
    match construir(f, ctx) {
        Ok(action) => ResultadoCatalogo::Aplicar(action),
        Err(e) => abstencion(e.to_string()),
    }
}

fn construir(f: &FormularioCatalogo, ctx: &ContextoCatalogo) -> Result<commands::Action> {
    let clase = f.clase.as_str();
    let id = id_pieza(clase, f);
    let edit = |e: commands::Edit| commands::Action::Edit { ops: vec![e] };
    Ok(match clase {
        "solid" => {
            let (start, end) = rango(f, ctx)?;
            let opacidad = (f.valor.clamp(0.0, 100.0) * 10.0).round() as i32;
            edit(panel::op_solido(
                &id,
                &panel::Solido {
                    start,
                    end,
                    rgb_milli: rgb_milli(f.color),
                    blend: if f.opcion.is_empty() {
                        "screen".into()
                    } else {
                        f.opcion.clone()
                    },
                    easing: "geodesica".into(),
                    opacity_keys: {
                        let mut claves = vec![panel::ClaveMilli {
                            frame: 0,
                            valor_milli: if f.duracion > 1 { 0 } else { opacidad },
                        }];
                        if f.duracion > 2 {
                            claves.push(panel::ClaveMilli {
                                frame: (f.duracion / 4).max(1),
                                valor_milli: opacidad,
                            });
                        }
                        if f.duracion > 1 {
                            claves.push(panel::ClaveMilli {
                                frame: f.duracion - 1,
                                valor_milli: opacidad,
                            });
                        }
                        claves
                    },
                },
            )?)
        }
        "humo_titulo" => {
            let (start, end) = rango(f, ctx)?;
            let borde = (f.duracion / 4).clamp(1, f.duracion / 2.max(1));
            edit(panel::op_humo_titulo(
                &id,
                &panel::HumoTitulo {
                    start,
                    end,
                    titulo: if f.texto.trim().is_empty() {
                        "Título".into()
                    } else {
                        f.texto.clone()
                    },
                    rgb_milli: rgb_milli(f.color),
                    densidad_milli: (f.valor.clamp(5.0, 100.0) * 10.0).round() as u16,
                    semilla: 7,
                    entrada: borde,
                    salida: borde,
                    y_milli: 0,
                    ancho_milli: 1600,
                },
            )?)
        }
        "motion_template" => {
            let (start, _end) = rango(f, ctx)?;
            use douno_motion_graphics as motion;
            let capa = motion::Layer {
                id: "barra".into(),
                start: 0,
                end: f.duracion,
                shape: motion::Shape::RoundedRect { radius: 0.15 },
                paint: motion::Paint::Solid {
                    rgb: f.color.map(|c| c as f32 / 255.0),
                },
                x: motion::Scalar::Constant(0.),
                y: motion::Scalar::Constant(0.38),
                width: motion::Scalar::Constant(0.42),
                height: motion::Scalar::Constant(0.018),
                rotation: motion::Scalar::Constant(0.),
                opacity: motion::Scalar::Constant(0.85),
                blend: motion::Blend::Screen,
            };
            let plantilla = panel::Plantilla::nueva(
                if f.texto.trim().is_empty() {
                    "Mi plantilla".into()
                } else {
                    f.texto.clone()
                },
                f.duracion,
                vec![panel::CapaPlantilla {
                    capa,
                    expresion: None,
                }],
            )?;
            edit(panel::op_plantilla(
                &id,
                &panel::InstanciaPlantilla { start, plantilla },
            )?)
        }
        "expression" => {
            let (start, end) = rango(f, ctx)?;
            use douno_motion_graphics as motion;
            edit(panel::op_expresion(
                &id,
                &panel::PiezaExpresion {
                    start,
                    end,
                    forma: panel::FormaBase {
                        shape: motion::Shape::Ellipse,
                        paint: motion::Paint::Solid {
                            rgb: f.color.map(|c| c as f32 / 255.0),
                        },
                        x_milli: 0,
                        y_milli: 0,
                        width_milli: 200,
                        height_milli: 200,
                        rotation_milli: 0,
                        opacity_milli: 1000,
                        blend: "normal".into(),
                    },
                    expresion: Some(panel::ExpresionCapa {
                        parametro: "opacity".into(),
                        expresion: if f.texto.trim().is_empty() {
                            "0.5 + 0.5*sin(pi*t)".into()
                        } else {
                            f.texto.clone()
                        },
                        rango_milli: [0, 1000],
                    }),
                    enlace: None,
                },
            )?)
        }
        "estilo_animado" => {
            let (start, end) = rango(f, ctx)?;
            let borde = (f.duracion / 5).clamp(1, f.duracion / 2.max(1));
            edit(panel::op_estilo_animado(
                &id,
                &panel::EstiloAnimado {
                    start,
                    end,
                    elemento: if f.texto.trim().is_empty() {
                        "Elemento".into()
                    } else {
                        f.texto.clone()
                    },
                    rgb_milli: rgb_milli(f.color),
                    blend: "screen".into(),
                    easing: "geodesica".into(),
                    entrada: borde,
                    salida: borde,
                    desde_milli: [0, 300],
                    escala_milli: [600, 1000],
                    ritmo_bpm: f.valor.clamp(0.0, 240.0).round() as u32,
                    pulso_milli: if f.valor > 0.0 { 120 } else { 0 },
                    sigue_sujeto: false,
                },
            )?)
        }
        "color_profesional" => {
            use douno_linear_render::residencia::{
                Grafo, Matriz, Nodo, Rango, Senal, Transferencia,
            };
            // Perfil de trabajo declarado del panel: 709 limitado 8-bit.
            let senal = Senal {
                bits: 8,
                matriz: Matriz::Bt709,
                rango: Rango::Limitado,
                transferencia: Transferencia::Bt709,
            };
            edit(panel::op_color_profesional(
                &id,
                &Grafo {
                    entrada: senal,
                    nodos: vec![Nodo::Exposicion {
                        ev: f.valor.clamp(-4.0, 4.0) as f32,
                    }],
                    salida: senal,
                },
            )?)
        }
        "plantilla_escena" => {
            let (start, end) = rango(f, ctx)?;
            edit(panel::op_plantilla_escena(
                &id,
                &panel::PlantillaEscena {
                    start,
                    end,
                    nombre: if f.texto.trim().is_empty() {
                        "Mi escena".into()
                    } else {
                        f.texto.clone()
                    },
                    partes: vec![
                        panel::ParteEscena {
                            nombre: "fondo".into(),
                            inicio: 0,
                            duracion: f.duracion,
                            x_milli: 0,
                            y_milli: 0,
                            ancho_milli: 1000,
                            alto_milli: 1000,
                            rgb_milli: rgb_milli(f.color),
                            blend: "normal".into(),
                            ajustable: false,
                        },
                        panel::ParteEscena {
                            nombre: "acento".into(),
                            inicio: 0,
                            duracion: f.duracion,
                            x_milli: 0,
                            y_milli: 300,
                            ancho_milli: 420,
                            alto_milli: 60,
                            rgb_milli: [1000, 1000, 1000],
                            blend: "screen".into(),
                            ajustable: true,
                        },
                    ],
                    factor_velocidad_milli: 1000,
                    ganancia_rgb_milli: [1000, 1000, 1000],
                },
            )?)
        }
        "motion_mapa" => {
            let mut escena = douno_motion_graphics::mapa::MapaMotion::default();
            if !f.texto.trim().is_empty() {
                escena.destino = f.texto.clone();
            }
            if !f.texto_largo.trim().is_empty() {
                escena.lema = f.texto_largo.clone();
            }
            if ctx.frames_secuencia > 0 && f.inicio + escena.duracion > ctx.frames_secuencia {
                return Err(err(format!(
                    "el anuncio de mapa dura {} cuadros y no cabe desde el cuadro {} en una secuencia de {}",
                    escena.duracion, f.inicio, ctx.frames_secuencia
                )));
            }
            edit(panel::op_mapa(
                &id,
                &panel::AnuncioMapa {
                    start: f.inicio,
                    escena,
                },
            )?)
        }
        "motion_anuncio" => {
            let mut anuncio = douno_motion_graphics::director::AnuncioProducto::default();
            if !f.texto.trim().is_empty() {
                anuncio.marca = f.texto.clone();
            }
            if !f.texto_largo.trim().is_empty() {
                anuncio.lema = f.texto_largo.clone();
            }
            if ctx.frames_secuencia > 0 && f.inicio + anuncio.duracion > ctx.frames_secuencia {
                return Err(err(format!(
                    "el anuncio dura {} cuadros y no cabe desde el cuadro {} en una secuencia de {}",
                    anuncio.duracion, f.inicio, ctx.frames_secuencia
                )));
            }
            edit(panel::op_anuncio(
                &id,
                &panel::AnuncioProductoPanel {
                    start: f.inicio,
                    anuncio,
                },
            )?)
        }
        "composicion_html" => edit(panel::op_composicion_html(
            &id,
            &panel::ComposicionHtmlPanel {
                start: f.inicio,
                html: if f.texto_largo.trim().is_empty() {
                    controles_nativos::PLANTILLA_RELIEVE.into()
                } else {
                    f.texto_largo.clone()
                },
                ancho: 1080,
                alto: 1920,
                fps: 30,
                duracion_s: 10.0,
            },
        )?),
        "video_3d" => {
            let mut video = douno_linear_render::video3d::Video3d::default();
            if !f.texto.trim().is_empty() {
                video.etiqueta = f.texto.clone();
            }
            video.color = f.color.map(|c| c as f32 / 255.0);
            if ctx.frames_secuencia > 0 && f.inicio + video.duracion > ctx.frames_secuencia {
                return Err(err(format!(
                    "el video 3D dura {} cuadros y no cabe desde el cuadro {} en una secuencia de {}",
                    video.duracion, f.inicio, ctx.frames_secuencia
                )));
            }
            edit(panel::op_video_3d(
                &id,
                &panel::Video3dPanel {
                    start: f.inicio,
                    video,
                },
            )?)
        }
        "scene3d" => {
            let (start, end) = rango(f, ctx)?;
            edit(panel3d::op_escena3d(
                &id,
                &panel3d::pieza_inicial(start, end),
            )?)
        }
        "forma_rapida" => {
            let (start, end) = rango(f, ctx)?;
            use douno_linear_render::formas::{FormaSpec, ParametrosForma};
            let nombre = if f.opcion.is_empty() {
                "estrella"
            } else {
                f.opcion.as_str()
            };
            edit(morph_formas::op_forma(
                &id,
                &morph_formas::PiezaForma {
                    start,
                    end,
                    forma: FormaSpec::Biblioteca {
                        nombre: nombre.into(),
                        parametros: ParametrosForma::default(),
                    },
                    rgb_milli: rgb_milli(f.color),
                    metalness_milli: 0,
                    roughness_milli: 450,
                    pos_milli: [0; 3],
                    rot_milli: [0; 3],
                    escala_milli: 1000,
                    giro_y_grados: f.valor.clamp(-3600.0, 3600.0).round() as i32,
                    plantilla_digest: None,
                },
            )?)
        }
        "grafo_creativo" => {
            let (inicio, fin) = rango(f, ctx)?;
            use douno_nucleos::grafo_creativo::{
                ClaveSenal, InterpolacionSenal, PistaSenal, grafo_canonico,
            };
            let ganancia = f.valor.clamp(0.0, 4.0);
            let pista = |nodo: &str, claves: Vec<(i64, f64)>| PistaSenal {
                nodo: nodo.into(),
                tasa_num: if ctx.fps_num == 0 { 30 } else { ctx.fps_num },
                tasa_den: if ctx.fps_den == 0 { 1 } else { ctx.fps_den },
                interpolacion: InterpolacionSenal::Lineal,
                claves: claves
                    .into_iter()
                    .map(|(ticks, valor)| ClaveSenal { ticks, valor })
                    .collect(),
            };
            let ultimo = (fin - inicio).saturating_sub(1) as i64;
            edit(grafo_web3d::op_grafo(
                &id,
                &grafo_web3d::PiezaGrafo {
                    inicio,
                    fin,
                    tasa_num: if ctx.fps_num == 0 { 30 } else { ctx.fps_num },
                    tasa_den: if ctx.fps_den == 0 { 1 } else { ctx.fps_den },
                    grafo: grafo_canonico().persistir(),
                    pistas: vec![
                        pista(
                            "tracking_x",
                            vec![(0, -0.8 * ganancia), (ultimo, 0.8 * ganancia)],
                        ),
                        pista("tracking_confianza", vec![(0, 1.0), (ultimo, 1.0)]),
                    ],
                    enlaces: vec![grafo_web3d::EnlaceReal {
                        nodo: "mascara_x".into(),
                        destino: grafo_web3d::DestinoReal::PerspectivaPlanaX,
                    }],
                    capa: None,
                },
            )?)
        }
        "subtitle_track" => {
            if f.texto_largo.trim().is_empty() {
                return Err(err("escribe primero los subtítulos en formato SRT"));
            }
            edit(primitivas::op_importar_subtitulos(
                &f.texto_largo,
                Some("srt"),
            )?)
        }
        "audio_cleanup" => edit(primitivas::op_limpieza_dialogo()?),
        "motor" => {
            let solicitud = match f.opcion.as_str() {
                "nativo" | "ffmpeg" | "craft" => f.opcion.as_str(),
                _ => "auto",
            };
            edit(panel_motor::op_motor(solicitud)?)
        }
        "entrega_nativa" => {
            let todo = f.opcion == "entregar_todo";
            edit(primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
                fundido_cruzado_cuadros: f.valor.clamp(0.0, 120.0).round() as u64,
                titulos: vec![],
                loudness: None,
                subtitulos_quemados: f.interruptor,
                preset: if todo {
                    None
                } else if f.opcion.is_empty() {
                    Some("mp4_distribucion".into())
                } else {
                    Some(f.opcion.clone())
                },
                entrega_unificada: todo,
            })?)
        }
        "web_relieve" => {
            let (inicio, _fin) = rango(f, ctx)?;
            let control = controles_nativos::ControlRelieveWeb {
                html: if f.texto_largo.trim().is_empty() {
                    controles_nativos::PLANTILLA_RELIEVE.into()
                } else {
                    f.texto_largo.clone()
                },
                inicio,
                duracion_cuadros: f.duracion,
                ..Default::default()
            };
            edit(control.operacion(&id)?)
        }
        "plugin_wasm" => {
            let (inicio, fin) = rango(f, ctx)?;
            let control = controles_nativos::ControlPluginWasm {
                archivo: f.ruta.clone(),
                activo: true,
                inicio,
                fin,
            };
            edit(control.operacion(&id)?)
        }
        "imagen_web" => {
            let (inicio, fin) = rango(f, ctx)?;
            let fps_num = if ctx.fps_num == 0 { 30 } else { ctx.fps_num };
            let fps_den = if ctx.fps_den == 0 { 1 } else { ctx.fps_den };
            if f.texto_largo.trim().is_empty() {
                // Plantilla: imagen sintética propia vectorizada y
                // sincronizada código↔SVG (misma ruta que una foto).
                let (w, h) = (160usize, 90usize);
                let mut rgb = vec![0u8; w * h * 3];
                for y in 0..h {
                    for x in 0..w {
                        let i = (y * w + x) * 3;
                        let caja = (50..110).contains(&x) && (25..65).contains(&y);
                        rgb[i..i + 3].copy_from_slice(if caja {
                            &[228, 87, 46]
                        } else {
                            &[16, 16, 24]
                        });
                    }
                }
                let (pieza, _informe) = imagen_web::pieza_desde_imagen(
                    &rgb,
                    w,
                    h,
                    douno_edit_analysis::imagen_codigo::ConfigImagen::default(),
                    16,
                    4.0,
                    inicio,
                    fin,
                    fps_num,
                    fps_den,
                    &douno_edit_analysis::imagen_codigo::SinOcr,
                )?;
                edit(imagen_web::op_pieza(&id, &pieza)?)
            } else {
                let svg = f.texto_largo.clone();
                let doc =
                    douno_edit_analysis::imagen_codigo::DocumentoImagen::desde_svg(&svg)
                        .map_err(err)?;
                edit(imagen_web::op_pieza(
                    &id,
                    &imagen_web::PiezaImagenWeb {
                        start: inicio,
                        end: fin,
                        fps_num,
                        fps_den,
                        codigo: doc.a_codigo(),
                        svg,
                        residuo_codigo: None,
                    },
                )?)
            }
        }
        "comp_espacial" => {
            let (inicio, fin) = rango(f, ctx)?;
            use douno_linear_render::espacial_fase4::*;
            let mut escena = Scene::default();
            escena.objects.push(Object::new("cubo", prim_box([1.4, 1.4, 1.4])));
            escena.lights.push(Light::Directional {
                dir: V3::new(-0.5, -1.0, -0.4),
                color: [1.0, 0.95, 0.9],
                intensity: 2.2,
                shadow: true,
            });
            let mut comp = ComposicionEspacial {
                nombre: id.clone(),
                inicio,
                fin,
                opacidad: 1.0,
                escena,
                intent: None,
                memoria: None,
            };
            let objetivo = if f.texto.trim().is_empty() {
                "producto flotando".to_string()
            } else {
                f.texto.clone()
            };
            comp.dirigir(Intent {
                objetivo,
                sujeto: "cubo".into(),
                mood: Mood::Producto,
                energia: 0.6,
                profundidad: 0.8,
                duracion_frames: fin - inicio,
                protegidos: vec![],
            })
            .map_err(|e| err(e.to_string()))?;
            edit(comp_espacial::op_comp(&id, &comp)?)
        }
        "splats" => {
            if f.ruta.trim().is_empty() {
                return Err(err(
                    "elige primero la foto PPM (P6): los splats se construyen desde tu foto, no se inventan",
                ));
            }
            let (inicio, fin) = rango(f, ctx)?;
            let foto = cargar_ppm(std::path::Path::new(f.ruta.trim()))?;
            let mut pieza = superficie_splats::PiezaSplats::desde_foto(&foto, inicio, fin);
            pieza.orbita_final_grados = Some(25);
            edit(superficie_splats::op_splats(&id, &pieza)?)
        }
        "raw_frontera" => {
            if f.ruta.trim().is_empty() {
                return Err(err(
                    "elige primero la foto RAW: se decodifica en el editor con su inventario firmado",
                ));
            }
            edit(raw_editor::op_importar_raw(
                &id,
                std::path::Path::new(f.ruta.trim()),
            )?)
        }
        "interop" => {
            if f.ruta.trim().is_empty() {
                return Err(err(
                    "elige primero el modelo OBJ, glTF o .blend: entra con inventario de lo que se conserva",
                ));
            }
            let (inicio, _fin) = rango(f, ctx)?;
            // Misma puerta que Importar: inventario firmado e
            // identidad aprobada dentro; lo que no entra se nombra.
            let plan = superficie_importar::planificar(&[PathBuf::from(f.ruta.trim())])?;
            let opciones = superficie_importar::OpcionesImportacion {
                inicio,
                duracion: f.duracion,
                fps: if ctx.fps_den == 0 {
                    30.0
                } else {
                    ctx.fps_num as f64 / ctx.fps_den as f64
                },
            };
            let acciones = superficie_importar::despachar(&plan, &opciones)?;
            match acciones.into_iter().next() {
                Some(superficie_importar::AccionImportacion::Editar(e)) => edit(e),
                Some(superficie_importar::AccionImportacion::Abstencion { motivo, .. }) => {
                    return Err(err(motivo));
                }
                Some(superficie_importar::AccionImportacion::RegistrarMedio { .. }) => {
                    return Err(err(
                        "ese archivo es un medio, no un modelo: impórtalo por Importar medios",
                    ));
                }
                None => return Err(err("el archivo no produjo ninguna pieza importable")),
            }
        }
        "intercambio_timeline" => {
            if f.ruta.trim().is_empty() {
                return Err(err(
                    "elige primero el archivo EDL: entra con su informe de fidelidad antes de tocar el montaje",
                ));
            }
            let Some(journal) = &ctx.journal else {
                return Err(err(
                    "abre primero un montaje: el EDL se revisa contra tu secuencia antes de aplicar",
                ));
            };
            let control = controles_nativos::ControlEdl {
                archivo: f.ruta.clone(),
                en_cuadro: f.inicio as i64,
                fps_num: if ctx.fps_num == 0 { 30 } else { ctx.fps_num },
                fps_den: if ctx.fps_den == 0 { 1 } else { ctx.fps_den },
                aceptar_perdidas: f.interruptor,
            };
            let vista = control.preparar(journal)?;
            if !vista.sin_perdida && !f.interruptor {
                let notas: Vec<String> = vista
                    .informe
                    .iter()
                    .take(4)
                    .filter(|n| n.perdida)
                    .map(|n| n.detalle.clone())
                    .collect();
                return Err(err(format!(
                    "el EDL trae elementos que no entran tal cual ({}); revisa el informe y marca «Acepto lo que no entra» solo si estás de acuerdo",
                    notas.join("; ")
                )));
            }
            vista.solicitud.change
        }
        otra => return Err(err(format!("«{otra}» no se aplica desde el formulario"))),
    })
}

/// PPM P6 acotado y reducido a la rejilla de splats (≤160 px),
/// la misma lectura que el control de Controles · Relieve y 3D.
fn cargar_ppm(ruta: &std::path::Path) -> Result<douno_nucleos::foto3d::Foto> {
    let bytes =
        std::fs::read(ruta).map_err(|e| err(format!("foto: no se lee {}: {e}", ruta.display())))?;
    let mut partes = bytes.splitn(2, |b| *b == b'\n');
    if partes.next() != Some(b"P6".as_slice()) {
        return Err(err("foto: se espera PPM binario (P6)"));
    }
    let resto = partes.next().unwrap_or_default();
    let mut tokens = resto.splitn(4, |b| b.is_ascii_whitespace());
    let mut numero = |nombre: &str| -> Result<u32> {
        std::str::from_utf8(tokens.next().unwrap_or_default())
            .unwrap_or_default()
            .parse()
            .map_err(|_| err(format!("foto: {nombre} ilegible")))
    };
    let (ancho, alto, maximo) = (numero("ancho")?, numero("alto")?, numero("máximo")?);
    let datos = tokens.next().unwrap_or_default();
    if maximo != 255 || !(2..=4096).contains(&ancho) || !(2..=4096).contains(&alto) {
        return Err(err("foto: tamaño o máximo fuera de cotas"));
    }
    let esperados = (ancho * alto * 3) as usize;
    if datos.len() < esperados {
        return Err(err("foto: píxeles truncados"));
    }
    // Reducción determinista por vecino a ≤160 px por lado.
    let paso = (ancho.max(alto) as f64 / 160.0).ceil().max(1.0) as u32;
    let (w, h) = (ancho.div_ceil(paso), alto.div_ceil(paso));
    let mut pixeles = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y * paso) * ancho + x * paso) * 3) as usize;
            pixeles.push([datos[i], datos[i + 1], datos[i + 2]]);
        }
    }
    douno_nucleos::foto3d::Foto::nueva(w, h, pixeles).map_err(|e| err(e.motivo))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> ContextoCatalogo {
        ContextoCatalogo {
            frames_secuencia: 3600,
            cursor: 0,
            clip_seleccionado: Some("clip-1".into()),
            journal: None,
            fps_num: 30,
            fps_den: 1,
        }
    }

    #[test]
    fn clasificacion_cubre_todo_el_catalogo() {
        let catalogo = superficie_importar::catalogo_accionable();
        assert_eq!(catalogo.len(), 52, "filas del catálogo vivo");
        let (mut aplica, mut con_archivo, mut abstiene) = (0, 0, 0);
        for op in &catalogo {
            match via_de(&op.clase) {
                Some(ViaCatalogo::AplicaJournal) => aplica += 1,
                Some(ViaCatalogo::AplicaConArchivo) => con_archivo += 1,
                Some(ViaCatalogo::AbstieneNombrada) => {
                    abstiene += 1;
                    let motivo = motivo_abstencion(&op.clase)
                        .unwrap_or_else(|| panic!("{} sin motivo nombrado", op.clase));
                    assert!(motivo.len() > 40, "{}: {motivo}", op.clase);
                }
                None => panic!("{} sin clasificar en el formulario", op.clase),
            }
            assert!(!campos_de(&op.clase).is_empty() || op.clase == "audio_cleanup");
        }
        assert_eq!((aplica, con_archivo, abstiene), (22, 4, 26));
        assert!(via_de("clase-inventada").is_none());
    }

    #[test]
    fn formulario_aplica_journal_real_en_clases_viables() {
        // Cada clase viable construye su operación con el formulario
        // por defecto: SetPrimitive con su clase (o la clase destino
        // declarada en relieve web) y motivos no vacíos.
        let esperada: &[(&str, &str)] = &[
            ("solid", "solid"),
            ("humo_titulo", "humo_titulo"),
            ("motion_template", "motion_template"),
            ("expression", "expression"),
            ("estilo_animado", "estilo_animado"),
            ("color_profesional", "color_profesional"),
            ("plantilla_escena", "plantilla_escena"),
            ("motion_mapa", "motion_mapa"),
            ("motion_anuncio", "motion_anuncio"),
            ("composicion_html", "composicion_html"),
            ("video_3d", "video_3d"),
            ("scene3d", "scene3d"),
            ("forma_rapida", "forma_rapida"),
            ("grafo_creativo", "grafo_creativo"),
            ("subtitle_track", "subtitle_track"),
            ("audio_cleanup", "audio_cleanup"),
            ("motor", "motor"),
            ("entrega_nativa", "entrega_nativa"),
            ("web_relieve", "scene3d"),
            ("plugin_wasm", "plugin_wasm"),
            ("imagen_web", "imagen_web"),
            ("comp_espacial", "comp_espacial"),
        ];
        for (clase, clase_journal) in esperada {
            let f = formulario_para(clase, &ctx());
            match aplicar_formulario(&f, &ctx()) {
                ResultadoCatalogo::Aplicar(commands::Action::Edit { ops }) => {
                    assert_eq!(ops.len(), 1, "{clase}");
                    let commands::Edit::SetPrimitive { registro } = &ops[0] else {
                        panic!("{clase}: no es registro del journal: {:?}", ops[0]);
                    };
                    assert_eq!(&registro.clase, clase_journal, "{clase}");
                    assert!(!registro.motivos.is_empty(), "{clase} sin motivos");
                }
                otro => panic!("{clase} debió aplicar: {otro:?}"),
            }
        }
    }

    #[test]
    fn con_archivo_sin_archivo_abstiene_nombrando() {
        for clase in ["splats", "raw_frontera", "interop", "intercambio_timeline"] {
            let f = formulario_para(clase, &ctx());
            match aplicar_formulario(&f, &ctx()) {
                ResultadoCatalogo::Abstencion { motivo, .. } => {
                    assert!(motivo.contains("elige primero"), "{clase}: {motivo}");
                }
                otro => panic!("{clase} sin archivo debió abstenerse: {otro:?}"),
            }
        }
    }

    #[test]
    fn abstenciones_nombradas_no_aplican_nada() {
        for op in superficie_importar::catalogo_accionable() {
            if via_de(&op.clase) != Some(ViaCatalogo::AbstieneNombrada) {
                continue;
            }
            let f = formulario_para(&op.clase, &ctx());
            match aplicar_formulario(&f, &ctx()) {
                ResultadoCatalogo::Abstencion { clase, motivo } => {
                    assert_eq!(clase, op.clase);
                    assert_eq!(motivo, motivo_abstencion(&op.clase).unwrap());
                }
                otro => panic!("{} debió abstenerse: {otro:?}", op.clase),
            }
        }
    }

    #[test]
    fn tramo_fuera_de_secuencia_abstiene_sin_recortar() {
        let mut f = formulario_para("solid", &ctx());
        f.inicio = 3590;
        f.duracion = 90;
        match aplicar_formulario(&f, &ctx()) {
            ResultadoCatalogo::Abstencion { motivo, .. } => {
                assert!(motivo.contains("sale de la secuencia"), "{motivo}");
            }
            otro => panic!("debió abstenerse: {otro:?}"),
        }
        // Expresión inválida: el constructor se abstiene nombrándola.
        let mut f = formulario_para("expression", &ctx());
        f.texto = "sistema(frame)".into();
        assert!(matches!(
            aplicar_formulario(&f, &ctx()),
            ResultadoCatalogo::Abstencion { .. }
        ));
    }
}
