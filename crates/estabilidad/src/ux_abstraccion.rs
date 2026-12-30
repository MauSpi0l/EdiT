//! UX · Branch by Abstraction de la superficie Luma/DOUNO.
//!
//! Orden de Mau (2026-12-30): solo mejorar y evaluar cambios de
//! lugar; no mover por mover. Este módulo pone los dos espacios del
//! editor final —**Luma** (rápido e intuitivo: asistentes) y
//! **DOUNO** (profesional: timeline multipista y paneles expertos) —
//! tras una única interfaz ([`Superficie`]), con un registro de
//! capacidades por espacio donde cada elemento declara dónde vive y
//! por qué. Una disposición nueva entra como implementación
//! candidata detrás de la misma interfaz ([`RamaAbstraccion`]) y solo
//! sustituye a la activa con aprobación explícita y motivo: evaluar
//! nunca aplica nada, y nada se mueve en silencio.
//!
//! La evaluación de un cambio de lugar es determinista y medible:
//! distancia de apuntamiento (ley de Fitts sobre una ventana de
//! referencia), frecuencia de uso con ratón por sesión, tasa de
//! error antes/después y coste único de reaprendizaje, amortizado
//! en un horizonte de sesiones. El veredicto es binario —mejorar o
//! no mover— con el desglose y las razones en lenguaje de editor.
//! Las frecuencias y errores de los candidatos son supuestos
//! declarados para decidir, no telemetría de Mau: cuando haya
//! medición real, se sustituyen los supuestos y se reevalúa igual.

use crate::{Error, Resultado};

/// Ventana de referencia para convertir posiciones normalizadas
/// (0..=1) a píxeles de recorrido del ratón.
pub const ANCHO_REFERENCIA_PX: f64 = 1920.0;
pub const ALTO_REFERENCIA_PX: f64 = 1080.0;
/// Ley de Fitts `t = a + b·log2(D/W + 1)`: constantes declaradas.
pub const FITTS_A_S: f64 = 0.10;
pub const FITTS_B_S_POR_BIT: f64 = 0.15;
/// Coste supuesto de un error de apuntamiento (deshacer,
/// reorientarse y repetir el gesto), en segundos.
pub const COSTE_ERROR_S: f64 = 20.0;
/// Horizonte por defecto para amortizar el reaprendizaje.
pub const HORIZONTE_SESIONES: u32 = 50;
/// Beneficio neto mínimo en el horizonte para recomendar mover:
/// por debajo, el gesto nuevo no compensa reaprender el sitio.
pub const UMBRAL_NETO_S: f64 = 60.0;

fn error(mensaje: impl Into<String>) -> Error {
    Error(mensaje.into())
}

// ---------------------------------------------------------------- espacios

/// Los dos espacios del editor final. Mismos nombres y descripciones
/// que la superficie real (`superficie_profesional::ModoEspacio`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Espacio {
    Luma,
    Douno,
}

impl Espacio {
    pub const TODOS: [Self; 2] = [Self::Luma, Self::Douno];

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
}

/// En qué espacio(s) vive una capacidad. `Ambos` es para lo que debe
/// ser el mismo gesto en los dos sitios (conmutador, ventana de
/// conexión oculta): moverlo en un solo espacio rompería eso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlcanceEspacio {
    Luma,
    Douno,
    Ambos,
}

impl AlcanceEspacio {
    pub fn contiene(self, espacio: Espacio) -> bool {
        match self {
            Self::Luma => espacio == Espacio::Luma,
            Self::Douno => espacio == Espacio::Douno,
            Self::Ambos => true,
        }
    }
}

/// Zonas de la disposición actual: material a la izquierda, visor en
/// el centro, paneles expertos en pestañas a la derecha y timeline
/// abajo (la `LayoutDouno` real), asistentes en Luma y barra
/// superior para acciones de programa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zona {
    Material,
    Visor,
    Paneles,
    Timeline,
    Asistentes,
    BarraSuperior,
}

impl Zona {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Material => "Material (izquierda)",
            Self::Visor => "Visor (centro)",
            Self::Paneles => "Paneles expertos (derecha)",
            Self::Timeline => "Timeline (abajo)",
            Self::Asistentes => "Asistentes de Luma",
            Self::BarraSuperior => "Barra superior",
        }
    }
}

/// Posición normalizada de un elemento (0..=1 en cada eje) con su
/// zona. Es el modelo de la disposición para medir recorridos, no
/// una medición píxel a píxel de la ventana real.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posicion {
    pub zona: Zona,
    pub x: f64,
    pub y: f64,
}

impl Posicion {
    pub fn nueva(zona: Zona, x: f64, y: f64) -> Resultado<Self> {
        let posicion = Self { zona, x, y };
        posicion.validar()?;
        Ok(posicion)
    }

    pub fn validar(&self) -> Resultado<()> {
        for (valor, eje) in [(self.x, "x"), (self.y, "y")] {
            if !valor.is_finite() || !(0.0..=1.0).contains(&valor) {
                return Err(error(format!(
                    "La posición {eje} debe estar entre 0 y 1; recibido {valor}"
                )));
            }
        }
        Ok(())
    }

    /// Recorrido del ratón entre dos posiciones, en píxeles de la
    /// ventana de referencia.
    pub fn distancia_px(&self, otra: &Posicion) -> f64 {
        let dx = (self.x - otra.x) * ANCHO_REFERENCIA_PX;
        let dy = (self.y - otra.y) * ALTO_REFERENCIA_PX;
        (dx * dx + dy * dy).sqrt()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoElemento {
    Panel,
    Accion,
    Asistente,
}

impl TipoElemento {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Accion => "acción",
            Self::Asistente => "asistente",
        }
    }
}

