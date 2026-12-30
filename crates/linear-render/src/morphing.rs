//! Morphing completo entre dos planos (paquete 5).
//!
//! No es la morfosis automática de flujo (`Flow`): aquí la persona
//! manda. Mallas deformables por zona con correspondencia de puntos
//! explícita (manual o propuesta determinista por bloques con
//! consistencia bidireccional, sin IA), zonas de cambio con máscara
//! y feather, recorte del área afectada, interpolación en τ con
//! easing propio y tracking de los puntos a lo largo de la ventana.
//!
//! Todo el payload va en milésimas enteras: el journal es exacto,
//! el digest de aprobación firma lo revisado y deshacer restaura el
//! documento bit a bit. Fuera de las zonas (o del recorte) el cuadro
//! es la disolución declarada; dentro, cada píxel se remuestrea
//! desde el punto correspondiente de ambos planos deformados a la
//! malla intermedia en τ. Extremos exactos: τ=0 es el plano
//! saliente y τ=1 el entrante, sin mezcla residual.
//!
//! Abstenciones con motivo: malla que se pliega en algún τ
//! muestreado, correspondencia automática sin evidencia suficiente,
//! tracking perdido (se retiene la última posición marcada con
//! confianza 0, nunca se inventa), parámetros fuera de cotas.

use crate::compositor::Pixel;
use crate::dissolve::sample;
use douno_core::Result;
use serde::{Deserialize, Serialize};

pub const EASINGS_MORPH: [&str; 6] = [
    "lineal",
    "suave",
    "entrada",
    "salida",
    "geodesica",
    "geodesica_inversa",
];

/// Easing propio del morphing en τ∈[0,1]. `geodesica` es la curva
/// hiperbólica exacta sinh(2τ)/sinh(2) de la Corriente Geodésica.
pub fn easing_morph(nombre: &str, tau: f32) -> Option<f32> {
    let t = tau.clamp(0., 1.);
    Some(match nombre {
        "lineal" => t,
        "suave" => t * t * (3. - 2. * t),
        "entrada" => t * t * t,
        "salida" => 1. - (1. - t).powi(3),
        "geodesica" => ((2. * t as f64).sinh() / 2.0f64.sinh()) as f32,
        "geodesica_inversa" => {
            // Inversa exacta de la geodésica: asinh(τ·sinh2)/2.
            ((t as f64 * 2.0f64.sinh()).asinh() / 2.) as f32
        }
        _ => return None,
    })
}

/// Clave de tracking de un punto: posición en el cuadro intermedio
/// en τ (milésimas de la ventana) con su confianza medida.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClavePunto {
    pub tau_milli: u16,
    pub pos_milli: [i32; 2],
    /// 0 = perdido en ese cuadro (posición retenida, declarada).
    pub confianza_milli: u16,
}

/// Correspondencia de un punto de malla: dónde está en el plano
/// saliente (`a`) y dónde en el entrante (`b`), en milésimas del
/// cuadro. `trayectoria` (tracking) desplaza la posición intermedia
/// cuadro a cuadro cuando el sujeto se mueve durante la ventana.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PuntoMorph {
    pub a_milli: [i32; 2],
    pub b_milli: [i32; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trayectoria: Vec<ClavePunto>,
}

impl PuntoMorph {
    pub fn nuevo(a: [i32; 2], b: [i32; 2]) -> Self {
        Self {
            a_milli: a,
            b_milli: b,
            trayectoria: vec![],
        }
    }
    /// Posición intermedia en τ (0..1 ya con easing aplicado):
    /// interpolación a→b más el desplazamiento trackeado, si hay.
    fn intermedia(&self, e: f32) -> [f32; 2] {
        let base = [
            (self.a_milli[0] as f32 + (self.b_milli[0] - self.a_milli[0]) as f32 * e) / 1000.,
            (self.a_milli[1] as f32 + (self.b_milli[1] - self.a_milli[1]) as f32 * e) / 1000.,
        ];
        if self.trayectoria.is_empty() {
            return base;
        }
        let tau = e * 1000.;
        let pos = interp_claves(&self.trayectoria, tau);
        // La trayectoria se grabó sobre la posición intermedia
        // esperada: el desplazamiento es la diferencia contra la
        // recta a→b en ese τ, así τ=0 y τ=1 siguen exactos si el
        // tracking parte y llega a los puntos declarados.
        let recta = [
            (self.a_milli[0] as f32 + (self.b_milli[0] - self.a_milli[0]) as f32 * e),
            (self.a_milli[1] as f32 + (self.b_milli[1] - self.a_milli[1]) as f32 * e),
        ];
        [
            base[0] + (pos[0] - recta[0]) / 1000.,
            base[1] + (pos[1] - recta[1]) / 1000.,
        ]
    }
}

