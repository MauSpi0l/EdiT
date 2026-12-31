//! Timeline por intervalos con tiempo racional exacto y montaje
//! semántico por intención con ramificaciones (evolución paquete 1,
//! 2026-12-30).
//!
//! Reutiliza lo existente, sin duplicar motores:
//! - [`crate::racional::Racional`] para todo el tiempo: intervalos
//!   semiabiertos `[inicio, fin)` en segundos racionales exactos
//!   (un fotograma a 30000/1001 fps no deriva nunca; `f64` no entra
//!   en ninguna decisión).
//! - [`crate::modelo::Proyecto`] como fuente: sus clips en ticks de
//!   48 kHz se convierten a intervalos racionales exactos.
//! - El patrón de [`crate::eventos`] (el estado es el pliegue de sus
//!   eventos) aplicado a las ramas de montaje: deshacer/rehacer es
//!   replay determinista hasta el cursor, con hash de estado estable.
//!
//! Montaje semántico: una rama declara su intención (tipo, etiquetas
//! deseadas, duración objetivo racional) y una secuencia de clips
//! candidatos; la puntuación es entera (milésimas), explicable por
//! componentes que suman el total, y la selección entre ramas es
//! determinista con desempate por id menor. Sin IA en el producto:
//! reglas declaradas y aritmética exacta, todo reversible.

use crate::modelo::{Proyecto, TICKS_POR_SEGUNDO};
use crate::racional::Racional;
use crate::{Error, Resultado};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

fn cero() -> Racional {
    Racional::entero(0)
}
fn cmp(a: Racional, b: Racional) -> Ordering {
    a.cmp_racional(&b)
}
fn min_r(a: Racional, b: Racional) -> Racional {
    if cmp(a, b) == Ordering::Greater { b } else { a }
}
fn max_r(a: Racional, b: Racional) -> Racional {
    if cmp(a, b) == Ordering::Less { b } else { a }
}

// ------------------------------------------------------------ intervalos

/// Intervalo semiabierto `[inicio, fin)` en segundos racionales.
/// Invariante: `fin > inicio` (los vacíos no existen; la intersección
/// vacía es `None`, nunca un intervalo degenerado).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Intervalo {
    pub inicio: Racional,
    pub fin: Racional,
}

impl Intervalo {
    pub fn nuevo(inicio: Racional, fin: Racional) -> Resultado<Self> {
        if cmp(fin, inicio) != Ordering::Greater {
            return Err(Error(format!(
                "intervalo vacío o invertido: [{}/{}, {}/{})",
                inicio.num(),
                inicio.den(),
                fin.num(),
                fin.den()
            )));
        }
        Ok(Self { inicio, fin })
    }
    /// Desde ticks del modelo existente (48 kHz), exacto.
    pub fn desde_ticks(inicio: i64, duracion: i64) -> Resultado<Self> {
        if duracion <= 0 {
            return Err(Error(format!("duración en ticks no positiva: {duracion}")));
        }
        let ini = Racional::nuevo(inicio, TICKS_POR_SEGUNDO)?;
        let fin = Racional::nuevo(
            inicio
                .checked_add(duracion)
                .ok_or_else(|| Error("ticks desbordados".into()))?,
            TICKS_POR_SEGUNDO,
        )?;
        Self::nuevo(ini, fin)
    }
    /// Instante exacto de un fotograma: `frame / fps` racional.
    pub fn fotograma(frame: i64, fps: Racional) -> Resultado<Racional> {
        Racional::entero(frame).div(fps)
    }
    pub fn duracion(&self) -> Resultado<Racional> {
        self.fin.restar(self.inicio)
    }
    pub fn contiene(&self, t: Racional) -> bool {
        cmp(t, self.inicio) != Ordering::Less && cmp(t, self.fin) == Ordering::Less
    }
    pub fn solapa(&self, otro: &Intervalo) -> bool {
        cmp(self.inicio, otro.fin) == Ordering::Less && cmp(otro.inicio, self.fin) == Ordering::Less
    }
    pub fn adyacente(&self, otro: &Intervalo) -> bool {
        self.fin == otro.inicio || otro.fin == self.inicio
    }
    pub fn interseccion(&self, otro: &Intervalo) -> Option<Intervalo> {
        Intervalo::nuevo(max_r(self.inicio, otro.inicio), min_r(self.fin, otro.fin)).ok()
    }
    /// Unión si solapan o son adyacentes; si hay hueco, `None`
    /// (unir inventaría tiempo que no existe).
    pub fn union(&self, otro: &Intervalo) -> Option<Intervalo> {
        if self.solapa(otro) || self.adyacente(otro) {
            Intervalo::nuevo(min_r(self.inicio, otro.inicio), max_r(self.fin, otro.fin)).ok()
        } else {
            None
        }
    }
    /// `self - otro`: 0, 1 o 2 intervalos, en orden.
    pub fn resta(&self, otro: &Intervalo) -> Vec<Intervalo> {
        let mut salida = Vec::new();
        if let Ok(i) = Intervalo::nuevo(self.inicio, min_r(self.fin, otro.inicio)) {
            if cmp(otro.inicio, self.inicio) == Ordering::Greater {
                salida.push(i);
            }
        }
        if cmp(otro.fin, self.fin) == Ordering::Less {
            if let Ok(i) = Intervalo::nuevo(max_r(self.inicio, otro.fin), self.fin) {
                salida.push(i);
            }
        }
        salida
    }
    pub fn desplazar(&self, delta: Racional) -> Resultado<Intervalo> {
        Intervalo::nuevo(self.inicio.sumar(delta)?, self.fin.sumar(delta)?)
    }
    /// Escala desde el inicio (velocidad): factor racional positivo.
    pub fn escalar(&self, factor: Racional) -> Resultado<Intervalo> {
        if cmp(factor, cero()) != Ordering::Greater {
            return Err(Error("factor de escala no positivo".into()));
        }
        let dur = self.duracion()?.mul(factor)?;
        Intervalo::nuevo(self.inicio, self.inicio.sumar(dur)?)
    }
    /// Hueco entre dos intervalos disjuntos; `None` si se tocan/solapan.
    pub fn hueco(&self, otro: &Intervalo) -> Option<Intervalo> {
        if cmp(self.fin, otro.inicio) == Ordering::Less {
            Intervalo::nuevo(self.fin, otro.inicio).ok()
        } else if cmp(otro.fin, self.inicio) == Ordering::Less {
            Intervalo::nuevo(otro.fin, self.inicio).ok()
        } else {
            None
        }
    }
}

fn ordenar(intervalos: &mut [Intervalo]) {
    intervalos.sort_by(|a, b| cmp(a.inicio, b.inicio).then_with(|| cmp(a.fin, b.fin)));
}