/// Una capacidad tal como vive en la superficie: qué es, en qué
/// espacio, dónde está y por qué está ahí. Sin motivo no entra en
/// el registro: nada ocupa un sitio sin razón declarada.
#[derive(Clone, Debug, PartialEq)]
pub struct Capacidad {
    pub id: String,
    pub nombre: String,
    pub tipo: TipoElemento,
    pub alcance: AlcanceEspacio,
    pub posicion: Posicion,
    pub motivo_sitio: String,
}

impl Capacidad {
    pub fn nueva(
        id: &str,
        nombre: &str,
        tipo: TipoElemento,
        alcance: AlcanceEspacio,
        posicion: Posicion,
        motivo_sitio: &str,
    ) -> Resultado<Self> {
        let capacidad = Self {
            id: id.to_string(),
            nombre: nombre.to_string(),
            tipo,
            alcance,
            posicion,
            motivo_sitio: motivo_sitio.to_string(),
        };
        capacidad.validar()?;
        Ok(capacidad)
    }

    fn validar(&self) -> Resultado<()> {
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(error(format!(
                "Identificador de capacidad no válido: «{}»",
                self.id
            )));
        }
        if self.nombre.trim().is_empty() || self.nombre.chars().count() > 80 {
            return Err(error(format!(
                "La capacidad «{}» necesita un nombre",
                self.id
            )));
        }
        if self.motivo_sitio.trim().is_empty() {
            return Err(error(format!(
                "La capacidad «{}» no declara por qué vive donde vive",
                self.id
            )));
        }
        self.posicion.validar()
    }
}

// ---------------------------------------------------------------- registro

/// Registro de capacidades por espacio. Es la única fuente de dónde
/// vive cada cosa: la interfaz [`Superficie`] lee de aquí, y la
/// evaluación de cambios de lugar también.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegistroCapacidades {
    capacidades: Vec<Capacidad>,
}

impl RegistroCapacidades {
    pub fn nuevo() -> Self {
        Self::default()
    }

    pub fn registrar(&mut self, capacidad: Capacidad) -> Resultado<()> {
        capacidad.validar()?;
        if self.buscar(&capacidad.id).is_some() {
            return Err(error(format!(
                "La capacidad «{}» ya está en el registro",
                capacidad.id
            )));
        }
        self.capacidades.push(capacidad);
        Ok(())
    }

    pub fn buscar(&self, id: &str) -> Option<&Capacidad> {
        self.capacidades.iter().find(|c| c.id == id)
    }

    pub fn todas(&self) -> &[Capacidad] {
        &self.capacidades
    }

    pub fn por_espacio(&self, espacio: Espacio) -> Vec<&Capacidad> {
        self.capacidades
            .iter()
            .filter(|c| c.alcance.contiene(espacio))
            .collect()
    }

    /// Problemas de cobertura: un espacio vacío o una capacidad sin
    /// motivo. Vacío = registro sano.
    pub fn problemas_cobertura(&self) -> Vec<String> {
        let mut problemas = Vec::new();
        for espacio in Espacio::TODOS {
            if self.por_espacio(espacio).is_empty() {
                problemas.push(format!(
                    "El espacio {} no tiene capacidades",
                    espacio.etiqueta()
                ));
            }
        }
        for capacidad in &self.capacidades {
            if capacidad.motivo_sitio.trim().is_empty() {
                problemas.push(format!("«{}» no declara su motivo de sitio", capacidad.id));
            }
        }
        problemas
    }
}

