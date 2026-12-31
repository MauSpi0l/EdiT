//! Superficie DOUNO del editor final (paquete 4 de superficie,
//! orden de Mau 2026-12-29): el sitio del mejor editor profesional
//! dentro del mismo programa que los asistentes de Luma.
//!
//! Dos espacios conmutables sin perder estado —**Luma** (rápido
//! e intuitivo: los asistentes hacen casi todo) y **DOUNO** (el
//! mejor profesional: timeline multipista y paneles expertos de
//! VFX, Motion, color, audio y 3D)—, con el playhead, la selección y el rango compartidos: lo
//! que marcas en un espacio es lo que ves en el otro.
//!
//! Backend oculto también en DOUNO: todo lo visible se
//! dice en lenguaje de editor. Los paneles se mapean a las clases
//! del journal y al catálogo que ya existen (`primitivas`,
//! `panel::catalogo`); no se inventa ninguna clase nueva y ninguna
//! clase existente queda sin sitio o sin motivo declarado. Las
//! operaciones de timeline se declaran como la edición journalable
//! real que se enviaría (`commands::Edit`), con su vista previa de
//! geometría, y se abstienen con motivo llano cuando el journal no
//! las puede hacer tal cual: nunca se sustituye otra cosa en
//! silencio. Armonía grafito/iris: los mismos tokens de
//! `ui::theme` (grafito de superficies, un solo acento iris).
//!
//! Sin IA: modelo determinista, validado en cotas y contra NaN /
//! infinitos en cada entrada numérica de la superficie.

#[cfg(test)]
use super::primitivas;
use super::{Result, commands, err, panel};
use douno_core::project_v2::Role;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// ------------------------------------------------------------------ cotas

/// Cota de cordura de la superficie (el journal impone la suya por
/// velocidad de secuencia al aplicar; aquí solo se rechaza lo
/// imposible antes de declarar la operación).
pub const MAX_FOTOGRAMAS_SUPERFICIE: u64 = 10_000_000;
pub const MAX_PISTAS: usize = 64;
pub const MAX_CLIPS: usize = 5_000;
pub const ALTURA_PISTA_MIN_PX: f64 = 24.0;
pub const ALTURA_PISTA_MAX_PX: f64 = 240.0;
pub const ZOOM_MIN_PX_POR_FOTOGRAMA: f64 = 0.01;
pub const ZOOM_MAX_PX_POR_FOTOGRAMA: f64 = 200.0;

fn finito_en(valor: f64, min: f64, max: f64, que: &str) -> Result<f64> {
    if !valor.is_finite() || valor < min || valor > max {
        return Err(err(format!(
            "{que} debe estar entre {min} y {max}; recibido {valor}"
        )));
    }
    Ok(valor)
}

fn id_valido(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-'))
}

fn nombre_valido(nombre: &str) -> bool {
    !nombre.trim().is_empty()
        && nombre.chars().count() <= 80
        && !nombre.chars().any(char::is_control)
}

// ---------------------------------------------------------------- armonía

/// Armonía grafito/iris de la casa, mismos valores que los tokens
/// de `ui::theme`: grafito para superficies, un solo acento iris
/// para selección, foco y gráficos. La superficie DOUNO no
/// introduce colores sueltos por panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Armonia {
    pub nombre: &'static str,
    pub fondo: [u8; 3],
    pub panel: [u8; 3],
    pub campo: [u8; 3],
    pub borde: [u8; 3],
    pub acento: [u8; 3],
    pub acento_superficie: [u8; 3],
    pub texto: [u8; 3],
    pub texto_suave: [u8; 3],
}

pub const ARMONIA_GRAFITO_IRIS: Armonia = Armonia {
    nombre: "Grafito e iris",
    fondo: [13, 15, 20],
    panel: [20, 23, 29],
    campo: [26, 30, 38],
    borde: [38, 43, 52],
    acento: [166, 160, 244],
    acento_superficie: [44, 42, 72],
    texto: [230, 232, 236],
    texto_suave: [139, 147, 161],
};

fn luminancia(rgb: [u8; 3]) -> f64 {
    fn lineal(v: u8) -> f64 {
        let x = f64::from(v) / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lineal(rgb[0]) + 0.7152 * lineal(rgb[1]) + 0.0722 * lineal(rgb[2])
}

/// Contraste WCAG entre dos colores de la armonía; el texto y el
/// acento sobre panel deben leerse sin esfuerzo (≥ 4.5).
pub fn contraste(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (x, y) = (luminancia(a), luminancia(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

// ------------------------------------------------------------- espacios

/// Los dos espacios del editor final. Conmutar no toca el estado
/// de ninguno: el asistente a medias y el panel experto abierto
/// siguen ahí al volver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModoEspacio {
    Luma,
    Douno,
}

impl ModoEspacio {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Luma => "Luma",
            Self::Douno => "DOUNO",
        }
    }
    pub fn descripcion(self) -> &'static str {
        match self {
            Self::Luma => {
                "Rápido e intuitivo: asistentes que montan por ti — anuncio, forma rápida, morphing y corrientes"
            }
            Self::Douno => {
                "El mejor profesional: timeline multipista y paneles expertos de efectos, movimiento, color, sonido y 3D"
            }
        }
    }
    pub fn otro(self) -> Self {
        match self {
            Self::Luma => Self::Douno,
            Self::Douno => Self::Luma,
        }
    }
}

/// Estado de Luma: qué asistente está abierto, en qué
/// paso y el borrador escrito. Sobrevive a ir y volver del
/// espacio DOUNO.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstadoLuma {
    pub asistente: Option<String>,
    pub paso: u32,
    pub borrador: String,
}

impl EstadoLuma {
    pub fn validar(&self) -> Result<()> {
        if self.paso > 64 {
            return Err(err("El asistente tiene demasiados pasos"));
        }
        if self.borrador.chars().count() > 4_000
            || self.borrador.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(err("El borrador del asistente es demasiado largo"));
        }
        if let Some(a) = &self.asistente {
            if !nombre_valido(a) {
                return Err(err("Nombre de asistente no válido"));
            }
        }
        Ok(())
    }
}

/// Lo que ambos espacios comparten: playhead, selección y rango.
/// Es el mismo montaje visto con dos manos distintas.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstadoCompartido {
    pub playhead: u64,
    pub seleccion: Option<String>,
    pub rango: Option<[u64; 2]>,
}

// ------------------------------------------------------ dominios expertos

/// Dominios de los paneles expertos. Cada uno mapea a clases del
/// journal y filas del catálogo que ya existen; el mapa es total:
/// toda clase del journal vive en un dominio o está declarada
/// fuera de los paneles con su motivo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DominioExperto {
    Vfx,
    Motion,
    Color,
    Audio,
    TresD,
}

impl DominioExperto {
    pub const TODOS: [Self; 5] = [
        Self::Vfx,
        Self::Motion,
        Self::Color,
        Self::Audio,
        Self::TresD,
    ];

    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Vfx => "Efectos",
            Self::Motion => "Movimiento",
            Self::Color => "Color",
            Self::Audio => "Sonido",
            Self::TresD => "3D",
        }
    }

    pub fn descripcion(self) -> &'static str {
        match self {
            Self::Vfx => "Recorte por color, máscaras, seguimiento, estabilización y transiciones",
            Self::Motion => "Títulos, sólidos, plantillas, expresiones y anuncios programables",
            Self::Color => "Primarias, curvas, secundaria, cuentagotas y capas de ajuste",
            Self::Audio => "Limpieza de diálogo, mezcla, subtítulos y generación de audio: banda sonora, Foley y EdiT Voice",
            Self::TresD => "Escena 3D con cámara, luces y materiales, y composición nodal",
        }
    }

    /// Clases del journal que este panel aplica con aprobación y
    /// deshacer exactos. Salen de las enumeraciones canónicas de
    /// `primitivas`; la prueba de cobertura lo verifica.
    pub fn clases_journal(self) -> &'static [&'static str] {
        match self {
            Self::Vfx => &[
                "keying",
                "feather_mask",
                "tracked_mask",
                "tracking",
                "stabilization",
                "freeze_reverse",
                "transition",
                "morphing",
                "plugin_wasm",
            ],
            Self::Motion => &[
                "title_keyframes",
                "solid",
                "humo_titulo",
                "motion_template",
                "expression",
                "estilo_animado",
                "plantilla_escena",
                "motion_mapa",
                "motion_anuncio",
                "composicion_html",
                "grafo_creativo",
            ],
            Self::Color => &["color_profesional", "cuentagotas"],
            Self::Audio => &["audio_cleanup", "subtitle_track"],
            Self::TresD => &["scene3d", "video_3d", "forma_rapida", "splats"],
        }
    }

    /// Filas del catálogo del panel que viven en este dominio sin
    /// ser clase del journal (superficies propias del editor).
    pub fn capacidades_catalogo(self) -> &'static [&'static str] {
        match self {
            Self::Vfx => &["blend_clip", "pila_efectos", "multicamara"],
            Self::Motion => &["tipografia_cinetica", "ingenieria_compositiva"],
            Self::Color => &["adjustment_layer", "film_finish", "camera_groups"],
            Self::Audio => &["mezcla", "gen_audio", "edit_voice"],
            Self::TresD => &["nodal", "interop", "web_relieve", "planar_warp"],
        }
    }
}

/// Clases del journal que no viven en los paneles expertos, con el
/// motivo en lenguaje de editor. Nada queda sin sitio en silencio.
pub const CLASES_FUERA_DE_PANELES: [(&str, &str); 5] = [
    ("corrientes", "Vive en Luma: el montaje completo en un clic"),
    (
        "style_reference",
        "Vive en Luma: estilo desde un vídeo de referencia",
    ),
    (
        "motor",
        "No es una herramienta de edición: cómo se procesa el material se declara en el inspector",
    ),
    (
        "raw_frontera",
        "Vive en Importar: material RAW de cámara y cine con inventario",
    ),
    (
        "entrega_nativa",
        "Vive en Entregar, con sus presets y su control de calidad",
    ),
];

/// Una capacidad tal como se ve en DOUNO: nombre, qué
/// hace y cuándo se abstiene. Sin clase, sin huella, sin texto
/// técnico: eso queda dentro.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapacidadVisible {
    pub nombre: String,
    pub que_hace: String,
    pub cuando_se_abstiene: String,
    /// Verdadero si se aplica con aprobación previa y deshacer
    /// exacto (clase del journal); falso si es superficie propia
    /// del panel con su propio gesto.
    pub con_aprobacion_y_deshacer: bool,
}

/// Capacidades visibles de un dominio, leídas del catálogo real
/// del panel: si una fila desaparece del catálogo, esto se
/// abstiene nombrándola en vez de mostrar un panel vacío.
pub fn capacidades_de(dominio: DominioExperto) -> Result<Vec<CapacidadVisible>> {
    let catalogo = panel::catalogo();
    let operaciones = catalogo["operaciones"]
        .as_array()
        .ok_or_else(|| err("El catálogo del panel no está disponible"))?;
    let mut salida = Vec::new();
    for clase in dominio
        .clases_journal()
        .iter()
        .chain(dominio.capacidades_catalogo())
    {
        let fila = operaciones
            .iter()
            .find(|f| f["clase"].as_str() == Some(clase))
            .ok_or_else(|| {
                err(format!(
                    "Falta «{clase}» en el catálogo del panel {}",
                    dominio.etiqueta()
                ))
            })?;
        let texto = |clave: &str| fila[clave].as_str().unwrap_or_default().to_string();
        salida.push(CapacidadVisible {
            nombre: texto("nombre"),
            que_hace: texto("parametros"),
            cuando_se_abstiene: texto("abstencion"),
            con_aprobacion_y_deshacer: fila["en_journal"].as_bool().unwrap_or(false),
        });
    }
    Ok(salida)
}

