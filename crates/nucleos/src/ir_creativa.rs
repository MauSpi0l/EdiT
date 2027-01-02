//! IR creativa unificada (fase 4): una sola forma tipada y reversible
//! para lo que hoy vive en IRs separadas — imagen→código
//! (`douno-edit-analysis::imagen_codigo`), web DOM/SVG→IR
//! (`douno-estabilidad::web_ir`), Motion (`Scene` de
//! motion-graphics), VFX nodal ([`crate::vfx_nodal`]), Scene3D
//! (`douno-linear-render::scene3d`) y el grafo de señales
//! ([`crate::grafo_creativo`]) — sin duplicar ninguno de esos
//! motores: cada nodo lleva su carga canónica (el JSON/texto que el
//! motor dueño ya sabe ejecutar) y declara puertos tipados.
//!
//! Grafos cooperativos, no un megagrafo: cada dominio conserva su
//! propio grafo ([`GrafoDominio`]) y los dominios cooperan por
//! enlaces entre grafos ([`Enlace`]) con puertos tipados — tipo,
//! unidad y rango deben casar; un escalar en Hz no entra en un
//! puerto de opacidad en alpha, y el rechazo nombra ambos puertos.
//! La validación es global: conexiones internas + enlaces forman un
//! solo DAG (ciclo entre grafos = rechazo con camino), cada puerto
//! de entrada admite una sola conexión y las entradas requeridas
//! deben estar conectadas.
//!
//! Canal paralelo lineal/no lineal complementario
//! ([`CanalParalelo`]): no es un nodo más del grafo — vive junto al
//! sistema, se aplica sobre el cuadro compuesto en luz lineal y por
//! tanto no satura el grafo ni su planificación. La ruta lineal
//! (ganancia/matriz/desplazamiento) y la no lineal
//! (gamma/saturación/curva/umbral suave) se evalúan en paralelo
//! desde el mismo píxel y se mezclan con pesos complementarios
//! `w` y `1-w`: con `w=1` el resultado es exactamente la ruta
//! lineal, con `w=0` exactamente la no lineal.
//!
//! Anti-saturación declarada: grafos, nodos, conexiones, carga por
//! nodo y total, fan-out y etapas del canal tienen topes duros
//! nombrados; [`SistemaCreativo::planificar`] reparte los niveles
//! topológicos en olas bajo un presupuesto de coste por ola, para
//! que un sistema grande se ejecute por tandas en vez de pedir todo
//! a la vez. Un nodo cuyo coste solo supera el presupuesto se
//! nombra, no se parte en silencio.
//!
//! Reversible: [`DiarioCreativo`] aplica operaciones con inversa
//! exacta (quitar un grafo/nodo captura sus enlaces para
//! restaurarlos bit a bit) y valida el sistema completo tras cada
//! gesto; si la validación falla, el gesto no entra. La forma
//! persistida lleva versión + digest SHA-256 verificado al cargar.
//!
//! Frontera: las cargas de VFX y señales se validan aquí con sus
//! motores dueños (mismo crate); las de Motion/web/imagen/3D las
//! valida el consumidor de preview/export al ejecutarlas, con
//! abstención nombrada si no parsean — nunca se finge que una carga
//! opaca compone.

use crate::grafo_creativo::{GrafoCreativo, GrafoPersistido, PistaSenal};
use crate::vfx_nodal::GrafoVfx;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION_IR: u32 = 1;
pub const MAX_GRAFOS: usize = 16;
pub const MAX_NODOS_TOTAL: usize = 512;
pub const MAX_CONEXIONES: usize = 2048;
/// Carga por nodo: la IR viaja journalada como param de texto
/// (`ir|proyecto|sistema`, tope 32768 caracteres del contrato), así
/// que el sistema completo debe caber ahí; cargas mayores entran
/// por las clases journal propias de cada dominio y se referencian,
/// no se incrustan (brecha declarada, no pérdida silenciosa).
pub const MAX_CARGA_NODO: usize = 16384;
pub const MAX_CARGA_TOTAL: usize = 28672;
pub const MAX_FANOUT: usize = 32;
pub const MAX_ETAPAS_CANAL: usize = 8;

fn err<T>(m: impl Into<String>) -> Result<T, String> {
    Err(m.into())
}

fn id_valido(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

// ------------------------------------------------------------------ puertos

/// Tipo de valor que viaja por un puerto. `Capas` es una pila de
/// capas motion ya resuelta (imagen/web/Motion producen capas; la
/// composición las pinta sobre la base), `Geometria` una malla
/// editable de Scene3D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PuertoTipo {
    ImagenLineal,
    Mascara,
    Escalar,
    Trayectoria,
    Profundidad,
    Normal,
    Geometria,
    Capas,
}

impl PuertoTipo {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::ImagenLineal => "imagen_lineal",
            Self::Mascara => "mascara",
            Self::Escalar => "escalar",
            Self::Trayectoria => "trayectoria",
            Self::Profundidad => "profundidad",
            Self::Normal => "normal",
            Self::Geometria => "geometria",
            Self::Capas => "capas",
        }
    }
}

/// Puerto tipado: nombre, tipo y —para escalares— unidad y rango.
/// Una salida solo puede alimentar una entrada del mismo tipo; si
/// es escalar, la unidad debe coincidir y el rango de la salida
/// debe caber en el de la entrada (nadie recorta en silencio).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PuertoTipado {
    pub nombre: String,
    pub tipo: PuertoTipo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unidad: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rango: Option<(f64, f64)>,
    /// Entrada que puede quedar sin conectar (p. ej. la imagen
    /// externa del grafo VFX, que alimenta el cuadro, o la
    /// opacidad modulable). En salidas se ignora.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opcional: bool,
}

impl PuertoTipado {
    pub fn nuevo(nombre: &str, tipo: PuertoTipo) -> Self {
        Self {
            nombre: nombre.into(),
            tipo,
            unidad: None,
            rango: None,
            opcional: false,
        }
    }
    pub fn escalar(nombre: &str, unidad: &str, rango: (f64, f64)) -> Self {
        Self {
            nombre: nombre.into(),
            tipo: PuertoTipo::Escalar,
            unidad: Some(unidad.into()),
            rango: Some(rango),
            opcional: false,
        }
    }
    pub fn opcional(mut self) -> Self {
        self.opcional = true;
        self
    }
    fn validar(&self, donde: &str) -> Result<(), String> {
        if !id_valido(&self.nombre) {
            return err(format!("{donde}: puerto «{}» no válido", self.nombre));
        }
        match self.tipo {
            PuertoTipo::Escalar => {
                let Some(u) = &self.unidad else {
                    return err(format!(
                        "{donde}: puerto escalar «{}» sin unidad declarada",
                        self.nombre
                    ));
                };
                if u.is_empty() || u.len() > 16 {
                    return err(format!("{donde}: unidad «{u}» no válida"));
                }
                let Some((lo, hi)) = self.rango else {
                    return err(format!(
                        "{donde}: puerto escalar «{}» sin rango declarado",
                        self.nombre
                    ));
                };
                if !lo.is_finite() || !hi.is_finite() || lo >= hi {
                    return err(format!(
                        "{donde}: rango [{lo}, {hi}] de «{}» no válido",
                        self.nombre
                    ));
                }
            }
            _ => {
                if self.unidad.is_some() || self.rango.is_some() {
                    return err(format!(
                        "{donde}: puerto {} «{}» no admite unidad/rango (solo escalar)",
                        self.tipo.etiqueta(),
                        self.nombre
                    ));
                }
            }
        }
        Ok(())
    }
    /// ¿Puede esta salida alimentar la entrada `destino`?
    pub fn compatible_con(&self, destino: &PuertoTipado) -> Result<(), String> {
        if self.tipo != destino.tipo {
            return err(format!(
                "puerto «{}» ({}) no alimenta «{}» ({})",
                self.nombre,
                self.tipo.etiqueta(),
                destino.nombre,
                destino.tipo.etiqueta()
            ));
        }
        if self.tipo == PuertoTipo::Escalar {
            if self.unidad != destino.unidad {
                return err(format!(
                    "puerto escalar «{}» en {} no alimenta «{}» en {} (unidad distinta, sin conversión en silencio)",
                    self.nombre,
                    self.unidad.as_deref().unwrap_or("-"),
                    destino.nombre,
                    destino.unidad.as_deref().unwrap_or("-")
                ));
            }
            let (lo, hi) = self.rango.unwrap();
            let (dlo, dhi) = destino.rango.unwrap();
            if lo < dlo || hi > dhi {
                return err(format!(
                    "puerto escalar «{}» rango [{lo}, {hi}] no cabe en «{}» [{dlo}, {dhi}] (recorte no declarado)",
                    self.nombre, destino.nombre
                ));
            }
        }
        Ok(())
    }
}

