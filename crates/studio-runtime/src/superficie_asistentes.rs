//! Asistentes de superficie sin payloads (paquete superficie 2/3,
//! 2026-12-29): el modelo que la GUI consume para que la persona
//! elija archivos, escriba textos y arrastre puntos, sin teclear
//! JSON, colores 0–1 ni digest alguno (hallazgo del tester-usuario:
//! «Anuncio desde logo y fotos» pedía color dominante y tripletas
//! tecleadas; el morphing mundo→cerillo→búho era imposible desde el
//! programa).
//!
//! Tres asistentes deterministas, sin IA, con el backend oculto:
//!
//! - **Anuncio**: logo + fotos + beneficios (o destino para el de
//!   mapa) → operación existente del journal (`motion_anuncio` /
//!   `motion_mapa` vía `panel::op_anuncio` / `panel::op_mapa`), ya
//!   validada. Los colores se derivan del color medido al importar
//!   cada archivo y se declaran con su origen; si un archivo no trae
//!   medición, el asistente se abstiene nombrándolo en vez de
//!   inventar un color.
//! - **Forma rápida**: catálogo de formas compuestas por parámetros
//!   (globo con continentes, cerillo con cabeza y llama, búho con
//!   ojos y pico, y básicas), cada una como partes con contorno
//!   normalizado y color sombreado derivado. Foto→silueta entra
//!   como paso nombrado del plan, no como payload ya construido.
//! - **Morphing automático**: secuencia de formas (mundo→cerillo→
//!   búho por defecto) con correspondencia automática declarada
//!   —mismo punto, mismo identificador en cada etapa—, puntos
//!   arrastrables normalizados, zonas de cambio/recorte y progreso
//!   finito validado. Toda mutación valida todo antes de tocar el
//!   estado: un dato malo no deja el morphing a medias.
//!
//! La salida es siempre una operación/clase existente o un
//! [`PlanJournalable`] con su deshacer descrito en lenguaje de
//! editor. Nada de JSON ni digest llega a la superficie: el resumen
//! visible se prueba sin llaves ni jerga de backend.

use super::{Result, commands, err, panel};
use douno_motion_graphics as motion;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------- comunes

/// Un paso de un plan que entra al journal como una sola
/// transacción deshacible. Nombre y detalle en lenguaje de editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasoPlan {
    pub nombre: String,
    pub detalle: String,
}

/// Plan journalable: pasos en orden, resumen visible y cómo se
/// deshace. Es la salida de los asistentes cuya capacidad aún no
/// tiene clase propia en el journal (forma rápida, morphing); la
/// GUI lo muestra tal cual y aprobarlo lo registra entero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanJournalable {
    pub pasos: Vec<PasoPlan>,
    pub resumen: Vec<String>,
    pub deshacer: String,
}

/// Color derivado por el asistente, declarado con su origen para
/// que la persona sepa de dónde salió sin ver tripletas.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorDerivado {
    pub papel: &'static str,
    pub rgb: [f32; 3],
    pub origen: String,
}

/// Archivo elegido por la persona en el selector. `color_medido`
/// lo rellena la medición automática al importar (color dominante
/// en luz lineal 0..=1); la persona nunca lo teclea. `None` =
/// todavía sin medir: el asistente se abstiene nombrando el
/// archivo en vez de inventar el color.
#[derive(Clone, Debug, PartialEq)]
pub struct ArchivoElegido {
    pub ruta: PathBuf,
    pub color_medido: Option<[f32; 3]>,
}

const EXTENSIONES_IMAGEN: [&str; 6] = ["png", "jpg", "jpeg", "webp", "heic", "svg"];

fn nombre_visible(ruta: &Path) -> String {
    ruta.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ruta.display().to_string())
}

/// Valida un archivo elegido: nombre, extensión de imagen y que
/// sigue donde la persona lo eligió. Error nombrado por papel.
fn validar_archivo(papel: &str, archivo: &ArchivoElegido) -> Result<()> {
    let nombre = nombre_visible(&archivo.ruta);
    if archivo.ruta.as_os_str().is_empty() || archivo.ruta.file_name().is_none() {
        return Err(err(format!(
            "Asistente: elige el archivo de {papel} antes de continuar"
        )));
    }
    let extension = archivo
        .ruta
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !EXTENSIONES_IMAGEN.contains(&extension.as_str()) {
        return Err(err(format!(
            "Asistente: «{nombre}» no es una imagen que el anuncio pueda usar (png, jpg, webp, heic o svg)"
        )));
    }
    if !archivo.ruta.is_file() {
        return Err(err(format!(
            "Asistente: «{nombre}» ya no está donde lo elegiste; vuelve a elegirlo"
        )));
    }
    Ok(())
}

/// Color medido obligatorio y dentro de cotas; sin medición hay
/// abstención nombrada, nunca un color inventado en silencio.
fn color_medido(papel: &str, archivo: &ArchivoElegido) -> Result<[f32; 3]> {
    let nombre = nombre_visible(&archivo.ruta);
    let rgb = archivo.color_medido.ok_or_else(|| {
        err(format!(
            "Asistente: todavía no medí el color de «{nombre}» ({papel}); sin esa medición me abstengo en vez de inventarlo"
        ))
    })?;
    if rgb
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err(err(format!(
            "Asistente: el color medido de «{nombre}» ({papel}) quedó fuera de cotas; vuelve a importar el archivo"
        )));
    }
    Ok(rgb)
}

fn validar_texto(papel: &str, texto: &str, maximo: usize) -> Result<String> {
    let limpio = texto.trim();
    if limpio.is_empty() {
        return Err(err(format!(
            "Asistente: escribe {papel} antes de continuar"
        )));
    }
    if limpio.chars().any(char::is_control) {
        return Err(err(format!(
            "Asistente: {papel} trae caracteres que no se pueden mostrar"
        )));
    }
    if limpio.chars().count() > maximo {
        return Err(err(format!(
            "Asistente: {papel} pasa de {maximo} caracteres y no cabría en el anuncio"
        )));
    }
    Ok(limpio.to_string())
}

fn validar_id(id: &str) -> Result<()> {
    if id.trim().is_empty() || id.chars().count() > 64 || id.chars().any(char::is_control) {
        return Err(err(
            "Asistente: la pieza necesita un nombre interno válido antes de entrar a la secuencia",
        ));
    }
    Ok(())
}

/// Duración en segundos (lo que la persona piensa) → cuadros a
/// `fps`, dentro de las cotas del anuncio. NaN/infinito/0/negativo
/// se nombran, no se recortan en silencio.
fn cuadros_desde_segundos(segundos: f64, fps: u32) -> Result<u64> {
    if segundos.is_nan() {
        return Err(err("Asistente: la duración no es un número"));
    }
    if !segundos.is_finite() {
        return Err(err("Asistente: la duración no puede ser infinita"));
    }
    if segundos <= 0.0 {
        return Err(err("Asistente: la duración tiene que ser mayor que cero"));
    }
    if !(12..=60).contains(&fps) {
        return Err(err(
            "Asistente: los cuadros por segundo quedan fuera de lo que el anuncio acepta (12 a 60)",
        ));
    }
    let cuadros = (segundos * f64::from(fps)).round();
    if !(180.0..=1800.0).contains(&cuadros) {
        return Err(err(
            "Asistente: el anuncio dura entre 6 y 60 segundos según los cuadros por segundo; ajusta la duración",
        ));
    }
    Ok(cuadros as u64)
}

fn validar_bpm(bpm: u32) -> Result<()> {
    if !(40..=220).contains(&bpm) {
        return Err(err(
            "Asistente: el ritmo queda fuera de lo que el anuncio acepta (40 a 220 pulsos por minuto)",
        ));
    }
    Ok(())
}

fn oscurecer(rgb: [f32; 3], factor: f32) -> [f32; 3] {
    rgb.map(|v| (v * factor).clamp(0.0, 1.0))
}

fn aclarar(rgb: [f32; 3], hacia_blanco: f32) -> [f32; 3] {
    rgb.map(|v| (v + (1.0 - v) * hacia_blanco).clamp(0.0, 1.0))
}