/// Forma normal de un conjunto: ordenado, sin solapes ni adyacencias
/// (fusionadas), determinista sea cual sea el orden de entrada.
pub fn normalizar(intervalos: &[Intervalo]) -> Vec<Intervalo> {
    let mut ordenados = intervalos.to_vec();
    ordenar(&mut ordenados);
    let mut salida: Vec<Intervalo> = Vec::new();
    for intervalo in ordenados {
        match salida.last_mut() {
            Some(ultimo) if ultimo.union(&intervalo).is_some() => {
                *ultimo = ultimo.union(&intervalo).expect("comprobado");
            }
            _ => salida.push(intervalo),
        }
    }
    salida
}

pub fn union_conjuntos(a: &[Intervalo], b: &[Intervalo]) -> Vec<Intervalo> {
    let mut todos = a.to_vec();
    todos.extend_from_slice(b);
    normalizar(&todos)
}

pub fn interseccion_conjuntos(a: &[Intervalo], b: &[Intervalo]) -> Vec<Intervalo> {
    let (a, b) = (normalizar(a), normalizar(b));
    let mut salida = Vec::new();
    for x in &a {
        for y in &b {
            if let Some(i) = x.interseccion(y) {
                salida.push(i);
            }
        }
    }
    normalizar(&salida)
}

pub fn diferencia_conjuntos(a: &[Intervalo], b: &[Intervalo]) -> Vec<Intervalo> {
    let b = normalizar(b);
    let mut salida = normalizar(a);
    for corte in &b {
        salida = salida.iter().flat_map(|i| i.resta(corte)).collect();
    }
    normalizar(&salida)
}

/// Duración total cubierta por el conjunto (sin doble conteo).
pub fn cobertura(intervalos: &[Intervalo]) -> Resultado<Racional> {
    let mut total = cero();
    for i in normalizar(intervalos) {
        total = total.sumar(i.duracion()?)?;
    }
    Ok(total)
}

/// Lo que falta para cubrir `[0, total)`: huecos exactos.
pub fn complementario(intervalos: &[Intervalo], total: Racional) -> Resultado<Vec<Intervalo>> {
    let universo = Intervalo::nuevo(cero(), total)?;
    Ok(diferencia_conjuntos(&[universo], intervalos))
}

/// Intervalos de los clips de un proyecto existente, por pista,
/// ordenados por (pista, inicio, id): puente con `modelo`.
pub fn intervalos_de_proyecto(proyecto: &Proyecto) -> Resultado<Vec<(u64, u16, Intervalo)>> {
    let mut salida = Vec::with_capacity(proyecto.clips.len());
    for clip in &proyecto.clips {
        salida.push((
            clip.id,
            clip.pista,
            Intervalo::desde_ticks(clip.inicio, clip.duracion)?,
        ));
    }
    salida.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| cmp(a.2.inicio, b.2.inicio))
            .then_with(|| a.0.cmp(&b.0))
    });
    Ok(salida)
}

// ------------------------------------------------- intención y candidatos

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoIntencion {
    EnergiaAlta,
    Calma,
    RitmoMusical,
    Narrativa,
    Continuidad,
    Contraste,
}

impl TipoIntencion {
    /// Energía objetivo en milésimas (0..=1000) que declara el tipo.
    pub fn energia_objetivo_milli(self) -> i64 {
        match self {
            TipoIntencion::EnergiaAlta => 900,
            TipoIntencion::Calma => 200,
            TipoIntencion::RitmoMusical => 700,
            TipoIntencion::Narrativa => 500,
            TipoIntencion::Continuidad => 500,
            TipoIntencion::Contraste => 650,
        }
    }
    fn nombre(self) -> &'static str {
        match self {
            TipoIntencion::EnergiaAlta => "energia-alta",
            TipoIntencion::Calma => "calma",
            TipoIntencion::RitmoMusical => "ritmo-musical",
            TipoIntencion::Narrativa => "narrativa",
            TipoIntencion::Continuidad => "continuidad",
            TipoIntencion::Contraste => "contraste",
        }
    }
}

/// Intención declarada de una rama: lo que el montaje debe cumplir,
/// en términos comprobables (nada de gustos sin declarar).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intencion {
    pub tipo: TipoIntencion,
    pub etiquetas_deseadas: BTreeSet<String>,
    pub duracion_objetivo: Racional,
}

/// Clip candidato medido deterministamente (señales ya extraídas por
/// los motores de análisis; aquí solo se puntúa, no se analiza).
/// Todas las magnitudes en milésimas enteras 0..=1000.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidato {
    pub id: u64,
    pub pista: u16,
    pub fuente: Intervalo,
    pub etiquetas: BTreeSet<String>,
    pub energia_milli: i64,
    pub movimiento_milli: i64,
    pub nitidez_milli: i64,
    /// Alineación de su inicio con la rejilla rítmica declarada.
    pub ritmo_milli: i64,
}

impl Candidato {
    pub fn validar(&self) -> Resultado<()> {
        for (nombre, v) in [
            ("energia", self.energia_milli),
            ("movimiento", self.movimiento_milli),
            ("nitidez", self.nitidez_milli),
            ("ritmo", self.ritmo_milli),
        ] {
            if !(0..=1000).contains(&v) {
                return Err(Error(format!(
                    "candidato {}: {nombre} {v} fuera de 0..=1000",
                    self.id
                )));
            }
        }
        Ok(())
    }
}

/// Clip ya colocado en una rama: candidato + dónde va en el timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipSemantico {
    pub candidato: u64,
    pub pista: u16,
    pub timeline: Intervalo,
}

/// Rama de montaje: alternativa completa con su intención declarada.
/// Las ramas conviven; elegir una no destruye las demás.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RamaMontaje {
    pub id: u64,
    pub nombre: String,
    pub intencion: Intencion,
    pub clips: Vec<ClipSemantico>,
}

impl RamaMontaje {
    pub fn validar(&self, candidatos: &BTreeMap<u64, Candidato>) -> Resultado<()> {
        if cmp(self.intencion.duracion_objetivo, cero()) != Ordering::Greater {
            return Err(Error(format!(
                "rama {}: duración objetivo no positiva",
                self.id
            )));
        }
        let mut por_pista: BTreeMap<u16, Vec<Intervalo>> = BTreeMap::new();
        for clip in &self.clips {
            let candidato = candidatos.get(&clip.candidato).ok_or_else(|| {
                Error(format!(
                    "rama {}: candidato {} inexistente",
                    self.id, clip.candidato
                ))
            })?;
            candidato.validar()?;
            if cmp(clip.timeline.inicio, cero()) == Ordering::Less {
                return Err(Error(format!("rama {}: clip antes del cero", self.id)));
            }
            // La duración colocada no puede exceder el material fuente.
            if cmp(clip.timeline.duracion()?, candidato.fuente.duracion()?) == Ordering::Greater {
                return Err(Error(format!(
                    "rama {}: clip {} más largo que su fuente",
                    self.id, clip.candidato
                )));
            }
            por_pista.entry(clip.pista).or_default().push(clip.timeline);
        }
        for (pista, intervalos) in por_pista {
            // Solape real: la cobertura normalizada es menor que la suma
            // (la adyacencia fusiona sin perder cobertura: no es solape).
            let mut suma = cero();
            for i in &intervalos {
                suma = suma.sumar(i.duracion()?)?;
            }
            if cmp(cobertura(&intervalos)?, suma) == Ordering::Less {
                return Err(Error(format!("rama {}: solape en pista {pista}", self.id)));
            }
        }
        Ok(())
    }
    /// Fin del último clip (0 si la rama está vacía).
    pub fn duracion(&self) -> Racional {
        self.clips
            .iter()
            .map(|c| c.timeline.fin)
            .fold(cero(), max_r)
    }
}