// ------------------------------------------- ventana oculta y bloques

/// Ventana oculta de conexión con la ayuda inteligente, presente
/// en Luma y en DOUNO por igual. La persona sin programar solo ve
/// un sitio donde pedir con sus palabras; la conexión en sí
/// —cuenta, claves, modelo— nunca se muestra ni se teclea aquí.
/// Es un borde opcional: sin conexión, Luma y DOUNO trabajan
/// igual, porque el editor no depende de ella para editar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoConexion {
    #[default]
    SinConectar,
    Conectada,
    NoDisponible,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VentanaConexionOculta {
    pub estado: EstadoConexion,
}

impl VentanaConexionOculta {
    /// La ventana está en ambos espacios: pedir desde Luma y
    /// seguir en DOUNO es el mismo gesto.
    pub fn presente_en(self, _modo: ModoEspacio) -> bool {
        true
    }

    pub fn puede_pedir(self) -> bool {
        self.estado == EstadoConexion::Conectada
    }

    /// Lo único que la persona lee sobre la conexión.
    pub fn texto_visible(self) -> &'static str {
        match self.estado {
            EstadoConexion::SinConectar => {
                "Pide con tus palabras cuando conectes la ayuda; sin ella, Luma y DOUNO trabajan igual"
            }
            EstadoConexion::Conectada => {
                "Ayuda lista: pide con tus palabras y revisa los bloques que se apilan"
            }
            EstadoConexion::NoDisponible => {
                "La ayuda no está disponible ahora; puedes seguir editando igual"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoReferencia {
    Video,
    Foto,
    Logo,
    Musica,
    Texto,
}

impl TipoReferencia {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Video => "vídeo de referencia",
            Self::Foto => "foto de referencia",
            Self::Logo => "logo",
            Self::Musica => "música de referencia",
            Self::Texto => "texto de referencia",
        }
    }
}

/// Referencia que EdiT estudia antes de construir: su ritmo,
/// paleta y forma guían los bloques, nunca se copia su contenido.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenciaEstudio {
    pub nombre: String,
    pub tipo: TipoReferencia,
}

/// Lo que la persona pide, con sus palabras y sus referencias.
/// Nada de parámetros: eso lo resuelven los bloques.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peticion {
    pub texto: String,
    pub referencias: Vec<ReferenciaEstudio>,
}

impl Peticion {
    pub fn validar(&self) -> Result<()> {
        let texto = self.texto.trim();
        if texto.is_empty() || texto.chars().count() > 1_000 {
            return Err(err(
                "Cuéntame qué quieres en una frase o dos, con tus palabras",
            ));
        }
        if texto.chars().any(|c| c.is_control() && c != '\n') {
            return Err(err("La petición trae caracteres que no se pueden leer"));
        }
        if self.referencias.len() > 16 {
            return Err(err(
                "Demasiadas referencias: trae las que de verdad guían el estilo",
            ));
        }
        for referencia in &self.referencias {
            if !nombre_valido(&referencia.nombre) {
                return Err(err("Una referencia no tiene nombre válido"));
            }
        }
        Ok(())
    }
}

/// Dónde vive un bloque de la pila: en Luma o en un panel de
/// DOUNO. La pila es la misma en ambos espacios; en DOUNO cada
/// bloque se abre en su panel experto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DestinoBloque {
    Luma,
    Panel(DominioExperto),
}

impl DestinoBloque {
    pub fn etiqueta(self) -> String {
        match self {
            Self::Luma => "Luma".to_string(),
            Self::Panel(dominio) => format!("DOUNO · {}", dominio.etiqueta()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrigenBloque {
    TuPeticion,
    ReferenciaEstudiada,
    AjusteManual,
}

impl OrigenBloque {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::TuPeticion => "de tu petición",
            Self::ReferenciaEstudiada => "de estudiar tu referencia",
            Self::AjusteManual => "añadido por ti",
        }
    }
}

/// Bloque profesional apilable: una capacidad real del catálogo,
/// con su sitio en la pila y de qué bloques depende. Apilar es
/// construir: el orden de la pila es el orden en que EdiT arma
/// el montaje, y cada bloque se puede apagar, mover o quitar
/// sin tocar los demás (salvo los que dependen de él, que se
/// nombran antes de quitar nada).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BloqueProfesional {
    pub id: String,
    pub titulo: String,
    pub destino: DestinoBloque,
    /// Nombre visible de la capacidad, tal como sale en el
    /// catálogo del panel; si no existe ahí, el bloque no entra.
    pub capacidad: String,
    pub activo: bool,
    pub origen: OrigenBloque,
    pub depende_de: Vec<String>,
}

impl BloqueProfesional {
    pub fn descripcion_visible(&self) -> String {
        format!(
            "{} ({}, {}){}",
            self.titulo,
            self.destino.etiqueta(),
            self.origen.etiqueta(),
            if self.activo { "" } else { " — apagado" }
        )
    }
}

pub const MAX_BLOQUES: usize = 64;

/// Pila de bloques con la que EdiT construye lo pedido. Se
/// revisa entera antes de aplicar nada: capacidades reales,
/// dependencias hacia atrás (sin ciclos posibles) y cotas.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PilaBloques {
    pub bloques: Vec<BloqueProfesional>,
}

impl PilaBloques {
    pub fn validar(&self) -> Result<()> {
        if self.bloques.len() > MAX_BLOQUES {
            return Err(err(
                "La pila tiene demasiados bloques para revisarla de un vistazo",
            ));
        }
        let catalogo = panel::catalogo();
        let nombres: HashSet<&str> = catalogo["operaciones"]
            .as_array()
            .map(|ops| ops.iter().filter_map(|f| f["nombre"].as_str()).collect())
            .unwrap_or_default();
        let mut vistos: HashSet<&str> = HashSet::new();
        for bloque in &self.bloques {
            if !id_valido(&bloque.id) || vistos.contains(bloque.id.as_str()) {
                return Err(err(format!(
                    "Bloque repetido o sin nombre válido: {}",
                    bloque.id
                )));
            }
            if !nombre_valido(&bloque.titulo) {
                return Err(err("Un bloque no tiene título válido"));
            }
            if !nombres.contains(bloque.capacidad.as_str()) {
                return Err(err(format!(
                    "«{}» no es una capacidad del editor: no se apila lo que no existe",
                    bloque.capacidad
                )));
            }
            for dependencia in &bloque.depende_de {
                if dependencia == &bloque.id {
                    return Err(err(format!("«{}» depende de sí mismo", bloque.titulo)));
                }
                if !vistos.contains(dependencia.as_str()) {
                    return Err(err(format!(
                        "«{}» depende de un bloque que va después en la pila o no existe",
                        bloque.titulo
                    )));
                }
            }
            vistos.insert(bloque.id.as_str());
        }
        Ok(())
    }

    pub fn apilar(&mut self, bloque: BloqueProfesional) -> Result<()> {
        let antes = self.clone();
        self.bloques.push(bloque);
        if let Err(e) = self.validar() {
            *self = antes;
            return Err(e);
        }
        Ok(())
    }

    /// Quitar un bloque del que dependen otros se abstiene
    /// nombrándolos: nada se cae en silencio.
    pub fn quitar(&mut self, id: &str) -> Result<BloqueProfesional> {
        let posicion = self
            .bloques
            .iter()
            .position(|b| b.id == id)
            .ok_or_else(|| err("Ese bloque ya no está en la pila"))?;
        let dependientes: Vec<&str> = self
            .bloques
            .iter()
            .filter(|b| b.depende_de.iter().any(|d| d == id))
            .map(|b| b.titulo.as_str())
            .collect();
        if !dependientes.is_empty() {
            return Err(err(format!(
                "Antes de quitarlo, revisa lo que depende de él: {}",
                dependientes.join(", ")
            )));
        }
        Ok(self.bloques.remove(posicion))
    }

    pub fn mover(&mut self, id: &str, nueva_posicion: usize) -> Result<()> {
        let posicion = self
            .bloques
            .iter()
            .position(|b| b.id == id)
            .ok_or_else(|| err("Ese bloque ya no está en la pila"))?;
        if nueva_posicion >= self.bloques.len() {
            return Err(err("Esa posición no existe en la pila"));
        }
        let antes = self.clone();
        let bloque = self.bloques.remove(posicion);
        self.bloques.insert(nueva_posicion, bloque);
        if let Err(e) = self.validar() {
            *self = antes;
            return Err(e);
        }
        Ok(())
    }

    pub fn alternar_activo(&mut self, id: &str) -> Result<bool> {
        let bloque = self
            .bloques
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or_else(|| err("Ese bloque ya no está en la pila"))?;
        bloque.activo = !bloque.activo;
        Ok(bloque.activo)
    }

    pub fn descripciones_visibles(&self) -> Vec<String> {
        self.bloques
            .iter()
            .map(BloqueProfesional::descripcion_visible)
            .collect()
    }
}