fn puerto_opacidad() -> PuertoTipado {
    PuertoTipado::escalar("opacidad", "alpha", (0.0, 1.0)).opcional()
}

// ------------------------------------------------------------------ nodos

/// Dominio dueño de un grafo cooperativo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DominioCreativo {
    ImagenCodigo,
    Web,
    Motion,
    Vfx,
    Escena3d,
    Senales,
    Color,
    Salida,
}

impl DominioCreativo {
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::ImagenCodigo => "imagen_codigo",
            Self::Web => "web",
            Self::Motion => "motion",
            Self::Vfx => "vfx",
            Self::Escena3d => "escena3d",
            Self::Senales => "senales",
            Self::Color => "color",
            Self::Salida => "salida",
        }
    }
    fn coste_base(self) -> u32 {
        match self {
            Self::Vfx | Self::Escena3d => 8,
            Self::Motion | Self::Web | Self::ImagenCodigo => 4,
            Self::Senales => 1,
            Self::Color | Self::Salida => 2,
        }
    }
}

/// Operación de un nodo: qué motor la ejecuta y con qué carga.
/// La carga es el formato canónico del motor dueño (Scene JSON de
/// Motion, grafo JSON de VFX, código de DocumentoImagen, fuente
/// SVG/HTML de la IR web, Escena JSON de Scene3D, grafo+pistas de
/// señales); la IR no reinterpreta esos formatos.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpCreativa {
    /// Cuadro de la timeline (entrada externa del sistema).
    Fuente,
    DocumentoImagen,
    DocumentoWeb,
    EscenaMotion,
    GrafoVfx,
    Escena3d,
    GrafoSenales,
    /// Pinta capas sobre la base con opacidad declarada.
    Componer {
        opacidad: f32,
    },
    /// Ajuste escalar ganancia/desplazamiento en la unidad del puerto.
    AjusteEscalar {
        ganancia: f64,
        desplazamiento: f64,
    },
    Salida,
}