fn luminancia(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Texto legible sobre `fondo`: blanco o tinta, el de mayor
/// contraste; declarado como derivado, no elegido a ciegas.
fn texto_sobre(fondo: [f32; 3]) -> [f32; 3] {
    if luminancia(fondo) < 0.35 {
        [0.95, 0.96, 1.0]
    } else {
        [0.04, 0.05, 0.08]
    }
}

// ------------------------------------------------------------- anuncio

/// Foto elegida para el anuncio, con su pie en palabras de la
/// persona. El color sale de la medición al importar.
#[derive(Clone, Debug, PartialEq)]
pub struct FotoElegida {
    pub archivo: ArchivoElegido,
    pub pie: String,
}

/// Entrada del asistente de anuncio de producto: archivos y
/// textos, nada más. Sin colores tecleados ni tripletas.
#[derive(Clone, Debug, PartialEq)]
pub struct EntradaAnuncio {
    pub id: String,
    pub inicio: u64,
    pub logo: ArchivoElegido,
    pub marca: String,
    pub lema: String,
    pub llamada: String,
    pub beneficios: Vec<String>,
    pub fotos: Vec<FotoElegida>,
    pub duracion_s: f64,
    pub fps: u32,
    pub bpm: u32,
    pub vertical: bool,
}

/// Solicitud lista para aprobar: operación existente del journal
/// ya validada, con resumen visible, colores derivados declarados
/// y deshacer descrito.
#[derive(Clone, Debug, PartialEq)]
pub struct SolicitudAnuncio {
    pub clase: &'static str,
    pub operacion: commands::Edit,
    pub resumen: Vec<String>,
    pub colores: Vec<ColorDerivado>,
    pub deshacer: String,
}

const DESHACER_ANUNCIO: &str = "Deshacer retira el anuncio completo y deja la secuencia como estaba; rehacer lo vuelve a poner igual.";

/// Asistente de anuncio de producto: logo + fotos + beneficios →
/// solicitud `motion_anuncio` válida. Valida archivos y textos,
/// deriva la paleta del color medido del logo y de las fotos
/// declarándola, y se abstiene nombrando el archivo sin medición.
pub fn solicitud_anuncio(entrada: &EntradaAnuncio) -> Result<SolicitudAnuncio> {
    validar_id(&entrada.id)?;
    validar_archivo("tu logo", &entrada.logo)?;
    let color_logo = color_medido("tu logo", &entrada.logo)?;
    let marca = validar_texto("el nombre de tu marca", &entrada.marca, 20)?;
    let lema = validar_texto("el lema", &entrada.lema, 44)?;
    let llamada = validar_texto("la llamada final", &entrada.llamada, 24)?;
    if entrada.beneficios.is_empty() || entrada.beneficios.len() > 4 {
        return Err(err(
            "Asistente: el anuncio lleva de uno a cuatro beneficios; ajusta la lista",
        ));
    }
    let mut beneficios = Vec::with_capacity(entrada.beneficios.len());
    for (i, beneficio) in entrada.beneficios.iter().enumerate() {
        beneficios.push(validar_texto(
            &format!("el beneficio {}", i + 1),
            beneficio,
            30,
        )?);
    }
    if entrada.fotos.is_empty() || entrada.fotos.len() > 4 {
        return Err(err(
            "Asistente: el anuncio lleva de una a cuatro fotos; ajusta la lista",
        ));
    }
    let mut fotos = Vec::with_capacity(entrada.fotos.len());
    let mut colores = Vec::new();
    for (i, foto) in entrada.fotos.iter().enumerate() {
        validar_archivo(&format!("la foto {}", i + 1), &foto.archivo)?;
        let color = color_medido(&format!("la foto {}", i + 1), &foto.archivo)?;
        let pie = validar_texto(&format!("el pie de la foto {}", i + 1), &foto.pie, 30)?;
        colores.push(ColorDerivado {
            papel: "tarjeta de foto",
            rgb: color,
            origen: format!(
                "color medido de «{}» al importarla",
                nombre_visible(&foto.archivo.ruta)
            ),
        });
        fotos.push(motion::director::FotoAnuncio {
            color,
            es_video: false,
            pie,
        });
    }
    let duracion = cuadros_desde_segundos(entrada.duracion_s, entrada.fps)?;
    validar_bpm(entrada.bpm)?;

    // Paleta derivada y declarada: acento del logo, fondo oscuro
    // del mismo tono para que el texto respire, etiqueta con el
    // color de la primera foto.
    let acento = color_logo;
    let fondo = oscurecer(color_logo, 0.10);
    let texto = texto_sobre(fondo);
    let color_etiqueta = fotos[0].color;
    let mut derivados = vec![
        ColorDerivado {
            papel: "acento",
            rgb: acento,
            origen: format!(
                "color medido de tu logo «{}»",
                nombre_visible(&entrada.logo.ruta)
            ),
        },
        ColorDerivado {
            papel: "fondo",
            rgb: fondo,
            origen: "el color de tu logo oscurecido para que el texto se lea".into(),
        },
        ColorDerivado {
            papel: "texto",
            rgb: texto,
            origen: "el tono de mayor contraste sobre ese fondo".into(),
        },
        ColorDerivado {
            papel: "etiqueta del producto",
            rgb: color_etiqueta,
            origen: format!(
                "color medido de «{}»",
                nombre_visible(&entrada.fotos[0].archivo.ruta)
            ),
        },
    ];
    derivados.append(&mut colores);

    // La etiqueta del producto admite 16 caracteres; si la marca es
    // más larga se recorta declarándolo en el resumen.
    let etiqueta: String = marca.chars().take(16).collect();
    let etiqueta_recortada = etiqueta.chars().count() < marca.chars().count();

    let anuncio = motion::director::AnuncioProducto {
        marca: marca.clone(),
        lema,
        llamada: llamada.clone(),
        beneficios,
        fotos,
        producto: motion::director::Producto3D {
            forma: motion::director::FormaProducto::Bolsa,
            etiqueta,
            color: acento,
            color_etiqueta,
            texto_rgb: texto_sobre(color_etiqueta),
            giros: 1.0,
            inclinacion: 12.0,
            escala: 1.0,
        },
        fondo,
        acento,
        texto,
        duracion,
        fps: entrada.fps,
        bpm: entrada.bpm,
        ancho: if entrada.vertical { 0.5625 } else { 16.0 / 9.0 },
    };
    let pieza = panel::AnuncioProductoPanel {
        start: entrada.inicio,
        anuncio,
    };
    // Validación completa del motor antes de ofrecer la operación:
    // si algo no compone, abstención aquí, no al entregar.
    panel::validar_anuncio_producto(&pieza)?;
    let operacion = panel::op_anuncio(&entrada.id, &pieza)?;

    let mut resumen = vec![
        format!(
            "Anuncio de «{marca}» desde tu logo y {} foto(s): entrada de marca, producto que gira, beneficios y llamada «{llamada}»",
            entrada.fotos.len()
        ),
        format!(
            "Dura {:.0} segundos a {} pulsos por minuto, en formato {}",
            entrada.duracion_s,
            entrada.bpm,
            if entrada.vertical {
                "vertical"
            } else {
                "horizontal"
            }
        ),
        "Los colores salen de tu logo y tus fotos, medidos al importarlos; no tecleaste ninguno"
            .into(),
    ];
    if etiqueta_recortada {
        resumen.push(
            "La etiqueta del producto lleva tu marca recortada a 16 caracteres para que quepa"
                .into(),
        );
    }
    Ok(SolicitudAnuncio {
        clase: "motion_anuncio",
        operacion,
        resumen,
        colores: derivados,
        deshacer: DESHACER_ANUNCIO.into(),
    })
}

/// Entrada del asistente de anuncio de mapa: destino y textos; el
/// color sale del logo elegido, igual que en el de producto.
#[derive(Clone, Debug, PartialEq)]
pub struct EntradaAnuncioMapa {
    pub id: String,
    pub inicio: u64,
    pub logo: ArchivoElegido,
    pub destino: String,
    pub marca: String,
    pub lema: String,
    pub tarjetas: Vec<String>,
    pub duracion_s: f64,
    pub fps: u32,
    pub bpm: u32,
    pub vertical: bool,
}

/// Asistente de anuncio de mapa: destino + logo → solicitud
/// `motion_mapa` válida, con paleta derivada declarada.
pub fn solicitud_anuncio_mapa(entrada: &EntradaAnuncioMapa) -> Result<SolicitudAnuncio> {
    validar_id(&entrada.id)?;
    validar_archivo("tu logo", &entrada.logo)?;
    let color_logo = color_medido("tu logo", &entrada.logo)?;
    let destino = validar_texto("el destino", &entrada.destino, 24)?;
    let marca = validar_texto("el nombre de tu marca", &entrada.marca, 16)?;
    let lema = validar_texto("el lema", &entrada.lema, 40)?;
    if entrada.tarjetas.len() > 3 {
        return Err(err(
            "Asistente: el anuncio de mapa lleva hasta tres tarjetas flotantes",
        ));
    }
    let mut tarjetas = Vec::with_capacity(entrada.tarjetas.len());
    for (i, tarjeta) in entrada.tarjetas.iter().enumerate() {
        tarjetas.push(validar_texto(
            &format!("la tarjeta {}", i + 1),
            tarjeta,
            30,
        )?);
    }
    let duracion = cuadros_desde_segundos(entrada.duracion_s, entrada.fps)?;
    validar_bpm(entrada.bpm)?;

    let acento = color_logo;
    let fondo = oscurecer(color_logo, 0.10);
    let ruta = aclarar(color_logo, 0.35);
    let calle = aclarar(oscurecer(color_logo, 0.35), 0.10);
    let texto = texto_sobre(fondo);
    let colores = vec![
        ColorDerivado {
            papel: "acento y pin",
            rgb: acento,
            origen: format!(
                "color medido de tu logo «{}»",
                nombre_visible(&entrada.logo.ruta)
            ),
        },
        ColorDerivado {
            papel: "ruta luminosa",
            rgb: ruta,
            origen: "el color de tu logo aclarado para que la ruta brille".into(),
        },
        ColorDerivado {
            papel: "fondo del mapa",
            rgb: fondo,
            origen: "el color de tu logo oscurecido".into(),
        },
        ColorDerivado {
            papel: "texto",
            rgb: texto,
            origen: "el tono de mayor contraste sobre ese fondo".into(),
        },
    ];
    // Semilla del mapa procedural derivada del destino: mismo
    // destino, mismo mapa; la persona no elige números.
    let semilla = destino.bytes().fold(7u32, |acc, b| {
        acc.wrapping_mul(31).wrapping_add(u32::from(b))
    });
    let escena = motion::mapa::MapaMotion {
        destino: destino.clone(),
        buscador: "Buscar aquí".into(),
        marca,
        lema: lema.clone(),
        tarjetas,
        fondo,
        calle,
        ruta,
        acento,
        texto,
        duracion,
        fps: entrada.fps,
        bpm: entrada.bpm,
        semilla,
        ancho: if entrada.vertical { 0.5625 } else { 16.0 / 9.0 },
    };
    let pieza = panel::AnuncioMapa {
        start: entrada.inicio,
        escena,
    };
    panel::validar_anuncio_mapa(&pieza)?;
    let operacion = panel::op_mapa(&entrada.id, &pieza)?;
    Ok(SolicitudAnuncio {
        clase: "motion_mapa",
        operacion,
        resumen: vec![
            format!(
                "Anuncio de mapa hacia «{destino}»: buscador que teclea, ruta luminosa, tarjetas flotantes y lema «{lema}»"
            ),
            format!(
                "Dura {:.0} segundos a {} pulsos por minuto, en formato {}",
                entrada.duracion_s,
                entrada.bpm,
                if entrada.vertical {
                    "vertical"
                } else {
                    "horizontal"
                }
            ),
            "Los colores salen de tu logo, medidos al importarlo; no tecleaste ninguno".into(),
        ],
        colores,
        deshacer: DESHACER_ANUNCIO.into(),
    })
}

// --------------------------------------------------------- forma rápida

/// Punto en el lienzo normalizado: 0..=1 en ambos ejes, el mismo
/// espacio en el que la persona arrastra puntos en pantalla.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PuntoNormalizado {
    pub x: f64,
    pub y: f64,
}