fn interp_claves(claves: &[ClavePunto], tau_milli: f32) -> [f32; 2] {
    if tau_milli <= claves[0].tau_milli as f32 {
        return claves[0].pos_milli.map(|v| v as f32);
    }
    for par in claves.windows(2) {
        let (p, q) = (&par[0], &par[1]);
        if tau_milli <= q.tau_milli as f32 {
            let span = (q.tau_milli - p.tau_milli).max(1) as f32;
            let t = (tau_milli - p.tau_milli as f32) / span;
            return [
                p.pos_milli[0] as f32 + (q.pos_milli[0] - p.pos_milli[0]) as f32 * t,
                p.pos_milli[1] as f32 + (q.pos_milli[1] - p.pos_milli[1]) as f32 * t,
            ];
        }
    }
    claves[claves.len() - 1].pos_milli.map(|v| v as f32)
}

/// Malla deformable regular cols×rows de puntos correspondientes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MallaMorph {
    pub cols: u16,
    pub rows: u16,
    pub puntos: Vec<PuntoMorph>,
}

impl MallaMorph {
    /// Malla identidad sobre una región [x0,y0,x1,y1] en milésimas:
    /// punto de partida editable (a=b, sin deformación).
    pub fn identidad(region_milli: [i32; 4], cols: u16, rows: u16) -> Self {
        let mut puntos = Vec::new();
        for j in 0..rows {
            for i in 0..cols {
                let x = region_milli[0]
                    + (region_milli[2] - region_milli[0]) * i as i32 / (cols.max(2) - 1) as i32;
                let y = region_milli[1]
                    + (region_milli[3] - region_milli[1]) * j as i32 / (rows.max(2) - 1) as i32;
                puntos.push(PuntoMorph::nuevo([x, y], [x, y]));
            }
        }
        Self { cols, rows, puntos }
    }
}

/// Forma de la máscara de una zona de cambio.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "forma", rename_all = "snake_case", deny_unknown_fields)]
pub enum MascaraZona {
    /// Todo el cuadro.
    Completa,
    Rect {
        rect_milli: [i32; 4],
    },
    Elipse {
        centro_milli: [i32; 2],
        radios_milli: [i32; 2],
    },
    Poligono {
        puntos_milli: Vec<[i32; 2]>,
    },
}

/// Zona de cambio: dónde manda la malla, con qué peso y con qué
/// feather. Fuera de toda zona el cuadro es disolución declarada.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ZonaMorph {
    pub nombre: String,
    pub mascara: MascaraZona,
    /// Suavidad del borde en milésimas del cuadro (0 = duro).
    pub feather_milli: u16,
    #[serde(default)]
    pub invertida: bool,
    /// Peso de la zona frente a la disolución, 0..1000.
    pub peso_milli: u16,
    pub malla: MallaMorph,
}

/// Recorte del área de morphing (milésimas por lado) con feather:
/// fuera del recorte no hay deformación, solo disolución.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecorteMorph {
    pub lados_milli: [u16; 4], // izq, sup, der, inf
    pub feather_milli: u16,
}

impl Default for RecorteMorph {
    fn default() -> Self {
        Self {
            lados_milli: [0; 4],
            feather_milli: 0,
        }
    }
}

/// Morphing completo de un corte. La ventana temporal es la de la
/// transición; `tau_milli` recorta en el tiempo qué tramo de la
/// ventana deforma (antes se retiene el saliente, después el
/// entrante: recorte temporal declarado, no un fundido encubierto).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Morph {
    pub zonas: Vec<ZonaMorph>,
    #[serde(default)]
    pub recorte: RecorteMorph,
    pub easing: String,
    /// [inicio, fin] en milésimas de la ventana de transición.
    pub tau_milli: [u16; 2],
}

impl Morph {
    /// Morphing de partida: una zona completa, malla identidad
    /// 5×5 editable, easing suave, τ completo.
    pub fn defecto() -> Self {
        Self {
            zonas: vec![ZonaMorph {
                nombre: "zona principal".into(),
                mascara: MascaraZona::Completa,
                feather_milli: 120,
                invertida: false,
                peso_milli: 1000,
                malla: MallaMorph::identidad([0, 0, 1000, 1000], 5, 5),
            }],
            recorte: RecorteMorph::default(),
            easing: "suave".into(),
            tau_milli: [0, 1000],
        }
    }

    pub fn validar(&self) -> Result<()> {
        let err = |m: String| -> Box<dyn std::error::Error + Send + Sync> { m.into() };
        if self.zonas.is_empty() || self.zonas.len() > 8 {
            return Err(err("Morphing: entre 1 y 8 zonas de cambio".into()));
        }
        if easing_morph(&self.easing, 0.5).is_none() {
            return Err(err(format!(
                "Morphing: easing desconocido «{}» (propios: {})",
                self.easing,
                EASINGS_MORPH.join(", ")
            )));
        }
        if self.tau_milli[0] >= self.tau_milli[1] || self.tau_milli[1] > 1000 {
            return Err(err(
                "Morphing: tramo τ inválido (inicio < fin ≤ 1000)".into()
            ));
        }
        if self.recorte.lados_milli.iter().any(|v| *v > 450)
            || self.recorte.lados_milli[0] + self.recorte.lados_milli[2] >= 1000
            || self.recorte.lados_milli[1] + self.recorte.lados_milli[3] >= 1000
            || self.recorte.feather_milli > 500
        {
            return Err(err("Morphing: recorte fuera de cotas".into()));
        }
        let mut nombres = std::collections::BTreeSet::new();
        for z in &self.zonas {
            if z.nombre.trim().is_empty()
                || z.nombre.chars().count() > 64
                || !nombres.insert(z.nombre.as_str())
            {
                return Err(err(format!(
                    "Morphing: nombre de zona inválido o duplicado «{}»",
                    z.nombre
                )));
            }
            if z.feather_milli > 500 || z.peso_milli > 1000 {
                return Err(err(format!(
                    "Morphing: feather/peso de la zona «{}» fuera de cotas",
                    z.nombre
                )));
            }
            validar_mascara(&z.mascara).map_err(|m| err(format!("Zona «{}»: {m}", z.nombre)))?;
            validar_malla(&z.malla).map_err(|m| err(format!("Zona «{}»: {m}", z.nombre)))?;
        }
        Ok(())
    }