/// Puntuación entera explicable: los componentes suman el total.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Puntuacion {
    pub rama: u64,
    pub total_milli: i64,
    pub componentes: Vec<(String, i64)>,
}

fn milli_de_racional(r: Racional) -> i64 {
    // Milésimas exactas con redondeo documentado del racional.
    r.mul(Racional::entero(1000))
        .map(|m| m.redondear())
        .unwrap_or(i64::MAX)
}

/// Puntúa una rama contra su intención declarada. Componentes:
/// etiquetas, energía, ritmo, nitidez, continuidad (huecos),
/// duración contra objetivo y variedad de candidatos. Todo entero.
pub fn puntuar(rama: &RamaMontaje, candidatos: &BTreeMap<u64, Candidato>) -> Resultado<Puntuacion> {
    rama.validar(candidatos)?;
    let n = rama.clips.len() as i64;
    let mut componentes: Vec<(String, i64)> = Vec::new();
    if n == 0 {
        componentes.push(("rama-vacia".into(), -1000));
        return Ok(Puntuacion {
            rama: rama.id,
            total_milli: -1000,
            componentes,
        });
    }
    let elegidos: Vec<&Candidato> = rama
        .clips
        .iter()
        .map(|c| &candidatos[&c.candidato])
        .collect();

    // Etiquetas: fracción de deseadas presentes en algún clip.
    let presentes: BTreeSet<&String> = elegidos.iter().flat_map(|c| c.etiquetas.iter()).collect();
    let deseadas = rama.intencion.etiquetas_deseadas.len() as i64;
    let etiquetas = if deseadas == 0 {
        0
    } else {
        let cubiertas = rama
            .intencion
            .etiquetas_deseadas
            .iter()
            .filter(|e| presentes.contains(e))
            .count() as i64;
        300 * cubiertas / deseadas
    };
    componentes.push(("etiquetas".into(), etiquetas));

    // Energía: cercanía de la media al objetivo del tipo de intención.
    let energia_media = elegidos.iter().map(|c| c.energia_milli).sum::<i64>() / n;
    let energia =
        250 - (energia_media - rama.intencion.tipo.energia_objetivo_milli()).abs() * 250 / 1000;
    componentes.push(("energia".into(), energia));

    // Ritmo y nitidez: medias directas acotadas.
    let ritmo = elegidos.iter().map(|c| c.ritmo_milli).sum::<i64>() / n * 200 / 1000;
    componentes.push(("ritmo".into(), ritmo));
    let nitidez = elegidos.iter().map(|c| c.nitidez_milli).sum::<i64>() / n * 100 / 1000;
    componentes.push(("nitidez".into(), nitidez));

    // Continuidad: penaliza huecos en la pista principal (la de más clips).
    let mut por_pista: BTreeMap<u16, Vec<Intervalo>> = BTreeMap::new();
    for clip in &rama.clips {
        por_pista.entry(clip.pista).or_default().push(clip.timeline);
    }
    let principal = por_pista
        .values()
        .max_by_key(|v| v.len())
        .expect("hay clips");
    let huecos = complementario(principal, rama.duracion())?;
    let hueco_total = cobertura(&huecos)?;
    let continuidad = if cmp(rama.duracion(), cero()) == Ordering::Greater {
        let fraccion_milli = milli_de_racional(hueco_total.div(rama.duracion())?);
        150 - fraccion_milli.clamp(0, 1000) * 150 / 1000
    } else {
        0
    };
    componentes.push(("continuidad".into(), continuidad));

    // Duración contra objetivo: penalización proporcional exacta.
    let diferencia = rama.duracion().restar(rama.intencion.duracion_objetivo)?;
    let diferencia_abs = if cmp(diferencia, cero()) == Ordering::Less {
        cero().restar(diferencia)?
    } else {
        diferencia
    };
    let fraccion_milli = milli_de_racional(diferencia_abs.div(rama.intencion.duracion_objetivo)?);
    let duracion = 200 - fraccion_milli.clamp(0, 1000) * 200 / 1000;
    componentes.push(("duracion".into(), duracion));

    // Variedad: candidatos únicos sobre total (repetir penaliza).
    let unicos: BTreeSet<u64> = rama.clips.iter().map(|c| c.candidato).collect();
    let variedad = 100 * unicos.len() as i64 / n;
    componentes.push(("variedad".into(), variedad));

    let total_milli = componentes.iter().map(|(_, v)| v).sum();
    Ok(Puntuacion {
        rama: rama.id,
        total_milli,
        componentes,
    })
}

/// Elige la mejor rama según su intención declarada. Determinista:
/// mayor puntuación, desempate por id menor. Devuelve también todas
/// las puntuaciones ordenadas (la elección es auditable).
pub fn elegir_rama(
    ramas: &[RamaMontaje],
    candidatos: &BTreeMap<u64, Candidato>,
) -> Resultado<(u64, Vec<Puntuacion>)> {
    if ramas.is_empty() {
        return Err(Error("sin ramas que elegir".into()));
    }
    let mut puntuaciones = Vec::with_capacity(ramas.len());
    for rama in ramas {
        puntuaciones.push(puntuar(rama, candidatos)?);
    }
    puntuaciones.sort_by(|a, b| {
        b.total_milli
            .cmp(&a.total_milli)
            .then_with(|| a.rama.cmp(&b.rama))
    });
    Ok((puntuaciones[0].rama, puntuaciones))
}

/// Puntuación individual de un candidato contra una intención
/// (para la selección voraz; componentes en el nombre del criterio).
fn puntuar_candidato(intencion: &Intencion, c: &Candidato) -> i64 {
    let etiquetas = c
        .etiquetas
        .intersection(&intencion.etiquetas_deseadas)
        .count() as i64
        * 300;
    let energia =
        250 - (c.energia_milli - intencion.tipo.energia_objetivo_milli()).abs() * 250 / 1000;
    let ritmo = c.ritmo_milli * 200 / 1000;
    let nitidez = c.nitidez_milli * 100 / 1000;
    etiquetas + energia + ritmo + nitidez
}