/// El registro de la disposición actual, leído de la superficie real:
/// asistentes de Luma, paneles expertos de DOUNO en el orden de sus
/// atajos Alt+1..5, y lo compartido en ambos espacios.
pub fn registro_actual() -> RegistroCapacidades {
    let mut registro = RegistroCapacidades::nuevo();
    let mut alta = |id, nombre, tipo, alcance, zona, x, y, motivo| {
        let capacidad = Capacidad::nueva(
            id,
            nombre,
            tipo,
            alcance,
            Posicion::nueva(zona, x, y).expect("posición del registro actual en cotas"),
            motivo,
        )
        .expect("capacidad del registro actual válida");
        registro
            .registrar(capacidad)
            .expect("registro actual sin duplicados");
    };

    // Luma: asistentes que hacen casi todo.
    alta(
        "corrientes",
        "Corrientes (montaje en un clic)",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.30,
        0.45,
        "Vive en Luma: el montaje completo en un clic",
    );
    alta(
        "estilo_referencia",
        "Estilo desde un vídeo de referencia",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.50,
        0.45,
        "Vive en Luma: estilo desde un vídeo de referencia",
    );
    alta(
        "anuncio",
        "Anuncio desde logo y fotos",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.70,
        0.45,
        "Vive en Luma: anuncio guiado sin paneles expertos",
    );
    alta(
        "morphing",
        "Morphing guiado",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.30,
        0.65,
        "Vive en Luma: transformación guiada entre formas",
    );
    alta(
        "forma_rapida",
        "Forma rápida",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.50,
        0.65,
        "Vive en Luma: crear la forma sin modelar a mano",
    );
    alta(
        "grafo_creativo",
        "Acoplar dominios (grafo creativo)",
        TipoElemento::Asistente,
        AlcanceEspacio::Luma,
        Zona::Asistentes,
        0.70,
        0.65,
        "Vive en Luma: acoplar frecuencia, montaje, voz, física, color y tracking en un clic (catálogo de nucleos::grafo_creativo)",
    );

    // DOUNO: paneles expertos en pestañas a la derecha, en el orden
    // de Alt+1..5 de la superficie real.
    alta(
        "panel_efectos",
        "Panel de efectos",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.18,
        "Pestaña Alt+1: recorte por color, máscaras y seguimiento",
    );
    alta(
        "panel_movimiento",
        "Panel de movimiento",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.27,
        "Pestaña Alt+2: títulos, plantillas y anuncios programables",
    );
    alta(
        "panel_color",
        "Panel de color",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.36,
        "Pestaña Alt+3: primarias, curvas y cuentagotas junto al visor",
    );
    alta(
        "panel_sonido",
        "Panel de sonido",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.45,
        "Pestaña Alt+4: limpieza de diálogo, mezcla y subtítulos",
    );
    alta(
        "panel_3d",
        "Panel 3D",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.54,
        "Pestaña Alt+5: escena 3D con cámara, luces y materiales",
    );
    alta(
        "panel_grafo_creativo",
        "Panel del grafo creativo",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.63,
        "Panel experto tras los Alt+1..5: curvas, ganancias y sensibilidad de los acoplamientos entre dominios (nucleos::grafo_creativo)",
    );

    // DOUNO: estructura y acciones del montaje.
    alta(
        "material",
        "Material",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Material,
        0.09,
        0.33,
        "A la izquierda del visor: de ahí se arrastra al timeline",
    );
    alta(
        "visor",
        "Visor de programa",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Visor,
        0.50,
        0.33,
        "En el centro y nunca por debajo de un cuarto de ventana",
    );
    alta(
        "timeline",
        "Timeline multipista",
        TipoElemento::Panel,
        AlcanceEspacio::Douno,
        Zona::Timeline,
        0.50,
        0.83,
        "Abajo a todo lo ancho: es donde vive el montaje",
    );
    alta(
        "cortar_en_playhead",
        "Cortar en el playhead",
        TipoElemento::Accion,
        AlcanceEspacio::Douno,
        Zona::BarraSuperior,
        0.86,
        0.04,
        "Acción visible lejos del timeline; el gesto fino es Ctrl+K",
    );
    alta(
        "pista_subtitulos",
        "Pista de subtítulos",
        TipoElemento::Accion,
        AlcanceEspacio::Douno,
        Zona::Paneles,
        0.86,
        0.45,
        "Su acceso vive dentro del panel de sonido (subtitle_track)",
    );
    alta(
        "deshacer",
        "Deshacer",
        TipoElemento::Accion,
        AlcanceEspacio::Ambos,
        Zona::BarraSuperior,
        0.05,
        0.04,
        "En la barra superior; el gesto dominante es Ctrl+Z",
    );
    alta(
        "importar",
        "Importar",
        TipoElemento::Accion,
        AlcanceEspacio::Ambos,
        Zona::Material,
        0.09,
        0.15,
        "Junto al material: la puerta única de entrada",
    );
    alta(
        "entregar",
        "Entregar",
        TipoElemento::Accion,
        AlcanceEspacio::Ambos,
        Zona::BarraSuperior,
        0.94,
        0.04,
        "Al final de la barra: es el último gesto de la sesión",
    );

    // Ambos espacios: el mismo gesto en los dos sitios.
    alta(
        "conmutador_espacio",
        "Conmutador Luma/DOUNO",
        TipoElemento::Accion,
        AlcanceEspacio::Ambos,
        Zona::BarraSuperior,
        0.50,
        0.04,
        "Centrado y en ambos espacios: cambiar sin perder estado (Alt+Tab)",
    );
    alta(
        "ventana_conexion",
        "Ventana de conexión oculta",
        TipoElemento::Accion,
        AlcanceEspacio::Ambos,
        Zona::BarraSuperior,
        0.72,
        0.04,
        "Presente en Luma y en DOUNO: pedir con palabras es el mismo gesto",
    );

    registro
}

// ------------------------------------------------- interfaz única (branch)

/// La interfaz única tras la que viven Luma y DOUNO. Quien usa la
/// superficie depende de esto, no de la disposición concreta: una
/// disposición nueva se introduce como otra implementación y se
/// evalúa antes de sustituir a la activa.
pub trait Superficie {
    fn espacio(&self) -> Espacio;
    fn capacidades(&self) -> Vec<&Capacidad>;
    fn ubicacion(&self, id: &str) -> Option<Posicion>;
    fn contiene(&self, id: &str) -> bool {
        self.ubicacion(id).is_some()
    }
}

fn capacidades_de<'a>(registro: &'a RegistroCapacidades, espacio: Espacio) -> Vec<&'a Capacidad> {
    registro.por_espacio(espacio)
}

fn ubicacion_en(registro: &RegistroCapacidades, espacio: Espacio, id: &str) -> Option<Posicion> {
    registro
        .buscar(id)
        .filter(|c| c.alcance.contiene(espacio))
        .map(|c| c.posicion)
}

/// Implementación Luma de la interfaz: solo asistentes y lo
/// compartido; ningún panel experto se filtra aquí.
pub struct SuperficieLuma {
    registro: RegistroCapacidades,
}

impl SuperficieLuma {
    pub fn nueva(registro: RegistroCapacidades) -> Self {
        Self { registro }
    }
}

impl Superficie for SuperficieLuma {
    fn espacio(&self) -> Espacio {
        Espacio::Luma
    }
    fn capacidades(&self) -> Vec<&Capacidad> {
        capacidades_de(&self.registro, Espacio::Luma)
    }
    fn ubicacion(&self, id: &str) -> Option<Posicion> {
        ubicacion_en(&self.registro, Espacio::Luma, id)
    }
}

/// Implementación DOUNO de la interfaz: timeline, material, visor,
/// paneles expertos y lo compartido.
pub struct SuperficieDouno {
    registro: RegistroCapacidades,
}

impl SuperficieDouno {
    pub fn nueva(registro: RegistroCapacidades) -> Self {
        Self { registro }
    }
}

impl Superficie for SuperficieDouno {
    fn espacio(&self) -> Espacio {
        Espacio::Douno
    }
    fn capacidades(&self) -> Vec<&Capacidad> {
        capacidades_de(&self.registro, Espacio::Douno)
    }
    fn ubicacion(&self, id: &str) -> Option<Posicion> {
        ubicacion_en(&self.registro, Espacio::Douno, id)
    }
}