    /// τ local de la ventana → avance con easing propio aplicado.
    /// Fuera del tramo τ declarado el avance se satura (retiene el
    /// plano correspondiente, declarado en los motivos).
    pub fn avance(&self, progreso: f32) -> f32 {
        let (ini, fin) = (
            self.tau_milli[0] as f32 / 1000.,
            self.tau_milli[1] as f32 / 1000.,
        );
        let local = ((progreso - ini) / (fin - ini)).clamp(0., 1.);
        easing_morph(&self.easing, local).unwrap_or(local)
    }

    pub fn motivos(&self) -> Vec<String> {
        let puntos: usize = self.zonas.iter().map(|z| z.malla.puntos.len()).sum();
        let trackeados: usize = self
            .zonas
            .iter()
            .flat_map(|z| &z.malla.puntos)
            .filter(|p| !p.trayectoria.is_empty())
            .count();
        let mut m = vec![format!(
            "morphing con {} zona(s) de cambio y {puntos} puntos de correspondencia en mallas deformables, interpolación τ {}..{} con easing «{}»",
            self.zonas.len(),
            self.tau_milli[0],
            self.tau_milli[1],
            self.easing
        )];
        for z in &self.zonas {
            m.push(format!(
                "zona «{}»: máscara {} con feather {}/1000, peso {}/1000, malla {}×{}",
                z.nombre,
                match &z.mascara {
                    MascaraZona::Completa => "completa".to_string(),
                    MascaraZona::Rect { rect_milli } => format!("rectangular {rect_milli:?}"),
                    MascaraZona::Elipse { .. } => "elíptica".to_string(),
                    MascaraZona::Poligono { puntos_milli } =>
                        format!("poligonal de {} vértices", puntos_milli.len()),
                },
                z.feather_milli,
                z.peso_milli,
                z.malla.cols,
                z.malla.rows
            ));
        }
        if self.recorte.lados_milli.iter().any(|v| *v > 0) {
            m.push(format!(
                "recorte del área de morphing {:?}/1000 con feather {}/1000; fuera solo disolución",
                self.recorte.lados_milli, self.recorte.feather_milli
            ));
        }
        if trackeados > 0 {
            m.push(format!(
                "tracking de {trackeados} punto(s) durante la ventana; donde se pierde se retiene la posición marcada con confianza 0"
            ));
        }
        if self.tau_milli != [0, 1000] {
            m.push(
                "recorte temporal τ: antes del tramo se retiene el plano saliente y después el entrante"
                    .into(),
            );
        }
        m
    }
}

fn validar_mascara(m: &MascaraZona) -> std::result::Result<(), String> {
    let en_cuadro = |v: i32| (-250..=1250).contains(&v);
    match m {
        MascaraZona::Completa => Ok(()),
        MascaraZona::Rect { rect_milli: r } => {
            if r.iter().all(|v| en_cuadro(*v)) && r[0] < r[2] && r[1] < r[3] {
                Ok(())
            } else {
                Err("máscara rectangular fuera de cotas".into())
            }
        }
        MascaraZona::Elipse {
            centro_milli,
            radios_milli,
        } => {
            if centro_milli.iter().all(|v| en_cuadro(*v))
                && radios_milli.iter().all(|v| (10..=1000).contains(v))
            {
                Ok(())
            } else {
                Err("máscara elíptica fuera de cotas".into())
            }
        }
        MascaraZona::Poligono { puntos_milli } => {
            if !(3..=128).contains(&puntos_milli.len())
                || puntos_milli.iter().flatten().any(|v| !en_cuadro(*v))
            {
                return Err("máscara poligonal fuera de cotas (3..128 vértices)".into());
            }
            if area_poligono(puntos_milli).abs() < 100. {
                return Err("máscara poligonal degenerada (área casi cero)".into());
            }
            Ok(())
        }
    }
}

fn area_poligono(p: &[[i32; 2]]) -> f64 {
    let mut a = 0f64;
    for i in 0..p.len() {
        let (x1, y1) = (p[i][0] as f64, p[i][1] as f64);
        let q = p[(i + 1) % p.len()];
        a += x1 * q[1] as f64 - q[0] as f64 * y1;
    }
    a / 2.
}