/// Formas del catálogo rápido. Globo, cerillo y búho son
/// compuestas: varias partes con nombre, no una silueta suelta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormaRapida {
    Globo,
    Cerillo,
    Buho,
    Circulo,
    RectanguloRedondeado,
    Estrella,
}

impl FormaRapida {
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Globo => "Globo terráqueo",
            Self::Cerillo => "Cerillo encendido",
            Self::Buho => "Búho",
            Self::Circulo => "Círculo",
            Self::RectanguloRedondeado => "Rectángulo redondeado",
            Self::Estrella => "Estrella",
        }
    }
    /// Partes con nombre, en orden de dibujo (fondo → frente).
    pub fn partes(&self) -> &'static [&'static str] {
        match self {
            Self::Globo => &["esfera", "continentes", "meridianos", "brillo"],
            Self::Cerillo => &["palo", "cabeza", "llama", "llama interior"],
            Self::Buho => &[
                "orejas", "alas", "cuerpo", "panza", "ojos", "pupilas", "pico",
            ],
            Self::Circulo => &["círculo"],
            Self::RectanguloRedondeado => &["rectángulo"],
            Self::Estrella => &["estrella"],
        }
    }
}

/// Ficha visible del catálogo: qué es y de qué partes se compone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FichaForma {
    pub forma: FormaRapida,
    pub nombre: &'static str,
    pub descripcion: String,
    pub partes: Vec<&'static str>,
}

/// Catálogo de forma rápida, en lenguaje de editor.
pub fn catalogo_formas() -> Vec<FichaForma> {
    [
        (
            FormaRapida::Globo,
            "Esfera con continentes, meridianos y brillo; sirve de mundo para morphing",
        ),
        (
            FormaRapida::Cerillo,
            "Palo de madera con cabeza y llama en dos tonos",
        ),
        (
            FormaRapida::Buho,
            "Cuerpo con panza, alas, orejas, ojos grandes y pico",
        ),
        (FormaRapida::Circulo, "Círculo liso"),
        (
            FormaRapida::RectanguloRedondeado,
            "Rectángulo de esquinas suaves",
        ),
        (FormaRapida::Estrella, "Estrella de cinco puntas"),
    ]
    .into_iter()
    .map(|(forma, descripcion)| FichaForma {
        forma,
        nombre: forma.nombre(),
        descripcion: descripcion.into(),
        partes: forma.partes().to_vec(),
    })
    .collect()
}

/// Parámetros que la persona sí toca: tamaño, giro, color base
/// (elegido en el selector de color, no tecleado) y detalle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParametrosForma {
    /// Fracción del lienzo que ocupa la forma: mayor que 0, hasta 1.
    pub tamano: f64,
    pub giro_grados: f64,
    pub color: [f32; 3],
    /// 0..=1: más detalle, contornos más finos y más continentes.
    pub detalle: f64,
}

impl Default for ParametrosForma {
    fn default() -> Self {
        Self {
            tamano: 0.8,
            giro_grados: 0.0,
            color: [0.10, 0.35, 0.80],
            detalle: 0.6,
        }
    }
}

/// Una parte compuesta de la forma: contorno cerrado normalizado
/// y color sombreado derivado del color base.
#[derive(Clone, Debug, PartialEq)]
pub struct ParteForma {
    pub nombre: &'static str,
    pub contorno: Vec<PuntoNormalizado>,
    pub color: [f32; 3],
}

/// Forma compuesta lista para poner en la secuencia o usar como
/// etapa de morphing.
#[derive(Clone, Debug, PartialEq)]
pub struct ComposicionForma {
    pub forma: FormaRapida,
    pub nombre: &'static str,
    pub partes: Vec<ParteForma>,
    pub resumen: Vec<String>,
}

fn validar_parametros(p: &ParametrosForma) -> Result<()> {
    if p.tamano.is_nan() || p.giro_grados.is_nan() || p.detalle.is_nan() {
        return Err(err("Forma rápida: un parámetro no es un número"));
    }
    if !p.tamano.is_finite() || !p.giro_grados.is_finite() || !p.detalle.is_finite() {
        return Err(err("Forma rápida: los parámetros no pueden ser infinitos"));
    }
    if p.tamano <= 0.0 {
        return Err(err(
            "Forma rápida: el tamaño tiene que ser mayor que cero; con cero la forma desaparece",
        ));
    }
    if p.tamano > 1.0 {
        return Err(err(
            "Forma rápida: el tamaño no puede pasar del lienzo completo",
        ));
    }
    if !(-360.0..=360.0).contains(&p.giro_grados) {
        return Err(err(
            "Forma rápida: el giro va de una vuelta completa en un sentido a una en el otro",
        ));
    }
    if !(0.0..=1.0).contains(&p.detalle) {
        return Err(err("Forma rápida: el detalle va de mínimo a máximo"));
    }
    if p.color
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
    {
        return Err(err(
            "Forma rápida: el color elegido quedó fuera de cotas; elige otro en el selector",
        ));
    }
    Ok(())
}