/// La superficie de un espacio detrás de la interfaz única.
pub fn superficie_para(espacio: Espacio, registro: RegistroCapacidades) -> Box<dyn Superficie> {
    match espacio {
        Espacio::Luma => Box::new(SuperficieLuma::nueva(registro)),
        Espacio::Douno => Box::new(SuperficieDouno::nueva(registro)),
    }
}

/// Aprobación explícita de la persona para aplicar un cambio de
/// disposición, con su motivo. Sin esto, la candidata no sustituye
/// a la activa: no hay aplicación en silencio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AprobacionExplicita {
    motivo: String,
}

impl AprobacionExplicita {
    pub fn de_la_persona(motivo: &str) -> Resultado<Self> {
        if motivo.trim().is_empty() || motivo.chars().count() > 200 {
            return Err(error(
                "Aplicar un cambio de lugar exige un motivo explícito de la persona",
            ));
        }
        Ok(Self {
            motivo: motivo.trim().to_string(),
        })
    }

    pub fn motivo(&self) -> &str {
        &self.motivo
    }
}

/// Branch by Abstraction en acto: una superficie activa y, como
/// mucho, una candidata propuesta detrás de la misma interfaz.
/// Proponer y evaluar no cambian nada visible; solo
/// [`RamaAbstraccion::aplicar_candidata`] con aprobación explícita
/// hace el cambio, y queda en el historial.
pub struct RamaAbstraccion {
    activa: Box<dyn Superficie>,
    candidata: Option<Box<dyn Superficie>>,
    historial: Vec<String>,
}

impl RamaAbstraccion {
    pub fn nueva(activa: Box<dyn Superficie>) -> Self {
        Self {
            activa,
            candidata: None,
            historial: Vec::new(),
        }
    }

    pub fn espacio_activo(&self) -> Espacio {
        self.activa.espacio()
    }

    pub fn activa(&self) -> &dyn Superficie {
        self.activa.as_ref()
    }

    pub fn hay_candidata(&self) -> bool {
        self.candidata.is_some()
    }

    pub fn historial(&self) -> &[String] {
        &self.historial
    }

    /// Propone una disposición candidata. No cambia la activa.
    pub fn proponer_candidata(&mut self, candidata: Box<dyn Superficie>) {
        self.historial.push(format!(
            "Candidata {} propuesta; la activa sigue siendo {}",
            candidata.espacio().etiqueta(),
            self.activa.espacio().etiqueta()
        ));
        self.candidata = Some(candidata);
    }

    /// Descarta la candidata sin tocar la activa.
    pub fn descartar_candidata(&mut self) {
        if self.candidata.take().is_some() {
            self.historial
                .push("Candidata descartada sin aplicar".to_string());
        }
    }

    /// Aplica la candidata solo con aprobación explícita y motivo.
    pub fn aplicar_candidata(&mut self, aprobacion: AprobacionExplicita) -> Resultado<()> {
        let candidata = self
            .candidata
            .take()
            .ok_or_else(|| error("No hay candidata propuesta que aplicar"))?;
        self.historial.push(format!(
            "Candidata {} aplicada con aprobación explícita: {}",
            candidata.espacio().etiqueta(),
            aprobacion.motivo()
        ));
        self.activa = candidata;
        Ok(())
    }
}

// ------------------------------------------------------ evaluación de lugar

/// Tiempo de apuntamiento de Fitts para recorrer `distancia_px`
/// hasta un objetivo de `ancho_objetivo_px`.
pub fn tiempo_apuntamiento_s(distancia_px: f64, ancho_objetivo_px: f64) -> f64 {
    FITTS_A_S + FITTS_B_S_POR_BIT * (distancia_px / ancho_objetivo_px + 1.0).log2()
}

/// Mediciones/supuestos de un cambio de lugar. La frecuencia es de
/// ratón: si el gesto dominante es un atajo (Ctrl+Z, Ctrl+K), la
/// frecuencia que cuenta para mover el botón es la del botón.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MedicionesCambio {
    pub frecuencia_raton_sesion: f64,
    pub tasa_error_actual: f64,
    pub tasa_error_destino: f64,
    pub ancho_objetivo_px: f64,
    pub coste_reaprendizaje_s: f64,
    pub horizonte_sesiones: u32,
}

impl MedicionesCambio {
    fn validar(&self) -> Resultado<()> {
        let en_rango = |valor: f64, min: f64, max: f64, que: &str| -> Resultado<()> {
            if !valor.is_finite() || valor < min || valor > max {
                return Err(error(format!(
                    "{que} debe estar entre {min} y {max}; recibido {valor}"
                )));
            }
            Ok(())
        };
        en_rango(
            self.frecuencia_raton_sesion,
            0.0,
            10_000.0,
            "La frecuencia por sesión",
        )?;
        en_rango(self.tasa_error_actual, 0.0, 1.0, "La tasa de error actual")?;
        en_rango(
            self.tasa_error_destino,
            0.0,
            1.0,
            "La tasa de error en el destino",
        )?;
        en_rango(
            self.ancho_objetivo_px,
            4.0,
            2_000.0,
            "El ancho del objetivo",
        )?;
        en_rango(
            self.coste_reaprendizaje_s,
            0.0,
            86_400.0,
            "El coste de reaprendizaje",
        )?;
        if self.horizonte_sesiones == 0 || self.horizonte_sesiones > 10_000 {
            return Err(error("El horizonte debe ser de 1 a 10000 sesiones"));
        }
        Ok(())
    }
}