fn validar_malla(m: &MallaMorph) -> std::result::Result<(), String> {
    if !(2..=17).contains(&m.cols) || !(2..=17).contains(&m.rows) {
        return Err("malla fuera de cotas (2..17 por eje)".into());
    }
    if m.puntos.len() != m.cols as usize * m.rows as usize {
        return Err(format!(
            "malla {}×{} exige {} puntos y trae {}",
            m.cols,
            m.rows,
            m.cols as usize * m.rows as usize,
            m.puntos.len()
        ));
    }
    for p in &m.puntos {
        if p.a_milli
            .iter()
            .chain(&p.b_milli)
            .any(|v| !(-250..=1250).contains(v))
        {
            return Err("punto de correspondencia fuera del cuadro ampliado".into());
        }
        if p.trayectoria.len() > 601 {
            return Err("trayectoria de tracking sobre presupuesto (601 claves)".into());
        }
        if p.trayectoria
            .windows(2)
            .any(|k| k[0].tau_milli >= k[1].tau_milli)
            || p.trayectoria.iter().any(|k| {
                k.tau_milli > 1000
                    || k.confianza_milli > 1000
                    || k.pos_milli.iter().any(|v| !(-250..=1250).contains(v))
            })
        {
            return Err("trayectoria de tracking inválida".into());
        }
    }
    // Pliegues: cada celda debe conservar orientación y área en a,
    // en b y en τ intermedios muestreados. Una malla que se pliega
    // se abstiene al aprobar, no se renderiza dada la vuelta.
    for paso in 0..=4 {
        let e = paso as f32 / 4.;
        let pos: Vec<[f32; 2]> = m.puntos.iter().map(|p| p.intermedia(e)).collect();
        let (cols, rows) = (m.cols as usize, m.rows as usize);
        for j in 0..rows - 1 {
            for i in 0..cols - 1 {
                let celda = [
                    pos[j * cols + i],
                    pos[j * cols + i + 1],
                    pos[(j + 1) * cols + i + 1],
                    pos[(j + 1) * cols + i],
                ];
                let mut area = 0f32;
                for k in 0..4 {
                    let p = celda[k];
                    let q = celda[(k + 1) % 4];
                    area += p[0] * q[1] - q[0] * p[1];
                }
                // Convexidad: cada giro de la celda en el mismo
                // sentido; un punto que cruza a su vecino rompe un
                // giro aunque el área total siga positiva.
                let giros = (0..4).map(|k| {
                    let a = celda[k];
                    let b = celda[(k + 1) % 4];
                    let c = celda[(k + 2) % 4];
                    (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
                });
                if area <= 1e-6 || giros.clone().any(|g| g <= 1e-9) {
                    return Err(format!(
                        "la malla se pliega en la celda ({i},{j}) en τ={e:.2}: separa los puntos que se cruzan"
                    ));
                }
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------- máscaras
fn suave(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// Peso de máscara en (u,v) normalizado con feather: distancia
/// firmada aproximada a la forma, suavizada en la banda feather.
fn peso_mascara(m: &MascaraZona, u: f32, v: f32, feather: f32, invertida: bool) -> f32 {
    let d = match m {
        MascaraZona::Completa => -1.,
        MascaraZona::Rect { rect_milli: r } => {
            let (x0, y0, x1, y1) = (
                r[0] as f32 / 1000.,
                r[1] as f32 / 1000.,
                r[2] as f32 / 1000.,
                r[3] as f32 / 1000.,
            );
            // Distancia firmada a la caja (negativa dentro).
            let dx = (x0 - u).max(u - x1);
            let dy = (y0 - v).max(v - y1);
            if dx <= 0. && dy <= 0. {
                dx.max(dy)
            } else {
                dx.max(0.).hypot(dy.max(0.))
            }
        }
        MascaraZona::Elipse {
            centro_milli,
            radios_milli,
        } => {
            let q = [
                (u - centro_milli[0] as f32 / 1000.) / (radios_milli[0] as f32 / 1000.),
                (v - centro_milli[1] as f32 / 1000.) / (radios_milli[1] as f32 / 1000.),
            ];
            // Aproximación de distancia: (norma-1)·radio menor.
            (q[0].hypot(q[1]) - 1.) * (radios_milli[0].min(radios_milli[1]) as f32 / 1000.)
        }
        MascaraZona::Poligono { puntos_milli } => {
            let p: Vec<[f32; 2]> = puntos_milli
                .iter()
                .map(|q| [q[0] as f32 / 1000., q[1] as f32 / 1000.])
                .collect();
            let mut dentro = false;
            let mut dmin = f32::MAX;
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                if (a[1] > v) != (b[1] > v) && u < (b[0] - a[0]) * (v - a[1]) / (b[1] - a[1]) + a[0]
                {
                    dentro = !dentro;
                }
                dmin = dmin.min(dist_segmento([u, v], a, b));
            }
            if dentro { -dmin } else { dmin }
        }
    };
    let w = if feather <= 0. {
        if d <= 0. { 1. } else { 0. }
    } else {
        suave(0.5 - d / feather)
    };
    if invertida { 1. - w } else { w }
}

fn dist_segmento(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let t = if ab[0] * ab[0] + ab[1] * ab[1] <= 0. {
        0.
    } else {
        (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]))
            .clamp(0., 1.)
    };
    (p[0] - (a[0] + ab[0] * t)).hypot(p[1] - (a[1] + ab[1] * t))
}

fn peso_recorte(r: &RecorteMorph, u: f32, v: f32) -> f32 {
    if r.lados_milli.iter().all(|v| *v == 0) {
        return 1.;
    }
    let rect = [
        r.lados_milli[0] as i32,
        r.lados_milli[1] as i32,
        1000 - r.lados_milli[2] as i32,
        1000 - r.lados_milli[3] as i32,
    ];
    peso_mascara(
        &MascaraZona::Rect { rect_milli: rect },
        u,
        v,
        r.feather_milli as f32 / 1000.,
        false,
    )
}

// ------------------------------------------------------------- render
/// Informe QC del cuadro morphado: cobertura real de las zonas,
/// desplazamiento máximo aplicado y energía de borde (para detectar
/// ghosting en la revisión, no para maquillarlo).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct InformeMorph {
    pub cobertura_milli: u32,
    pub desplazamiento_max_milli: u32,
    pub avance_milli: u32,
}

/// Compone el cuadro de morphing en progreso `progreso` (0..1 de la
/// ventana). Luz lineal premultiplicada, como el resto de
/// transiciones. Determinista: mismo payload, mismo cuadro.
#[allow(clippy::too_many_arguments)]
pub fn componer_morph(
    morph: &Morph,
    progreso: f32,
    w: usize,
    h: usize,
    a: &[Pixel],
    b: &[Pixel],
    out: &mut [Pixel],
    cancel: &dyn Fn() -> bool,
) -> Result<InformeMorph> {
    morph.validar()?;
    let n = w.checked_mul(h).ok_or("Morphing: geometría desbordada")?;
    if w == 0 || h == 0 || n > 16_777_216 || a.len() != n || b.len() != n || out.len() != n {
        return Err("Morphing: geometría inválida".into());
    }
    let e = morph.avance(progreso.clamp(0., 1.));
    if e <= 0. {
        out.copy_from_slice(a);
        return Ok(InformeMorph {
            cobertura_milli: 0,
            desplazamiento_max_milli: 0,
            avance_milli: 0,
        });
    }
    if e >= 1. {
        out.copy_from_slice(b);
        return Ok(InformeMorph {
            cobertura_milli: 1000,
            desplazamiento_max_milli: 0,
            avance_milli: 1000,
        });
    }
    // Posiciones intermedias por zona, una vez por cuadro.
    let zonas: Vec<Vec<[f32; 2]>> = morph
        .zonas
        .iter()
        .map(|z| z.malla.puntos.iter().map(|p| p.intermedia(e)).collect())
        .collect();
    let mut cobertura = 0f64;
    let mut desp_max = 0f32;
    for y in 0..h {
        if cancel() {
            return Err("Morphing cancelado".into());
        }
        let v = (y as f32 + 0.5) / h as f32;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let j = y * w + x;
            let base = a[j].mix(b[j], e);
            let recorte = peso_recorte(&morph.recorte, u, v);
            if recorte <= 0. {
                out[j] = base;
                continue;
            }
            // Desplazamiento inverso ponderado por zona: cada zona
            // aporta su campo (Shepard compacto sobre su malla: el
            // soporte es la celda, así la deformación es local y
            // exacta en los puntos de correspondencia).
            let (mut da, mut db, mut peso_total) = ([0f32; 2], [0f32; 2], 0f32);
            for (zi, z) in morph.zonas.iter().enumerate() {
                let mascara = peso_mascara(
                    &z.mascara,
                    u,
                    v,
                    z.feather_milli as f32 / 1000.,
                    z.invertida,
                ) * (z.peso_milli as f32 / 1000.);
                if mascara <= 0. {
                    continue;
                }
                let cols = z.malla.cols.max(2) as f32;
                let rows = z.malla.rows.max(2) as f32;
                let soporte = (1.6 / (cols - 1.)).max(1.6 / (rows - 1.));
                let (mut sa, mut sb, mut sw) = ([0f32; 2], [0f32; 2], 0f32);
                for (pi, p) in z.malla.puntos.iter().enumerate() {
                    let inter = zonas[zi][pi];
                    let d2 = (u - inter[0]).powi(2) + (v - inter[1]).powi(2);
                    if d2 > soporte * soporte {
                        continue;
                    }
                    let r = (d2.sqrt() / soporte).clamp(0., 1.);
                    // Wendland compacto C2.
                    let peso = (1. - r).powi(4) * (4. * r + 1.) / (d2 + 1e-7);
                    let pa = p.a_milli.map(|c| c as f32 / 1000.);
                    let pb = p.b_milli.map(|c| c as f32 / 1000.);
                    sa[0] += (pa[0] - inter[0]) * peso;
                    sa[1] += (pa[1] - inter[1]) * peso;
                    sb[0] += (pb[0] - inter[0]) * peso;
                    sb[1] += (pb[1] - inter[1]) * peso;
                    sw += peso;
                }
                if sw <= 0. {
                    continue;
                }
                da[0] += sa[0] / sw * mascara;
                da[1] += sa[1] / sw * mascara;
                db[0] += sb[0] / sw * mascara;
                db[1] += sb[1] / sw * mascara;
                peso_total += mascara;
            }
            if peso_total <= 0. {
                out[j] = base;
                continue;
            }
            let inv = 1. / peso_total;
            da = [da[0] * inv, da[1] * inv];
            db = [db[0] * inv, db[1] * inv];
            desp_max = desp_max.max(da[0].hypot(da[1])).max(db[0].hypot(db[1]));
            let deformado =
                sample(a, w, h, u + da[0], v + da[1]).mix(sample(b, w, h, u + db[0], v + db[1]), e);
            let mezcla = (peso_total * recorte).clamp(0., 1.);
            cobertura += mezcla as f64;
            out[j] = base.mix(deformado, mezcla);
        }
    }
    Ok(InformeMorph {
        cobertura_milli: (cobertura / n as f64 * 1000.).round() as u32,
        desplazamiento_max_milli: (desp_max * 1000.).round() as u32,
        avance_milli: (e * 1000.).round() as u32,
    })
}

// ------------------------------------------- correspondencia y tracking
fn gris(p: &[Pixel]) -> Vec<u8> {
    p.iter()
        .map(|px| {
            let s = px.straight();
            ((0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2])
                .clamp(0., 1.)
                .sqrt()
                * 255.) as u8
        })
        .collect()
}