/// Elipse paramétrica en coordenadas de forma (-0.5..=0.5).
fn elipse(cx: f64, cy: f64, rx: f64, ry: f64, puntos: usize) -> Vec<PuntoNormalizado> {
    (0..puntos)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / puntos as f64;
            PuntoNormalizado {
                x: cx + rx * a.cos(),
                y: cy + ry * a.sin(),
            }
        })
        .collect()
}

/// Mancha orgánica determinista (continente): radio modulado por
/// senos con semilla fija; misma semilla, misma mancha.
fn mancha(cx: f64, cy: f64, radio: f64, semilla: f64, puntos: usize) -> Vec<PuntoNormalizado> {
    (0..puntos)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / puntos as f64;
            let r = radio
                * (1.0 + 0.28 * (3.0 * a + semilla).sin() + 0.16 * (5.0 * a + semilla * 2.0).cos());
            PuntoNormalizado {
                x: cx + r * a.cos(),
                y: cy + r * 0.8 * a.sin(),
            }
        })
        .collect()
}

/// Gota paramétrica (llama): punta arriba, base redonda abajo.
fn gota(cx: f64, cy: f64, ancho: f64, alto: f64, puntos: usize) -> Vec<PuntoNormalizado> {
    (0..puntos)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / puntos as f64;
            let estrechez = 1.0 - 0.55 * (a.sin() * 0.5 + 0.5);
            PuntoNormalizado {
                x: cx + ancho * a.cos() * estrechez,
                y: cy + alto * a.sin(),
            }
        })
        .collect()
}

fn poligono(puntos: &[(f64, f64)]) -> Vec<PuntoNormalizado> {
    puntos
        .iter()
        .map(|&(x, y)| PuntoNormalizado { x, y })
        .collect()
}

/// Partes en coordenadas de forma (-0.5..=0.5, origen al centro),
/// antes de tamaño y giro. Todo cabe en el círculo de radio 0.45
/// para que girar nunca saque la forma del lienzo.
fn partes_crudas(
    forma: FormaRapida,
    detalle: f64,
    color: [f32; 3],
) -> Vec<(&'static str, Vec<PuntoNormalizado>, [f32; 3])> {
    let fino = 24 + (detalle * 40.0).round() as usize; // 24..=64 puntos
    let claro = aclarar(color, 0.45);
    let oscuro = oscurecer(color, 0.55);
    match forma {
        FormaRapida::Globo => {
            let continentes = [
                mancha(-0.16, -0.14, 0.15, 1.0, fino),
                mancha(0.18, 0.02, 0.12, 2.7, fino),
                mancha(-0.05, 0.22, 0.09, 4.1, fino),
                mancha(0.10, -0.26, 0.08, 5.3, fino),
            ];
            let cuantos = 2 + (detalle * 2.0).round() as usize; // 2..=4
            let mut partes = vec![("esfera", elipse(0.0, 0.0, 0.45, 0.45, fino), color)];
            for continente in continentes.into_iter().take(cuantos) {
                partes.push(("continentes", continente, claro));
            }
            // Meridianos: elipses estrechas sobre la esfera.
            for rx in [0.15, 0.30] {
                partes.push(("meridianos", elipse(0.0, 0.0, rx, 0.45, fino), oscuro));
            }
            partes.push((
                "brillo",
                elipse(-0.18, -0.20, 0.10, 0.06, fino),
                aclarar(color, 0.75),
            ));
            partes
        }
        FormaRapida::Cerillo => vec![
            (
                "palo",
                poligono(&[(-0.045, 0.02), (0.045, 0.02), (0.035, 0.45), (-0.035, 0.45)]),
                [0.85, 0.68, 0.42],
            ),
            ("cabeza", elipse(0.0, -0.03, 0.085, 0.11, fino), oscuro),
            (
                "llama",
                gota(0.0, -0.24, 0.16, 0.21, fino),
                [0.98, 0.55, 0.10],
            ),
            (
                "llama interior",
                gota(0.0, -0.18, 0.085, 0.12, fino),
                [1.0, 0.85, 0.35],
            ),
        ],
        FormaRapida::Buho => vec![
            (
                "orejas",
                poligono(&[(-0.34, -0.18), (-0.30, -0.42), (-0.10, -0.28)]),
                oscuro,
            ),
            (
                "orejas",
                poligono(&[(0.34, -0.18), (0.30, -0.42), (0.10, -0.28)]),
                oscuro,
            ),
            ("alas", elipse(-0.34, 0.08, 0.10, 0.26, fino), oscuro),
            ("alas", elipse(0.34, 0.08, 0.10, 0.26, fino), oscuro),
            ("cuerpo", elipse(0.0, 0.0, 0.34, 0.44, fino), color),
            ("panza", elipse(0.0, 0.16, 0.20, 0.24, fino), claro),
            (
                "ojos",
                elipse(-0.14, -0.16, 0.115, 0.115, fino),
                [0.97, 0.97, 0.95],
            ),
            (
                "ojos",
                elipse(0.14, -0.16, 0.115, 0.115, fino),
                [0.97, 0.97, 0.95],
            ),
            (
                "pupilas",
                elipse(-0.14, -0.16, 0.05, 0.05, fino),
                [0.05, 0.05, 0.08],
            ),
            (
                "pupilas",
                elipse(0.14, -0.16, 0.05, 0.05, fino),
                [0.05, 0.05, 0.08],
            ),
            (
                "pico",
                poligono(&[(-0.07, -0.02), (0.07, -0.02), (0.0, 0.09)]),
                [0.98, 0.65, 0.10],
            ),
        ],
        FormaRapida::Circulo => vec![("círculo", elipse(0.0, 0.0, 0.45, 0.45, fino), color)],
        FormaRapida::RectanguloRedondeado => {
            // Esquinas suaves por muestreo paramétrico de la
            // superelipse: exponente alto, esquinas redondas.
            let contorno = (0..fino)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / fino as f64;
                    let (s, c) = a.sin_cos();
                    let e = 0.35;
                    PuntoNormalizado {
                        x: 0.44 * c.signum() * c.abs().powf(e),
                        y: 0.32 * s.signum() * s.abs().powf(e),
                    }
                })
                .collect();
            vec![("rectángulo", contorno, color)]
        }
        FormaRapida::Estrella => {
            let contorno = (0..10)
                .map(|i| {
                    let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * i as f64 / 5.0;
                    let r = if i % 2 == 0 { 0.45 } else { 0.19 };
                    PuntoNormalizado {
                        x: r * a.cos(),
                        y: r * a.sin(),
                    }
                })
                .collect();
            vec![("estrella", contorno, color)]
        }
    }
}

/// Compone la forma por parámetros: partes con nombre, contornos
/// normalizados 0..=1 ya con tamaño y giro aplicados, colores
/// sombreados derivados del color base. Si al girar algo saliera
/// del lienzo, se abstiene nombrándolo en vez de recortar.
pub fn componer_forma(
    forma: FormaRapida,
    parametros: &ParametrosForma,
) -> Result<ComposicionForma> {
    validar_parametros(parametros)?;
    let (seno, coseno) = parametros.giro_grados.to_radians().sin_cos();
    let mut partes = Vec::new();
    for (nombre, contorno, color) in partes_crudas(forma, parametros.detalle, parametros.color) {
        let mut transformado = Vec::with_capacity(contorno.len());
        for p in contorno {
            let x = (p.x * coseno - p.y * seno) * parametros.tamano + 0.5;
            let y = (p.x * seno + p.y * coseno) * parametros.tamano + 0.5;
            if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                return Err(err(format!(
                    "Forma rápida: «{}» girada así se sale del lienzo; reduce el tamaño o el giro",
                    forma.nombre()
                )));
            }
            transformado.push(PuntoNormalizado { x, y });
        }
        partes.push(ParteForma {
            nombre,
            contorno: transformado,
            color,
        });
    }
    let nombres: Vec<&str> = forma.partes().to_vec();
    Ok(ComposicionForma {
        forma,
        nombre: forma.nombre(),
        resumen: vec![
            format!(
                "{} compuesto de {} parte(s): {}",
                forma.nombre(),
                partes.len(),
                nombres.join(", ")
            ),
            "Los tonos de cada parte se derivan del color que elegiste".into(),
        ],
        partes,
    })
}