/// Un cambio de lugar candidato: qué elemento, desde dónde parte
/// habitualmente la mano/la vista (ancla), a dónde iría y si el
/// sitio actual se conserva (acceso visible nuevo sin quitar el de
/// siempre: reaprender cuesta menos y nadie pierde su gesto).
#[derive(Clone, Debug, PartialEq)]
pub struct CambioLugar {
    pub elemento_id: String,
    pub ancla: Posicion,
    pub destino: Posicion,
    pub conserva_sitio_actual: bool,
    pub mediciones: MedicionesCambio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Veredicto {
    /// Compensa: recomendar el cambio (aplicarlo sigue exigiendo
    /// aprobación explícita).
    Mejorar,
    /// No compensa: el elemento se queda donde está.
    NoMover,
}

impl Veredicto {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Mejorar => "mejorar",
            Self::NoMover => "no mover",
        }
    }
}

/// Evaluación completa y explicable de un cambio de lugar. Nunca
/// viene aplicada: `aplicada` es siempre falso y
/// `requiere_aprobacion_explicita` siempre verdadero.
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluacionCambio {
    pub elemento_id: String,
    pub nombre: String,
    pub veredicto: Veredicto,
    pub distancia_actual_px: f64,
    pub distancia_destino_px: f64,
    pub tiempo_actual_s: f64,
    pub tiempo_destino_s: f64,
    pub beneficio_distancia_s_sesion: f64,
    pub beneficio_errores_s_sesion: f64,
    pub beneficio_sesion_s: f64,
    pub coste_reaprendizaje_s: f64,
    pub neto_horizonte_s: f64,
    pub horizonte_sesiones: u32,
    /// Sesiones para recuperar el reaprendizaje; `None` si el
    /// beneficio por sesión no es positivo (nunca se recupera).
    pub sesiones_recuperacion: Option<f64>,
    pub razones: Vec<String>,
    pub requiere_aprobacion_explicita: bool,
    pub aplicada: bool,
}

/// Evalúa un cambio de lugar contra el registro. Es pura: no muta
/// el registro ni ninguna superficie, y el mismo cambio da siempre
/// la misma evaluación.
pub fn evaluar_cambio(
    registro: &RegistroCapacidades,
    cambio: &CambioLugar,
) -> Resultado<EvaluacionCambio> {
    cambio.ancla.validar()?;
    cambio.destino.validar()?;
    cambio.mediciones.validar()?;
    let capacidad = registro.buscar(&cambio.elemento_id).ok_or_else(|| {
        error(format!(
            "«{}» no está en el registro de capacidades",
            cambio.elemento_id
        ))
    })?;
    let m = &cambio.mediciones;
    let distancia_actual_px = cambio.ancla.distancia_px(&capacidad.posicion);
    let distancia_destino_px = cambio.ancla.distancia_px(&cambio.destino);
    let tiempo_actual_s = tiempo_apuntamiento_s(distancia_actual_px, m.ancho_objetivo_px);
    let tiempo_destino_s = tiempo_apuntamiento_s(distancia_destino_px, m.ancho_objetivo_px);
    let beneficio_distancia_s_sesion =
        m.frecuencia_raton_sesion * (tiempo_actual_s - tiempo_destino_s);
    let beneficio_errores_s_sesion =
        m.frecuencia_raton_sesion * (m.tasa_error_actual - m.tasa_error_destino) * COSTE_ERROR_S;
    let beneficio_sesion_s = beneficio_distancia_s_sesion + beneficio_errores_s_sesion;
    let neto_horizonte_s =
        beneficio_sesion_s * f64::from(m.horizonte_sesiones) - m.coste_reaprendizaje_s;
    let sesiones_recuperacion = if beneficio_sesion_s > 0.0 {
        Some(m.coste_reaprendizaje_s / beneficio_sesion_s)
    } else {
        None
    };

    let mismo_sitio = capacidad.posicion.zona == cambio.destino.zona
        && (capacidad.posicion.x - cambio.destino.x).abs() < f64::EPSILON
        && (capacidad.posicion.y - cambio.destino.y).abs() < f64::EPSILON;
    let veredicto = if mismo_sitio
        || beneficio_sesion_s <= 0.0
        || neto_horizonte_s <= UMBRAL_NETO_S
        || sesiones_recuperacion.is_some_and(|s| s > f64::from(m.horizonte_sesiones) / 2.0)
    {
        Veredicto::NoMover
    } else {
        Veredicto::Mejorar
    };

    let mut razones = vec![
        format!(
            "Recorrido desde el ancla: {:.0} px hoy, {:.0} px en el destino ({} → {})",
            distancia_actual_px,
            distancia_destino_px,
            capacidad.posicion.zona.etiqueta(),
            cambio.destino.zona.etiqueta()
        ),
        format!(
            "Apuntamiento Fitts: {:.3} s hoy, {:.3} s en el destino; a {:.0} usos de ratón por sesión, {:+.2} s/sesión por distancia",
            tiempo_actual_s,
            tiempo_destino_s,
            m.frecuencia_raton_sesion,
            beneficio_distancia_s_sesion
        ),
        format!(
            "Errores: {:.1}% hoy, {:.1}% en el destino; {:+.2} s/sesión a {:.0} s por error",
            m.tasa_error_actual * 100.0,
            m.tasa_error_destino * 100.0,
            beneficio_errores_s_sesion,
            COSTE_ERROR_S
        ),
        format!(
            "Reaprendizaje único de {:.0} s; neto en {} sesiones: {:+.1} s (umbral para mover: más de {:.0} s)",
            m.coste_reaprendizaje_s, m.horizonte_sesiones, neto_horizonte_s, UMBRAL_NETO_S
        ),
    ];
    if cambio.conserva_sitio_actual {
        razones.push(
            "El sitio actual se conserva: es un acceso visible nuevo, nadie pierde su gesto"
                .to_string(),
        );
    }
    razones.push(match (veredicto, mismo_sitio) {
        (_, true) => "El destino es el sitio actual: no hay cambio que evaluar".to_string(),
        (Veredicto::Mejorar, false) => format!(
            "Veredicto mejorar: se recupera en {:.1} sesiones y el neto supera el umbral; aplicarlo exige aprobación explícita",
            sesiones_recuperacion.unwrap_or_default()
        ),
        (Veredicto::NoMover, false) if beneficio_sesion_s <= 0.0 => {
            "Veredicto no mover: el destino no ahorra tiempo ni errores por sesión".to_string()
        }
        (Veredicto::NoMover, false) => {
            "Veredicto no mover: el ahorro no compensa reaprender el sitio en el horizonte"
                .to_string()
        }
    });

    Ok(EvaluacionCambio {
        elemento_id: capacidad.id.clone(),
        nombre: capacidad.nombre.clone(),
        veredicto,
        distancia_actual_px,
        distancia_destino_px,
        tiempo_actual_s,
        tiempo_destino_s,
        beneficio_distancia_s_sesion,
        beneficio_errores_s_sesion,
        beneficio_sesion_s,
        coste_reaprendizaje_s: m.coste_reaprendizaje_s,
        neto_horizonte_s,
        horizonte_sesiones: m.horizonte_sesiones,
        sesiones_recuperacion,
        razones,
        requiere_aprobacion_explicita: true,
        aplicada: false,
    })
}