/// Propone la pila que construye una petición: primero estudiar
/// las referencias, después apilar los bloques profesionales que
/// la petición nombra. Contrato de superficie determinista —la
/// conexión oculta propone, la pila se valida igual venga de
/// donde venga— y si no se entiende qué construir, se abstiene
/// pidiendo otra frase en vez de inventar una pila.
pub fn proponer_pila(peticion: &Peticion) -> Result<PilaBloques> {
    peticion.validar()?;
    let texto = peticion.texto.to_lowercase();
    let pide = |palabras: &[&str]| palabras.iter().any(|p| texto.contains(p));
    let mut pila = PilaBloques::default();
    let mut siguiente = 0usize;
    let mut apilar = |pila: &mut PilaBloques,
                      titulo: &str,
                      destino: DestinoBloque,
                      capacidad: &str,
                      origen: OrigenBloque,
                      depende_de: Vec<String>| {
        siguiente += 1;
        pila.bloques.push(BloqueProfesional {
            id: format!("bloque-{siguiente}"),
            titulo: titulo.to_string(),
            destino,
            capacidad: capacidad.to_string(),
            activo: true,
            origen,
            depende_de,
        });
    };
    // Estudiar referencias va primero: todo lo demás se apoya ahí.
    let base: Vec<String> = if peticion.referencias.is_empty() {
        Vec::new()
    } else {
        let nombres = peticion
            .referencias
            .iter()
            .map(|r| format!("{} ({})", r.nombre, r.tipo.etiqueta()))
            .collect::<Vec<_>>()
            .join(", ");
        apilar(
            &mut pila,
            &format!("Estudiar referencia: {nombres}"),
            DestinoBloque::Luma,
            "Estilo por referencia",
            OrigenBloque::ReferenciaEstudiada,
            Vec::new(),
        );
        vec!["bloque-1".to_string()]
    };
    if pide(&["corrientes", "montaje completo", "ritmo", "al ritmo"]) {
        apilar(
            &mut pila,
            "Montaje al ritmo",
            DestinoBloque::Luma,
            "Corrientes: el montaje completo en un clic",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "mapa",
        "ubicación",
        "ubicacion",
        "cómo llegar",
        "como llegar",
    ]) {
        apilar(
            &mut pila,
            "Anuncio de mapa",
            DestinoBloque::Panel(DominioExperto::Motion),
            "Anuncio de mapa",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    } else if pide(&["anuncio", "logo", "producto", "vender"]) {
        apilar(
            &mut pila,
            "Anuncio desde tu logo y tus fotos",
            DestinoBloque::Panel(DominioExperto::Motion),
            "Anuncio de producto desde logo y fotos",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&["3d", "gire", "girando", "órbita", "orbita"]) {
        apilar(
            &mut pila,
            "Producto en 3D",
            DestinoBloque::Panel(DominioExperto::TresD),
            "Escena 3D (cámara, luces y materiales)",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "fondo verde",
        "recorte",
        "máscara",
        "mascara",
        "quitar el fondo",
    ]) {
        apilar(
            &mut pila,
            "Recorte y máscara",
            DestinoBloque::Panel(DominioExperto::Vfx),
            "Recorte por color (keying)",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "transición",
        "transicion",
        "transiciones",
        "pasar de un plano",
    ]) {
        apilar(
            &mut pila,
            "Transiciones entre planos",
            DestinoBloque::Panel(DominioExperto::Vfx),
            "Transiciones entre planos",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "título",
        "titulo",
        "titulos",
        "títulos",
        "texto animado",
        "nombre en pantalla",
    ]) {
        apilar(
            &mut pila,
            "Título animado",
            DestinoBloque::Panel(DominioExperto::Motion),
            "Título animado",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "color",
        "paleta",
        "look",
        "tono de cine",
        "corrección",
        "correccion",
    ]) {
        apilar(
            &mut pila,
            "Color de la pieza",
            DestinoBloque::Panel(DominioExperto::Color),
            "Color profesional (primarias, curvas y secundaria)",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "subtítulo",
        "subtitulo",
        "subtítulos",
        "subtitulos",
        "transcri",
    ]) {
        apilar(
            &mut pila,
            "Subtítulos desde la voz",
            DestinoBloque::Panel(DominioExperto::Audio),
            "Pista de subtítulos",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pide(&[
        "sonido",
        "audio",
        "diálogo",
        "dialogo",
        "ruido",
        "voz limpia",
        "música",
        "musica",
    ]) {
        apilar(
            &mut pila,
            "Sonido limpio",
            DestinoBloque::Panel(DominioExperto::Audio),
            "Limpieza de diálogo",
            OrigenBloque::TuPeticion,
            base.clone(),
        );
    }
    if pila.bloques.is_empty() {
        return Err(err(
            "No entendí qué construir: dime qué quieres ver y oír, o trae una referencia y la estudio",
        ));
    }
    pila.validar()?;
    Ok(pila)
}

// ---------------------------------------------------------------- layout

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zona {
    /// Material y estructura, a la izquierda del visor.
    Material,
    /// Visor de programa, en el centro.
    Visor,
    /// Paneles expertos en pestañas, a la derecha.
    Paneles,
    /// Timeline multipista, abajo a todo lo ancho.
    Timeline,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelLayout {
    pub dominio: DominioExperto,
    pub zona: Zona,
    /// Ancho que toma el panel cuando es la pestaña activa, como
    /// fracción de la ventana.
    pub proporcion: f64,
    pub visible: bool,
}

/// Disposición de DOUNO (LayoutDouno): material a la izquierda,
/// visor en el centro, paneles expertos en pestañas a la derecha
/// y timeline abajo. El visor nunca baja de un cuarto de ventana:
/// si el layout lo ahoga, se abstiene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutDouno {
    pub paneles: Vec<PanelLayout>,
    pub proporcion_material: f64,
    pub proporcion_timeline: f64,
}

impl Default for LayoutDouno {
    fn default() -> Self {
        Self {
            paneles: DominioExperto::TODOS
                .into_iter()
                .map(|dominio| PanelLayout {
                    dominio,
                    zona: Zona::Paneles,
                    proporcion: 0.28,
                    visible: true,
                })
                .collect(),
            proporcion_material: 0.18,
            proporcion_timeline: 0.34,
        }
    }
}

impl LayoutDouno {
    pub fn validar(&self) -> Result<()> {
        finito_en(
            self.proporcion_material,
            0.10,
            0.40,
            "El ancho del material",
        )?;
        finito_en(self.proporcion_timeline, 0.15, 0.70, "El alto del timeline")?;
        let mut vistos = HashSet::new();
        for panel in &self.paneles {
            if !vistos.insert(panel.dominio) {
                return Err(err(format!(
                    "El panel {} está dos veces en la disposición",
                    panel.dominio.etiqueta()
                )));
            }
            if panel.zona != Zona::Paneles {
                return Err(err(format!(
                    "El panel {} debe vivir en la zona de paneles",
                    panel.dominio.etiqueta()
                )));
            }
            finito_en(
                panel.proporcion,
                0.15,
                0.60,
                &format!("El ancho del panel {}", panel.dominio.etiqueta()),
            )?;
        }
        for dominio in DominioExperto::TODOS {
            if !vistos.contains(&dominio) {
                return Err(err(format!(
                    "Falta el panel {} en la disposición",
                    dominio.etiqueta()
                )));
            }
        }
        // El visor conserva al menos un cuarto de la ventana con la
        // pestaña activa más ancha.
        let panel_max = self
            .paneles
            .iter()
            .filter(|p| p.visible)
            .map(|p| p.proporcion)
            .fold(0.0_f64, f64::max);
        if 1.0 - self.proporcion_material - panel_max < 0.25 {
            return Err(err(
                "La disposición ahoga el visor: deja al menos un cuarto de ventana para el programa",
            ));
        }
        Ok(())
    }

    pub fn redimensionar_panel(&mut self, dominio: DominioExperto, proporcion: f64) -> Result<()> {
        finito_en(proporcion, 0.15, 0.60, "El ancho del panel")?;
        let antes = self.clone();
        let panel = self
            .paneles
            .iter_mut()
            .find(|p| p.dominio == dominio)
            .ok_or_else(|| err(format!("No hay panel {}", dominio.etiqueta())))?;
        panel.proporcion = proporcion;
        if let Err(e) = self.validar() {
            *self = antes;
            return Err(e);
        }
        Ok(())
    }

    pub fn mostrar(&mut self, dominio: DominioExperto, visible: bool) -> Result<()> {
        let antes = self.clone();
        let panel = self
            .paneles
            .iter_mut()
            .find(|p| p.dominio == dominio)
            .ok_or_else(|| err(format!("No hay panel {}", dominio.etiqueta())))?;
        panel.visible = visible;
        if let Err(e) = self.validar() {
            *self = antes;
            return Err(e);
        }
        Ok(())
    }
}

// -------------------------------------------------------------- timeline

/// Tipos de pista del timeline multipista. Vídeo, diálogo, música
/// y títulos son pistas de la secuencia; subtítulos y ajuste son
/// pistas de superficie sobre lo que ya existe (la pista de
/// subtítulos aprobada y las capas de ajuste de color), sin
/// inventar un rol nuevo en el documento.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoPista {
    Video,
    Dialogo,
    Musica,
    Titulos,
    Subtitulos,
    Ajuste,
}

impl TipoPista {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Video => "Vídeo",
            Self::Dialogo => "Diálogo",
            Self::Musica => "Música",
            Self::Titulos => "Títulos",
            Self::Subtitulos => "Subtítulos",
            Self::Ajuste => "Ajuste de color",
        }
    }

    /// Rol de la secuencia al que corresponde, si lo hay. Interno:
    /// la superficie habla de pistas, no de roles.
    fn rol_secuencia(self) -> Option<Role> {
        match self {
            Self::Video => Some(Role::Video),
            Self::Dialogo => Some(Role::Dialogue),
            Self::Musica => Some(Role::Music),
            Self::Titulos => Some(Role::Graphics),
            Self::Subtitulos | Self::Ajuste => None,
        }
    }

    fn es_audio(self) -> bool {
        matches!(self, Self::Dialogo | Self::Musica)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pista {
    pub id: String,
    pub tipo: TipoPista,
    pub nombre: String,
    pub altura_px: f64,
    pub visible: bool,
    pub bloqueada: bool,
    /// Solo tiene sentido en pistas de sonido.
    pub silenciada: bool,
    pub solo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSuperficie {
    pub id: String,
    pub pista: String,
    pub nombre: String,
    /// Inicio en fotogramas de la secuencia.
    pub inicio: u64,
    pub duracion: u64,
    pub bloqueado: bool,
    /// Grupo vinculado (vídeo con su diálogo, por ejemplo).
    pub vinculado: Option<String>,
}

impl ClipSuperficie {
    pub fn fin(&self) -> u64 {
        self.inicio.saturating_add(self.duracion)
    }
}

/// Timeline multipista de DOUNO. Es la
/// geometría de superficie: las operaciones se declaran contra el
/// journal real y la vista previa muestra el resultado antes de
/// aprobar; el journal decide al aplicar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimelineDouno {
    pub duracion_fotogramas: u64,
    /// De arriba abajo en pantalla.
    pub pistas: Vec<Pista>,
    pub clips: Vec<ClipSuperficie>,
}

impl TimelineDouno {
    /// Pila inicial: ajuste y títulos sobre el vídeo, subtítulos
    /// visibles, diálogo y música debajo.
    pub fn plantilla(duracion_fotogramas: u64) -> Result<Self> {
        let pista = |id: &str, tipo: TipoPista, nombre: &str, altura: f64| Pista {
            id: id.into(),
            tipo,
            nombre: nombre.into(),
            altura_px: altura,
            visible: true,
            bloqueada: false,
            silenciada: false,
            solo: false,
        };
        let t = Self {
            duracion_fotogramas,
            pistas: vec![
                pista("ajuste-1", TipoPista::Ajuste, "Ajuste 1", 36.0),
                pista("titulos-1", TipoPista::Titulos, "Títulos 1", 44.0),
                pista("subtitulos-1", TipoPista::Subtitulos, "Subtítulos", 36.0),
                pista("video-1", TipoPista::Video, "Vídeo 1", 72.0),
                pista("dialogo-1", TipoPista::Dialogo, "Diálogo 1", 56.0),
                pista("musica-1", TipoPista::Musica, "Música", 56.0),
            ],
            clips: Vec::new(),
        };
        t.validar()?;
        Ok(t)
    }

    pub fn validar(&self) -> Result<()> {
        if self.duracion_fotogramas == 0 || self.duracion_fotogramas > MAX_FOTOGRAMAS_SUPERFICIE {
            return Err(err("La duración de la secuencia está fuera de cotas"));
        }
        if self.pistas.is_empty() || self.pistas.len() > MAX_PISTAS {
            return Err(err("El timeline necesita entre 1 y 64 pistas"));
        }
        if self.clips.len() > MAX_CLIPS {
            return Err(err("Demasiados clips en el timeline"));
        }
        let mut pistas = HashSet::new();
        let mut subtitulos = 0;
        for pista in &self.pistas {
            if !id_valido(&pista.id) || !pistas.insert(pista.id.as_str()) {
                return Err(err(format!(
                    "Pista repetida o sin nombre válido: {}",
                    pista.id
                )));
            }
            if !nombre_valido(&pista.nombre) {
                return Err(err("Nombre de pista no válido"));
            }
            finito_en(
                pista.altura_px,
                ALTURA_PISTA_MIN_PX,
                ALTURA_PISTA_MAX_PX,
                &format!("El alto de la pista {}", pista.nombre),
            )?;
            if (pista.silenciada || pista.solo) && !pista.tipo.es_audio() {
                return Err(err(format!(
                    "Solo las pistas de sonido se silencian o se escuchan en solo: {}",
                    pista.nombre
                )));
            }
            if pista.tipo == TipoPista::Subtitulos {
                subtitulos += 1;
            }
        }
        if subtitulos > 1 {
            return Err(err(
                "Hay una sola pista de subtítulos: la aprobada para la secuencia",
            ));
        }
        if !self.pistas.iter().any(|p| p.tipo == TipoPista::Video) {
            return Err(err("El timeline necesita al menos una pista de vídeo"));
        }
        let mut clips = HashSet::new();
        for clip in &self.clips {
            if !id_valido(&clip.id) || !clips.insert(clip.id.as_str()) {
                return Err(err(format!(
                    "Clip repetido o sin nombre válido: {}",
                    clip.id
                )));
            }
            if !nombre_valido(&clip.nombre) {
                return Err(err("Nombre de clip no válido"));
            }
            if !pistas.contains(clip.pista.as_str()) {
                return Err(err(format!(
                    "El clip «{}» está en una pista que no existe",
                    clip.nombre
                )));
            }
            if clip.duracion == 0
                || clip
                    .inicio
                    .checked_add(clip.duracion)
                    .is_none_or(|fin| fin > self.duracion_fotogramas)
            {
                return Err(err(format!(
                    "El clip «{}» se sale de la secuencia",
                    clip.nombre
                )));
            }
            if let Some(grupo) = &clip.vinculado {
                if !id_valido(grupo) {
                    return Err(err("Grupo vinculado no válido"));
                }
            }
        }
        // Sin solapes dentro de cada pista.
        for pista in &self.pistas {
            let mut en_pista: Vec<&ClipSuperficie> =
                self.clips.iter().filter(|c| c.pista == pista.id).collect();
            en_pista.sort_by_key(|c| c.inicio);
            for par in en_pista.windows(2) {
                if par[1].inicio < par[0].fin() {
                    return Err(err(format!(
                        "«{}» y «{}» se solapan en {}",
                        par[0].nombre, par[1].nombre, pista.nombre
                    )));
                }
            }
        }
        Ok(())
    }

    fn pista_de(&self, clip: &ClipSuperficie) -> Result<&Pista> {
        self.pistas
            .iter()
            .find(|p| p.id == clip.pista)
            .ok_or_else(|| {
                err(format!(
                    "El clip «{}» está en una pista que no existe",
                    clip.nombre
                ))
            })
    }

    fn clip(&self, id: &str) -> Result<&ClipSuperficie> {
        self.clips
            .iter()
            .find(|c| c.id == id)
            .ok_or_else(|| err("Ese clip ya no está en el timeline"))
    }

    /// Solo los planos de vídeo se recortan, cortan y arrastran
    /// como edición journalable directa; el resto se abstiene
    /// nombrando su vía, en vez de mover otra cosa en silencio.
    fn clip_de_video_editable(&self, id: &str) -> Result<&ClipSuperficie> {
        let clip = self.clip(id)?;
        let pista = self.pista_de(clip)?;
        if pista.tipo != TipoPista::Video {
            let via = match pista.tipo {
                TipoPista::Titulos => "los títulos se mueven y se editan desde su pista",
                TipoPista::Subtitulos => {
                    "los subtítulos se corrigen cue a cue en su pista aprobada"
                }
                TipoPista::Ajuste => {
                    "las capas de ajuste se reordenan, duplican y apagan desde Color"
                }
                TipoPista::Dialogo | TipoPista::Musica => {
                    "el sonido vinculado sigue a su plano de vídeo"
                }
                TipoPista::Video => unreachable!(),
            };
            return Err(err(format!("«{}» no se recorta así: {via}", clip.nombre)));
        }
        if clip.bloqueado || pista.bloqueada {
            return Err(err(format!(
                "«{}» está bloqueado: desbloquéalo antes de editarlo",
                clip.nombre
            )));
        }
        Ok(clip)
    }

    /// Recorte (trim) declarado: nuevos inicio y fin del plano,
    /// sin mover a los demás. Vista previa + edición journalable.
    pub fn planificar_trim(
        &self,
        clip_id: &str,
        nuevo_inicio: u64,
        nuevo_fin: u64,
    ) -> Result<OperacionDeclarada> {
        self.validar()?;
        let clip = self.clip_de_video_editable(clip_id)?.clone();
        if nuevo_inicio >= nuevo_fin || nuevo_fin > self.duracion_fotogramas {
            return Err(err(format!(
                "El recorte de «{}» debe quedar dentro de la secuencia y durar al menos un fotograma",
                clip.nombre
            )));
        }
        let mut previa = self.clone();
        let destino = previa
            .clips
            .iter_mut()
            .find(|c| c.id == clip.id)
            .expect("clip presente");
        destino.inicio = nuevo_inicio;
        destino.duracion = nuevo_fin - nuevo_inicio;
        previa.validar().map_err(|_| {
            err(format!(
                "El recorte de «{}» chocaría con un vecino en su pista",
                clip.nombre
            ))
        })?;
        Ok(OperacionDeclarada {
            descripcion: format!(
                "Recortar «{}» a los fotogramas {nuevo_inicio}–{nuevo_fin}",
                clip.nombre
            ),
            edicion_journal: commands::Edit::TrimVideo {
                id: clip.id.clone(),
                start_frame: nuevo_inicio as i64,
                end_frame: nuevo_fin as i64,
            },
            transaccion_propia: true,
            vista_previa: previa,
        })
    }

    /// Corte (split) declarado en un fotograma interior del plano.
    pub fn planificar_split(
        &self,
        clip_id: &str,
        en_fotograma: u64,
        nuevo_id: &str,
    ) -> Result<OperacionDeclarada> {
        self.validar()?;
        let clip = self.clip_de_video_editable(clip_id)?.clone();
        if en_fotograma <= clip.inicio || en_fotograma >= clip.fin() {
            return Err(err(format!(
                "El corte debe caer dentro de «{}», no en su borde",
                clip.nombre
            )));
        }
        if !id_valido(nuevo_id) || self.clips.iter().any(|c| c.id == nuevo_id) {
            return Err(err(
                "La segunda mitad del corte necesita un nombre nuevo y válido",
            ));
        }
        let mut previa = self.clone();
        let segunda = ClipSuperficie {
            id: nuevo_id.to_string(),
            inicio: en_fotograma,
            duracion: clip.fin() - en_fotograma,
            ..clip.clone()
        };
        let primera = previa
            .clips
            .iter_mut()
            .find(|c| c.id == clip.id)
            .expect("clip presente");
        primera.duracion = en_fotograma - clip.inicio;
        previa.clips.push(segunda);
        previa.validar()?;
        Ok(OperacionDeclarada {
            descripcion: format!("Cortar «{}» en el fotograma {en_fotograma}", clip.nombre),
            edicion_journal: commands::Edit::SplitVideo {
                id: clip.id.clone(),
                at_frame: en_fotograma as i64,
                new_id: nuevo_id.to_string(),
            },
            transaccion_propia: true,
            vista_previa: previa,
        })
    }

    /// Ripple declarado: el plano crece o encoge por su fin (o se
    /// recorta por su inicio) y todo lo que sigue se arrastra,
    /// salvo la cama de música que cubre la secuencia entera, que
    /// se ajusta a la nueva duración. Espejo de la geometría del
    /// journal; si un vecino bloqueado o cruzado lo impide, se
    /// abstiene antes de declarar nada.
    pub fn planificar_ripple(
        &self,
        clip_id: &str,
        borde: Borde,
        delta_fotogramas: i64,
    ) -> Result<OperacionDeclarada> {
        self.validar()?;
        let clip = self.clip_de_video_editable(clip_id)?.clone();
        if delta_fotogramas == 0 || delta_fotogramas.unsigned_abs() > MAX_FOTOGRAMAS_SUPERFICIE {
            return Err(err("El arrastre debe mover al menos un fotograma"));
        }
        // Desplazamiento que sufren los que siguen y nuevo fin del
        // plano, según el borde (semántica del journal).
        let (desplazamiento, nuevo_fin) = match borde {
            Borde::Fin => (delta_fotogramas, clip.fin() as i64 + delta_fotogramas),
            Borde::Inicio => (-delta_fotogramas, clip.fin() as i64 - delta_fotogramas),
        };
        if nuevo_fin <= clip.inicio as i64 {
            return Err(err(format!(
                "«{}» desaparecería con ese arrastre",
                clip.nombre
            )));
        }
        let nueva_duracion = self.duracion_fotogramas as i64 + desplazamiento;
        if nueva_duracion <= 0 || nueva_duracion as u64 > MAX_FOTOGRAMAS_SUPERFICIE {
            return Err(err("La secuencia quedaría fuera de cotas con ese arrastre"));
        }
        let frontera = clip.fin();
        let mut previa = self.clone();
        previa.duracion_fotogramas = nueva_duracion as u64;
        for otro in &mut previa.clips {
            if otro.id == clip.id {
                otro.duracion = (nuevo_fin - clip.inicio as i64) as u64;
                continue;
            }
            let pista = self
                .pistas
                .iter()
                .find(|p| p.id == otro.pista)
                .expect("pista validada");
            let cama_musica = pista.tipo == TipoPista::Musica
                && otro.inicio == 0
                && otro.fin() == self.duracion_fotogramas;
            if cama_musica {
                if otro.bloqueado || pista.bloqueada {
                    return Err(err(
                        "La cama de música está bloqueada y el arrastre la ajustaría",
                    ));
                }
                otro.duracion = nueva_duracion as u64;
                continue;
            }
            if otro.inicio < frontera && otro.fin() > frontera {
                return Err(err(format!(
                    "El arrastre cruzaría «{}» en {}: córtalo o muévelo antes",
                    otro.nombre, pista.nombre
                )));
            }
            if otro.inicio >= frontera {
                if otro.bloqueado || pista.bloqueada {
                    return Err(err(format!(
                        "«{}» está bloqueado y el arrastre lo movería",
                        otro.nombre
                    )));
                }
                let nuevo_inicio = otro.inicio as i64 + desplazamiento;
                if nuevo_inicio < 0 {
                    return Err(err(format!(
                        "«{}» saldría de la secuencia con ese arrastre",
                        otro.nombre
                    )));
                }
                otro.inicio = nuevo_inicio as u64;
            }
        }
        previa.validar().map_err(|_| {
            err(format!(
                "El arrastre de «{}» chocaría con un vecino",
                clip.nombre
            ))
        })?;
        let (descripcion, edicion_journal) = match borde {
            Borde::Fin => (
                format!(
                    "Arrastrar el fin de «{}» {delta_fotogramas:+} fotogramas y todo lo que sigue",
                    clip.nombre
                ),
                commands::Edit::RippleVideo {
                    id: clip.id.clone(),
                    delta_frames: delta_fotogramas,
                },
            ),
            Borde::Inicio => (
                format!(
                    "Recortar el inicio de «{}» {delta_fotogramas:+} fotogramas arrastrando lo que sigue",
                    clip.nombre
                ),
                commands::Edit::RippleStartVideo {
                    id: clip.id.clone(),
                    delta_frames: delta_fotogramas,
                },
            ),
        };
        Ok(OperacionDeclarada {
            descripcion,
            edicion_journal,
            transaccion_propia: true,
            vista_previa: previa,
        })
    }

    /// Eliminar un rango arrastrando el resto (ripple de rango)
    /// sobre las pistas de vídeo declaradas.
    pub fn planificar_eliminar_rango(
        &self,
        inicio: u64,
        fin: u64,
        prefijo: &str,
    ) -> Result<OperacionDeclarada> {
        self.validar()?;
        if inicio >= fin || fin > self.duracion_fotogramas {
            return Err(err(
                "El rango a eliminar debe quedar dentro de la secuencia",
            ));
        }
        if !id_valido(prefijo) {
            return Err(err("Nombre de operación no válido"));
        }
        let pistas_video: Vec<String> = self
            .pistas
            .iter()
            .filter(|p| p.tipo == TipoPista::Video)
            .map(|p| p.id.clone())
            .collect();
        let ancho = fin - inicio;
        let mut previa = self.clone();
        previa.duracion_fotogramas -= ancho;
        if previa.duracion_fotogramas == 0 {
            return Err(err("Eliminar el rango dejaría la secuencia vacía"));
        }
        previa
            .clips
            .retain(|c| !(c.inicio >= inicio && c.fin() <= fin));
        for clip in &mut previa.clips {
            if clip.inicio >= fin {
                clip.inicio -= ancho;
            } else if clip.inicio < fin && clip.fin() > inicio {
                if pistas_video.contains(&clip.pista) {
                    return Err(err(format!(
                        "El rango cruzaría «{}»: córtalo en los bordes antes de eliminarlo",
                        clip.nombre
                    )));
                }
                // Pistas no vídeo (música, títulos): el rango se
                // recorta de su duración, sin perder el clip.
                let solape = clip.fin().min(fin) - clip.inicio.max(inicio);
                clip.duracion -= solape;
                if clip.inicio > inicio {
                    clip.inicio = inicio;
                }
            }
        }
        previa.validar()?;
        Ok(OperacionDeclarada {
            descripcion: format!("Eliminar los fotogramas {inicio}–{fin} arrastrando el resto"),
            edicion_journal: commands::Edit::RippleRange {
                prefix: prefijo.to_string(),
                start: inicio as i64,
                end: fin as i64,
                tracks: pistas_video,
            },
            transaccion_propia: true,
            vista_previa: previa,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Borde {
    Inicio,
    Fin,
}

/// Operación de timeline declarada y lista para aprobar: qué se
/// hará en lenguaje de editor, la edición journalable exacta que
/// se enviará (en su propia transacción, como exige el journal
/// para recortes avanzados) y la geometría resultante en vista
/// previa. Nada se aplica hasta aprobarla.
#[derive(Clone, Debug, PartialEq)]
pub struct OperacionDeclarada {
    pub descripcion: String,
    pub edicion_journal: commands::Edit,
    pub transaccion_propia: bool,
    pub vista_previa: TimelineDouno,
}

// ---------------------------------------------------------------- atajos

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccionDouno {
    ReproducirPausar,
    Retroceder,
    Avanzar,
    FotogramaAnterior,
    FotogramaSiguiente,
    SaltoAnterior,
    SaltoSiguiente,
    IrAlInicio,
    IrAlFin,
    MarcarEntrada,
    MarcarSalida,
    CortarEnPlayhead,
    RippleInicio,
    RippleFin,
    Deshacer,
    Rehacer,
    AlternarEspacio,
    PanelEfectos,
    PanelMovimiento,
    PanelColor,
    PanelSonido,
    Panel3d,
    AjusteMagnetico,
    ZoomAcercar,
    ZoomAlejar,
    ZoomAjustar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbitoAtajo {
    /// En todo el editor.
    Global,
    /// Con el timeline enfocado y sin estar escribiendo texto.
    Timeline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Atajo {
    pub combinacion: &'static str,
    pub accion: AccionDouno,
    pub descripcion: &'static str,
    pub ambito: AmbitoAtajo,
}

/// Atajos de DOUNO por defecto, en la memoria muscular de
/// quien viene de otros editores: J/K/L, I/O, Q/W de ripple,
/// corte en el playhead y paneles por número.
pub const ATAJOS_DOUNO: &[Atajo] = &[
    Atajo {
        combinacion: "Espacio",
        accion: AccionDouno::ReproducirPausar,
        descripcion: "Reproducir o pausar",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "J",
        accion: AccionDouno::Retroceder,
        descripcion: "Reproducir hacia atrás",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "K",
        accion: AccionDouno::ReproducirPausar,
        descripcion: "Pausar",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "L",
        accion: AccionDouno::Avanzar,
        descripcion: "Reproducir hacia adelante",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Izquierda",
        accion: AccionDouno::FotogramaAnterior,
        descripcion: "Un fotograma atrás",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Derecha",
        accion: AccionDouno::FotogramaSiguiente,
        descripcion: "Un fotograma adelante",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Shift+Izquierda",
        accion: AccionDouno::SaltoAnterior,
        descripcion: "Diez fotogramas atrás",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Shift+Derecha",
        accion: AccionDouno::SaltoSiguiente,
        descripcion: "Diez fotogramas adelante",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Inicio",
        accion: AccionDouno::IrAlInicio,
        descripcion: "Ir al inicio de la secuencia",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Fin",
        accion: AccionDouno::IrAlFin,
        descripcion: "Ir al fin de la secuencia",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "I",
        accion: AccionDouno::MarcarEntrada,
        descripcion: "Marcar entrada del rango",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "O",
        accion: AccionDouno::MarcarSalida,
        descripcion: "Marcar salida del rango",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Ctrl+K",
        accion: AccionDouno::CortarEnPlayhead,
        descripcion: "Cortar el plano en el playhead",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Q",
        accion: AccionDouno::RippleInicio,
        descripcion: "Recortar el inicio arrastrando lo que sigue",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "W",
        accion: AccionDouno::RippleFin,
        descripcion: "Arrastrar el fin y todo lo que sigue",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "S",
        accion: AccionDouno::AjusteMagnetico,
        descripcion: "Ajuste magnético a bordes y playhead",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Ctrl+Z",
        accion: AccionDouno::Deshacer,
        descripcion: "Deshacer",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Ctrl+Shift+Z",
        accion: AccionDouno::Rehacer,
        descripcion: "Rehacer",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+Tab",
        accion: AccionDouno::AlternarEspacio,
        descripcion: "Cambiar entre Luma y DOUNO sin perder nada",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+1",
        accion: AccionDouno::PanelEfectos,
        descripcion: "Panel de efectos",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+2",
        accion: AccionDouno::PanelMovimiento,
        descripcion: "Panel de movimiento",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+3",
        accion: AccionDouno::PanelColor,
        descripcion: "Panel de color",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+4",
        accion: AccionDouno::PanelSonido,
        descripcion: "Panel de sonido",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Alt+5",
        accion: AccionDouno::Panel3d,
        descripcion: "Panel 3D",
        ambito: AmbitoAtajo::Global,
    },
    Atajo {
        combinacion: "Ctrl+=",
        accion: AccionDouno::ZoomAcercar,
        descripcion: "Acercar el timeline",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Ctrl+-",
        accion: AccionDouno::ZoomAlejar,
        descripcion: "Alejar el timeline",
        ambito: AmbitoAtajo::Timeline,
    },
    Atajo {
        combinacion: "Ctrl+0",
        accion: AccionDouno::ZoomAjustar,
        descripcion: "Ver la secuencia entera",
        ambito: AmbitoAtajo::Timeline,
    },
];

const TECLAS_NOMBRADAS: [&str; 10] = [
    "Espacio",
    "Inicio",
    "Fin",
    "Izquierda",
    "Derecha",
    "Arriba",
    "Abajo",
    "Tab",
    "Enter",
    "Escape",
];

/// Normaliza una combinación («ctrl + shift + z» → «Ctrl+Shift+Z»)
/// y rechaza lo que no es una combinación de verdad.
pub fn normalizar_combinacion(combinacion: &str) -> Result<String> {
    let partes: Vec<&str> = combinacion.split('+').map(str::trim).collect();
    if partes.is_empty() || partes.iter().any(|p| p.is_empty()) || partes.len() > 4 {
        return Err(err(format!(
            "Combinación de teclas no válida: {combinacion}"
        )));
    }
    let (modificadores, tecla) = partes.split_at(partes.len() - 1);
    let mut vistos = HashSet::new();
    let mut salida: Vec<String> = Vec::new();
    for m in modificadores {
        let canonico = match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl",
            "alt" => "Alt",
            "shift" | "mayus" | "mayús" => "Shift",
            "meta" | "cmd" | "super" => "Meta",
            _ => return Err(err(format!("Modificador no conocido: {m}"))),
        };
        if !vistos.insert(canonico) {
            return Err(err(format!("Modificador repetido: {m}")));
        }
        salida.push(canonico.to_string());
    }
    let tecla = tecla[0];
    let canonica = if tecla.chars().count() == 1 {
        let c = tecla.chars().next().expect("un carácter");
        if !(c.is_ascii_alphanumeric() || matches!(c, '=' | '-' | '[' | ']' | ',' | '.')) {
            return Err(err(format!("Tecla no válida: {tecla}")));
        }
        c.to_ascii_uppercase().to_string()
    } else if let Some(nombre) = TECLAS_NOMBRADAS
        .iter()
        .find(|n| n.eq_ignore_ascii_case(tecla))
    {
        (*nombre).to_string()
    } else {
        return Err(err(format!("Tecla no conocida: {tecla}")));
    };
    salida.push(canonica);
    Ok(salida.join("+"))
}

/// Ninguna combinación puede hacer dos cosas a la vez.
pub fn validar_atajos(atajos: &[Atajo]) -> Result<()> {
    let mut vistos = HashSet::new();
    for atajo in atajos {
        let normalizada = normalizar_combinacion(atajo.combinacion)?;
        if normalizada != atajo.combinacion {
            return Err(err(format!(
                "Atajo sin normalizar: {} debería ser {normalizada}",
                atajo.combinacion
            )));
        }
        if !vistos.insert(normalizada) {
            return Err(err(format!(
                "La combinación {} ya hace otra cosa",
                atajo.combinacion
            )));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtajoPersonalizado {
    pub accion: AccionDouno,
    pub combinacion: String,
}

// --------------------------------------------------------- estado completo

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstadoDouno {
    pub layout: LayoutDouno,
    pub dominio_activo: DominioExperto,
    pub timeline: TimelineDouno,
    pub zoom_px_por_fotograma: f64,
    pub desplazamiento_fotogramas: u64,
    pub atajos_personalizados: Vec<AtajoPersonalizado>,
}

impl EstadoDouno {
    pub fn validar(&self) -> Result<()> {
        self.layout.validar()?;
        self.timeline.validar()?;
        finito_en(
            self.zoom_px_por_fotograma,
            ZOOM_MIN_PX_POR_FOTOGRAMA,
            ZOOM_MAX_PX_POR_FOTOGRAMA,
            "El zoom del timeline",
        )?;
        if self.desplazamiento_fotogramas > self.timeline.duracion_fotogramas {
            return Err(err("La vista del timeline empieza después del fin"));
        }
        // Atajos efectivos: los de la casa con los personalizados
        // encima; ninguna combinación puede quedar duplicada.
        let mut efectivos: Vec<(String, AccionDouno)> = ATAJOS_DOUNO
            .iter()
            .map(|a| (a.combinacion.to_string(), a.accion))
            .collect();
        let mut personalizadas = HashSet::new();
        for personalizado in &self.atajos_personalizados {
            if !personalizadas.insert(personalizado.accion) {
                return Err(err("Una acción tiene dos atajos personalizados"));
            }
            let combinacion = normalizar_combinacion(&personalizado.combinacion)?;
            efectivos.retain(|(_, accion)| *accion != personalizado.accion);
            if efectivos.iter().any(|(c, _)| *c == combinacion) {
                return Err(err(format!(
                    "La combinación {combinacion} ya hace otra cosa"
                )));
            }
            efectivos.push((combinacion, personalizado.accion));
        }
        Ok(())
    }

    pub fn fijar_zoom(&mut self, zoom: f64) -> Result<()> {
        self.zoom_px_por_fotograma = finito_en(
            zoom,
            ZOOM_MIN_PX_POR_FOTOGRAMA,
            ZOOM_MAX_PX_POR_FOTOGRAMA,
            "El zoom del timeline",
        )?;
        Ok(())
    }

    pub fn activar_dominio(&mut self, dominio: DominioExperto) -> Result<()> {
        self.layout.mostrar(dominio, true)?;
        self.dominio_activo = dominio;
        Ok(())
    }
}

fn armonia_grafito_iris() -> Armonia {
    ARMONIA_GRAFITO_IRIS
}

/// La superficie completa del editor final: dos espacios, un solo
/// montaje. Conmutar solo cambia el modo; el estado de ambos
/// espacios y lo compartido quedan intactos.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuperficieEditor {
    pub modo: ModoEspacio,
    pub luma: EstadoLuma,
    pub douno: EstadoDouno,
    pub compartido: EstadoCompartido,
    /// Ventana oculta de conexión: pedir con palabras en Luma y
    /// en DOUNO, sin ver la conexión.
    pub conexion: VentanaConexionOculta,
    /// Pila de bloques con la que se construye lo pedido; la
    /// misma en ambos espacios, revisable bloque a bloque.
    pub pila: PilaBloques,
    #[serde(skip, default = "armonia_grafito_iris")]
    pub armonia: Armonia,
}

impl SuperficieEditor {
    pub fn nueva(duracion_fotogramas: u64) -> Result<Self> {
        let superficie = Self {
            modo: ModoEspacio::Luma,
            luma: EstadoLuma::default(),
            douno: EstadoDouno {
                layout: LayoutDouno::default(),
                dominio_activo: DominioExperto::Vfx,
                timeline: TimelineDouno::plantilla(duracion_fotogramas)?,
                zoom_px_por_fotograma: 2.0,
                desplazamiento_fotogramas: 0,
                atajos_personalizados: Vec::new(),
            },
            compartido: EstadoCompartido::default(),
            conexion: VentanaConexionOculta::default(),
            pila: PilaBloques::default(),
            armonia: ARMONIA_GRAFITO_IRIS,
        };
        superficie.validar()?;
        Ok(superficie)
    }

    /// Cambia de espacio sin perder nada: ni el asistente a
    /// medias, ni el panel abierto, ni el playhead.
    pub fn conmutar(&mut self, modo: ModoEspacio) {
        self.modo = modo;
    }

    pub fn alternar(&mut self) {
        self.modo = self.modo.otro();
    }

    pub fn validar(&self) -> Result<()> {
        self.luma.validar()?;
        self.douno.validar()?;
        self.pila.validar()?;
        let duracion = self.douno.timeline.duracion_fotogramas;
        if self.compartido.playhead > duracion {
            return Err(err("El playhead está después del fin de la secuencia"));
        }
        if let Some([inicio, fin]) = self.compartido.rango {
            if inicio >= fin || fin > duracion {
                return Err(err("El rango marcado debe quedar dentro de la secuencia"));
            }
        }
        if let Some(seleccion) = &self.compartido.seleccion {
            if !self.douno.timeline.clips.iter().any(|c| &c.id == seleccion) {
                return Err(err("El clip seleccionado ya no está en el timeline"));
            }
        }
        if contraste(self.armonia.texto, self.armonia.panel) < 4.5
            || contraste(self.armonia.acento, self.armonia.panel) < 4.5
        {
            return Err(err(
                "La armonía no se lee: texto y acento deben contrastar sobre el panel",
            ));
        }
        Ok(())
    }

    /// Pedir con palabras desde la ventana oculta, en Luma o en
    /// DOUNO: EdiT estudia las referencias y apila los bloques
    /// profesionales que construyen lo pedido, listos para
    /// revisar. Sin conexión se abstiene sin bloquear la edición.
    pub fn pedir(&mut self, peticion: &Peticion) -> Result<usize> {
        if !self.conexion.puede_pedir() {
            return Err(err(self.conexion.texto_visible()));
        }
        let pila = proponer_pila(peticion)?;
        let cuantos = pila.bloques.len();
        self.pila = pila;
        Ok(cuantos)
    }

    /// Lo que la superficie dice de sí misma, en lenguaje de
    /// editor: espacios, panel activo, pistas y atajos clave.
    pub fn resumen_visible(&self) -> Vec<String> {
        let mut lineas = vec![
            format!(
                "Espacio {}: {}",
                self.modo.etiqueta(),
                self.modo.descripcion()
            ),
            format!(
                "Panel {}: {}",
                self.douno.dominio_activo.etiqueta(),
                self.douno.dominio_activo.descripcion()
            ),
            format!(
                "Timeline de {} fotogramas con {} pistas: {}",
                self.douno.timeline.duracion_fotogramas,
                self.douno.timeline.pistas.len(),
                self.douno
                    .timeline
                    .pistas
                    .iter()
                    .map(|p| p.nombre.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            format!("Armonía {}", self.armonia.nombre.to_lowercase()),
            self.conexion.texto_visible().to_string(),
        ];
        if !self.pila.bloques.is_empty() {
            lineas.push(format!(
                "Bloques apilados para construirlo: {}",
                self.pila.descripciones_visibles().join("; ")
            ));
        }
        if self.modo == ModoEspacio::Douno {
            lineas.push("Corta con Ctrl+K, arrastra con Q y W, deshaz con Ctrl+Z".to_string());
        }
        lineas
    }
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str, pista: &str, inicio: u64, duracion: u64) -> ClipSuperficie {
        ClipSuperficie {
            id: id.into(),
            pista: pista.into(),
            nombre: format!("Plano {id}"),
            inicio,
            duracion,
            bloqueado: false,
            vinculado: None,
        }
    }

    fn timeline() -> TimelineDouno {
        let mut t = TimelineDouno::plantilla(300).unwrap();
        t.clips = vec![
            clip("v1", "video-1", 0, 100),
            clip("v2", "video-1", 100, 100),
            clip("v3", "video-1", 200, 100),
            clip("musica", "musica-1", 0, 300),
            clip("titulo", "titulos-1", 10, 60),
        ];
        t.validar().unwrap();
        t
    }

    #[test]
    fn superficie_profesional_conmuta_sin_perder_estado() {
        let mut s = SuperficieEditor::nueva(300).unwrap();
        s.luma.asistente = Some("Anuncio".into());
        s.luma.paso = 2;
        s.luma.borrador = "Logo y tres beneficios".into();
        s.douno.timeline = timeline();
        s.douno.activar_dominio(DominioExperto::Color).unwrap();
        s.douno.fijar_zoom(4.5).unwrap();
        s.compartido.playhead = 120;
        s.compartido.seleccion = Some("v2".into());
        s.compartido.rango = Some([100, 200]);
        let luma = s.luma.clone();
        let douno = s.douno.clone();
        let compartido = s.compartido.clone();

        assert_eq!(ModoEspacio::Luma.etiqueta(), "Luma");
        assert_eq!(ModoEspacio::Douno.etiqueta(), "DOUNO");
        assert!(
            ModoEspacio::Luma
                .descripcion()
                .contains("Rápido e intuitivo")
        );
        assert!(
            ModoEspacio::Douno
                .descripcion()
                .contains("mejor profesional")
        );
        s.conmutar(ModoEspacio::Douno);
        assert_eq!(s.modo, ModoEspacio::Douno);
        assert_eq!(s.luma, luma);
        assert_eq!(s.douno, douno);
        assert_eq!(s.compartido, compartido);
        s.alternar();
        assert_eq!(s.modo, ModoEspacio::Luma);
        assert_eq!(s.luma, luma);
        assert_eq!(s.douno, douno);
        s.validar().unwrap();
    }

    #[test]
    fn superficie_profesional_toda_clase_tiene_sitio_o_motivo() {
        // Cobertura total y sin duplicados sobre las enumeraciones
        // canónicas: ningún panel inventa clases y ninguna clase
        // del journal queda huérfana.
        let mut asignadas: Vec<&str> = Vec::new();
        for dominio in DominioExperto::TODOS {
            for clase in dominio.clases_journal() {
                assert!(
                    primitivas::ambito_de(clase).is_some(),
                    "{clase} no es clase del journal"
                );
                asignadas.push(clase);
            }
        }
        for (clase, motivo) in CLASES_FUERA_DE_PANELES {
            assert!(primitivas::ambito_de(clase).is_some(), "{clase}");
            assert!(!motivo.is_empty());
            asignadas.push(clase);
        }
        let unicas: HashSet<&&str> = asignadas.iter().collect();
        assert_eq!(unicas.len(), asignadas.len(), "clase asignada dos veces");
        let canonicas: Vec<&str> = primitivas::CLASES_CLIP
            .iter()
            .chain(primitivas::CLASES_GRAFICO.iter())
            .chain(primitivas::CLASES_SECUENCIA.iter())
            .copied()
            .collect();
        assert_eq!(asignadas.len(), canonicas.len());
        for clase in canonicas {
            assert!(asignadas.contains(&clase), "clase sin sitio: {clase}");
        }
        // Las clases del panel experto viven en dominios.
        for clase in panel::CLASES_PANEL {
            assert!(
                DominioExperto::TODOS
                    .iter()
                    .any(|d| d.clases_journal().contains(&clase)),
                "clase de panel sin dominio: {clase}"
            );
        }
    }

    #[test]
    fn superficie_profesional_capacidades_del_catalogo_en_lenguaje_llano() {
        for dominio in DominioExperto::TODOS {
            let capacidades = capacidades_de(dominio).unwrap();
            assert_eq!(
                capacidades.len(),
                dominio.clases_journal().len() + dominio.capacidades_catalogo().len(),
                "{}",
                dominio.etiqueta()
            );
            for capacidad in &capacidades {
                assert!(!capacidad.nombre.is_empty(), "{}", dominio.etiqueta());
                assert!(!capacidad.que_hace.is_empty(), "{}", capacidad.nombre);
                assert!(
                    !capacidad.cuando_se_abstiene.is_empty(),
                    "{}",
                    capacidad.nombre
                );
            }
            // Las del journal se aprueban y deshacen; las de
            // superficie propia, no se promete lo que no es.
            let con_deshacer = capacidades
                .iter()
                .filter(|c| c.con_aprobacion_y_deshacer)
                .count();
            assert_eq!(
                con_deshacer,
                dominio.clases_journal().len(),
                "{}",
                dominio.etiqueta()
            );
        }
    }

    #[test]
    fn superficie_profesional_backend_oculto_en_todo_lo_visible() {
        let mut s = SuperficieEditor::nueva(300).unwrap();
        s.conmutar(ModoEspacio::Douno);
        let mut visible = s.resumen_visible();
        for dominio in DominioExperto::TODOS {
            visible.push(dominio.etiqueta().to_string());
            visible.push(dominio.descripcion().to_string());
            for capacidad in capacidades_de(dominio).unwrap() {
                visible.push(capacidad.nombre);
                visible.push(capacidad.que_hace);
                visible.push(capacidad.cuando_se_abstiene);
            }
        }
        for (_, motivo) in CLASES_FUERA_DE_PANELES {
            visible.push(motivo.to_string());
        }
        for atajo in ATAJOS_DOUNO {
            visible.push(atajo.descripcion.to_string());
        }
        for estado in [
            EstadoConexion::SinConectar,
            EstadoConexion::Conectada,
            EstadoConexion::NoDisponible,
        ] {
            visible.push(VentanaConexionOculta { estado }.texto_visible().to_string());
        }
        let pila = proponer_pila(&Peticion {
            texto: "Anuncio con logo, color de cine y subtítulos".into(),
            referencias: vec![ReferenciaEstudio {
                nombre: "Referencia".into(),
                tipo: TipoReferencia::Video,
            }],
        })
        .unwrap();
        visible.extend(pila.descripciones_visibles());
        let prohibido = [
            "json",
            "digest",
            "sha-256",
            "sha256",
            "panel-op",
            "_edit_",
            "/1000",
            "ppm",
            "payload",
            "prompt",
            "token",
            "mcp",
            "api key",
            "clave de acceso",
        ];
        for linea in &visible {
            let baja = linea.to_lowercase();
            for token in prohibido {
                assert!(!baja.contains(token), "jerga visible «{token}» en: {linea}");
            }
        }
    }

    #[test]
    fn superficie_profesional_layout_valida_y_no_ahoga_el_visor() {
        let mut layout = LayoutDouno::default();
        layout.validar().unwrap();
        layout
            .redimensionar_panel(DominioExperto::Color, 0.40)
            .unwrap();
        assert_eq!(
            layout
                .paneles
                .iter()
                .find(|p| p.dominio == DominioExperto::Color)
                .unwrap()
                .proporcion,
            0.40
        );
        // NaN, infinito y fuera de cotas: abstención y sin cambio.
        for mala in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -0.2,
            0.61,
            2.0,
        ] {
            assert!(
                layout
                    .redimensionar_panel(DominioExperto::Color, mala)
                    .is_err(),
                "{mala}"
            );
            assert_eq!(
                layout
                    .paneles
                    .iter()
                    .find(|p| p.dominio == DominioExperto::Color)
                    .unwrap()
                    .proporcion,
                0.40
            );
        }
        // Panel ancho + material ancho ahogan el visor: se abstiene
        // y el layout anterior queda intacto.
        layout.proporcion_material = 0.40;
        assert!(
            layout
                .redimensionar_panel(DominioExperto::Vfx, 0.60)
                .is_err()
        );
        layout.proporcion_material = 0.18;
        // Falta un dominio o sobra uno: no valida.
        let mut incompleto = LayoutDouno::default();
        incompleto
            .paneles
            .retain(|p| p.dominio != DominioExperto::TresD);
        assert!(incompleto.validar().is_err());
        let mut duplicado = LayoutDouno::default();
        duplicado.paneles.push(duplicado.paneles[0].clone());
        assert!(duplicado.validar().is_err());
    }

    #[test]
    fn superficie_profesional_timeline_multipista_y_cotas() {
        let t = timeline();
        let tipos: Vec<TipoPista> = t.pistas.iter().map(|p| p.tipo).collect();
        for esperado in [
            TipoPista::Video,
            TipoPista::Dialogo,
            TipoPista::Musica,
            TipoPista::Titulos,
            TipoPista::Subtitulos,
            TipoPista::Ajuste,
        ] {
            assert!(tipos.contains(&esperado), "{esperado:?}");
        }
        // Roles de secuencia donde los hay; subtítulos y ajuste son
        // superficie sobre lo existente, sin rol inventado.
        assert_eq!(TipoPista::Video.rol_secuencia(), Some(Role::Video));
        assert_eq!(TipoPista::Titulos.rol_secuencia(), Some(Role::Graphics));
        assert_eq!(TipoPista::Subtitulos.rol_secuencia(), None);
        assert_eq!(TipoPista::Ajuste.rol_secuencia(), None);

        let mut mala = timeline();
        mala.pistas[3].altura_px = f64::NAN;
        assert!(mala.validar().is_err());
        mala.pistas[3].altura_px = f64::INFINITY;
        assert!(mala.validar().is_err());
        mala.pistas[3].altura_px = 10.0;
        assert!(mala.validar().is_err());
        mala = timeline();
        mala.clips.push(clip("v4", "video-1", 50, 100));
        assert!(mala.validar().is_err(), "solape en la misma pista");
        mala = timeline();
        mala.clips.push(clip("v4", "video-1", 290, 20));
        assert!(mala.validar().is_err(), "fuera de la secuencia");
        mala = timeline();
        mala.clips.push(clip("v1", "dialogo-1", 0, 10));
        assert!(mala.validar().is_err(), "id repetido");
        mala = timeline();
        mala.pistas[3].silenciada = true;
        assert!(mala.validar().is_err(), "silenciar vídeo no tiene sentido");
        assert!(TimelineDouno::plantilla(0).is_err());
        assert!(TimelineDouno::plantilla(MAX_FOTOGRAMAS_SUPERFICIE + 1).is_err());
    }

    #[test]
    fn superficie_profesional_trim_split_ripple_declarados_journalables() {
        let t = timeline();

        let trim = t.planificar_trim("v2", 110, 190).unwrap();
        assert!(trim.transaccion_propia);
        assert_eq!(
            trim.edicion_journal,
            commands::Edit::TrimVideo {
                id: "v2".into(),
                start_frame: 110,
                end_frame: 190
            }
        );
        let v2 = trim
            .vista_previa
            .clips
            .iter()
            .find(|c| c.id == "v2")
            .unwrap();
        assert_eq!((v2.inicio, v2.duracion), (110, 80));
        assert!(t.planificar_trim("v2", 90, 190).is_err(), "choca con v1");
        assert!(t.planificar_trim("v2", 190, 110).is_err());
        assert!(t.planificar_trim("v2", 100, 301).is_err());

        let split = t.planificar_split("v2", 150, "v2b").unwrap();
        assert_eq!(
            split.edicion_journal,
            commands::Edit::SplitVideo {
                id: "v2".into(),
                at_frame: 150,
                new_id: "v2b".into()
            }
        );
        let mut mitades: Vec<(u64, u64)> = split
            .vista_previa
            .clips
            .iter()
            .filter(|c| c.pista == "video-1" && c.inicio >= 100 && c.fin() <= 200)
            .map(|c| (c.inicio, c.duracion))
            .collect();
        mitades.sort();
        assert_eq!(mitades, vec![(100, 50), (150, 50)]);
        assert!(
            t.planificar_split("v2", 100, "v2b").is_err(),
            "borde, no interior"
        );
        assert!(t.planificar_split("v2", 150, "v3").is_err(), "id ya usado");
        assert!(t.planificar_split("v2", 150, "con espacios").is_err());

        // Ripple de fin: v1 crece 20, v2/v3 se arrastran y la cama
        // de música se ajusta a la nueva duración.
        let ripple = t.planificar_ripple("v1", Borde::Fin, 20).unwrap();
        assert_eq!(
            ripple.edicion_journal,
            commands::Edit::RippleVideo {
                id: "v1".into(),
                delta_frames: 20
            }
        );
        assert_eq!(ripple.vista_previa.duracion_fotogramas, 320);
        let busca = |id: &str| {
            ripple
                .vista_previa
                .clips
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .clone()
        };
        assert_eq!((busca("v1").inicio, busca("v1").duracion), (0, 120));
        assert_eq!(busca("v2").inicio, 120);
        assert_eq!(busca("v3").inicio, 220);
        assert_eq!((busca("musica").inicio, busca("musica").duracion), (0, 320));
        assert_eq!(
            busca("titulo").inicio,
            10,
            "antes de la frontera no se mueve"
        );

        // Ripple de inicio: recorta la cabeza de v2 y arrastra v3.
        let ripple = t.planificar_ripple("v2", Borde::Inicio, 30).unwrap();
        assert_eq!(
            ripple.edicion_journal,
            commands::Edit::RippleStartVideo {
                id: "v2".into(),
                delta_frames: 30
            }
        );
        assert_eq!(ripple.vista_previa.duracion_fotogramas, 270);
        let busca = |id: &str| {
            ripple
                .vista_previa
                .clips
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .clone()
        };
        assert_eq!((busca("v2").inicio, busca("v2").duracion), (100, 70));
        assert_eq!(busca("v3").inicio, 170);
        assert_eq!(busca("musica").duracion, 270);

        assert!(t.planificar_ripple("v1", Borde::Fin, 0).is_err());
        assert!(
            t.planificar_ripple("v1", Borde::Fin, -100).is_err(),
            "desaparecería"
        );
        assert!(t.planificar_ripple("v1", Borde::Fin, i64::MAX).is_err());
    }

    #[test]
    fn superficie_profesional_operaciones_se_abstienen_con_motivo_llano() {
        let t = timeline();
        // Título, música y ajuste no se recortan como plano de vídeo.
        for id in ["titulo", "musica"] {
            let e = t.planificar_trim(id, 0, 10).unwrap_err().to_string();
            assert!(e.contains("no se recorta así"), "{e}");
        }
        // Bloqueado: abstención nombrada.
        let mut bloqueado = timeline();
        bloqueado
            .clips
            .iter_mut()
            .find(|c| c.id == "v2")
            .unwrap()
            .bloqueado = true;
        assert!(bloqueado.planificar_split("v2", 150, "v2b").is_err());
        // Ripple que movería un bloqueado o cruzaría un título.
        let mut con_bloqueo = timeline();
        con_bloqueo
            .clips
            .iter_mut()
            .find(|c| c.id == "v3")
            .unwrap()
            .bloqueado = true;
        let e = con_bloqueo
            .planificar_ripple("v1", Borde::Fin, 10)
            .unwrap_err()
            .to_string();
        assert!(e.contains("bloqueado"), "{e}");
        let mut cruzado = timeline();
        cruzado.clips.push(clip("titulo2", "titulos-1", 90, 30));
        let e = cruzado
            .planificar_ripple("v1", Borde::Fin, 10)
            .unwrap_err()
            .to_string();
        assert!(e.contains("cruzaría"), "{e}");
        // Clip inexistente.
        assert!(t.planificar_trim("fantasma", 0, 10).is_err());
    }

    #[test]
    fn superficie_profesional_eliminar_rango_arrastrando() {
        let t = timeline();
        let op = t.planificar_eliminar_rango(100, 200, "limpieza").unwrap();
        assert_eq!(
            op.edicion_journal,
            commands::Edit::RippleRange {
                prefix: "limpieza".into(),
                start: 100,
                end: 200,
                tracks: vec!["video-1".into()],
            }
        );
        assert_eq!(op.vista_previa.duracion_fotogramas, 200);
        assert!(op.vista_previa.clips.iter().all(|c| c.id != "v2"));
        assert_eq!(
            op.vista_previa
                .clips
                .iter()
                .find(|c| c.id == "v3")
                .unwrap()
                .inicio,
            100
        );
        assert!(
            t.planificar_eliminar_rango(150, 250, "x").is_err(),
            "cruza v2/v3"
        );
        assert!(
            t.planificar_eliminar_rango(0, 300, "x").is_err(),
            "secuencia vacía"
        );
        assert!(t.planificar_eliminar_rango(200, 100, "x").is_err());
    }

    #[test]
    fn superficie_profesional_atajos_douno_sin_conflicto() {
        validar_atajos(ATAJOS_DOUNO).unwrap();
        assert!(ATAJOS_DOUNO.len() >= 24);
        assert_eq!(
            normalizar_combinacion("ctrl + shift + z").unwrap(),
            "Ctrl+Shift+Z"
        );
        assert_eq!(normalizar_combinacion("ESPACIO").unwrap(), "Espacio");
        for mala in [
            "",
            "Ctrl+",
            "Ctrl+Ctrl+Z",
            "Hyper+Z",
            "Ctrl+TeclaRara",
            "Ctrl+Shift+Alt+Meta+Z",
        ] {
            assert!(normalizar_combinacion(mala).is_err(), "{mala}");
        }
        // Personalizar: libre vale, ocupada se abstiene.
        let mut s = SuperficieEditor::nueva(300).unwrap();
        s.douno.atajos_personalizados.push(AtajoPersonalizado {
            accion: AccionDouno::CortarEnPlayhead,
            combinacion: "Ctrl+B".into(),
        });
        s.validar().unwrap();
        s.douno.atajos_personalizados[0].combinacion = "Ctrl+Z".into();
        assert!(s.validar().is_err(), "Ctrl+Z ya deshace");
        s.douno.atajos_personalizados[0].combinacion = "no es atajo".into();
        assert!(s.validar().is_err());
    }

    #[test]
    fn superficie_profesional_validacion_nan_y_cotas_de_estado() {
        let mut s = SuperficieEditor::nueva(300).unwrap();
        for malo in [f64::NAN, f64::INFINITY, 0.0, -1.0, 201.0] {
            assert!(s.douno.fijar_zoom(malo).is_err(), "{malo}");
        }
        s.douno.fijar_zoom(0.5).unwrap();
        s.compartido.playhead = 301;
        assert!(s.validar().is_err());
        s.compartido.playhead = 300;
        s.compartido.rango = Some([200, 200]);
        assert!(s.validar().is_err());
        s.compartido.rango = Some([100, 200]);
        s.compartido.seleccion = Some("fantasma".into());
        assert!(s.validar().is_err());
        s.compartido.seleccion = None;
        s.luma.paso = 65;
        assert!(s.validar().is_err());
        s.luma.paso = 1;
        s.validar().unwrap();
    }

    #[test]
    fn superficie_profesional_ventana_oculta_pide_y_apila_bloques() {
        let mut s = SuperficieEditor::nueva(300).unwrap();
        // La ventana está en Luma y en DOUNO; sin conexión pedir se
        // abstiene en llano y el editor sigue válido sin ella.
        assert!(s.conexion.presente_en(ModoEspacio::Luma));
        assert!(s.conexion.presente_en(ModoEspacio::Douno));
        let peticion = Peticion {
            texto: "Quiero un anuncio con mi logo, el producto girando en 3D, \
                    título animado, color de cine y subtítulos"
                .into(),
            referencias: vec![ReferenciaEstudio {
                nombre: "Anuncio que me gusta".into(),
                tipo: TipoReferencia::Video,
            }],
        };
        let e = s.pedir(&peticion).unwrap_err().to_string();
        assert!(e.contains("sin ella, Luma y DOUNO trabajan igual"), "{e}");
        s.validar().unwrap();
        assert!(s.pila.bloques.is_empty());

        // Conectada (la conexión no se ve): estudia la referencia
        // primero y apila bloques profesionales que dependen de ella.
        s.conexion.estado = EstadoConexion::Conectada;
        let cuantos = s.pedir(&peticion).unwrap();
        assert!(cuantos >= 5, "{cuantos}");
        let primero = &s.pila.bloques[0];
        assert_eq!(primero.origen, OrigenBloque::ReferenciaEstudiada);
        assert_eq!(primero.destino, DestinoBloque::Luma);
        assert!(primero.titulo.contains("Anuncio que me gusta"));
        for bloque in &s.pila.bloques[1..] {
            assert_eq!(
                bloque.depende_de,
                vec![primero.id.clone()],
                "{}",
                bloque.titulo
            );
        }
        let destinos: Vec<DestinoBloque> = s.pila.bloques.iter().map(|b| b.destino).collect();
        for esperado in [
            DestinoBloque::Panel(DominioExperto::Motion),
            DestinoBloque::Panel(DominioExperto::TresD),
            DestinoBloque::Panel(DominioExperto::Color),
            DestinoBloque::Panel(DominioExperto::Audio),
        ] {
            assert!(destinos.contains(&esperado), "{esperado:?}");
        }
        s.validar().unwrap();

        // La pila es la misma al conmutar: se pide en Luma y se
        // revisa bloque a bloque en DOUNO sin perder nada.
        let pila = s.pila.clone();
        s.conmutar(ModoEspacio::Douno);
        assert_eq!(s.pila, pila);
        assert!(
            s.resumen_visible()
                .iter()
                .any(|l| l.contains("Bloques apilados"))
        );

        // Quitar la base con dependientes se abstiene nombrándolos;
        // apagar y quitar una hoja sí.
        let e = s.pila.quitar("bloque-1").unwrap_err().to_string();
        assert!(e.contains("depende de él"), "{e}");
        let hoja = s.pila.bloques.last().unwrap().id.clone();
        assert!(!s.pila.alternar_activo(&hoja).unwrap());
        assert!(s.pila.alternar_activo(&hoja).unwrap());
        s.pila.quitar(&hoja).unwrap();
        s.validar().unwrap();
    }

    #[test]
    fn superficie_profesional_pila_valida_capacidades_y_dependencias() {
        let bloque = |id: &str, capacidad: &str, depende_de: Vec<String>| BloqueProfesional {
            id: id.into(),
            titulo: format!("Bloque {id}"),
            destino: DestinoBloque::Panel(DominioExperto::Color),
            capacidad: capacidad.into(),
            activo: true,
            origen: OrigenBloque::AjusteManual,
            depende_de,
        };
        let mut pila = PilaBloques::default();
        // Capacidad inventada: no se apila lo que no existe.
        assert!(
            pila.apilar(bloque("b1", "Magia automática total", vec![]))
                .is_err()
        );
        assert!(pila.bloques.is_empty(), "sin cambio tras abstención");
        pila.apilar(bloque(
            "b1",
            "Color profesional (primarias, curvas y secundaria)",
            vec![],
        ))
        .unwrap();
        // Dependencia hacia adelante, de sí mismo o repetida: no.
        assert!(
            pila.apilar(bloque(
                "b2",
                "Cuentagotas de color de escena",
                vec!["b9".into()]
            ))
            .is_err()
        );
        assert!(
            pila.apilar(bloque(
                "b2",
                "Cuentagotas de color de escena",
                vec!["b2".into()]
            ))
            .is_err()
        );
        assert!(
            pila.apilar(bloque("b1", "Cuentagotas de color de escena", vec![]))
                .is_err()
        );
        pila.apilar(bloque(
            "b2",
            "Cuentagotas de color de escena",
            vec!["b1".into()],
        ))
        .unwrap();
        // Mover b1 detrás de su dependiente rompería la pila: se
        // abstiene y el orden queda intacto.
        assert!(pila.mover("b1", 1).is_err());
        assert_eq!(pila.bloques[0].id, "b1");
        assert!(pila.mover("b2", 5).is_err());
        pila.validar().unwrap();
    }

    #[test]
    fn superficie_profesional_peticion_en_llano_o_abstencion() {
        // Sin palabras que construir ni referencias: abstención
        // que pide otra frase, no pila inventada.
        let vaga = Peticion {
            texto: "Haz algo bonito".into(),
            referencias: vec![],
        };
        let e = proponer_pila(&vaga).unwrap_err().to_string();
        assert!(e.contains("No entendí qué construir"), "{e}");
        // Solo referencia: basta para empezar estudiándola.
        let con_referencia = Peticion {
            texto: "Como este, pero con mi material".into(),
            referencias: vec![ReferenciaEstudio {
                nombre: "Referencia".into(),
                tipo: TipoReferencia::Video,
            }],
        };
        let pila = proponer_pila(&con_referencia).unwrap();
        assert_eq!(pila.bloques.len(), 1);
        // Peticiones fuera de cotas.
        for mala in [
            Peticion {
                texto: "   ".into(),
                referencias: vec![],
            },
            Peticion {
                texto: "color ".repeat(300),
                referencias: vec![],
            },
            Peticion {
                texto: "Color de cine".into(),
                referencias: (0..17)
                    .map(|i| ReferenciaEstudio {
                        nombre: format!("Ref {i}"),
                        tipo: TipoReferencia::Foto,
                    })
                    .collect(),
            },
        ] {
            assert!(proponer_pila(&mala).is_err());
        }
        // No disponible: se dice y se sigue editando.
        let mut s = SuperficieEditor::nueva(300).unwrap();
        s.conexion.estado = EstadoConexion::NoDisponible;
        assert!(s.pedir(&con_referencia).is_err());
        s.validar().unwrap();
    }

    #[test]
    fn superficie_profesional_armonia_grafito_iris_legible() {
        let a = ARMONIA_GRAFITO_IRIS;
        assert_eq!(a.acento, [166, 160, 244], "el iris histórico de la casa");
        assert!(luminancia(a.fondo) < luminancia(a.panel));
        assert!(luminancia(a.panel) < luminancia(a.campo));
        assert!(contraste(a.texto, a.panel) >= 4.5);
        assert!(contraste(a.acento, a.panel) >= 4.5);
        assert!(contraste(a.texto_suave, a.panel) >= 4.5);
        assert!(contraste(a.acento, a.acento_superficie) >= 4.5);
    }
}