/// Paso nombrado foto→silueta: la persona elige la foto y cuánto
/// separa el fondo; el plan declara el paso antes de ejecutarlo,
/// en vez de pedir un contorno ya construido.
#[derive(Clone, Debug, PartialEq)]
pub struct PasoSilueta {
    pub nombre_visible: &'static str,
    pub archivo: PathBuf,
    pub umbral: f64,
    pub descripcion: String,
    pub deshacer: String,
}

pub fn paso_silueta_desde_foto(archivo: &ArchivoElegido, umbral: f64) -> Result<PasoSilueta> {
    validar_archivo("la foto para la silueta", archivo)?;
    if umbral.is_nan() {
        return Err(err(
            "Silueta desde foto: la separación del fondo no es un número",
        ));
    }
    if !umbral.is_finite() {
        return Err(err(
            "Silueta desde foto: la separación del fondo no puede ser infinita",
        ));
    }
    if !(0.0..=1.0).contains(&umbral) {
        return Err(err(
            "Silueta desde foto: la separación del fondo va de mínima a máxima",
        ));
    }
    Ok(PasoSilueta {
        nombre_visible: "Crear silueta desde tu foto",
        archivo: archivo.ruta.clone(),
        umbral,
        descripcion: format!(
            "Se mide «{}», se separa el sujeto del fondo y su contorno queda como forma editable con puntos arrastrables",
            nombre_visible(&archivo.ruta)
        ),
        deshacer: "Deshacer retira la silueta y deja la foto como estaba".into(),
    })
}

/// Solicitud de forma rápida: composición + plan journalable con
/// deshacer descrito (y el paso de silueta si la forma nace de una
/// foto).
#[derive(Clone, Debug, PartialEq)]
pub struct SolicitudForma {
    pub composicion: ComposicionForma,
    pub plan: PlanJournalable,
}

pub fn solicitud_forma_rapida(
    forma: FormaRapida,
    parametros: &ParametrosForma,
    silueta: Option<&PasoSilueta>,
) -> Result<SolicitudForma> {
    let composicion = componer_forma(forma, parametros)?;
    let mut pasos = Vec::new();
    if let Some(paso) = silueta {
        pasos.push(PasoPlan {
            nombre: paso.nombre_visible.into(),
            detalle: paso.descripcion.clone(),
        });
    }
    pasos.push(PasoPlan {
        nombre: format!("Poner {} en la secuencia", forma.nombre()),
        detalle: format!(
            "Entra compuesto de {} parte(s) con nombre, listo para mover, girar y deshacer",
            composicion.partes.len()
        ),
    });
    Ok(SolicitudForma {
        plan: PlanJournalable {
            pasos,
            resumen: composicion.resumen.clone(),
            deshacer:
                "Deshacer retira la forma completa de una vez; rehacer la vuelve a poner igual."
                    .into(),
        },
        composicion,
    })
}

// ------------------------------------------------------------- morphing