/// Candidatos de cambio de lugar evaluados para la disposición
/// actual, con supuestos declarados (frecuencia de ratón, errores y
/// reaprendizaje estimados para decidir, no telemetría). El detalle
/// y el veredicto de cada uno viven en
/// `docs/UX-BRANCH-BY-ABSTRACTION.md`.
pub fn candidatos() -> Vec<CambioLugar> {
    let posicion = |zona, x, y| Posicion::nueva(zona, x, y).expect("candidato en cotas");
    let mediciones =
        |frecuencia, error_actual, error_destino, ancho, reaprendizaje| MedicionesCambio {
            frecuencia_raton_sesion: frecuencia,
            tasa_error_actual: error_actual,
            tasa_error_destino: error_destino,
            ancho_objetivo_px: ancho,
            coste_reaprendizaje_s: reaprendizaje,
            horizonte_sesiones: HORIZONTE_SESIONES,
        };
    let ancla_timeline = posicion(Zona::Timeline, 0.50, 0.83);
    vec![
        // Acceso visible junto al timeline, conservando Ctrl+K.
        CambioLugar {
            elemento_id: "cortar_en_playhead".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::Timeline, 0.50, 0.68),
            conserva_sitio_actual: true,
            mediciones: mediciones(20.0, 0.04, 0.01, 48.0, 60.0),
        },
        // Acceso visible a subtítulos junto al timeline, conservando
        // su sitio en el panel de sonido.
        CambioLugar {
            elemento_id: "pista_subtitulos".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::Timeline, 0.62, 0.68),
            conserva_sitio_actual: true,
            mediciones: mediciones(15.0, 0.05, 0.02, 64.0, 60.0),
        },
        // Acercar la pestaña de color al visor moviendo la zona de
        // paneles: ahorra poco y rompe la memoria de Alt+3.
        CambioLugar {
            elemento_id: "panel_color".into(),
            ancla: posicion(Zona::Visor, 0.50, 0.33),
            destino: posicion(Zona::Paneles, 0.74, 0.36),
            conserva_sitio_actual: false,
            mediciones: mediciones(25.0, 0.03, 0.02, 120.0, 300.0),
        },
        // Entregar al centro de la barra: se usa dos veces por sesión.
        CambioLugar {
            elemento_id: "entregar".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::BarraSuperior, 0.62, 0.04),
            conserva_sitio_actual: false,
            mediciones: mediciones(2.0, 0.01, 0.01, 64.0, 180.0),
        },
        // Deshacer junto al timeline: el gesto dominante es Ctrl+Z.
        CambioLugar {
            elemento_id: "deshacer".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::Timeline, 0.38, 0.68),
            conserva_sitio_actual: false,
            mediciones: mediciones(5.0, 0.02, 0.02, 40.0, 240.0),
        },
        // Conmutador a la esquina: lejos del centro y fácil de perder.
        CambioLugar {
            elemento_id: "conmutador_espacio".into(),
            ancla: posicion(Zona::Visor, 0.50, 0.50),
            destino: posicion(Zona::BarraSuperior, 0.94, 0.04),
            conserva_sitio_actual: false,
            mediciones: mediciones(6.0, 0.01, 0.04, 96.0, 180.0),
        },
        // Importar a la barra superior, lejos del material.
        CambioLugar {
            elemento_id: "importar".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::BarraSuperior, 0.30, 0.04),
            conserva_sitio_actual: false,
            mediciones: mediciones(3.0, 0.02, 0.02, 64.0, 120.0),
        },
        // Estilo por referencia a los paneles de DOUNO: es un
        // asistente de Luma, no una herramienta experta.
        CambioLugar {
            elemento_id: "estilo_referencia".into(),
            ancla: posicion(Zona::Asistentes, 0.50, 0.50),
            destino: posicion(Zona::Paneles, 0.86, 0.33),
            conserva_sitio_actual: false,
            mediciones: mediciones(4.0, 0.02, 0.06, 160.0, 300.0),
        },
        // Material a la derecha, sobre los paneles: mismo recorrido,
        // más errores y se rompe el arrastre izquierda → timeline.
        CambioLugar {
            elemento_id: "material".into(),
            ancla: ancla_timeline,
            destino: posicion(Zona::Paneles, 0.91, 0.33),
            conserva_sitio_actual: false,
            mediciones: mediciones(30.0, 0.02, 0.05, 200.0, 600.0),
        },
    ]
}