/// Construye una rama por selección voraz determinista: ordena los
/// candidatos por puntuación individual (desempate id menor), los
/// coloca en secuencia sin huecos recortando el último al objetivo
/// exacto, y se detiene al alcanzarlo. Mismo material + misma
/// intención = misma rama, siempre.
pub fn seleccionar(
    id_rama: u64,
    nombre: &str,
    intencion: Intencion,
    candidatos: &BTreeMap<u64, Candidato>,
) -> Resultado<RamaMontaje> {
    if cmp(intencion.duracion_objetivo, cero()) != Ordering::Greater {
        return Err(Error("duración objetivo no positiva".into()));
    }
    let mut ordenados: Vec<&Candidato> = candidatos.values().collect();
    for c in &ordenados {
        c.validar()?;
    }
    ordenados.sort_by(|a, b| {
        puntuar_candidato(&intencion, b)
            .cmp(&puntuar_candidato(&intencion, a))
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut clips = Vec::new();
    let mut cursor = cero();
    for candidato in ordenados {
        if cmp(cursor, intencion.duracion_objetivo) != Ordering::Less {
            break;
        }
        let restante = intencion.duracion_objetivo.restar(cursor)?;
        let duracion = min_r(candidato.fuente.duracion()?, restante);
        let timeline = Intervalo::nuevo(cursor, cursor.sumar(duracion)?)?;
        clips.push(ClipSemantico {
            candidato: candidato.id,
            pista: candidato.pista,
            timeline,
        });
        cursor = timeline.fin;
    }
    let rama = RamaMontaje {
        id: id_rama,
        nombre: nombre.into(),
        intencion,
        clips,
    };
    rama.validar(candidatos)?;
    Ok(rama)
}

// ------------------------------------------- eventos, undo y estado

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventoTimeline {
    AgregarRama(RamaMontaje),
    EliminarRama(u64),
    AgregarClip { rama: u64, clip: ClipSemantico },
    QuitarClip { rama: u64, indice: usize },
    CambiarIntencion { rama: u64, intencion: Intencion },
    SeleccionarRama(Option<u64>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EstadoTimeline {
    pub ramas: BTreeMap<u64, RamaMontaje>,
    pub seleccionada: Option<u64>,
}

impl EstadoTimeline {
    fn aplicar(&mut self, evento: &EventoTimeline) -> Resultado<()> {
        match evento {
            EventoTimeline::AgregarRama(rama) => {
                if self.ramas.contains_key(&rama.id) {
                    return Err(Error(format!("rama {} ya existe", rama.id)));
                }
                self.ramas.insert(rama.id, rama.clone());
            }
            EventoTimeline::EliminarRama(id) => {
                if self.ramas.remove(id).is_none() {
                    return Err(Error(format!("rama {id} inexistente")));
                }
                if self.seleccionada == Some(*id) {
                    self.seleccionada = None;
                }
            }
            EventoTimeline::AgregarClip { rama, clip } => {
                let r = self
                    .ramas
                    .get_mut(rama)
                    .ok_or_else(|| Error(format!("rama {rama} inexistente")))?;
                r.clips.push(clip.clone());
                r.clips.sort_by(|a, b| {
                    a.pista
                        .cmp(&b.pista)
                        .then_with(|| cmp(a.timeline.inicio, b.timeline.inicio))
                });
            }
            EventoTimeline::QuitarClip { rama, indice } => {
                let r = self
                    .ramas
                    .get_mut(rama)
                    .ok_or_else(|| Error(format!("rama {rama} inexistente")))?;
                if *indice >= r.clips.len() {
                    return Err(Error(format!("rama {rama}: clip {indice} inexistente")));
                }
                r.clips.remove(*indice);
            }
            EventoTimeline::CambiarIntencion { rama, intencion } => {
                let r = self
                    .ramas
                    .get_mut(rama)
                    .ok_or_else(|| Error(format!("rama {rama} inexistente")))?;
                r.intencion = intencion.clone();
            }
            EventoTimeline::SeleccionarRama(id) => {
                if let Some(id) = id {
                    if !self.ramas.contains_key(id) {
                        return Err(Error(format!("rama {id} inexistente")));
                    }
                }
                self.seleccionada = *id;
            }
        }
        Ok(())
    }

    /// Hash estable del estado (FNV-1a sobre codificación canónica
    /// ordenada por id; independiente del orden de llegada).
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mezcla = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        let racional = |r: Racional, mezcla: &mut dyn FnMut(&[u8])| {
            mezcla(&r.num().to_le_bytes());
            mezcla(&r.den().to_le_bytes());
        };
        for rama in self.ramas.values() {
            mezcla(&rama.id.to_le_bytes());
            mezcla(rama.nombre.as_bytes());
            mezcla(rama.intencion.tipo.nombre().as_bytes());
            for etiqueta in &rama.intencion.etiquetas_deseadas {
                mezcla(etiqueta.as_bytes());
                mezcla(b"|");
            }
            racional(rama.intencion.duracion_objetivo, &mut mezcla);
            for clip in &rama.clips {
                mezcla(&clip.candidato.to_le_bytes());
                mezcla(&clip.pista.to_le_bytes());
                racional(clip.timeline.inicio, &mut mezcla);
                racional(clip.timeline.fin, &mut mezcla);
            }
        }
        mezcla(&self.seleccionada.unwrap_or(u64::MAX).to_le_bytes());
        h
    }
}

/// Historial por eventos: el estado es el pliegue de los eventos
/// hasta el cursor. Deshacer/rehacer mueven el cursor y repliegan;
/// anexar tras deshacer descarta el futuro. Reversible exacto.
#[derive(Clone, Debug, Default)]
pub struct HistorialTimeline {
    eventos: Vec<EventoTimeline>,
    cursor: usize,
    estado: EstadoTimeline,
}

impl HistorialTimeline {
    pub fn nuevo() -> Self {
        Self::default()
    }
    pub fn estado(&self) -> &EstadoTimeline {
        &self.estado
    }
    pub fn seq(&self) -> usize {
        self.cursor
    }
    fn replegar(&self, hasta: usize) -> Resultado<EstadoTimeline> {
        let mut estado = EstadoTimeline::default();
        for evento in &self.eventos[..hasta] {
            estado.aplicar(evento)?;
        }
        Ok(estado)
    }
    pub fn anexar(&mut self, evento: EventoTimeline) -> Resultado<usize> {
        // Validar sobre una copia: un evento inválido no entra al diario.
        let mut prueba = self.estado.clone();
        prueba.aplicar(&evento)?;
        self.eventos.truncate(self.cursor);
        self.eventos.push(evento);
        self.cursor += 1;
        self.estado = prueba;
        Ok(self.cursor)
    }
    pub fn deshacer(&mut self) -> Resultado<bool> {
        if self.cursor == 0 {
            return Ok(false);
        }
        self.cursor -= 1;
        self.estado = self.replegar(self.cursor)?;
        Ok(true)
    }
    pub fn rehacer(&mut self) -> Resultado<bool> {
        if self.cursor >= self.eventos.len() {
            return Ok(false);
        }
        self.cursor += 1;
        self.estado = self.replegar(self.cursor)?;
        Ok(true)
    }
    /// Estado en cualquier punto del diario, sin mover el cursor.
    pub fn estado_en(&self, seq: usize) -> Resultado<EstadoTimeline> {
        if seq > self.eventos.len() {
            return Err(Error(format!("seq {seq} futura")));
        }
        self.replegar(seq)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::{Clip, Fuente, Pista};

    fn r(num: i64, den: i64) -> Racional {
        Racional::nuevo(num, den).unwrap()
    }
    fn iv(a: Racional, b: Racional) -> Intervalo {
        Intervalo::nuevo(a, b).unwrap()
    }

    #[test]
    fn intervalo_semiabierto_y_fotograma_exacto() {
        let i = iv(r(1, 1), r(2, 1));
        assert!(i.contiene(r(1, 1)));
        assert!(!i.contiene(r(2, 1)), "fin excluido");
        assert!(Intervalo::nuevo(r(2, 1), r(2, 1)).is_err());
        // 30000/1001 fps: el fotograma 30000 cae exacto en 1001 s.
        let t = Intervalo::fotograma(30000, r(30000, 1001)).unwrap();
        assert_eq!(t, r(1001, 1));
        // Sin deriva: 8 h a 24000/1001, ida y vuelta exacta.
        let fps = r(24000, 1001);
        let t8 = Intervalo::fotograma(8 * 3600 * 24, fps).unwrap();
        assert_eq!(t8.mul(fps).unwrap(), Racional::entero(8 * 3600 * 24));
    }

    #[test]
    fn algebra_de_intervalos() {
        let a = iv(r(0, 1), r(4, 1));
        let b = iv(r(3, 1), r(6, 1));
        assert!(a.solapa(&b));
        assert_eq!(a.interseccion(&b), Some(iv(r(3, 1), r(4, 1))));
        assert_eq!(a.union(&b), Some(iv(r(0, 1), r(6, 1))));
        assert_eq!(a.resta(&b), vec![iv(r(0, 1), r(3, 1))]);
        let c = iv(r(6, 1), r(8, 1));
        assert!(b.adyacente(&c));
        assert_eq!(b.union(&c), Some(iv(r(3, 1), r(8, 1))));
        assert_eq!(a.union(&c), None, "hueco: no se inventa tiempo");
        assert_eq!(a.hueco(&c), Some(iv(r(4, 1), r(6, 1))));
        // Resta que parte en dos.
        assert_eq!(
            iv(r(0, 1), r(10, 1)).resta(&iv(r(4, 1), r(6, 1))),
            vec![iv(r(0, 1), r(4, 1)), iv(r(6, 1), r(10, 1))]
        );
        assert_eq!(a.desplazar(r(1, 2)).unwrap(), iv(r(1, 2), r(9, 2)));
        assert_eq!(a.escalar(r(1, 2)).unwrap(), iv(r(0, 1), r(2, 1)));
        assert!(a.escalar(r(0, 1)).is_err());
    }

    #[test]
    fn conjuntos_normalizar_union_interseccion_diferencia() {
        let a = vec![
            iv(r(5, 1), r(7, 1)),
            iv(r(0, 1), r(2, 1)),
            iv(r(2, 1), r(3, 1)),
        ];
        assert_eq!(
            normalizar(&a),
            vec![iv(r(0, 1), r(3, 1)), iv(r(5, 1), r(7, 1))]
        );
        assert_eq!(cobertura(&a).unwrap(), r(5, 1));
        let b = vec![iv(r(1, 1), r(6, 1))];
        assert_eq!(union_conjuntos(&a, &b), vec![iv(r(0, 1), r(7, 1))]);
        assert_eq!(
            interseccion_conjuntos(&a, &b),
            vec![iv(r(1, 1), r(3, 1)), iv(r(5, 1), r(6, 1))]
        );
        assert_eq!(
            diferencia_conjuntos(&a, &b),
            vec![iv(r(0, 1), r(1, 1)), iv(r(6, 1), r(7, 1))]
        );
        assert_eq!(
            complementario(&a, r(8, 1)).unwrap(),
            vec![iv(r(3, 1), r(5, 1)), iv(r(7, 1), r(8, 1))]
        );
    }

    fn candidato(id: u64, energia: i64, etiquetas: &[&str]) -> Candidato {
        Candidato {
            id,
            pista: 0,
            fuente: iv(r(0, 1), r(10, 1)),
            etiquetas: etiquetas.iter().map(|e| e.to_string()).collect(),
            energia_milli: energia,
            movimiento_milli: 500,
            nitidez_milli: 800,
            ritmo_milli: 900,
        }
    }
    fn mapa(cs: Vec<Candidato>) -> BTreeMap<u64, Candidato> {
        cs.into_iter().map(|c| (c.id, c)).collect()
    }
    fn intencion(tipo: TipoIntencion, objetivo: i64) -> Intencion {
        Intencion {
            tipo,
            etiquetas_deseadas: ["fiesta", "baile"].iter().map(|e| e.to_string()).collect(),
            duracion_objetivo: r(objetivo, 1),
        }
    }

    #[test]
    fn seleccion_voraz_determinista_y_exacta() {
        let candidatos = mapa(vec![
            candidato(1, 200, &[]),
            candidato(2, 950, &["fiesta", "baile"]),
            candidato(3, 900, &["fiesta"]),
        ]);
        let rama = seleccionar(
            10,
            "energia",
            intencion(TipoIntencion::EnergiaAlta, 15),
            &candidatos,
        )
        .unwrap();
        // Mejor primero (2), luego 3 recortado a 5 s exactos.
        assert_eq!(
            rama.clips.iter().map(|c| c.candidato).collect::<Vec<_>>(),
            vec![2, 3]
        );
        assert_eq!(rama.duracion(), r(15, 1));
        assert_eq!(rama.clips[1].timeline, iv(r(10, 1), r(15, 1)));
        let otra = seleccionar(
            10,
            "energia",
            intencion(TipoIntencion::EnergiaAlta, 15),
            &candidatos,
        )
        .unwrap();
        assert_eq!(rama, otra, "misma intención + material = misma rama");
    }

    #[test]
    fn puntuacion_explicable_y_eleccion_entre_ramas() {
        let candidatos = mapa(vec![
            candidato(1, 200, &[]),
            candidato(2, 950, &["fiesta", "baile"]),
            candidato(3, 900, &["fiesta"]),
        ]);
        let buena = seleccionar(
            10,
            "energia",
            intencion(TipoIntencion::EnergiaAlta, 15),
            &candidatos,
        )
        .unwrap();
        let floja = RamaMontaje {
            id: 11,
            nombre: "floja".into(),
            intencion: intencion(TipoIntencion::EnergiaAlta, 15),
            clips: vec![ClipSemantico {
                candidato: 1,
                pista: 0,
                timeline: iv(r(0, 1), r(5, 1)),
            }],
        };
        let (elegida, puntuaciones) = elegir_rama(&[floja, buena], &candidatos).unwrap();
        assert_eq!(elegida, 10);
        for p in &puntuaciones {
            assert_eq!(
                p.componentes.iter().map(|(_, v)| v).sum::<i64>(),
                p.total_milli,
                "los componentes suman el total"
            );
        }
        assert!(puntuaciones[0].total_milli > puntuaciones[1].total_milli);
    }

    #[test]
    fn rama_rechaza_solape_y_clip_mas_largo_que_fuente() {
        let candidatos = mapa(vec![candidato(1, 500, &[]), candidato(2, 500, &[])]);
        let solapada = RamaMontaje {
            id: 1,
            nombre: "x".into(),
            intencion: intencion(TipoIntencion::Narrativa, 20),
            clips: vec![
                ClipSemantico {
                    candidato: 1,
                    pista: 0,
                    timeline: iv(r(0, 1), r(10, 1)),
                },
                ClipSemantico {
                    candidato: 2,
                    pista: 0,
                    timeline: iv(r(5, 1), r(15, 1)),
                },
            ],
        };
        assert!(
            solapada
                .validar(&candidatos)
                .unwrap_err()
                .0
                .contains("solape")
        );
        let larga = RamaMontaje {
            id: 2,
            nombre: "y".into(),
            intencion: intencion(TipoIntencion::Narrativa, 20),
            clips: vec![ClipSemantico {
                candidato: 1,
                pista: 0,
                timeline: iv(r(0, 1), r(11, 1)),
            }],
        };
        assert!(
            larga
                .validar(&candidatos)
                .unwrap_err()
                .0
                .contains("más largo")
        );
    }

    #[test]
    fn historial_por_eventos_undo_redo_exacto() {
        let candidatos = mapa(vec![
            candidato(1, 900, &["fiesta"]),
            candidato(2, 950, &["baile"]),
        ]);
        let rama = seleccionar(
            10,
            "energia",
            intencion(TipoIntencion::EnergiaAlta, 15),
            &candidatos,
        )
        .unwrap();
        let mut h = HistorialTimeline::nuevo();
        let hash_vacio = h.estado().hash();
        h.anexar(EventoTimeline::AgregarRama(rama)).unwrap();
        h.anexar(EventoTimeline::SeleccionarRama(Some(10))).unwrap();
        let hash_lleno = h.estado().hash();
        assert_ne!(hash_vacio, hash_lleno);
        assert!(h.deshacer().unwrap());
        assert_eq!(h.estado().seleccionada, None);
        assert!(h.deshacer().unwrap());
        assert_eq!(h.estado().hash(), hash_vacio);
        assert!(!h.deshacer().unwrap());
        assert!(h.rehacer().unwrap());
        assert!(h.rehacer().unwrap());
        assert_eq!(h.estado().hash(), hash_lleno);
        assert_eq!(h.estado_en(0).unwrap().hash(), hash_vacio);
        // Evento inválido no entra al diario.
        assert!(h.anexar(EventoTimeline::SeleccionarRama(Some(99))).is_err());
        assert_eq!(h.estado().hash(), hash_lleno);
        // Anexar tras deshacer descarta el futuro.
        assert!(h.deshacer().unwrap());
        h.anexar(EventoTimeline::EliminarRama(10)).unwrap();
        assert!(!h.rehacer().unwrap());
        assert_eq!(h.estado().hash(), hash_vacio);
    }

    #[test]
    fn puente_con_proyecto_ticks_exactos() {
        let mut proyecto = Proyecto::nuevo("prueba");
        proyecto.agregar_pista(Pista {
            id: 0,
            nombre: "V1".into(),
            audio: false,
        });
        let fuente = Fuente {
            hash: "abc".into(),
            codec: "hevc".into(),
            fps_num: 30000,
            fps_den: 1001,
            ancho: 1920,
            alto: 1080,
            audio: true,
        };
        proyecto
            .insertar(Clip {
                id: 1,
                pista: 0,
                inicio: 48_000,
                duracion: 24_000,
                fuente_inicio: 0,
                fuente,
                nombre: "clip".into(),
            })
            .unwrap();
        let intervalos = intervalos_de_proyecto(&proyecto).unwrap();
        assert_eq!(intervalos, vec![(1, 0, iv(r(1, 1), r(3, 2)))]);
    }
}

// --------------------------------- serialización para el journal
//
// Puente con el documento/journal existentes de studio-runtime: el
// historial de ramas viaja como JSON acotado dentro de los settings
// del documento (sin timeline paralelo: la secuencia sigue siendo la
// única fuente; las ramas son alternativas declaradas). Decodificar
// repliega los eventos con `anexar`, así un JSON inválido o un
// evento imposible se rechaza nombrando y nunca entra al journal.
// Los racionales viajan como [num, den] exactos, nunca f64.

use serde_json::{json, Value};

pub const MAX_EVENTOS_RAMA: usize = 4096;
pub const MAX_CANDIDATOS: usize = 4096;
pub const MAX_CLIPS_RAMA: usize = 1024;
pub const MAX_ETIQUETAS: usize = 64;

fn racional_json(r: Racional) -> Value {
    json!([r.num(), r.den()])
}
fn racional_de(v: &Value) -> Resultado<Racional> {
    let par = v
        .as_array()
        .filter(|a| a.len() == 2)
        .ok_or_else(|| Error("racional debe ser [num, den]".into()))?;
    let num = par[0].as_i64().ok_or_else(|| Error("racional: num no entero".into()))?;
    let den = par[1].as_i64().ok_or_else(|| Error("racional: den no entero".into()))?;
    Racional::nuevo(num, den)
}
fn intervalo_json(i: &Intervalo) -> Value {
    json!({"inicio": racional_json(i.inicio), "fin": racional_json(i.fin)})
}
fn intervalo_de(v: &Value) -> Resultado<Intervalo> {
    Intervalo::nuevo(
        racional_de(v.get("inicio").ok_or_else(|| Error("intervalo sin inicio".into()))?)?,
        racional_de(v.get("fin").ok_or_else(|| Error("intervalo sin fin".into()))?)?,
    )
}
fn texto_acotado(v: Option<&Value>, campo: &str) -> Resultado<String> {
    let s = v
        .and_then(Value::as_str)
        .ok_or_else(|| Error(format!("{campo}: texto requerido")))?;
    if s.is_empty() || s.chars().count() > 128 || s.chars().any(char::is_control) {
        return Err(Error(format!("{campo}: fuera de presupuesto")));
    }
    Ok(s.to_string())
}
fn etiquetas_json(e: &BTreeSet<String>) -> Value {
    json!(e.iter().collect::<Vec<_>>())
}
fn etiquetas_de(v: Option<&Value>) -> Resultado<BTreeSet<String>> {
    let lista = v
        .and_then(Value::as_array)
        .ok_or_else(|| Error("etiquetas: lista requerida".into()))?;
    if lista.len() > MAX_ETIQUETAS {
        return Err(Error("etiquetas sobre el límite declarado".into()));
    }
    lista
        .iter()
        .map(|e| texto_acotado(Some(e), "etiqueta"))
        .collect()
}
fn intencion_json(i: &Intencion) -> Value {
    json!({
        "tipo": i.tipo.nombre(),
        "etiquetas_deseadas": etiquetas_json(&i.etiquetas_deseadas),
        "duracion_objetivo": racional_json(i.duracion_objetivo),
    })
}
fn intencion_de(v: &Value) -> Resultado<Intencion> {
    let tipo = match v.get("tipo").and_then(Value::as_str) {
        Some("energia-alta") => TipoIntencion::EnergiaAlta,
        Some("calma") => TipoIntencion::Calma,
        Some("ritmo-musical") => TipoIntencion::RitmoMusical,
        Some("narrativa") => TipoIntencion::Narrativa,
        Some("continuidad") => TipoIntencion::Continuidad,
        Some("contraste") => TipoIntencion::Contraste,
        otro => return Err(Error(format!("tipo de intención desconocido: {otro:?}"))),
    };
    Ok(Intencion {
        tipo,
        etiquetas_deseadas: etiquetas_de(v.get("etiquetas_deseadas"))?,
        duracion_objetivo: racional_de(
            v.get("duracion_objetivo")
                .ok_or_else(|| Error("intención sin duración objetivo".into()))?,
        )?,
    })
}
fn clip_json(c: &ClipSemantico) -> Value {
    json!({"candidato": c.candidato, "pista": c.pista, "timeline": intervalo_json(&c.timeline)})
}
fn clip_de(v: &Value) -> Resultado<ClipSemantico> {
    Ok(ClipSemantico {
        candidato: v
            .get("candidato")
            .and_then(Value::as_u64)
            .ok_or_else(|| Error("clip sin candidato".into()))?,
        pista: v
            .get("pista")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .ok_or_else(|| Error("clip sin pista válida".into()))?,
        timeline: intervalo_de(
            v.get("timeline")
                .ok_or_else(|| Error("clip sin intervalo".into()))?,
        )?,
    })
}

impl RamaMontaje {
    pub fn a_json(&self) -> Value {
        json!({
            "id": self.id,
            "nombre": self.nombre,
            "intencion": intencion_json(&self.intencion),
            "clips": self.clips.iter().map(clip_json).collect::<Vec<_>>(),
        })
    }
    pub fn desde_json(v: &Value) -> Resultado<Self> {
        let clips = v
            .get("clips")
            .and_then(Value::as_array)
            .ok_or_else(|| Error("rama sin clips".into()))?;
        if clips.len() > MAX_CLIPS_RAMA {
            return Err(Error("rama sobre el límite de clips declarado".into()));
        }
        Ok(RamaMontaje {
            id: v
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| Error("rama sin id".into()))?,
            nombre: texto_acotado(v.get("nombre"), "nombre de rama")?,
            intencion: intencion_de(
                v.get("intencion")
                    .ok_or_else(|| Error("rama sin intención".into()))?,
            )?,
            clips: clips.iter().map(clip_de).collect::<Resultado<Vec<_>>>()?,
        })
    }
}

impl Candidato {
    pub fn a_json(&self) -> Value {
        json!({
            "id": self.id, "pista": self.pista,
            "fuente": intervalo_json(&self.fuente),
            "etiquetas": etiquetas_json(&self.etiquetas),
            "energia_milli": self.energia_milli,
            "movimiento_milli": self.movimiento_milli,
            "nitidez_milli": self.nitidez_milli,
            "ritmo_milli": self.ritmo_milli,
        })
    }
    pub fn desde_json(v: &Value) -> Resultado<Self> {
        let milli = |campo: &str| -> Resultado<i64> {
            v.get(campo)
                .and_then(Value::as_i64)
                .ok_or_else(|| Error(format!("candidato sin {campo}")))
        };
        let c = Candidato {
            id: v
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| Error("candidato sin id".into()))?,
            pista: v
                .get("pista")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .ok_or_else(|| Error("candidato sin pista válida".into()))?,
            fuente: intervalo_de(
                v.get("fuente")
                    .ok_or_else(|| Error("candidato sin fuente".into()))?,
            )?,
            etiquetas: etiquetas_de(v.get("etiquetas"))?,
            energia_milli: milli("energia_milli")?,
            movimiento_milli: milli("movimiento_milli")?,
            nitidez_milli: milli("nitidez_milli")?,
            ritmo_milli: milli("ritmo_milli")?,
        };
        c.validar()?;
        Ok(c)
    }
}

/// Candidatos medidos declarados en el documento, por id.
pub fn candidatos_a_json(candidatos: &BTreeMap<u64, Candidato>) -> Value {
    json!(candidatos.values().map(Candidato::a_json).collect::<Vec<_>>())
}
pub fn candidatos_desde_json(v: &Value) -> Resultado<BTreeMap<u64, Candidato>> {
    let lista = v
        .as_array()
        .ok_or_else(|| Error("candidatos: lista requerida".into()))?;
    if lista.len() > MAX_CANDIDATOS {
        return Err(Error("candidatos sobre el límite declarado".into()));
    }
    let mut mapa = BTreeMap::new();
    for item in lista {
        let c = Candidato::desde_json(item)?;
        if mapa.insert(c.id, c).is_some() {
            return Err(Error("candidato duplicado".into()));
        }
    }
    Ok(mapa)
}

impl EventoTimeline {
    pub fn a_json(&self) -> Value {
        match self {
            EventoTimeline::AgregarRama(rama) => {
                json!({"evento": "agregar_rama", "rama": rama.a_json()})
            }
            EventoTimeline::EliminarRama(id) => json!({"evento": "eliminar_rama", "id": id}),
            EventoTimeline::AgregarClip { rama, clip } => {
                json!({"evento": "agregar_clip", "rama": rama, "clip": clip_json(clip)})
            }
            EventoTimeline::QuitarClip { rama, indice } => {
                json!({"evento": "quitar_clip", "rama": rama, "indice": indice})
            }
            EventoTimeline::CambiarIntencion { rama, intencion } => {
                json!({"evento": "cambiar_intencion", "rama": rama, "intencion": intencion_json(intencion)})
            }
            EventoTimeline::SeleccionarRama(id) => {
                json!({"evento": "seleccionar_rama", "id": id})
            }
        }
    }
    pub fn desde_json(v: &Value) -> Resultado<Self> {
        let id_de = |campo: &str| -> Resultado<u64> {
            v.get(campo)
                .and_then(Value::as_u64)
                .ok_or_else(|| Error(format!("evento sin {campo}")))
        };
        match v.get("evento").and_then(Value::as_str) {
            Some("agregar_rama") => Ok(EventoTimeline::AgregarRama(RamaMontaje::desde_json(
                v.get("rama")
                    .ok_or_else(|| Error("agregar_rama sin rama".into()))?,
            )?)),
            Some("eliminar_rama") => Ok(EventoTimeline::EliminarRama(id_de("id")?)),
            Some("agregar_clip") => Ok(EventoTimeline::AgregarClip {
                rama: id_de("rama")?,
                clip: clip_de(
                    v.get("clip")
                        .ok_or_else(|| Error("agregar_clip sin clip".into()))?,
                )?,
            }),
            Some("quitar_clip") => Ok(EventoTimeline::QuitarClip {
                rama: id_de("rama")?,
                indice: usize::try_from(id_de("indice")?)
                    .map_err(|_| Error("indice fuera de rango".into()))?,
            }),
            Some("cambiar_intencion") => Ok(EventoTimeline::CambiarIntencion {
                rama: id_de("rama")?,
                intencion: intencion_de(
                    v.get("intencion")
                        .ok_or_else(|| Error("cambiar_intencion sin intención".into()))?,
                )?,
            }),
            Some("seleccionar_rama") => Ok(EventoTimeline::SeleccionarRama(
                match v.get("id") {
                    Some(Value::Null) | None => None,
                    Some(otro) => Some(
                        otro.as_u64()
                            .ok_or_else(|| Error("seleccionar_rama: id inválido".into()))?,
                    ),
                },
            )),
            otro => Err(Error(format!("evento de rama desconocido: {otro:?}"))),
        }
    }
}

impl HistorialTimeline {
    /// JSON del historial completo (eventos + cursor): deshacer
    /// dentro del historial y deshacer del journal componen sin
    /// perder el futuro redo de las ramas.
    pub fn a_json(&self) -> Value {
        json!({
            "schema": 1,
            "cursor": self.cursor,
            "eventos": self.eventos.iter().map(EventoTimeline::a_json).collect::<Vec<_>>(),
        })
    }
    /// Decodifica replegando: cada evento debe ser aplicable en
    /// orden; el cursor se restaura deshaciendo hasta él.
    pub fn desde_json(v: &Value) -> Resultado<Self> {
        if v.get("schema").and_then(Value::as_u64) != Some(1) {
            return Err(Error("historial de ramas: schema no soportado".into()));
        }
        let eventos = v
            .get("eventos")
            .and_then(Value::as_array)
            .ok_or_else(|| Error("historial de ramas sin eventos".into()))?;
        if eventos.len() > MAX_EVENTOS_RAMA {
            return Err(Error("historial de ramas sobre el límite declarado".into()));
        }
        let cursor = v
            .get("cursor")
            .and_then(Value::as_u64)
            .and_then(|c| usize::try_from(c).ok())
            .filter(|c| *c <= eventos.len())
            .ok_or_else(|| Error("historial de ramas: cursor inválido".into()))?;
        let mut historial = HistorialTimeline::nuevo();
        for evento in eventos {
            historial.anexar(EventoTimeline::desde_json(evento)?)?;
        }
        while historial.cursor > cursor {
            historial.deshacer()?;
        }
        Ok(historial)
    }
    pub fn eventos_len(&self) -> usize {
        self.eventos.len()
    }
}

#[cfg(test)]
mod json_tests {
    use super::*;

    #[test]
    fn historial_json_ida_y_vuelta_con_cursor_y_hash() {
        let candidatos = candidatos_desde_json(&json!([
            {"id":1,"pista":0,"fuente":{"inicio":[0,1],"fin":[10,1]},"etiquetas":["fiesta"],
             "energia_milli":900,"movimiento_milli":500,"nitidez_milli":800,"ritmo_milli":900},
            {"id":2,"pista":0,"fuente":{"inicio":[0,1],"fin":[10,1]},"etiquetas":["baile"],
             "energia_milli":950,"movimiento_milli":500,"nitidez_milli":800,"ritmo_milli":900}
        ]))
        .unwrap();
        assert_eq!(candidatos.len(), 2);
        let rama = seleccionar(
            10,
            "energia",
            Intencion {
                tipo: TipoIntencion::EnergiaAlta,
                etiquetas_deseadas: ["fiesta".to_string()].into_iter().collect(),
                duracion_objetivo: Racional::nuevo(15, 1).unwrap(),
            },
            &candidatos,
        )
        .unwrap();
        let mut h = HistorialTimeline::nuevo();
        h.anexar(EventoTimeline::AgregarRama(rama)).unwrap();
        h.anexar(EventoTimeline::SeleccionarRama(Some(10))).unwrap();
        assert!(h.deshacer().unwrap());
        let hash_cursor = h.estado().hash();
        let vuelta = HistorialTimeline::desde_json(&h.a_json()).unwrap();
        assert_eq!(vuelta.seq(), 1);
        assert_eq!(vuelta.eventos_len(), 2);
        assert_eq!(vuelta.estado().hash(), hash_cursor);
        // El futuro redo sobrevive a la serialización.
        let mut vuelta = vuelta;
        assert!(vuelta.rehacer().unwrap());
        assert_eq!(vuelta.estado().seleccionada, Some(10));
        // Racionales exactos: 30000/1001 no pasa por f64.
        let evento = EventoTimeline::desde_json(&json!({
            "evento":"agregar_clip","rama":10,
            "clip":{"candidato":1,"pista":0,"timeline":{"inicio":[1001,1],"fin":[2002,1]}}
        }))
        .unwrap();
        let EventoTimeline::AgregarClip { clip, .. } = evento else {
            panic!("evento inesperado")
        };
        assert_eq!(clip.timeline.inicio, Racional::entero(1001));
        // Inválidos nombrados.
        assert!(HistorialTimeline::desde_json(&json!({"schema":2,"cursor":0,"eventos":[]})).is_err());
        assert!(EventoTimeline::desde_json(&json!({"evento":"volar"})).is_err());
        assert!(candidatos_desde_json(&json!([{"id":1}])).is_err());
    }
}