/// Propone la correspondencia automática entre los cuadros del
/// corte: malla cols×rows localizada por bloques con consistencia
/// bidireccional (la misma evidencia que la morfosis de flujo, pero
/// el resultado es una malla editable y aprobada, no un efecto
/// opaco). Sin evidencia en ≥50% de los puntos se abstiene.
pub fn proponer_correspondencia(
    a: &[Pixel],
    b: &[Pixel],
    w: usize,
    h: usize,
    cols: u16,
    rows: u16,
) -> Result<Morph> {
    if w < 32 || h < 32 || a.len() != w * h || b.len() != w * h {
        return Err("Morphing: cuadros demasiado pequeños para proponer correspondencia".into());
    }
    if !(2..=9).contains(&cols) || !(2..=9).contains(&rows) {
        return Err("Morphing: malla propuesta entre 2 y 9 por eje".into());
    }
    let (ga, gb) = (gris(a), gris(b));
    let mut puntos = Vec::new();
    let mut buenos = 0usize;
    for j in 0..rows {
        for i in 0..cols {
            // Interior con margen para el bloque de búsqueda.
            let x = ((i as usize * 2 + 1) * w) / (cols as usize * 2);
            let y = ((j as usize * 2 + 1) * h) / (rows as usize * 2);
            let pa = [(x * 1000 / w) as i32, (y * 1000 / h) as i32];
            let mut pb = pa;
            if let Ok(f) = crate::tracking::locate(&ga, &gb, w, h, x, y, 4, 12)
                && f.accepted
                && let Ok(back) = crate::tracking::locate(&gb, &ga, w, h, f.x, f.y, 4, 12)
                && back.accepted
                && back.x.abs_diff(x) + back.y.abs_diff(y) <= 2
            {
                pb = [(f.x * 1000 / w) as i32, (f.y * 1000 / h) as i32];
                buenos += 1;
            }
            puntos.push(PuntoMorph::nuevo(pa, pb));
        }
    }
    if buenos * 2 < puntos.len() {
        return Err(format!(
            "Morphing: correspondencia automática sin evidencia ({buenos}/{} puntos consistentes); coloca los puntos a mano o elige otro corte",
            puntos.len()
        )
        .into());
    }
    let morph = Morph {
        zonas: vec![ZonaMorph {
            nombre: "zona principal".into(),
            mascara: MascaraZona::Completa,
            feather_milli: 120,
            invertida: false,
            peso_milli: 1000,
            malla: MallaMorph { cols, rows, puntos },
        }],
        recorte: RecorteMorph::default(),
        easing: "suave".into(),
        tau_milli: [0, 1000],
    };
    morph.validar()?;
    Ok(morph)
}