impl OpCreativa {
    fn exige_carga(self) -> bool {
        matches!(
            self,
            Self::DocumentoImagen
                | Self::DocumentoWeb
                | Self::EscenaMotion
                | Self::GrafoVfx
                | Self::Escena3d
                | Self::GrafoSenales
        )
    }
    fn dominio_natural(self) -> Option<DominioCreativo> {
        match self {
            Self::DocumentoImagen => Some(DominioCreativo::ImagenCodigo),
            Self::DocumentoWeb => Some(DominioCreativo::Web),
            Self::EscenaMotion => Some(DominioCreativo::Motion),
            Self::GrafoVfx => Some(DominioCreativo::Vfx),
            Self::Escena3d => Some(DominioCreativo::Escena3d),
            Self::GrafoSenales => Some(DominioCreativo::Senales),
            Self::Fuente | Self::Componer { .. } | Self::AjusteEscalar { .. } | Self::Salida => {
                None
            }
        }
    }
    /// Puertos que la op declara: (entradas, salidas) esperadas.
    /// `None` en salidas = libres pero tipadas (señales).
    fn puertos_esperados(self) -> (Vec<PuertoTipado>, Option<Vec<PuertoTipado>>) {
        use PuertoTipo::*;
        match self {
            Self::Fuente => (
                vec![],
                Some(vec![PuertoTipado::nuevo("imagen", ImagenLineal)]),
            ),
            Self::DocumentoImagen | Self::DocumentoWeb | Self::EscenaMotion => (
                vec![puerto_opacidad()],
                Some(vec![PuertoTipado::nuevo("capas", Capas)]),
            ),
            Self::GrafoVfx => (
                vec![
                    PuertoTipado::nuevo("imagen", ImagenLineal).opcional(),
                    puerto_opacidad(),
                ],
                Some(vec![PuertoTipado::nuevo("imagen", ImagenLineal)]),
            ),
            Self::Escena3d => (
                vec![puerto_opacidad()],
                Some(vec![
                    PuertoTipado::nuevo("imagen", ImagenLineal),
                    PuertoTipado::nuevo("geometria", Geometria),
                ]),
            ),
            Self::GrafoSenales => (vec![], None),
            Self::Componer { .. } => (
                vec![
                    PuertoTipado::nuevo("base", ImagenLineal),
                    PuertoTipado::nuevo("capas", Capas),
                    puerto_opacidad(),
                ],
                Some(vec![PuertoTipado::nuevo("imagen", ImagenLineal)]),
            ),
            Self::AjusteEscalar { .. } => (
                // Unidad/rango los fija el nodo; aquí solo el tipo.
                vec![PuertoTipado {
                    nombre: "valor".into(),
                    tipo: Escalar,
                    unidad: Some(String::new()),
                    rango: Some((0.0, 1.0)),
                    opcional: false,
                }],
                None,
            ),
            Self::Salida => (
                vec![PuertoTipado::nuevo("imagen", ImagenLineal)],
                Some(vec![]),
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodoCreativo {
    pub id: String,
    pub op: OpCreativa,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub carga: String,
    pub entradas: Vec<PuertoTipado>,
    pub salidas: Vec<PuertoTipado>,
}

impl NodoCreativo {
    pub fn nuevo(id: &str, op: OpCreativa, carga: String) -> Self {
        let (entradas, salidas) = op.puertos_esperados();
        Self {
            id: id.into(),
            op,
            carga,
            entradas,
            salidas: salidas.unwrap_or_default(),
        }
    }
    pub fn entrada(&self, nombre: &str) -> Option<&PuertoTipado> {
        self.entradas.iter().find(|p| p.nombre == nombre)
    }
    pub fn salida(&self, nombre: &str) -> Option<&PuertoTipado> {
        self.salidas.iter().find(|p| p.nombre == nombre)
    }
    fn coste(&self, dominio: DominioCreativo) -> u32 {
        dominio.coste_base() + (self.carga.len() / 2048) as u32
    }
    fn validar(&self, dominio: DominioCreativo, donde: &str) -> Result<(), String> {
        if !id_valido(&self.id) {
            return err(format!("{donde}: nodo «{}» no válido", self.id));
        }
        if let Some(natural) = self.op.dominio_natural() {
            if natural != dominio {
                return err(format!(
                    "{donde}: nodo «{}» es de {} y vive en un grafo {} (cada dominio en su grafo; coopera por enlaces)",
                    self.id,
                    natural.etiqueta(),
                    dominio.etiqueta()
                ));
            }
        }
        if self.op.exige_carga() && self.carga.trim().is_empty() {
            return err(format!("{donde}: nodo «{}» sin carga ejecutable", self.id));
        }
        if !self.op.exige_carga() && !self.carga.is_empty() {
            return err(format!(
                "{donde}: nodo «{}» lleva carga que su op no ejecuta (no se guarda en silencio)",
                self.id
            ));
        }
        if self.carga.len() > MAX_CARGA_NODO {
            return err(format!(
                "{donde}: carga de «{}» {} bytes supera {MAX_CARGA_NODO} (referencia la clase journal de su dominio)",
                self.id,
                self.carga.len()
            ));
        }
        match self.op {
            OpCreativa::Componer { opacidad } if !(0.0..=1.0).contains(&opacidad) => {
                return err(format!("{donde}: opacidad de componer fuera de [0,1]"));
            }
            OpCreativa::AjusteEscalar {
                ganancia,
                desplazamiento,
            } if !ganancia.is_finite() || !desplazamiento.is_finite() => {
                return err(format!("{donde}: ajuste escalar no finito"));
            }
            _ => {}
        }
        for (lista, que) in [(&self.entradas, "entrada"), (&self.salidas, "salida")] {
            let mut vistos = BTreeSet::new();
            for p in lista {
                p.validar(&format!("{donde} nodo «{}»", self.id))?;
                if !vistos.insert(p.nombre.clone()) {
                    return err(format!(
                        "{donde}: puerto de {que} «{}» duplicado en «{}»",
                        p.nombre, self.id
                    ));
                }
            }
        }
        // Coherencia op↔puertos: las entradas declaradas son las de
        // la op (la opcional puede omitirse); salidas exactas salvo
        // señales/ajuste, cuyas salidas son escalares tipados.
        let (esp_in, esp_out) = self.op.puertos_esperados();
        for esp in &esp_in {
            match self.entrada(&esp.nombre) {
                Some(p) => {
                    if p.tipo != esp.tipo {
                        return err(format!(
                            "{donde}: entrada «{}» de «{}» debe ser {}",
                            esp.nombre,
                            self.id,
                            esp.tipo.etiqueta()
                        ));
                    }
                    if esp.tipo == PuertoTipo::Escalar
                        && esp.nombre != "valor"
                        && (p.unidad != esp.unidad || p.rango != esp.rango)
                    {
                        return err(format!(
                            "{donde}: entrada escalar «{}» de «{}» debe ser {} en {:?}",
                            esp.nombre,
                            self.id,
                            esp.unidad.as_deref().unwrap_or("-"),
                            esp.rango
                        ));
                    }
                }
                None if !esp.opcional => {
                    return err(format!(
                        "{donde}: nodo «{}» sin entrada requerida «{}»",
                        self.id, esp.nombre
                    ));
                }
                None => {}
            }
        }
        for p in &self.entradas {
            if !esp_in.iter().any(|e| e.nombre == p.nombre) {
                return err(format!(
                    "{donde}: entrada «{}» no pertenece a la op de «{}»",
                    p.nombre, self.id
                ));
            }
        }
        match esp_out {
            Some(esperadas) => {
                if self.salidas.len() != esperadas.len()
                    || esperadas
                        .iter()
                        .any(|e| self.salida(&e.nombre).is_none_or(|p| p.tipo != e.tipo))
                {
                    return err(format!(
                        "{donde}: salidas de «{}» no casan con su op ({})",
                        self.id,
                        esperadas
                            .iter()
                            .map(|e| e.nombre.as_str())
                            .collect::<Vec<_>>()
                            .join(",")
                    ));
                }
            }
            None => {
                if self.salidas.is_empty()
                    || self.salidas.iter().any(|p| p.tipo != PuertoTipo::Escalar)
                {
                    return err(format!(
                        "{donde}: nodo «{}» debe declarar salidas escalares tipadas",
                        self.id
                    ));
                }
                if matches!(self.op, OpCreativa::AjusteEscalar { .. }) {
                    let (Some(i), Some(o)) = (self.entrada("valor"), self.salida("valor")) else {
                        return err(format!(
                            "{donde}: ajuste «{}» exige entrada y salida «valor»",
                            self.id
                        ));
                    };
                    if i.unidad != o.unidad {
                        return err(format!(
                            "{donde}: ajuste «{}» cambia la unidad ({} -> {}) sin conversión declarada",
                            self.id,
                            i.unidad.as_deref().unwrap_or("-"),
                            o.unidad.as_deref().unwrap_or("-")
                        ));
                    }
                }
            }
        }
        // Cargas de motores del mismo crate: validación real aquí.
        match self.op {
            OpCreativa::GrafoVfx => {
                let v: serde_json::Value = serde_json::from_str(&self.carga)
                    .map_err(|e| format!("{donde}: carga VFX de «{}» no es JSON: {e}", self.id))?;
                GrafoVfx::desde_json(&v)
                    .map_err(|e| format!("{donde}: grafo VFX de «{}» inválido: {e}", self.id))?;
            }
            OpCreativa::GrafoSenales => {
                let carga: CargaSenales = serde_json::from_str(&self.carga).map_err(|e| {
                    format!("{donde}: carga de señales de «{}» inválida: {e}", self.id)
                })?;
                let grafo = carga
                    .grafo
                    .validar_evaluable()
                    .map_err(|e| format!("{donde}: señales de «{}»: {e}", self.id))?;
                // Cada salida declarada es un nodo real del grafo,
                // con su unidad y rango: nada inventado.
                for p in &self.salidas {
                    let Some(n) = grafo.nodo(&p.nombre) else {
                        return err(format!(
                            "{donde}: salida «{}» no es un nodo del grafo de señales «{}»",
                            p.nombre, self.id
                        ));
                    };
                    if p.unidad.as_deref() != Some(n.unidad.as_str())
                        || p.rango != Some((n.minimo, n.maximo))
                    {
                        return err(format!(
                            "{donde}: salida «{}» declara {} {:?} y el nodo es {} [{}, {}]",
                            p.nombre,
                            p.unidad.as_deref().unwrap_or("-"),
                            p.rango,
                            n.unidad,
                            n.minimo,
                            n.maximo
                        ));
                    }
                }
                if carga.duracion_frames == 0 || carga.duracion_frames > 4096 {
                    return err(format!(
                        "{donde}: duración de señales de «{}» fuera de 1..=4096 fotogramas",
                        self.id
                    ));
                }
                if carga.fps.0 == 0 || carga.fps.1 == 0 {
                    return err(format!("{donde}: fps de señales de «{}» inválido", self.id));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Carga canónica de un nodo de señales: grafo persistido + pistas
/// medidas + ventana de horneado sobre el reloj racional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CargaSenales {
    pub grafo: GrafoPersistido,
    #[serde(default)]
    pub pistas: Vec<PistaSenal>,
    pub duracion_frames: u64,
    pub fps: (u32, u32),
}

// ------------------------------------------------------------------ grafos

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conexion {
    pub desde_nodo: String,
    pub desde_puerto: String,
    pub hacia_nodo: String,
    pub hacia_puerto: String,
}

/// Enlace entre grafos cooperativos: la única vía entre dominios.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enlace {
    pub desde_grafo: String,
    pub desde_nodo: String,
    pub desde_puerto: String,
    pub hacia_grafo: String,
    pub hacia_nodo: String,
    pub hacia_puerto: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrafoDominio {
    pub id: String,
    pub dominio: DominioCreativo,
    pub nodos: Vec<NodoCreativo>,
    #[serde(default)]
    pub conexiones: Vec<Conexion>,
    /// Salida declarada del grafo: (nodo, puerto).
    pub salida: (String, String),
}

impl GrafoDominio {
    pub fn nodo(&self, id: &str) -> Option<&NodoCreativo> {
        self.nodos.iter().find(|n| n.id == id)
    }
}

// ------------------------------------------------------------------ canal

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "etapa", rename_all = "snake_case")]
pub enum EtapaLineal {
    Ganancia { rgb: [f32; 3] },
    Matriz { m: [[f32; 3]; 3] },
    Desplazamiento { rgb: [f32; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "etapa", rename_all = "snake_case")]
pub enum EtapaNoLineal {
    Gamma {
        gamma: f32,
    },
    Saturacion {
        cantidad: f32,
    },
    /// Curva suave 3x²−2x³ mezclada con la identidad.
    CurvaSuave {
        mezcla: f32,
    },
    /// Realce suave sobre un umbral de luminancia (sin escalón).
    UmbralSuave {
        umbral: f32,
        suavidad: f32,
        ganancia: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PuntoCanal {
    /// Tras VFX/color, antes de componer Motion/3D.
    AntesComposicion,
    /// Sobre el cuadro ya compuesto.
    TrasComposicion,
}

/// Canal paralelo complementario: ruta lineal y ruta no lineal
/// desde el mismo píxel en luz lineal, mezcladas `w` / `1-w`.
/// Ruta vacía = identidad declarada de ese lado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanalParalelo {
    pub lineal: Vec<EtapaLineal>,
    pub no_lineal: Vec<EtapaNoLineal>,
    pub peso_lineal: f32,
    pub punto: PuntoCanal,
}

impl CanalParalelo {
    pub fn validar(&self) -> Result<(), String> {
        if !(0.0..=1.0).contains(&self.peso_lineal) {
            return err("canal paralelo: peso_lineal fuera de [0,1]");
        }
        if self.lineal.len() > MAX_ETAPAS_CANAL || self.no_lineal.len() > MAX_ETAPAS_CANAL {
            return err(format!(
                "canal paralelo: más de {MAX_ETAPAS_CANAL} etapas en una ruta (sin saturar)"
            ));
        }
        if self.lineal.is_empty() && self.no_lineal.is_empty() {
            return err("canal paralelo: ambas rutas vacías (identidad disfrazada)");
        }
        let fin = |vs: &[f32]| vs.iter().all(|v| v.is_finite() && v.abs() <= 16.0);
        for e in &self.lineal {
            let ok = match e {
                EtapaLineal::Ganancia { rgb } | EtapaLineal::Desplazamiento { rgb } => fin(rgb),
                EtapaLineal::Matriz { m } => m.iter().all(|f| fin(f)),
            };
            if !ok {
                return err("canal paralelo: etapa lineal no finita o enorme");
            }
        }
        for e in &self.no_lineal {
            let ok = match *e {
                EtapaNoLineal::Gamma { gamma } => gamma.is_finite() && gamma > 0.0 && gamma <= 4.0,
                EtapaNoLineal::Saturacion { cantidad } => (0.0..=4.0).contains(&cantidad),
                EtapaNoLineal::CurvaSuave { mezcla } => (0.0..=1.0).contains(&mezcla),
                EtapaNoLineal::UmbralSuave {
                    umbral,
                    suavidad,
                    ganancia,
                } => {
                    (0.0..=4.0).contains(&umbral)
                        && suavidad.is_finite()
                        && suavidad > 0.0
                        && suavidad <= 4.0
                        && ganancia.is_finite()
                        && ganancia.abs() <= 4.0
                }
            };
            if !ok {
                return err("canal paralelo: etapa no lineal fuera de cotas");
            }
        }
        Ok(())
    }

    fn ruta_lineal(&self, mut rgb: [f32; 3]) -> [f32; 3] {
        for e in &self.lineal {
            rgb = match *e {
                EtapaLineal::Ganancia { rgb: g } => std::array::from_fn(|i| rgb[i] * g[i]),
                EtapaLineal::Desplazamiento { rgb: d } => std::array::from_fn(|i| rgb[i] + d[i]),
                EtapaLineal::Matriz { m } => {
                    std::array::from_fn(|i| m[i][0] * rgb[0] + m[i][1] * rgb[1] + m[i][2] * rgb[2])
                }
            };
        }
        rgb
    }

    fn ruta_no_lineal(&self, mut rgb: [f32; 3]) -> [f32; 3] {
        for e in &self.no_lineal {
            rgb = match *e {
                EtapaNoLineal::Gamma { gamma } => {
                    rgb.map(|v| v.abs().powf(gamma) * if v < 0.0 { -1.0 } else { 1.0 })
                }
                EtapaNoLineal::Saturacion { cantidad } => {
                    let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                    rgb.map(|v| luma + (v - luma) * cantidad)
                }
                EtapaNoLineal::CurvaSuave { mezcla } => rgb.map(|v| {
                    let x = v.clamp(0.0, 1.0);
                    let s = x * x * (3.0 - 2.0 * x);
                    v + (s - x) * mezcla
                }),
                EtapaNoLineal::UmbralSuave {
                    umbral,
                    suavidad,
                    ganancia,
                } => {
                    let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                    let t = ((luma - umbral) / suavidad).clamp(0.0, 1.0);
                    let s = t * t * (3.0 - 2.0 * t);
                    let f = 1.0 + ganancia * s;
                    rgb.map(|v| v * f)
                }
            };
        }
        rgb
    }

    /// Píxel en luz lineal -> píxel en luz lineal, mezcla
    /// complementaria exacta en los extremos.
    pub fn aplicar(&self, rgb: [f32; 3]) -> [f32; 3] {
        if self.peso_lineal >= 1.0 {
            return self.ruta_lineal(rgb);
        }
        if self.peso_lineal <= 0.0 {
            return self.ruta_no_lineal(rgb);
        }
        let l = self.ruta_lineal(rgb);
        let n = self.ruta_no_lineal(rgb);
        let w = self.peso_lineal;
        std::array::from_fn(|i| l[i] * w + n[i] * (1.0 - w))
    }

    pub fn aplicar_sobre(&self, pixeles: &mut [[f32; 3]]) {
        for p in pixeles.iter_mut() {
            *p = self.aplicar(*p);
        }
    }
}

// ------------------------------------------------------------------ sistema

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SistemaCreativo {
    pub version: u32,
    pub grafos: Vec<GrafoDominio>,
    #[serde(default)]
    pub enlaces: Vec<Enlace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canal: Option<CanalParalelo>,
}

impl Default for SistemaCreativo {
    fn default() -> Self {
        Self {
            version: VERSION_IR,
            grafos: Vec::new(),
            enlaces: Vec::new(),
            canal: None,
        }
    }
}

/// Ola de ejecución: nodos del mismo nivel topológico (o tanda de
/// él) que caben en el presupuesto; pueden evaluarse en paralelo.
#[derive(Clone, Debug, PartialEq)]
pub struct Ola {
    pub nodos: Vec<(String, String)>,
    pub coste: u32,
}

impl SistemaCreativo {
    pub fn grafo(&self, id: &str) -> Option<&GrafoDominio> {
        self.grafos.iter().find(|g| g.id == id)
    }

    fn indice_nodos(&self) -> BTreeMap<(String, String), (DominioCreativo, &NodoCreativo)> {
        let mut m = BTreeMap::new();
        for g in &self.grafos {
            for n in &g.nodos {
                m.insert((g.id.clone(), n.id.clone()), (g.dominio, n));
            }
        }
        m
    }

    /// Aristas globales (grafo,nodo) -> (grafo,nodo), conexiones y
    /// enlaces ya resueltos a puertos.
    fn aristas(&self) -> Vec<((String, String), (String, String))> {
        let mut v = Vec::new();
        for g in &self.grafos {
            for c in &g.conexiones {
                v.push((
                    (g.id.clone(), c.desde_nodo.clone()),
                    (g.id.clone(), c.hacia_nodo.clone()),
                ));
            }
        }
        for e in &self.enlaces {
            v.push((
                (e.desde_grafo.clone(), e.desde_nodo.clone()),
                (e.hacia_grafo.clone(), e.hacia_nodo.clone()),
            ));
        }
        v
    }

    pub fn validar(&self) -> Result<(), String> {
        if self.version != VERSION_IR {
            return err(format!(
                "IR creativa: versión {} no soportada (esperada {VERSION_IR})",
                self.version
            ));
        }
        if self.grafos.is_empty() || self.grafos.len() > MAX_GRAFOS {
            return err(format!(
                "IR creativa: {} grafos fuera de 1..={MAX_GRAFOS}",
                self.grafos.len()
            ));
        }
        let total_nodos: usize = self.grafos.iter().map(|g| g.nodos.len()).sum();
        if total_nodos == 0 || total_nodos > MAX_NODOS_TOTAL {
            return err(format!(
                "IR creativa: {total_nodos} nodos fuera de 1..={MAX_NODOS_TOTAL} (sin saturar el grafo)"
            ));
        }
        let total_conexiones: usize = self
            .grafos
            .iter()
            .map(|g| g.conexiones.len())
            .sum::<usize>()
            + self.enlaces.len();
        if total_conexiones > MAX_CONEXIONES {
            return err(format!(
                "IR creativa: {total_conexiones} conexiones superan {MAX_CONEXIONES}"
            ));
        }
        let carga_total: usize = self
            .grafos
            .iter()
            .flat_map(|g| &g.nodos)
            .map(|n| n.carga.len())
            .sum();
        if carga_total > MAX_CARGA_TOTAL {
            return err(format!(
                "IR creativa: carga total {carga_total} bytes supera {MAX_CARGA_TOTAL} (tope del param journalado)"
            ));
        }
        if let Some(c) = &self.canal {
            c.validar()?;
        }
        let mut grafos_vistos = BTreeSet::new();
        for g in &self.grafos {
            if !id_valido(&g.id) || !grafos_vistos.insert(g.id.clone()) {
                return err(format!(
                    "IR creativa: grafo «{}» no válido o duplicado",
                    g.id
                ));
            }
            if g.nodos.is_empty() {
                return err(format!("IR creativa: grafo «{}» sin nodos", g.id));
            }
            let mut nodos_vistos = BTreeSet::new();
            for n in &g.nodos {
                if !nodos_vistos.insert(n.id.clone()) {
                    return err(format!(
                        "IR creativa: nodo «{}» duplicado en grafo «{}»",
                        n.id, g.id
                    ));
                }
                n.validar(g.dominio, &format!("grafo «{}»", g.id))?;
            }
            let Some(salida_nodo) = g.nodo(&g.salida.0) else {
                return err(format!(
                    "IR creativa: salida de «{}» apunta a nodo inexistente «{}»",
                    g.id, g.salida.0
                ));
            };
            if salida_nodo.salida(&g.salida.1).is_none() {
                return err(format!(
                    "IR creativa: salida de «{}» es «{}.{}», que no es puerto de salida",
                    g.id, g.salida.0, g.salida.1
                ));
            }
        }
        // Conexiones + enlaces: puertos reales, tipados, entrada
        // única, fan-out acotado.
        let indice = self.indice_nodos();
        let mut entradas_ocupadas: BTreeSet<(String, String, String)> = BTreeSet::new();
        let mut fanout: BTreeMap<(String, String, String), usize> = BTreeMap::new();
        let mut conectar = |desde: (&str, &str, &str), hacia: (&str, &str, &str)| {
            let (dg, dn, dp) = desde;
            let (hg, hn, hp) = hacia;
            let Some((_, nodo_desde)) = indice.get(&(dg.to_string(), dn.to_string())) else {
                return err(format!(
                    "IR creativa: conexión desde nodo inexistente {dg}.{dn}"
                ));
            };
            let Some((_, nodo_hacia)) = indice.get(&(hg.to_string(), hn.to_string())) else {
                return err(format!(
                    "IR creativa: conexión hacia nodo inexistente {hg}.{hn}"
                ));
            };
            let Some(p_desde) = nodo_desde.salida(dp) else {
                return err(format!("IR creativa: {dg}.{dn} no tiene salida «{dp}»"));
            };
            let Some(p_hacia) = nodo_hacia.entrada(hp) else {
                return err(format!("IR creativa: {hg}.{hn} no tiene entrada «{hp}»"));
            };
            p_desde
                .compatible_con(p_hacia)
                .map_err(|e| format!("IR creativa: {dg}.{dn}.{dp} -> {hg}.{hn}.{hp}: {e}"))?;
            if !entradas_ocupadas.insert((hg.into(), hn.into(), hp.into())) {
                return err(format!(
                    "IR creativa: entrada {hg}.{hn}.{hp} ya tiene conexión (una sola fuente por puerto)"
                ));
            }
            let f = fanout.entry((dg.into(), dn.into(), dp.into())).or_default();
            *f += 1;
            if *f > MAX_FANOUT {
                return err(format!(
                    "IR creativa: salida {dg}.{dn}.{dp} alimenta {f} puertos (tope {MAX_FANOUT})"
                ));
            }
            Ok(())
        };
        for g in &self.grafos {
            for c in &g.conexiones {
                conectar(
                    (&g.id, &c.desde_nodo, &c.desde_puerto),
                    (&g.id, &c.hacia_nodo, &c.hacia_puerto),
                )?;
            }
        }
        for e in &self.enlaces {
            if e.desde_grafo == e.hacia_grafo {
                return err(format!(
                    "IR creativa: enlace dentro del mismo grafo «{}» (eso es una conexión)",
                    e.desde_grafo
                ));
            }
            conectar(
                (&e.desde_grafo, &e.desde_nodo, &e.desde_puerto),
                (&e.hacia_grafo, &e.hacia_nodo, &e.hacia_puerto),
            )?;
        }
        // Entradas requeridas conectadas.
        for g in &self.grafos {
            for n in &g.nodos {
                for p in &n.entradas {
                    if !p.opcional
                        && !entradas_ocupadas.contains(&(
                            g.id.clone(),
                            n.id.clone(),
                            p.nombre.clone(),
                        ))
                    {
                        return err(format!(
                            "IR creativa: entrada requerida {}.{}.{} sin conectar",
                            g.id, n.id, p.nombre
                        ));
                    }
                }
            }
        }
        // DAG global con camino de ciclo nombrado.
        self.orden_topologico().map(|_| ())
    }

    /// Orden topológico global determinista (desempate por
    /// (grafo, nodo)); ciclo = error con el camino.
    pub fn orden_topologico(&self) -> Result<Vec<(String, String)>, String> {
        let aristas = self.aristas();
        let mut grado: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut salientes: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
        for g in &self.grafos {
            for n in &g.nodos {
                grado.insert((g.id.clone(), n.id.clone()), 0);
            }
        }
        for (a, b) in &aristas {
            if grado.contains_key(a) && grado.contains_key(b) {
                *grado.get_mut(b).unwrap() += 1;
                salientes.entry(a.clone()).or_default().push(b.clone());
            }
        }
        let mut listos: BTreeSet<(String, String)> = grado
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(k, _)| k.clone())
            .collect();
        let mut orden = Vec::new();
        while let Some(n) = listos.pop_first() {
            orden.push(n.clone());
            for m in salientes.get(&n).cloned().unwrap_or_default() {
                let d = grado.get_mut(&m).unwrap();
                *d -= 1;
                if *d == 0 {
                    listos.insert(m);
                }
            }
        }
        if orden.len() != grado.len() {
            let restantes: Vec<String> = grado
                .iter()
                .filter(|(_, d)| **d > 0)
                .map(|((g, n), _)| format!("{g}.{n}"))
                .collect();
            return err(format!(
                "IR creativa: ciclo entre grafos cooperativos en {} (sin evaluación parcial)",
                restantes.join(" -> ")
            ));
        }
        Ok(orden)
    }

    /// Plan por olas: niveles topológicos repartidos bajo el
    /// presupuesto de coste por ola. Determinista.
    pub fn planificar(&self, presupuesto_por_ola: u32) -> Result<Vec<Ola>, String> {
        self.validar()?;
        if presupuesto_por_ola == 0 {
            return err("IR creativa: presupuesto por ola cero");
        }
        let indice = self.indice_nodos();
        let aristas = self.aristas();
        let mut nivel: BTreeMap<(String, String), usize> = BTreeMap::new();
        for n in self.orden_topologico()? {
            let deps = aristas
                .iter()
                .filter(|(_, b)| *b == n)
                .map(|(a, _)| nivel.get(a).copied().unwrap_or(0) + 1)
                .max()
                .unwrap_or(0);
            nivel.insert(n, deps);
        }
        let max_nivel = nivel.values().copied().max().unwrap_or(0);
        let mut olas = Vec::new();
        for lv in 0..=max_nivel {
            let mut tanda: Vec<(String, String)> = Vec::new();
            let mut coste = 0u32;
            for n in nivel
                .iter()
                .filter(|(_, l)| **l == lv)
                .map(|(k, _)| k.clone())
            {
                let (dominio, nodo) = indice[&n];
                let c = nodo.coste(dominio);
                if c > presupuesto_por_ola {
                    return err(format!(
                        "IR creativa: nodo {}.{} cuesta {c} y supera el presupuesto por ola {presupuesto_por_ola} (no se parte en silencio)",
                        n.0, n.1
                    ));
                }
                if coste + c > presupuesto_por_ola && !tanda.is_empty() {
                    olas.push(Ola {
                        nodos: std::mem::take(&mut tanda),
                        coste,
                    });
                    coste = 0;
                }
                tanda.push(n);
                coste += c;
            }
            if !tanda.is_empty() {
                olas.push(Ola {
                    nodos: tanda,
                    coste,
                });
            }
        }
        Ok(olas)
    }

    pub fn digest_sha256(&self) -> String {
        let bytes = serde_json::to_vec(self).expect("sistema serializable siempre");
        let mut h = Sha256::new();
        h.update(b"douno-ir-creativa-v1\0");
        h.update(&bytes);
        format!("{:x}", h.finalize())
    }

    /// Forma persistida: sobre con versión y digest verificado.
    pub fn a_json(&self) -> Result<String, String> {
        self.validar()?;
        Ok(serde_json::json!({
            "version": VERSION_IR,
            "digest": self.digest_sha256(),
            "sistema": self,
        })
        .to_string())
    }

    pub fn desde_json(texto: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(texto).map_err(|e| format!("IR creativa: JSON inválido: {e}"))?;
        // Acepta el sobre persistido o el sistema desnudo (lo que
        // journala el param); con sobre, el digest se verifica.
        let (sistema_v, digest) = match v.get("sistema") {
            Some(s) => (
                s.clone(),
                v.get("digest").and_then(|d| d.as_str()).map(str::to_string),
            ),
            None => (v, None),
        };
        let sistema: SistemaCreativo = serde_json::from_value(sistema_v)
            .map_err(|e| format!("IR creativa: sistema inválido: {e}"))?;
        sistema.validar()?;
        if let Some(d) = digest {
            if d != sistema.digest_sha256() {
                return err("IR creativa: digest no casa con el sistema (payload alterado)");
            }
        }
        Ok(sistema)
    }
}

// ------------------------------------------------------------------ diario

/// Operación reversible sobre el sistema. Las variantes
/// `Restaurar*` son las inversas capturadas al quitar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpSistema {
    AgregarGrafo {
        grafo: GrafoDominio,
    },
    QuitarGrafo {
        id: String,
    },
    RestaurarGrafo {
        grafo: GrafoDominio,
        enlaces: Vec<Enlace>,
        #[serde(default)]
        posicion: usize,
    },
    AgregarNodo {
        grafo: String,
        nodo: NodoCreativo,
    },
    QuitarNodo {
        grafo: String,
        id: String,
    },
    RestaurarNodo {
        grafo: String,
        nodo: NodoCreativo,
        conexiones: Vec<Conexion>,
        enlaces: Vec<Enlace>,
        #[serde(default)]
        posicion: usize,
    },
    Conectar {
        grafo: String,
        conexion: Conexion,
    },
    Desconectar {
        grafo: String,
        conexion: Conexion,
    },
    Enlazar {
        enlace: Enlace,
    },
    Desenlazar {
        enlace: Enlace,
    },
    FijarCanal {
        canal: Option<CanalParalelo>,
    },
}

/// Diario reversible: cada gesto valida el sistema completo antes
/// de entrar; deshacer/rehacer restauran el estado exacto.
#[derive(Clone, Debug, Default)]
pub struct DiarioCreativo {
    pub sistema: SistemaCreativo,
    deshacer: Vec<OpSistema>,
    rehacer: Vec<OpSistema>,
}

impl DiarioCreativo {
    pub fn nuevo(sistema: SistemaCreativo) -> Result<Self, String> {
        if !sistema.grafos.is_empty() {
            sistema.validar()?;
        }
        Ok(Self {
            sistema,
            deshacer: Vec::new(),
            rehacer: Vec::new(),
        })
    }

    fn aplicar_sin_validar(s: &mut SistemaCreativo, op: &OpSistema) -> Result<OpSistema, String> {
        match op {
            OpSistema::AgregarGrafo { grafo } => {
                if s.grafo(&grafo.id).is_some() {
                    return err(format!("IR creativa: grafo «{}» ya existe", grafo.id));
                }
                s.grafos.push(grafo.clone());
                Ok(OpSistema::QuitarGrafo {
                    id: grafo.id.clone(),
                })
            }
            OpSistema::QuitarGrafo { id } => {
                let pos = s
                    .grafos
                    .iter()
                    .position(|g| &g.id == id)
                    .ok_or_else(|| format!("IR creativa: grafo «{id}» inexistente"))?;
                let grafo = s.grafos.remove(pos);
                let (enlaces, resto): (Vec<_>, Vec<_>) = s
                    .enlaces
                    .drain(..)
                    .partition(|e| &e.desde_grafo == id || &e.hacia_grafo == id);
                s.enlaces = resto;
                Ok(OpSistema::RestaurarGrafo {
                    grafo,
                    enlaces,
                    posicion: pos,
                })
            }
            OpSistema::RestaurarGrafo {
                grafo,
                enlaces,
                posicion,
            } => {
                if s.grafo(&grafo.id).is_some() {
                    return err(format!("IR creativa: grafo «{}» ya existe", grafo.id));
                }
                s.grafos
                    .insert((*posicion).min(s.grafos.len()), grafo.clone());
                s.enlaces.extend(enlaces.iter().cloned());
                Ok(OpSistema::QuitarGrafo {
                    id: grafo.id.clone(),
                })
            }
            OpSistema::AgregarNodo { grafo, nodo } => {
                let g = s
                    .grafos
                    .iter_mut()
                    .find(|g| &g.id == grafo)
                    .ok_or_else(|| format!("IR creativa: grafo «{grafo}» inexistente"))?;
                if g.nodo(&nodo.id).is_some() {
                    return err(format!(
                        "IR creativa: nodo «{}» ya existe en «{grafo}»",
                        nodo.id
                    ));
                }
                g.nodos.push(nodo.clone());
                Ok(OpSistema::QuitarNodo {
                    grafo: grafo.clone(),
                    id: nodo.id.clone(),
                })
            }
            OpSistema::QuitarNodo { grafo, id } => {
                let g = s
                    .grafos
                    .iter_mut()
                    .find(|g| &g.id == grafo)
                    .ok_or_else(|| format!("IR creativa: grafo «{grafo}» inexistente"))?;
                let pos =
                    g.nodos.iter().position(|n| &n.id == id).ok_or_else(|| {
                        format!("IR creativa: nodo «{id}» inexistente en «{grafo}»")
                    })?;
                let nodo = g.nodos.remove(pos);
                let (conexiones, resto): (Vec<_>, Vec<_>) = g
                    .conexiones
                    .drain(..)
                    .partition(|c| &c.desde_nodo == id || &c.hacia_nodo == id);
                g.conexiones = resto;
                let (enlaces, resto): (Vec<_>, Vec<_>) = s.enlaces.drain(..).partition(|e| {
                    (&e.desde_grafo == grafo && &e.desde_nodo == id)
                        || (&e.hacia_grafo == grafo && &e.hacia_nodo == id)
                });
                s.enlaces = resto;
                Ok(OpSistema::RestaurarNodo {
                    grafo: grafo.clone(),
                    nodo,
                    conexiones,
                    enlaces,
                    posicion: pos,
                })
            }
            OpSistema::RestaurarNodo {
                grafo,
                nodo,
                conexiones,
                enlaces,
                posicion,
            } => {
                let g = s
                    .grafos
                    .iter_mut()
                    .find(|g| &g.id == grafo)
                    .ok_or_else(|| format!("IR creativa: grafo «{grafo}» inexistente"))?;
                g.nodos.insert((*posicion).min(g.nodos.len()), nodo.clone());
                g.conexiones.extend(conexiones.iter().cloned());
                s.enlaces.extend(enlaces.iter().cloned());
                Ok(OpSistema::QuitarNodo {
                    grafo: grafo.clone(),
                    id: nodo.id.clone(),
                })
            }
            OpSistema::Conectar { grafo, conexion } => {
                let g = s
                    .grafos
                    .iter_mut()
                    .find(|g| &g.id == grafo)
                    .ok_or_else(|| format!("IR creativa: grafo «{grafo}» inexistente"))?;
                g.conexiones.push(conexion.clone());
                Ok(OpSistema::Desconectar {
                    grafo: grafo.clone(),
                    conexion: conexion.clone(),
                })
            }
            OpSistema::Desconectar { grafo, conexion } => {
                let g = s
                    .grafos
                    .iter_mut()
                    .find(|g| &g.id == grafo)
                    .ok_or_else(|| format!("IR creativa: grafo «{grafo}» inexistente"))?;
                let pos = g
                    .conexiones
                    .iter()
                    .position(|c| c == conexion)
                    .ok_or("IR creativa: conexión inexistente")?;
                g.conexiones.remove(pos);
                Ok(OpSistema::Conectar {
                    grafo: grafo.clone(),
                    conexion: conexion.clone(),
                })
            }
            OpSistema::Enlazar { enlace } => {
                s.enlaces.push(enlace.clone());
                Ok(OpSistema::Desenlazar {
                    enlace: enlace.clone(),
                })
            }
            OpSistema::Desenlazar { enlace } => {
                let pos = s
                    .enlaces
                    .iter()
                    .position(|e| e == enlace)
                    .ok_or("IR creativa: enlace inexistente")?;
                s.enlaces.remove(pos);
                Ok(OpSistema::Enlazar {
                    enlace: enlace.clone(),
                })
            }
            OpSistema::FijarCanal { canal } => {
                let antes = std::mem::replace(&mut s.canal, canal.clone());
                Ok(OpSistema::FijarCanal { canal: antes })
            }
        }
    }

    /// Aplica y valida; si el sistema resultante no valida, el
    /// gesto no entra y el estado queda intacto. Un sistema vacío
    /// (sin grafos) solo es válido como punto de partida del
    /// diario, no como resultado de un gesto que lo vacía todo
    /// salvo deshacer hasta el origen.
    pub fn aplicar(&mut self, op: OpSistema) -> Result<(), String> {
        let mut candidato = self.sistema.clone();
        let inversa = Self::aplicar_sin_validar(&mut candidato, &op)?;
        if !candidato.grafos.is_empty() {
            candidato.validar()?;
        }
        self.sistema = candidato;
        self.deshacer.push(inversa);
        self.rehacer.clear();
        Ok(())
    }

    pub fn deshacer(&mut self) -> Result<bool, String> {
        let Some(inversa) = self.deshacer.pop() else {
            return Ok(false);
        };
        let mut candidato = self.sistema.clone();
        let directa = Self::aplicar_sin_validar(&mut candidato, &inversa)?;
        if !candidato.grafos.is_empty() {
            candidato.validar()?;
        }
        self.sistema = candidato;
        self.rehacer.push(directa);
        Ok(true)
    }

    pub fn rehacer(&mut self) -> Result<bool, String> {
        let Some(directa) = self.rehacer.pop() else {
            return Ok(false);
        };
        let mut candidato = self.sistema.clone();
        let inversa = Self::aplicar_sin_validar(&mut candidato, &directa)?;
        if !candidato.grafos.is_empty() {
            candidato.validar()?;
        }
        self.sistema = candidato;
        self.deshacer.push(inversa);
        Ok(true)
    }
}

// ------------------------------------------------------------------ adaptadores

/// Nodo VFX desde el grafo nodal real (carga = su JSON canónico).
pub fn nodo_vfx(id: &str, grafo: &GrafoVfx, salida: &str) -> Result<NodoCreativo, String> {
    let carga = grafo.a_json(salida)?.to_string();
    Ok(NodoCreativo::nuevo(id, OpCreativa::GrafoVfx, carga))
}

/// Nodo de señales desde el grafo creativo real: salidas escalares
/// tipadas por nodo, carga con grafo+pistas+ventana.
pub fn nodo_senales(
    id: &str,
    grafo: &GrafoCreativo,
    pistas: Vec<PistaSenal>,
    duracion_frames: u64,
    fps: (u32, u32),
) -> Result<NodoCreativo, String> {
    let carga = CargaSenales {
        grafo: grafo.persistir(),
        pistas,
        duracion_frames,
        fps,
    };
    let mut nodo = NodoCreativo::nuevo(
        id,
        OpCreativa::GrafoSenales,
        serde_json::to_string(&carga).map_err(|e| e.to_string())?,
    );
    nodo.salidas = grafo
        .nodos()
        .iter()
        .map(|n| PuertoTipado::escalar(&n.id, &n.unidad, (n.minimo, n.maximo)))
        .collect();
    Ok(nodo)
}

pub fn nodo_motion(id: &str, escena_json: String) -> NodoCreativo {
    NodoCreativo::nuevo(id, OpCreativa::EscenaMotion, escena_json)
}
pub fn nodo_web(id: &str, fuente: String) -> NodoCreativo {
    NodoCreativo::nuevo(id, OpCreativa::DocumentoWeb, fuente)
}
pub fn nodo_imagen(id: &str, codigo: String) -> NodoCreativo {
    NodoCreativo::nuevo(id, OpCreativa::DocumentoImagen, codigo)
}
pub fn nodo_escena3d(id: &str, escena_json: String) -> NodoCreativo {
    NodoCreativo::nuevo(id, OpCreativa::Escena3d, escena_json)
}

/// Grafo de un solo nodo con su salida principal declarada.
pub fn grafo_simple(id: &str, dominio: DominioCreativo, nodo: NodoCreativo) -> GrafoDominio {
    let puerto = nodo
        .salidas
        .first()
        .map(|p| p.nombre.clone())
        .unwrap_or_default();
    let salida = (nodo.id.clone(), puerto);
    GrafoDominio {
        id: id.into(),
        dominio,
        nodos: vec![nodo],
        conexiones: Vec::new(),
        salida,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grafo_creativo::{Curva, Dominio, Escala, Nodo};
    use crate::vfx_nodal::{NodoVfx, OperacionVfx, TipoPuerto};

    fn grafo_vfx_simple() -> GrafoVfx {
        GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "in".into(),
                    operacion: OperacionVfx::Entrada {
                        nombre: "imagen".into(),
                        tipo: TipoPuerto::Imagen,
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "g".into(),
                    operacion: OperacionVfx::Ganancia {
                        ganancia: 0.5,
                        desplazamiento: 0.0,
                    },
                    entradas: vec!["in".into()],
                },
            ],
        }
    }

    fn senales_opacidad() -> GrafoCreativo {
        let mut g = GrafoCreativo::nuevo();
        g.agregar_nodo(
            Nodo::nuevo(
                "ritmo",
                "Ritmo",
                Dominio::Montaje,
                "alpha",
                0.0,
                1.0,
                0.25,
                Escala::Lineal,
            )
            .unwrap(),
        )
        .unwrap();
        g.agregar_nodo(
            Nodo::nuevo(
                "opacidad",
                "Opacidad",
                Dominio::Mascara,
                "alpha",
                0.0,
                1.0,
                0.0,
                Escala::Lineal,
            )
            .unwrap(),
        )
        .unwrap();
        g.conectar("ritmo", "opacidad", Curva::Lineal, 1.0).unwrap();
        g
    }

    fn sistema_cooperativo() -> SistemaCreativo {
        let senales = nodo_senales("sen", &senales_opacidad(), vec![], 60, (30, 1)).unwrap();
        let motion = nodo_motion("capas", "{\"layers\":[]}".into());
        let vfx = nodo_vfx("fx", &grafo_vfx_simple(), "g").unwrap();
        SistemaCreativo {
            version: VERSION_IR,
            grafos: vec![
                grafo_simple("senales", DominioCreativo::Senales, senales),
                grafo_simple("motion", DominioCreativo::Motion, motion),
                grafo_simple("vfx", DominioCreativo::Vfx, vfx),
            ],
            enlaces: vec![Enlace {
                desde_grafo: "senales".into(),
                desde_nodo: "sen".into(),
                desde_puerto: "opacidad".into(),
                hacia_grafo: "motion".into(),
                hacia_nodo: "capas".into(),
                hacia_puerto: "opacidad".into(),
            }],
            canal: Some(CanalParalelo {
                lineal: vec![EtapaLineal::Ganancia {
                    rgb: [1.2, 1.0, 0.8],
                }],
                no_lineal: vec![EtapaNoLineal::Gamma { gamma: 1.1 }],
                peso_lineal: 0.5,
                punto: PuntoCanal::TrasComposicion,
            }),
        }
    }

    #[test]
    fn cooperativo_valida_planifica_y_persiste() {
        let s = sistema_cooperativo();
        s.validar().unwrap();
        let olas = s.planificar(8).unwrap();
        // Señales (coste 1) antes que Motion (4+): niveles distintos.
        let pos = |g: &str| {
            olas.iter()
                .position(|o| o.nodos.iter().any(|(gg, _)| gg == g))
                .unwrap()
        };
        assert!(pos("senales") < pos("motion"));
        assert!(olas.iter().all(|o| o.coste <= 8));
        let json = s.a_json().unwrap();
        assert_eq!(SistemaCreativo::desde_json(&json).unwrap(), s);
        // Digest alterado: rechazo nombrado.
        let alterado = json.replace("0.5", "0.6");
        assert!(SistemaCreativo::desde_json(&alterado).is_err());
    }

    #[test]
    fn puertos_tipados_rechazan_unidad_rango_y_tipo() {
        let mut s = sistema_cooperativo();
        // Hz no entra en alpha.
        s.grafos[0].nodos[0].salidas[0].unidad = Some("hz".into());
        // La carga manda: la salida ya no casa con el nodo real.
        assert!(s.validar().unwrap_err().contains("declara hz"));
        // Tipo distinto: capas no alimenta imagen.
        let mut s = sistema_cooperativo();
        s.enlaces.push(Enlace {
            desde_grafo: "motion".into(),
            desde_nodo: "capas".into(),
            desde_puerto: "capas".into(),
            hacia_grafo: "vfx".into(),
            hacia_nodo: "fx".into(),
            hacia_puerto: "imagen".into(),
        });
        assert!(s.validar().unwrap_err().contains("capas"));
        // Rango que no cabe: ajuste alpha [0,2] -> opacidad [0,1].
        let mut ajuste = NodoCreativo::nuevo(
            "aj",
            OpCreativa::AjusteEscalar {
                ganancia: 1.0,
                desplazamiento: 0.0,
            },
            String::new(),
        );
        ajuste.entradas = vec![PuertoTipado::escalar("valor", "alpha", (0.0, 2.0))];
        ajuste.salidas = vec![PuertoTipado::escalar("valor", "alpha", (0.0, 2.0))];
        let mut s = sistema_cooperativo();
        s.grafos.push(GrafoDominio {
            id: "color".into(),
            dominio: DominioCreativo::Color,
            nodos: vec![ajuste],
            conexiones: vec![],
            salida: ("aj".into(), "valor".into()),
        });
        s.enlaces.push(Enlace {
            desde_grafo: "color".into(),
            desde_nodo: "aj".into(),
            desde_puerto: "valor".into(),
            hacia_grafo: "vfx".into(),
            hacia_nodo: "fx".into(),
            hacia_puerto: "opacidad".into(),
        });
        let e = s.validar().unwrap_err();
        assert!(e.contains("no cabe"), "{e}");
    }

    #[test]
    fn ciclo_entre_grafos_y_entrada_doble_rechazan() {
        let mut s = sistema_cooperativo();
        // Segundo enlace a la misma entrada opacidad.
        s.enlaces.push(Enlace {
            desde_grafo: "senales".into(),
            desde_nodo: "sen".into(),
            desde_puerto: "ritmo".into(),
            hacia_grafo: "motion".into(),
            hacia_nodo: "capas".into(),
            hacia_puerto: "opacidad".into(),
        });
        assert!(s.validar().unwrap_err().contains("ya tiene conexión"));
        // Ciclo: componer A -> componer B -> A (base).
        let comp = |id: &str| {
            NodoCreativo::nuevo(id, OpCreativa::Componer { opacidad: 1.0 }, String::new())
        };
        let mut a = grafo_simple("a", DominioCreativo::Color, comp("ca"));
        a.salida = ("ca".into(), "imagen".into());
        let mut b = grafo_simple("b", DominioCreativo::Color, comp("cb"));
        b.salida = ("cb".into(), "imagen".into());
        let s = SistemaCreativo {
            version: VERSION_IR,
            grafos: vec![a, b],
            enlaces: vec![
                Enlace {
                    desde_grafo: "a".into(),
                    desde_nodo: "ca".into(),
                    desde_puerto: "imagen".into(),
                    hacia_grafo: "b".into(),
                    hacia_nodo: "cb".into(),
                    hacia_puerto: "base".into(),
                },
                Enlace {
                    desde_grafo: "b".into(),
                    desde_nodo: "cb".into(),
                    desde_puerto: "imagen".into(),
                    hacia_grafo: "a".into(),
                    hacia_nodo: "ca".into(),
                    hacia_puerto: "base".into(),
                },
            ],
            canal: None,
        };
        // Faltan capas requeridas: eso rechaza antes que el ciclo;
        // con capas conectadas el ciclo se nombra.
        assert!(s.validar().is_err());
        let mut s2 = s.clone();
        for (g, n) in [("a", "ca"), ("b", "cb")] {
            let grafo = s2.grafos.iter_mut().find(|x| x.id == g).unwrap();
            grafo.nodos[0]
                .entradas
                .iter_mut()
                .find(|p| p.nombre == "capas")
                .unwrap()
                .opcional = true;
            let _ = n;
        }
        // opcional en capas no es de la op: la coherencia lo permite
        // (es la misma entrada), y el ciclo global se detecta.
        let e = s2.validar().unwrap_err();
        assert!(e.contains("ciclo"), "{e}");
    }

    #[test]
    fn canal_complementario_extremos_exactos_y_mezcla() {
        let canal = CanalParalelo {
            lineal: vec![EtapaLineal::Ganancia {
                rgb: [2.0, 1.0, 0.5],
            }],
            no_lineal: vec![EtapaNoLineal::Gamma { gamma: 2.0 }],
            peso_lineal: 1.0,
            punto: PuntoCanal::TrasComposicion,
        };
        assert_eq!(canal.aplicar([0.25, 0.5, 1.0]), [0.5, 0.5, 0.5]);
        let canal = CanalParalelo {
            peso_lineal: 0.0,
            ..canal.clone()
        };
        assert_eq!(canal.aplicar([0.5, 0.5, 0.5]), [0.25, 0.25, 0.25]);
        let canal = CanalParalelo {
            peso_lineal: 0.5,
            ..canal
        };
        let out = canal.aplicar([0.5, 0.5, 0.5]);
        assert_eq!(
            out,
            [(1.0 + 0.25) / 2.0, (0.5 + 0.25) / 2.0, (0.25 + 0.25) / 2.0]
        );
        // Saturación 0 = gris de luminancia; curva suave fija 0 y 1.
        let gris = CanalParalelo {
            lineal: vec![],
            no_lineal: vec![EtapaNoLineal::Saturacion { cantidad: 0.0 }],
            peso_lineal: 0.0,
            punto: PuntoCanal::AntesComposicion,
        };
        let out = gris.aplicar([1.0, 0.0, 0.0]);
        assert!(out.iter().all(|v| (*v - 0.2126).abs() < 1e-6));
        assert!(
            CanalParalelo {
                lineal: vec![],
                no_lineal: vec![],
                peso_lineal: 0.5,
                punto: PuntoCanal::TrasComposicion
            }
            .validar()
            .is_err()
        );
    }

    #[test]
    fn diario_reversible_exacto_con_enlaces() {
        let s = sistema_cooperativo();
        let mut d = DiarioCreativo::nuevo(s.clone()).unwrap();
        // Quitar el grafo de señales captura su enlace; deshacer lo
        // restaura exacto (mismo digest).
        d.aplicar(OpSistema::QuitarGrafo {
            id: "senales".into(),
        })
        .unwrap();
        assert!(d.sistema.enlaces.is_empty());
        assert!(d.deshacer().unwrap());
        assert_eq!(d.sistema.digest_sha256(), s.digest_sha256());
        assert!(d.rehacer().unwrap());
        assert_eq!(d.sistema.grafos.len(), 2);
        assert!(d.deshacer().unwrap());
        // Canal: fijar y deshacer.
        d.aplicar(OpSistema::FijarCanal { canal: None }).unwrap();
        assert!(d.sistema.canal.is_none());
        assert!(d.deshacer().unwrap());
        assert_eq!(d.sistema.digest_sha256(), s.digest_sha256());
        // Gesto inválido no entra: enlazar Hz->alpha vía nodo nuevo.
        let antes = d.sistema.clone();
        let r = d.aplicar(OpSistema::Enlazar {
            enlace: Enlace {
                desde_grafo: "motion".into(),
                desde_nodo: "capas".into(),
                desde_puerto: "capas".into(),
                hacia_grafo: "vfx".into(),
                hacia_nodo: "fx".into(),
                hacia_puerto: "imagen".into(),
            },
        });
        assert!(r.is_err());
        assert_eq!(d.sistema, antes);
    }

    #[test]
    fn limites_anti_saturacion_nombrados() {
        let mut s = sistema_cooperativo();
        s.grafos[1].nodos[0].carga = "x".repeat(MAX_CARGA_NODO + 1);
        assert!(s.validar().unwrap_err().contains("supera"));
        // Presupuesto menor que el nodo más caro: nombrado.
        let s = sistema_cooperativo();
        let e = s.planificar(2).unwrap_err();
        assert!(e.contains("presupuesto"), "{e}");
        // Dominio equivocado: nodo Motion en grafo VFX.
        let mut s = sistema_cooperativo();
        s.grafos[1].dominio = DominioCreativo::Vfx;
        assert!(
            s.validar()
                .unwrap_err()
                .contains("cada dominio en su grafo")
        );
    }
}