/// Punto arrastrable del morphing, normalizado 0..=1. El mismo
/// identificador en cada etapa es la correspondencia automática:
/// la persona arrastra el punto y sabe qué punto es en la forma
/// siguiente sin marcar correspondencias a mano.
#[derive(Clone, Debug, PartialEq)]
pub struct PuntoArrastrable {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// Zona de cambio/recorte normalizada: dónde la forma entrante
/// reemplaza a la saliente (o se recorta) durante la transición.
#[derive(Clone, Debug, PartialEq)]
pub struct ZonaCambio {
    pub nombre: String,
    pub x: f64,
    pub y: f64,
    pub ancho: f64,
    pub alto: f64,
}

/// Una etapa del morphing: forma y sus puntos arrastrables.
#[derive(Clone, Debug, PartialEq)]
pub struct EtapaMorphing {
    pub forma: FormaRapida,
    pub puntos: Vec<PuntoArrastrable>,
}

fn validar_coordenada(papel: &str, valor: f64) -> Result<()> {
    if valor.is_nan() {
        return Err(err(format!("Morphing: {papel} no es un número")));
    }
    if !valor.is_finite() {
        return Err(err(format!("Morphing: {papel} no puede ser infinito")));
    }
    if !(0.0..=1.0).contains(&valor) {
        return Err(err(format!(
            "Morphing: {papel} queda fuera del lienzo; arrastra el punto dentro del cuadro"
        )));
    }
    Ok(())
}

fn validar_zona(zona: &ZonaCambio) -> Result<()> {
    if zona.nombre.trim().is_empty() || zona.nombre.chars().any(char::is_control) {
        return Err(err("Morphing: cada zona de cambio lleva un nombre visible"));
    }
    validar_coordenada(&format!("la esquina de la zona «{}»", zona.nombre), zona.x)?;
    validar_coordenada(&format!("la esquina de la zona «{}»", zona.nombre), zona.y)?;
    for (papel, valor) in [("el ancho", zona.ancho), ("el alto", zona.alto)] {
        if valor.is_nan() || !valor.is_finite() {
            return Err(err(format!(
                "Morphing: {papel} de la zona «{}» no es un número válido",
                zona.nombre
            )));
        }
        if valor <= 0.0 {
            return Err(err(format!(
                "Morphing: {papel} de la zona «{}» tiene que ser mayor que cero",
                zona.nombre
            )));
        }
    }
    if zona.x + zona.ancho > 1.0 || zona.y + zona.alto > 1.0 {
        return Err(err(format!(
            "Morphing: la zona «{}» se sale del lienzo; muévela o hazla más pequeña",
            zona.nombre
        )));
    }
    Ok(())
}

/// Progreso del morphing: finito y entre 0 y 1, con error nombrado
/// por causa (no número, infinito, negativo, mayor que uno). 0 y 1
/// son válidos: son la primera y la última forma exactas.
pub fn validar_progreso(progreso: f64) -> Result<f64> {
    if progreso.is_nan() {
        return Err(err("Morphing: el progreso no es un número"));
    }
    if progreso.is_infinite() {
        return Err(err("Morphing: el progreso no puede ser infinito"));
    }
    if progreso < 0.0 {
        return Err(err(
            "Morphing: el progreso no puede ser negativo; empieza en la primera forma",
        ));
    }
    if progreso > 1.0 {
        return Err(err(
            "Morphing: el progreso no puede pasar de la última forma",
        ));
    }
    Ok(progreso)
}

fn validar_etapas(etapas: &[EtapaMorphing]) -> Result<()> {
    if etapas.len() < 2 {
        return Err(err(
            "Morphing: hacen falta al menos dos formas para transformar una en otra",
        ));
    }
    let referencia = &etapas[0].puntos;
    if referencia.len() < 3 {
        return Err(err(
            "Morphing: cada forma lleva al menos tres puntos arrastrables",
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for punto in referencia {
        if punto.id.trim().is_empty() || !ids.insert(punto.id.as_str()) {
            return Err(err(
                "Morphing: cada punto arrastrable lleva un nombre único para seguirlo entre formas",
            ));
        }
        validar_coordenada(&format!("el punto «{}»", punto.id), punto.x)?;
        validar_coordenada(&format!("el punto «{}»", punto.id), punto.y)?;
    }
    for etapa in &etapas[1..] {
        if etapa.puntos.len() != referencia.len()
            || etapa
                .puntos
                .iter()
                .zip(referencia)
                .any(|(a, b)| a.id != b.id)
        {
            return Err(err(format!(
                "Morphing: «{}» no trae los mismos puntos que la primera forma; la correspondencia automática necesita los mismos puntos en cada etapa",
                etapa.forma.nombre()
            )));
        }
        for punto in &etapa.puntos {
            validar_coordenada(&format!("el punto «{}»", punto.id), punto.x)?;
            validar_coordenada(&format!("el punto «{}»", punto.id), punto.y)?;
        }
    }
    Ok(())
}

/// Morphing automático con estado: etapas, zonas y progreso. Toda
/// mutación valida todo antes de tocar el estado (atomicidad): si
/// un dato es malo, el morphing queda exactamente como estaba.
#[derive(Clone, Debug, PartialEq)]
pub struct MorphingAutomatico {
    etapas: Vec<EtapaMorphing>,
    zonas: Vec<ZonaCambio>,
    progreso: f64,
}

/// Puntos de una forma para morphing: el contorno principal
/// remuestreado a `cuantos` puntos con identificadores estables.
fn puntos_de_forma(forma: FormaRapida, cuantos: usize) -> Vec<PuntoArrastrable> {
    let composicion = componer_forma(forma, &ParametrosForma::default())
        .expect("la forma por defecto siempre compone");
    // Contorno principal: la parte de mayor área aproximada.
    let principal = composicion
        .partes
        .iter()
        .max_by(|a, b| {
            let area = |p: &ParteForma| {
                let (mut minx, mut maxx, mut miny, mut maxy) = (1.0f64, 0.0f64, 1.0f64, 0.0f64);
                for q in &p.contorno {
                    minx = minx.min(q.x);
                    maxx = maxx.max(q.x);
                    miny = miny.min(q.y);
                    maxy = maxy.max(q.y);
                }
                (maxx - minx) * (maxy - miny)
            };
            area(a)
                .partial_cmp(&area(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("toda forma tiene partes");
    (0..cuantos)
        .map(|i| {
            let p = principal.contorno[i * principal.contorno.len() / cuantos];
            PuntoArrastrable {
                id: format!("punto-{:02}", i + 1),
                x: p.x,
                y: p.y,
            }
        })
        .collect()
}

impl MorphingAutomatico {
    pub fn nuevo(etapas: Vec<EtapaMorphing>, zonas: Vec<ZonaCambio>) -> Result<Self> {
        validar_etapas(&etapas)?;
        for zona in &zonas {
            validar_zona(zona)?;
        }
        Ok(Self {
            etapas,
            zonas,
            progreso: 0.0,
        })
    }

    /// La secuencia pedida: mundo → cerillo → búho, con
    /// correspondencia automática por contorno y una zona de
    /// cambio central declarada.
    pub fn mundo_cerillo_buho() -> Self {
        let etapas = [FormaRapida::Globo, FormaRapida::Cerillo, FormaRapida::Buho]
            .into_iter()
            .map(|forma| EtapaMorphing {
                forma,
                puntos: puntos_de_forma(forma, 24),
            })
            .collect();
        Self::nuevo(
            etapas,
            vec![ZonaCambio {
                nombre: "centro del cuadro".into(),
                x: 0.2,
                y: 0.2,
                ancho: 0.6,
                alto: 0.6,
            }],
        )
        .expect("la secuencia mundo-cerillo-búho siempre valida")
    }

    pub fn etapas(&self) -> &[EtapaMorphing] {
        &self.etapas
    }

    pub fn zonas(&self) -> &[ZonaCambio] {
        &self.zonas
    }

    pub fn progreso(&self) -> f64 {
        self.progreso
    }

    /// Correspondencia automática declarada, en lenguaje de editor:
    /// qué punto va a qué punto en cada transición, sin que la
    /// persona marque nada.
    pub fn correspondencia(&self) -> Vec<String> {
        let mut lineas = vec![format!(
            "Correspondencia automática: los {} puntos se siguen por su nombre de forma en forma; no marcas nada a mano",
            self.etapas[0].puntos.len()
        )];
        for par in self.etapas.windows(2) {
            lineas.push(format!(
                "«{}» se transforma en «{}» punto a punto, en el orden del contorno",
                par[0].forma.nombre(),
                par[1].forma.nombre()
            ));
        }
        lineas
    }

    /// Fija el progreso validándolo antes de mutar.
    pub fn fijar_progreso(&mut self, progreso: f64) -> Result<()> {
        self.progreso = validar_progreso(progreso)?;
        Ok(())
    }

    /// Arrastra un punto de una etapa. Valida etapa, punto y
    /// destino antes de mutar: si algo falla, nada se mueve.
    pub fn mover_punto(&mut self, etapa: usize, id: &str, x: f64, y: f64) -> Result<()> {
        let destino = self.indice_punto(etapa, id)?;
        validar_coordenada(&format!("el destino del punto «{id}»"), x)?;
        validar_coordenada(&format!("el destino del punto «{id}»"), y)?;
        self.etapas[etapa].puntos[destino].x = x;
        self.etapas[etapa].puntos[destino].y = y;
        Ok(())
    }

    fn indice_punto(&self, etapa: usize, id: &str) -> Result<usize> {
        let etapa_ref = self
            .etapas
            .get(etapa)
            .ok_or_else(|| err("Morphing: esa etapa no existe en la secuencia de formas"))?;
        etapa_ref
            .puntos
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| err(format!("Morphing: el punto «{id}» no existe en esa forma")))
    }

    /// Aplica de una vez progreso, arrastres y zonas nuevas.
    /// Atomicidad: se valida TODO (progreso, cada arrastre, cada
    /// zona) antes de mutar nada; con un solo dato malo el estado
    /// queda intacto y el error nombra la causa.
    pub fn aplicar(
        &mut self,
        progreso: f64,
        movimientos: &[(usize, String, f64, f64)],
        zonas: &[ZonaCambio],
    ) -> Result<PlanJournalable> {
        // 1) Validar todo, sin tocar el estado.
        let progreso = validar_progreso(progreso)?;
        let mut destinos = Vec::with_capacity(movimientos.len());
        for (etapa, id, x, y) in movimientos {
            let indice = self.indice_punto(*etapa, id)?;
            validar_coordenada(&format!("el destino del punto «{id}»"), *x)?;
            validar_coordenada(&format!("el destino del punto «{id}»"), *y)?;
            destinos.push((*etapa, indice, *x, *y));
        }
        for zona in zonas {
            validar_zona(zona)?;
        }
        // 2) Todo válido: mutar de una vez.
        self.progreso = progreso;
        for (etapa, indice, x, y) in destinos {
            self.etapas[etapa].puntos[indice].x = x;
            self.etapas[etapa].puntos[indice].y = y;
        }
        self.zonas = zonas.to_vec();
        Ok(self.plan())
    }

    /// Puntos interpolados en el progreso actual: en 0 la primera
    /// forma exacta, en 1 la última, y entre etapas el mismo punto
    /// viajando a su correspondencia.
    pub fn puntos_en_progreso(&self) -> Vec<PuntoArrastrable> {
        let tramos = (self.etapas.len() - 1) as f64;
        let posicion = self.progreso * tramos;
        let tramo = (posicion.floor() as usize).min(self.etapas.len() - 2);
        let local = posicion - tramo as f64;
        let (a, b) = (&self.etapas[tramo], &self.etapas[tramo + 1]);
        a.puntos
            .iter()
            .zip(&b.puntos)
            .map(|(pa, pb)| PuntoArrastrable {
                id: pa.id.clone(),
                x: pa.x + (pb.x - pa.x) * local,
                y: pa.y + (pb.y - pa.y) * local,
            })
            .collect()
    }

    /// Plan journalable del morphing tal como está: pasos,
    /// correspondencia declarada, zonas y deshacer descrito.
    pub fn plan(&self) -> PlanJournalable {
        let nombres: Vec<&str> = self.etapas.iter().map(|e| e.forma.nombre()).collect();
        let mut pasos = vec![PasoPlan {
            nombre: format!("Morphing {}", nombres.join(" → ")),
            detalle: format!(
                "{} puntos arrastrables con correspondencia automática y {} zona(s) de cambio",
                self.etapas[0].puntos.len(),
                self.zonas.len()
            ),
        }];
        for zona in &self.zonas {
            pasos.push(PasoPlan {
                nombre: format!("Zona de cambio «{}»", zona.nombre),
                detalle: "Ahí la forma entrante reemplaza a la saliente durante la transición"
                    .into(),
            });
        }
        let mut resumen = vec![format!(
            "Transformación {} con progreso de principio a fin",
            nombres.join(" → ")
        )];
        resumen.extend(self.correspondencia());
        PlanJournalable {
            pasos,
            resumen,
            deshacer:
                "Deshacer retira el morphing completo y deja las formas como estaban; rehacer lo vuelve a poner igual."
                    .into(),
        }
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn archivo_temporal(nombre: &str, color: Option<[f32; 3]>) -> ArchivoElegido {
        let ruta = std::env::temp_dir().join(format!(
            "edit-superficie-asistentes-{}-{nombre}",
            std::process::id()
        ));
        std::fs::write(&ruta, b"imagen de prueba").unwrap();
        ArchivoElegido {
            ruta,
            color_medido: color,
        }
    }

    fn entrada_anuncio() -> EntradaAnuncio {
        EntradaAnuncio {
            id: "anuncio-prueba".into(),
            inicio: 0,
            logo: archivo_temporal("logo.png", Some([0.80, 0.20, 0.10])),
            marca: "Café Sol".into(),
            lema: "Despierta rico".into(),
            llamada: "Pídelo hoy".into(),
            beneficios: vec!["Tueste fresco".into(), "Envío rápido".into()],
            fotos: vec![
                FotoElegida {
                    archivo: archivo_temporal("foto1.jpg", Some([0.90, 0.70, 0.30])),
                    pie: "Frente".into(),
                },
                FotoElegida {
                    archivo: archivo_temporal("foto2.jpg", Some([0.20, 0.50, 0.30])),
                    pie: "En uso".into(),
                },
            ],
            duracion_s: 12.0,
            fps: 30,
            bpm: 120,
            vertical: true,
        }
    }

    fn sin_jerga(lineas: &[String]) {
        for linea in lineas {
            assert!(!linea.contains('{'), "sin JSON a la vista: {linea}");
            assert!(!linea.to_lowercase().contains("digest"), "{linea}");
            assert!(!linea.to_lowercase().contains("payload"), "{linea}");
        }
    }

    #[test]
    fn superficie_asistentes_anuncio_valido_sin_payload() {
        let solicitud = solicitud_anuncio(&entrada_anuncio()).unwrap();
        assert_eq!(solicitud.clase, "motion_anuncio");
        match &solicitud.operacion {
            commands::Edit::SetPrimitive { registro } => {
                assert_eq!(registro.clase, "motion_anuncio");
                assert!(!registro.motivos.is_empty());
            }
            otra => panic!("operación inesperada: {otra:?}"),
        }
        sin_jerga(&solicitud.resumen);
        // Colores derivados declarados con origen, acento = logo.
        let acento = solicitud
            .colores
            .iter()
            .find(|c| c.papel == "acento")
            .unwrap();
        assert_eq!(acento.rgb, [0.80, 0.20, 0.10]);
        assert!(acento.origen.contains("logo"));
        assert!(solicitud.colores.iter().all(|c| !c.origen.is_empty()));
        assert!(solicitud.deshacer.contains("Deshacer"));
    }

    #[test]
    fn superficie_asistentes_anuncio_mapa_valido() {
        let entrada = EntradaAnuncioMapa {
            id: "mapa-prueba".into(),
            inicio: 30,
            logo: archivo_temporal("logo-mapa.png", Some([0.10, 0.60, 0.90])),
            destino: "Casa de Karen".into(),
            marca: "Café Sol".into(),
            lema: "Llega sin vueltas".into(),
            tarjetas: vec!["12 min directo".into()],
            duracion_s: 12.0,
            fps: 30,
            bpm: 120,
            vertical: true,
        };
        let solicitud = solicitud_anuncio_mapa(&entrada).unwrap();
        assert_eq!(solicitud.clase, "motion_mapa");
        match &solicitud.operacion {
            commands::Edit::SetPrimitive { registro } => {
                assert_eq!(registro.clase, "motion_mapa");
            }
            otra => panic!("operación inesperada: {otra:?}"),
        }
        sin_jerga(&solicitud.resumen);
        assert!(solicitud.colores.iter().any(|c| c.papel == "ruta luminosa"));
    }

    #[test]
    fn superficie_asistentes_anuncio_se_abstiene_sin_color_medido() {
        let mut entrada = entrada_anuncio();
        entrada.logo.color_medido = None;
        let error = solicitud_anuncio(&entrada).unwrap_err().to_string();
        assert!(error.contains("me abstengo"), "{error}");
        assert!(error.contains("logo"), "{error}");

        let mut entrada = entrada_anuncio();
        entrada.fotos[1].archivo.color_medido = None;
        let error = solicitud_anuncio(&entrada).unwrap_err().to_string();
        assert!(error.contains("me abstengo"), "{error}");

        // Color medido corrupto (NaN) tampoco entra.
        let mut entrada = entrada_anuncio();
        entrada.logo.color_medido = Some([f32::NAN, 0.0, 0.0]);
        assert!(solicitud_anuncio(&entrada).is_err());
    }

    #[test]
    fn superficie_asistentes_anuncio_valida_archivos_y_textos() {
        // Archivo que ya no está.
        let mut entrada = entrada_anuncio();
        entrada.logo.ruta = std::env::temp_dir().join("edit-no-existe-jamas.png");
        let error = solicitud_anuncio(&entrada).unwrap_err().to_string();
        assert!(error.contains("ya no está"), "{error}");
        // Extensión que no es imagen.
        let mut entrada = entrada_anuncio();
        entrada.fotos[0].archivo = archivo_temporal("notas.txt", Some([0.5, 0.5, 0.5]));
        assert!(solicitud_anuncio(&entrada).is_err());
        // Textos: vacío, demasiado largo, control.
        for marca in ["", "   ", "Una marca larguísima que no cabe", "Mal\u{7}"] {
            let mut entrada = entrada_anuncio();
            entrada.marca = marca.into();
            assert!(solicitud_anuncio(&entrada).is_err(), "marca {marca:?}");
        }
        // Beneficios y fotos fuera de cotas.
        let mut entrada = entrada_anuncio();
        entrada.beneficios.clear();
        assert!(solicitud_anuncio(&entrada).is_err());
        let mut entrada = entrada_anuncio();
        entrada.beneficios = vec!["x".into(); 5];
        assert!(solicitud_anuncio(&entrada).is_err());
        let mut entrada = entrada_anuncio();
        entrada.fotos.clear();
        assert!(solicitud_anuncio(&entrada).is_err());
    }

    #[test]
    fn superficie_asistentes_anuncio_duracion_nan_inf_cero() {
        for duracion in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -3.0,
            1.0,
            999.0,
        ] {
            let mut entrada = entrada_anuncio();
            entrada.duracion_s = duracion;
            let error = solicitud_anuncio(&entrada).unwrap_err().to_string();
            assert!(
                error.contains("duración") || error.contains("dura"),
                "{duracion}: {error}"
            );
        }
    }

    #[test]
    fn superficie_asistentes_catalogo_formas_compuestas() {
        let catalogo = catalogo_formas();
        let nombres: Vec<&str> = catalogo.iter().map(|f| f.nombre).collect();
        assert!(nombres.contains(&"Globo terráqueo"));
        assert!(nombres.contains(&"Cerillo encendido"));
        assert!(nombres.contains(&"Búho"));
        let globo = catalogo
            .iter()
            .find(|f| f.forma == FormaRapida::Globo)
            .unwrap();
        assert!(globo.partes.contains(&"continentes"));
        let cerillo = catalogo
            .iter()
            .find(|f| f.forma == FormaRapida::Cerillo)
            .unwrap();
        assert!(cerillo.partes.contains(&"cabeza") && cerillo.partes.contains(&"llama"));
        let buho = catalogo
            .iter()
            .find(|f| f.forma == FormaRapida::Buho)
            .unwrap();
        assert!(buho.partes.contains(&"ojos") && buho.partes.contains(&"pico"));
    }

    #[test]
    fn superficie_asistentes_compone_globo_cerillo_buho() {
        for forma in [FormaRapida::Globo, FormaRapida::Cerillo, FormaRapida::Buho] {
            let composicion = componer_forma(forma, &ParametrosForma::default()).unwrap();
            assert!(composicion.partes.len() >= 4, "{}", forma.nombre());
            for parte in &composicion.partes {
                assert!(parte.contorno.len() >= 3, "{}", parte.nombre);
                for p in &parte.contorno {
                    assert!((0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y));
                    assert!(p.x.is_finite() && p.y.is_finite());
                }
                assert!(parte.color.iter().all(|v| (0.0..=1.0).contains(v)));
            }
            sin_jerga(&composicion.resumen);
        }
        // El detalle cambia la composición (más continentes).
        let poco = componer_forma(
            FormaRapida::Globo,
            &ParametrosForma {
                detalle: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let mucho = componer_forma(
            FormaRapida::Globo,
            &ParametrosForma {
                detalle: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(mucho.partes.len() > poco.partes.len());
        // Girar 90° sigue dentro del lienzo.
        let girado = componer_forma(
            FormaRapida::Buho,
            &ParametrosForma {
                giro_grados: 90.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!girado.partes.is_empty());
    }

    #[test]
    fn superficie_asistentes_forma_parametros_nan_inf_cero() {
        let base = ParametrosForma::default();
        for parametros in [
            ParametrosForma {
                tamano: f64::NAN,
                ..base
            },
            ParametrosForma {
                tamano: f64::INFINITY,
                ..base
            },
            ParametrosForma {
                tamano: 0.0,
                ..base
            },
            ParametrosForma {
                tamano: -0.5,
                ..base
            },
            ParametrosForma {
                tamano: 1.5,
                ..base
            },
            ParametrosForma {
                giro_grados: f64::NAN,
                ..base
            },
            ParametrosForma {
                detalle: f64::INFINITY,
                ..base
            },
            ParametrosForma {
                detalle: 1.1,
                ..base
            },
            ParametrosForma {
                color: [f32::NAN, 0.0, 0.0],
                ..base
            },
        ] {
            assert!(componer_forma(FormaRapida::Globo, &parametros).is_err());
        }
    }

    #[test]
    fn superficie_asistentes_silueta_paso_nombrado() {
        let foto = archivo_temporal("sujeto.jpg", None);
        let paso = paso_silueta_desde_foto(&foto, 0.5).unwrap();
        assert_eq!(paso.nombre_visible, "Crear silueta desde tu foto");
        assert!(paso.descripcion.contains("sujeto.jpg"));
        for umbral in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
            assert!(paso_silueta_desde_foto(&foto, umbral).is_err(), "{umbral}");
        }
        // Entra como primer paso del plan de forma rápida.
        let solicitud =
            solicitud_forma_rapida(FormaRapida::Buho, &ParametrosForma::default(), Some(&paso))
                .unwrap();
        assert_eq!(
            solicitud.plan.pasos[0].nombre,
            "Crear silueta desde tu foto"
        );
        assert!(solicitud.plan.deshacer.contains("Deshacer"));
        sin_jerga(&solicitud.plan.resumen);
    }

    #[test]
    fn superficie_asistentes_morphing_mundo_cerillo_buho() {
        let mut morphing = MorphingAutomatico::mundo_cerillo_buho();
        assert_eq!(morphing.etapas().len(), 3);
        assert_eq!(morphing.etapas()[0].forma, FormaRapida::Globo);
        assert_eq!(morphing.etapas()[1].forma, FormaRapida::Cerillo);
        assert_eq!(morphing.etapas()[2].forma, FormaRapida::Buho);
        // Correspondencia automática declarada.
        let correspondencia = morphing.correspondencia();
        assert!(correspondencia[0].contains("Correspondencia automática"));
        sin_jerga(&correspondencia);
        // Mismos puntos en cada etapa, normalizados.
        for etapa in morphing.etapas() {
            assert_eq!(etapa.puntos.len(), 24);
            for punto in &etapa.puntos {
                assert!((0.0..=1.0).contains(&punto.x));
                assert!((0.0..=1.0).contains(&punto.y));
            }
        }
        // Progreso 0 / 0.5 / 1 = cada forma exacta.
        assert_eq!(morphing.puntos_en_progreso(), morphing.etapas()[0].puntos);
        morphing.fijar_progreso(0.5).unwrap();
        assert_eq!(morphing.puntos_en_progreso(), morphing.etapas()[1].puntos);
        morphing.fijar_progreso(1.0).unwrap();
        assert_eq!(morphing.puntos_en_progreso(), morphing.etapas()[2].puntos);
        // Intermedio: el punto viaja entre correspondencias.
        morphing.fijar_progreso(0.25).unwrap();
        let medio = morphing.puntos_en_progreso();
        let a = &morphing.etapas()[0].puntos[0];
        let b = &morphing.etapas()[1].puntos[0];
        assert!((medio[0].x - (a.x + b.x) / 2.0).abs() < 1e-9);
        let plan = morphing.plan();
        assert!(plan.pasos[0].nombre.contains("→"));
        assert!(plan.deshacer.contains("Deshacer"));
        sin_jerga(&plan.resumen);
    }

    #[test]
    fn superficie_asistentes_morphing_progreso_nan_inf_negativo_mayor() {
        let mut morphing = MorphingAutomatico::mundo_cerillo_buho();
        morphing.fijar_progreso(0.4).unwrap();
        for (progreso, causa) in [
            (f64::NAN, "no es un número"),
            (f64::INFINITY, "infinito"),
            (f64::NEG_INFINITY, "infinito"),
            (-0.1, "negativo"),
            (1.1, "pasar de la última"),
        ] {
            let error = morphing.fijar_progreso(progreso).unwrap_err().to_string();
            assert!(error.contains(causa), "{progreso}: {error}");
            // El progreso anterior no se mueve con un dato malo.
            assert_eq!(morphing.progreso(), 0.4);
        }
        assert!(validar_progreso(0.0).is_ok());
        assert!(validar_progreso(1.0).is_ok());
    }

    #[test]
    fn superficie_asistentes_morphing_atomicidad() {
        let mut morphing = MorphingAutomatico::mundo_cerillo_buho();
        morphing.fijar_progreso(0.3).unwrap();
        let antes = morphing.clone();
        let zonas_malas = vec![ZonaCambio {
            nombre: "fuera".into(),
            x: 0.8,
            y: 0.8,
            ancho: 0.5,
            alto: 0.1,
        }];
        // Un movimiento bueno + progreso malo: no muta nada.
        assert!(
            morphing
                .aplicar(
                    f64::NAN,
                    &[(0, "punto-01".into(), 0.5, 0.5)],
                    &antes.zonas().to_vec(),
                )
                .is_err()
        );
        assert_eq!(morphing, antes);
        // Movimiento bueno + uno fuera del lienzo: no muta nada.
        assert!(
            morphing
                .aplicar(
                    0.9,
                    &[
                        (0, "punto-01".into(), 0.5, 0.5),
                        (1, "punto-02".into(), 1.5, 0.5),
                    ],
                    &antes.zonas().to_vec(),
                )
                .is_err()
        );
        assert_eq!(morphing, antes);
        // Zona inválida: tampoco.
        assert!(morphing.aplicar(0.9, &[], &zonas_malas).is_err());
        assert_eq!(morphing, antes);
        // Todo válido: muta de una vez y devuelve el plan.
        let plan = morphing
            .aplicar(
                0.9,
                &[(0, "punto-01".into(), 0.5, 0.5)],
                &[ZonaCambio {
                    nombre: "recorte central".into(),
                    x: 0.25,
                    y: 0.25,
                    ancho: 0.5,
                    alto: 0.5,
                }],
            )
            .unwrap();
        assert_eq!(morphing.progreso(), 0.9);
        assert_eq!(morphing.etapas()[0].puntos[0].x, 0.5);
        assert_eq!(morphing.zonas()[0].nombre, "recorte central");
        assert!(
            plan.pasos
                .iter()
                .any(|p| p.nombre.contains("recorte central"))
        );
    }

    #[test]
    fn superficie_asistentes_morphing_arrastre_y_zonas_invalidas() {
        let mut morphing = MorphingAutomatico::mundo_cerillo_buho();
        let antes = morphing.clone();
        for (etapa, id, x, y) in [
            (0, "punto-01", f64::NAN, 0.5),
            (0, "punto-01", f64::INFINITY, 0.5),
            (0, "punto-01", -0.1, 0.5),
            (0, "punto-01", 0.5, 1.1),
            (0, "no-existe", 0.5, 0.5),
            (9, "punto-01", 0.5, 0.5),
        ] {
            assert!(morphing.mover_punto(etapa, id, x, y).is_err());
            assert_eq!(morphing, antes);
        }
        morphing.mover_punto(2, "punto-01", 0.5, 0.5).unwrap();
        assert_eq!(morphing.etapas()[2].puntos[0].x, 0.5);
        // Zonas: ancho 0, NaN, fuera del lienzo.
        for zona in [
            ZonaCambio {
                nombre: "z".into(),
                x: 0.1,
                y: 0.1,
                ancho: 0.0,
                alto: 0.5,
            },
            ZonaCambio {
                nombre: "z".into(),
                x: f64::NAN,
                y: 0.1,
                ancho: 0.5,
                alto: 0.5,
            },
            ZonaCambio {
                nombre: "z".into(),
                x: 0.1,
                y: 0.1,
                ancho: f64::INFINITY,
                alto: 0.5,
            },
            ZonaCambio {
                nombre: "".into(),
                x: 0.1,
                y: 0.1,
                ancho: 0.5,
                alto: 0.5,
            },
        ] {
            assert!(MorphingAutomatico::nuevo(antes.etapas().to_vec(), vec![zona]).is_err());
        }
        // Etapas sin correspondencia: puntos distintos.
        let mut etapas = antes.etapas().to_vec();
        etapas[1].puntos.pop();
        assert!(MorphingAutomatico::nuevo(etapas, vec![]).is_err());
    }
}