/// Sigue los puntos de la malla cuadro a cuadro sobre los cuadros
/// de la ventana (saliente→entrante ya compuestos en orden) y
/// escribe su trayectoria con confianza. Punto perdido: retiene la
/// última posición con confianza 0 y lo cuenta en el informe.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct InformeTracking {
    pub puntos: usize,
    pub cuadros: usize,
    pub perdidos: usize,
    pub confianza_media_milli: u32,
}

pub fn seguir_puntos(
    morph: &mut Morph,
    cuadros: &[Vec<Pixel>],
    w: usize,
    h: usize,
) -> Result<InformeTracking> {
    morph.validar()?;
    if cuadros.len() < 2 || cuadros.len() > 601 || cuadros.iter().any(|c| c.len() != w * h) {
        return Err("Morphing: tracking exige 2..601 cuadros de la ventana".into());
    }
    let grises: Vec<Vec<u8>> = cuadros.iter().map(|c| gris(c)).collect();
    let (mut perdidos, mut confianza_total, mut claves_total) = (0usize, 0u64, 0usize);
    let mut puntos_total = 0usize;
    for zona in &mut morph.zonas {
        for p in &mut zona.malla.puntos {
            puntos_total += 1;
            let mut pos = [
                (p.a_milli[0] as usize * w / 1000).min(w - 1),
                (p.a_milli[1] as usize * h / 1000).min(h - 1),
            ];
            let mut trayectoria = Vec::with_capacity(cuadros.len());
            for (fi, _) in cuadros.iter().enumerate() {
                let tau = (fi * 1000 / (cuadros.len() - 1)) as u16;
                if fi == 0 {
                    trayectoria.push(ClavePunto {
                        tau_milli: 0,
                        pos_milli: p.a_milli,
                        confianza_milli: 1000,
                    });
                    confianza_total += 1000;
                    claves_total += 1;
                    continue;
                }
                let hit = crate::tracking::locate(
                    &grises[fi - 1],
                    &grises[fi],
                    w,
                    h,
                    pos[0],
                    pos[1],
                    4,
                    12,
                );
                match hit {
                    Ok(f) if f.accepted => {
                        pos = [f.x, f.y];
                        let confianza = ((f.score.clamp(0., 1.)) * 1000.) as u16;
                        confianza_total += confianza as u64;
                        trayectoria.push(ClavePunto {
                            tau_milli: tau,
                            pos_milli: [(pos[0] * 1000 / w) as i32, (pos[1] * 1000 / h) as i32],
                            confianza_milli: confianza.max(1),
                        });
                    }
                    _ => {
                        perdidos += 1;
                        trayectoria.push(ClavePunto {
                            tau_milli: tau,
                            pos_milli: [(pos[0] * 1000 / w) as i32, (pos[1] * 1000 / h) as i32],
                            confianza_milli: 0,
                        });
                    }
                }
                claves_total += 1;
            }
            // El último cuadro ancla en b si el tracking llegó: la
            // trayectoria manda en el medio, los extremos son los
            // puntos declarados.
            if let Some(ultima) = trayectoria.last_mut()
                && ultima.confianza_milli > 0
            {
                ultima.pos_milli = p.b_milli;
            }
            p.trayectoria = trayectoria;
        }
    }
    morph.validar()?;
    Ok(InformeTracking {
        puntos: puntos_total,
        cuadros: cuadros.len(),
        perdidos,
        confianza_media_milli: if claves_total > 0 {
            (confianza_total / claves_total as u64) as u32
        } else {
            0
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuadro(w: usize, h: usize, rgb: [f32; 3]) -> Vec<Pixel> {
        vec![Pixel::from_straight(rgb, 1.); w * h]
    }

    fn morph_desplazado() -> Morph {
        // Punto central de a en (400,500), en b en (600,500): la
        // mancha debe viajar, no fundirse en el sitio.
        let mut m = Morph::defecto();
        let centro = 2 * 5 + 2;
        m.zonas[0].malla.puntos[centro].a_milli = [400, 500];
        m.zonas[0].malla.puntos[centro].b_milli = [600, 500];
        m
    }

    #[test]
    fn extremos_exactos_y_tau_recortado() {
        let (w, h) = (32, 32);
        let a = cuadro(w, h, [1., 0., 0.]);
        let b = cuadro(w, h, [0., 0., 1.]);
        let mut out = vec![Pixel::default(); w * h];
        let mut m = morph_desplazado();
        componer_morph(&m, 0., w, h, &a, &b, &mut out, &|| false).unwrap();
        assert_eq!(out, a);
        componer_morph(&m, 1., w, h, &a, &b, &mut out, &|| false).unwrap();
        assert_eq!(out, b);
        m.tau_milli = [250, 750];
        componer_morph(&m, 0.2, w, h, &a, &b, &mut out, &|| false).unwrap();
        assert_eq!(out, a, "antes del tramo τ se retiene el saliente");
        componer_morph(&m, 0.8, w, h, &a, &b, &mut out, &|| false).unwrap();
        assert_eq!(out, b);
    }

    #[test]
    fn la_mancha_viaja_con_la_malla() {
        let (w, h) = (64, 64);
        let mut a = cuadro(w, h, [0., 0., 0.]);
        let mut b = cuadro(w, h, [0., 0., 0.]);
        for y in 28..36 {
            for x in 22..30 {
                a[y * w + x] = Pixel::from_straight([1., 1., 1.], 1.);
            }
            for x in 34..42 {
                b[y * w + x] = Pixel::from_straight([1., 1., 1.], 1.);
            }
        }
        let m = morph_desplazado();
        let mut out = vec![Pixel::default(); w * h];
        let informe = componer_morph(&m, 0.5, w, h, &a, &b, &mut out, &|| false).unwrap();
        // Centro de masa horizontal de la mancha en τ=0.5: entre
        // ambas posiciones, no dos manchas fantasma en los extremos.
        let (mut masa, mut momento) = (0f64, 0f64);
        for y in 0..h {
            for x in 0..w {
                let l = out[y * w + x].rgb[0] as f64;
                masa += l;
                momento += l * x as f64;
            }
        }
        let centro = momento / masa;
        assert!((28. ..=36.).contains(&centro), "centro {centro}");
        assert!(informe.desplazamiento_max_milli > 50, "{informe:?}");
        assert!(informe.cobertura_milli > 500);
    }

    #[test]
    fn zona_y_recorte_limitan_la_deformacion() {
        let (w, h) = (64, 64);
        let a = cuadro(w, h, [1., 0., 0.]);
        let b = cuadro(w, h, [0., 0., 1.]);
        let mut m = morph_desplazado();
        m.zonas[0].mascara = MascaraZona::Rect {
            rect_milli: [0, 0, 400, 1000],
        };
        m.zonas[0].feather_milli = 0;
        m.recorte.lados_milli = [0, 0, 450, 0];
        let mut out = vec![Pixel::default(); w * h];
        componer_morph(&m, 0.5, w, h, &a, &b, &mut out, &|| false).unwrap();
        // Lejos a la derecha: disolución pura en τ suave=0.5.
        let lejos = out[32 * w + 60];
        assert!((lejos.rgb[0] - lejos.rgb[2]).abs() < 0.05, "{lejos:?}");
    }

    #[test]
    fn malla_plegada_se_abstiene() {
        let mut m = Morph::defecto();
        // Cruza el punto central más allá de su vecino.
        m.zonas[0].malla.puntos[2 * 5 + 2].b_milli = [900, 500];
        let e = m.validar().unwrap_err().to_string();
        assert!(e.contains("pliega"), "{e}");
    }

    #[test]
    fn easing_propio_monotono_y_geodesica_exacta() {
        for nombre in EASINGS_MORPH {
            let mut previo = -1f32;
            for i in 0..=20 {
                let v = easing_morph(nombre, i as f32 / 20.).unwrap();
                assert!(v >= previo && (0. ..=1.).contains(&v), "{nombre} {v}");
                previo = v;
            }
            assert_eq!(easing_morph(nombre, 0.), Some(0.));
            assert!((easing_morph(nombre, 1.).unwrap() - 1.).abs() < 1e-6);
        }
        assert!(easing_morph("geodesica", 0.5).unwrap() < 0.5);
        assert!(easing_morph("inventado", 0.5).is_none());
    }

    #[test]
    fn correspondencia_automatica_y_abstencion() {
        let (w, h) = (96, 96);
        let mut a = vec![Pixel::default(); w * h];
        let mut b = vec![Pixel::default(); w * h];
        for y in 0..h {
            for x in 0..w - 3 {
                let p = Pixel::from_straight([crate::dissolve::hash(7, x as i32, y as i32); 3], 1.);
                a[y * w + x] = p;
                b[y * w + x + 3] = p;
            }
        }
        let m = proponer_correspondencia(&a, &b, w, h, 4, 4).unwrap();
        assert!(
            m.zonas[0]
                .malla
                .puntos
                .iter()
                .any(|p| p.b_milli[0] > p.a_milli[0]),
            "debe detectar el desplazamiento"
        );
        let negro = cuadro(w, h, [0., 0., 0.]);
        assert!(proponer_correspondencia(&negro, &negro, w, h, 4, 4).is_err());
    }

    #[test]
    fn tracking_sigue_y_marca_perdidos() {
        let (w, h) = (96, 96);
        let mut cuadros = Vec::new();
        for paso in 0..5 {
            let mut c = vec![Pixel::default(); w * h];
            for y in 0..h {
                for x in 0..w - 8 {
                    let p =
                        Pixel::from_straight([crate::dissolve::hash(9, x as i32, y as i32); 3], 1.);
                    c[y * w + x + paso * 2] = p;
                }
            }
            cuadros.push(c);
        }
        let mut m = Morph::defecto();
        m.zonas[0].malla = MallaMorph::identidad([250, 250, 750, 750], 3, 3);
        for p in &mut m.zonas[0].malla.puntos {
            p.b_milli = [p.a_milli[0] + 80, p.a_milli[1]];
        }
        let informe = seguir_puntos(&mut m, &cuadros, w, h).unwrap();
        assert_eq!(informe.cuadros, 5);
        assert!(
            m.zonas[0]
                .malla
                .puntos
                .iter()
                .all(|p| p.trayectoria.len() == 5)
        );
        // Cuadros negros: todo perdido, marcado, sin inventar.
        let negros = vec![cuadro(w, h, [0., 0., 0.]); 3];
        let mut m2 = Morph::defecto();
        let informe2 = seguir_puntos(&mut m2, &negros, w, h).unwrap();
        assert!(informe2.perdidos > 0);
        assert!(
            m2.zonas[0].malla.puntos[0]
                .trayectoria
                .iter()
                .skip(1)
                .all(|k| k.confianza_milli == 0)
        );
    }
}