/// Evalúa todos los candidatos contra el registro actual. Solo
/// evalúa: ninguna evaluación viene aplicada.
pub fn evaluar_candidatos() -> Resultado<Vec<EvaluacionCambio>> {
    let registro = registro_actual();
    candidatos()
        .iter()
        .map(|cambio| evaluar_cambio(&registro, cambio))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registro_actual_cubre_ambos_espacios_con_motivo() {
        let registro = registro_actual();
        assert!(registro.problemas_cobertura().is_empty());
        assert!(registro.por_espacio(Espacio::Luma).len() >= 5);
        assert!(registro.por_espacio(Espacio::Douno).len() >= 10);
        for capacidad in registro.todas() {
            assert!(
                !capacidad.motivo_sitio.trim().is_empty(),
                "{}",
                capacidad.id
            );
        }
        // Paneles expertos solo en DOUNO; asistentes solo en Luma.
        for id in [
            "panel_efectos",
            "panel_movimiento",
            "panel_color",
            "panel_sonido",
            "panel_3d",
        ] {
            assert_eq!(
                registro.buscar(id).unwrap().alcance,
                AlcanceEspacio::Douno,
                "{id}"
            );
        }
        for id in [
            "corrientes",
            "estilo_referencia",
            "anuncio",
            "morphing",
            "forma_rapida",
        ] {
            assert_eq!(
                registro.buscar(id).unwrap().alcance,
                AlcanceEspacio::Luma,
                "{id}"
            );
        }
        // Lo compartido vive en ambos: mismo gesto en los dos sitios.
        for id in ["conmutador_espacio", "ventana_conexion"] {
            assert_eq!(
                registro.buscar(id).unwrap().alcance,
                AlcanceEspacio::Ambos,
                "{id}"
            );
        }
    }

    #[test]
    fn registro_rechaza_duplicados_y_sin_motivo() {
        let mut registro = RegistroCapacidades::nuevo();
        let capacidad = Capacidad::nueva(
            "panel_color",
            "Panel de color",
            TipoElemento::Panel,
            AlcanceEspacio::Douno,
            Posicion::nueva(Zona::Paneles, 0.86, 0.36).unwrap(),
            "Pestaña Alt+3",
        )
        .unwrap();
        registro.registrar(capacidad.clone()).unwrap();
        assert!(registro.registrar(capacidad).is_err());
        assert!(
            Capacidad::nueva(
                "sin_motivo",
                "Sin motivo",
                TipoElemento::Accion,
                AlcanceEspacio::Ambos,
                Posicion::nueva(Zona::Visor, 0.5, 0.5).unwrap(),
                "  ",
            )
            .is_err()
        );
        assert!(Posicion::nueva(Zona::Visor, f64::NAN, 0.5).is_err());
        assert!(Posicion::nueva(Zona::Visor, 1.5, 0.5).is_err());
    }

    #[test]
    fn interfaz_unica_luma_y_douno_tras_el_mismo_trait() {
        let luma = superficie_para(Espacio::Luma, registro_actual());
        let douno = superficie_para(Espacio::Douno, registro_actual());
        assert_eq!(luma.espacio().etiqueta(), "Luma");
        assert_eq!(douno.espacio().etiqueta(), "DOUNO");
        // Luma no filtra paneles expertos; DOUNO no filtra asistentes.
        assert!(!luma.contiene("panel_color"));
        assert!(luma.contiene("corrientes"));
        assert!(douno.contiene("panel_color"));
        assert!(!douno.contiene("corrientes"));
        // El grafo creativo vive en ambos espacios con su forma:
        // asistente en Luma, panel experto en DOUNO, sin filtrarse.
        assert!(luma.contiene("grafo_creativo"));
        assert!(!luma.contiene("panel_grafo_creativo"));
        assert!(douno.contiene("panel_grafo_creativo"));
        assert!(!douno.contiene("grafo_creativo"));
        // Lo compartido está en ambas, en el mismo sitio.
        assert_eq!(
            luma.ubicacion("conmutador_espacio"),
            douno.ubicacion("conmutador_espacio")
        );
        assert!(
            luma.capacidades()
                .iter()
                .all(|c| c.alcance.contiene(Espacio::Luma))
        );
        assert!(
            douno
                .capacidades()
                .iter()
                .all(|c| c.alcance.contiene(Espacio::Douno))
        );
    }

    #[test]
    fn rama_proponer_y_evaluar_no_aplica_nada_en_silencio() {
        let mut rama = RamaAbstraccion::nueva(superficie_para(Espacio::Luma, registro_actual()));
        rama.proponer_candidata(superficie_para(Espacio::Douno, registro_actual()));
        // Proponer no cambia la activa.
        assert_eq!(rama.espacio_activo(), Espacio::Luma);
        assert!(rama.hay_candidata());
        // Sin motivo explícito no hay aprobación posible.
        assert!(AprobacionExplicita::de_la_persona("  ").is_err());
        // Descartar deja la activa intacta.
        rama.descartar_candidata();
        assert_eq!(rama.espacio_activo(), Espacio::Luma);
        assert!(
            rama.aplicar_candidata(AprobacionExplicita::de_la_persona("me vale").unwrap())
                .is_err()
        );
        // Con aprobación explícita y motivo, sí cambia y queda registrado.
        rama.proponer_candidata(superficie_para(Espacio::Douno, registro_actual()));
        rama.aplicar_candidata(
            AprobacionExplicita::de_la_persona("La evaluación compensa").unwrap(),
        )
        .unwrap();
        assert_eq!(rama.espacio_activo(), Espacio::Douno);
        assert!(!rama.hay_candidata());
        assert!(
            rama.historial()
                .iter()
                .any(|h| h.contains("aprobación explícita"))
        );
    }

    #[test]
    fn fitts_crece_con_distancia_y_decrece_con_ancho() {
        assert!(tiempo_apuntamiento_s(1000.0, 48.0) > tiempo_apuntamiento_s(200.0, 48.0));
        assert!(tiempo_apuntamiento_s(1000.0, 120.0) < tiempo_apuntamiento_s(1000.0, 48.0));
        // Valor conocido: D=1098, W=48 → 0.10 + 0.15·log2(23.875) ≈ 0.787 s.
        assert!((tiempo_apuntamiento_s(1098.0, 48.0) - 0.787).abs() < 0.002);
    }

    #[test]
    fn evaluar_es_pura_determinista_y_nunca_aplicada() {
        let registro = registro_actual();
        let antes = registro.clone();
        let cambio = &candidatos()[0];
        let una = evaluar_cambio(&registro, cambio).unwrap();
        let otra = evaluar_cambio(&registro, cambio).unwrap();
        assert_eq!(una, otra);
        assert_eq!(registro, antes, "evaluar no muta el registro");
        assert!(!una.aplicada);
        assert!(una.requiere_aprobacion_explicita);
        assert!(!una.razones.is_empty());
    }

    #[test]
    fn candidatos_veredictos_mejorar_solo_donde_compensa() {
        let evaluaciones = evaluar_candidatos().unwrap();
        assert_eq!(evaluaciones.len(), 9);
        let veredicto = |id: &str| {
            evaluaciones
                .iter()
                .find(|e| e.elemento_id == id)
                .unwrap_or_else(|| panic!("falta candidato {id}"))
                .veredicto
        };
        // Mejorar: accesos visibles junto al timeline conservando el
        // sitio actual (y el atajo), con neto muy por encima del umbral.
        assert_eq!(veredicto("cortar_en_playhead"), Veredicto::Mejorar);
        assert_eq!(veredicto("pista_subtitulos"), Veredicto::Mejorar);
        // No mover: lo demás no compensa reaprender, empeora errores
        // o se usa demasiado poco con ratón.
        for id in [
            "panel_color",
            "entregar",
            "deshacer",
            "conmutador_espacio",
            "importar",
            "estilo_referencia",
            "material",
        ] {
            assert_eq!(veredicto(id), Veredicto::NoMover, "{id}");
        }
        for evaluacion in &evaluaciones {
            assert!(!evaluacion.aplicada, "{}", evaluacion.elemento_id);
            assert!(evaluacion.requiere_aprobacion_explicita);
            match evaluacion.veredicto {
                Veredicto::Mejorar => {
                    assert!(evaluacion.neto_horizonte_s > UMBRAL_NETO_S);
                    assert!(evaluacion.sesiones_recuperacion.unwrap() <= 25.0);
                }
                Veredicto::NoMover => {
                    assert!(
                        evaluacion.beneficio_sesion_s <= 0.0
                            || evaluacion.neto_horizonte_s <= UMBRAL_NETO_S,
                        "{}",
                        evaluacion.elemento_id
                    );
                }
            }
        }
        // Números conocidos del candidato de cortar (supuestos
        // declarados): neto en 50 sesiones ≈ +907 s.
        let cortar = evaluaciones
            .iter()
            .find(|e| e.elemento_id == "cortar_en_playhead")
            .unwrap();
        assert!(
            (cortar.neto_horizonte_s - 907.2).abs() < 1.0,
            "{}",
            cortar.neto_horizonte_s
        );
        assert!((cortar.distancia_actual_px - 1098.0).abs() < 2.0);
        assert!((cortar.distancia_destino_px - 162.0).abs() < 2.0);
        // El panel de color es el caso límite instructivo: ahorra por
        // sesión pero el neto (+40 s) no supera el umbral de 60 s.
        let color = evaluaciones
            .iter()
            .find(|e| e.elemento_id == "panel_color")
            .unwrap();
        assert!(color.beneficio_sesion_s > 0.0);
        assert!(color.neto_horizonte_s > 0.0 && color.neto_horizonte_s <= UMBRAL_NETO_S);
    }

    #[test]
    fn mismo_sitio_y_beneficio_negativo_no_mueven() {
        let registro = registro_actual();
        let mediciones = MedicionesCambio {
            frecuencia_raton_sesion: 100.0,
            tasa_error_actual: 0.10,
            tasa_error_destino: 0.0,
            ancho_objetivo_px: 48.0,
            coste_reaprendizaje_s: 0.0,
            horizonte_sesiones: HORIZONTE_SESIONES,
        };
        let actual = registro.buscar("panel_color").unwrap().posicion;
        let mismo = CambioLugar {
            elemento_id: "panel_color".into(),
            ancla: Posicion::nueva(Zona::Visor, 0.5, 0.33).unwrap(),
            destino: actual,
            conserva_sitio_actual: false,
            mediciones,
        };
        let evaluacion = evaluar_cambio(&registro, &mismo).unwrap();
        assert_eq!(evaluacion.veredicto, Veredicto::NoMover);
        assert!(
            evaluacion
                .razones
                .iter()
                .any(|r| r.contains("sitio actual"))
        );
    }

    #[test]
    fn evaluacion_rechaza_mediciones_imposibles() {
        let registro = registro_actual();
        let base = candidatos()[0].clone();
        let mut invalido = base.clone();
        invalido.mediciones.frecuencia_raton_sesion = f64::NAN;
        assert!(evaluar_cambio(&registro, &invalido).is_err());
        let mut invalido = base.clone();
        invalido.mediciones.tasa_error_destino = 1.5;
        assert!(evaluar_cambio(&registro, &invalido).is_err());
        let mut invalido = base.clone();
        invalido.mediciones.horizonte_sesiones = 0;
        assert!(evaluar_cambio(&registro, &invalido).is_err());
        let mut invalido = base;
        invalido.elemento_id = "no_existe".into();
        assert!(evaluar_cambio(&registro, &invalido).is_err());
    }
}
