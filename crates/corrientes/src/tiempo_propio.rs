//! Tiempo Propio: mapa temporal τ(t) exacto, monótono y reversible.
//!
//! τ lleva tiempo de secuencia a tiempo de fuente (muestras enteras a
//! 48 kHz en ambos marcos). Es lineal a tramos entre nodos declarados; la
//! interpolación es racional exacta (i128), sin flotantes acumulados. La
//! inversa es otro mapa del mismo tipo y componen a la identidad en los
//! nodos. Es el punto de conexión que el paquete τ/retime debe adoptar o
//! convertir (doctrina §5.2–§5.5).

use serde::{Deserialize, Serialize};

use crate::{Capa, CorrienteId};

/// Nodo del mapa: en el instante de secuencia `t` va la fuente `s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nodo {
    pub t: u64,
    pub s: u64,
}

/// Racional exacto reducido, denominador positivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Racional {
    pub num: i128,
    pub den: i128,
}

impl Racional {
    pub fn nuevo(num: i128, den: i128) -> Self {
        assert!(den != 0);
        let g = mcd(num.unsigned_abs(), den.unsigned_abs()) as i128;
        let signo = if den < 0 { -1 } else { 1 };
        Self {
            num: signo * num / g,
            den: signo * den / g,
        }
    }
    pub fn a_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    /// Redondeo declarado al convertir a muestras enteras: al más cercano,
    /// empates hacia arriba. Solo en fronteras, nunca acumulado.
    pub fn redondear(self) -> i128 {
        (2 * self.num + self.den).div_euclid(2 * self.den)
    }
}

fn mcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorTau {
    NodosInsuficientes,
    NoMonotono,
    VelocidadFueraDeLimites,
    FueraDeRango,
}

impl std::fmt::Display for ErrorTau {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NodosInsuficientes => write!(f, "τ necesita al menos dos nodos"),
            Self::NoMonotono => write!(f, "τ debe ser estrictamente creciente en t y en s"),
            Self::VelocidadFueraDeLimites => write!(f, "velocidad local ds/dt fuera de límites"),
            Self::FueraDeRango => write!(f, "instante fuera del dominio de τ"),
        }
    }
}
impl std::error::Error for ErrorTau {}

/// Límites declarados de velocidad local ds/dt (racionales num/den).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LimitesVelocidad {
    pub min: (u64, u64),
    pub max: (u64, u64),
}

impl Default for LimitesVelocidad {
    /// De 0,25× (cámara lenta) a 4×: fuera de ahí se declara, no se finge.
    fn default() -> Self {
        Self {
            min: (1, 4),
            max: (4, 1),
        }
    }
}

/// Mapa τ(t) lineal a tramos, validado al construirse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapaTau {
    nodos: Vec<Nodo>,
}

impl MapaTau {
    pub fn nuevo(nodos: Vec<Nodo>, limites: LimitesVelocidad) -> Result<Self, ErrorTau> {
        if nodos.len() < 2 {
            return Err(ErrorTau::NodosInsuficientes);
        }
        for w in nodos.windows(2) {
            if w[1].t <= w[0].t || w[1].s <= w[0].s {
                return Err(ErrorTau::NoMonotono);
            }
            let (dt, ds) = ((w[1].t - w[0].t) as u128, (w[1].s - w[0].s) as u128);
            // min ≤ ds/dt ≤ max, comparado en enteros exactos.
            if (ds * limites.min.1 as u128) < dt * limites.min.0 as u128
                || ds * limites.max.1 as u128 > dt * limites.max.0 as u128
            {
                return Err(ErrorTau::VelocidadFueraDeLimites);
            }
        }
        Ok(Self { nodos })
    }

    /// Identidad sobre [inicio, fin): velocidad 1, τ(t)=t.
    pub fn identidad(inicio: u64, fin: u64) -> Self {
        Self {
            nodos: vec![
                Nodo {
                    t: inicio,
                    s: inicio,
                },
                Nodo { t: fin, s: fin },
            ],
        }
    }

    /// Rampa lineal de velocidad constante: la secuencia [t0,t1) recorre la
    /// fuente [s0,s1). Es la deformación métrica más simple (doctrina §5.5).
    pub fn rampa(
        t0: u64,
        t1: u64,
        s0: u64,
        s1: u64,
        limites: LimitesVelocidad,
    ) -> Result<Self, ErrorTau> {
        Self::nuevo(vec![Nodo { t: t0, s: s0 }, Nodo { t: t1, s: s1 }], limites)
    }

    pub fn nodos(&self) -> &[Nodo] {
        &self.nodos
    }
    pub fn dominio(&self) -> (u64, u64) {
        (self.nodos[0].t, self.nodos[self.nodos.len() - 1].t)
    }
    /// Tiempo propio total: fuente realmente recorrida, exacto.
    pub fn tiempo_propio_total(&self) -> u64 {
        self.nodos[self.nodos.len() - 1].s - self.nodos[0].s
    }
    pub fn duracion_secuencia(&self) -> u64 {
        self.nodos[self.nodos.len() - 1].t - self.nodos[0].t
    }

    fn tramo(&self, t: u64) -> Result<usize, ErrorTau> {
        let (a, b) = self.dominio();
        if t < a || t > b {
            return Err(ErrorTau::FueraDeRango);
        }
        Ok(self
            .nodos
            .partition_point(|n| n.t <= t)
            .saturating_sub(1)
            .min(self.nodos.len() - 2))
    }

    /// τ(t) exacto como racional.
    pub fn tau(&self, t: u64) -> Result<Racional, ErrorTau> {
        let i = self.tramo(t)?;
        let (a, b) = (self.nodos[i], self.nodos[i + 1]);
        // s = a.s + (t-a.t)·(b.s-a.s)/(b.t-a.t), todo en i128 exacto.
        let num = a.s as i128 * (b.t - a.t) as i128 + (t - a.t) as i128 * (b.s - a.s) as i128;
        Ok(Racional::nuevo(num, (b.t - a.t) as i128))
    }

    /// Velocidad local ds/dt del tramo que contiene t, racional exacta.
    pub fn velocidad(&self, t: u64) -> Result<Racional, ErrorTau> {
        let i = self.tramo(t)?;
        let (a, b) = (self.nodos[i], self.nodos[i + 1]);
        Ok(Racional::nuevo((b.s - a.s) as i128, (b.t - a.t) as i128))
    }

    /// Inversa exacta: intercambia marcos. τ⁻¹∘τ = identidad en los nodos.
    pub fn inversa(&self) -> Self {
        Self {
            nodos: self.nodos.iter().map(|n| Nodo { t: n.s, s: n.t }).collect(),
        }
    }

    /// Composición τ2∘τ1: aplicar τ1 y después τ2. Los nodos resultantes
    /// son los de τ1 más las preimágenes de los nodos de τ2, redondeadas a
    /// muestra entera en la frontera declarada (error ≤ 1 muestra, medido
    /// por la métrica de ida y vuelta).
    pub fn componer(&self, despues: &Self, limites: LimitesVelocidad) -> Result<Self, ErrorTau> {
        let mut nodos: Vec<Nodo> = Vec::new();
        for n in &self.nodos {
            let s = despues.tau(n.s)?.redondear();
            nodos.push(Nodo {
                t: n.t,
                s: s as u64,
            });
        }
        let inv = self.inversa();
        for n in &despues.nodos {
            if n.t > self.nodos[0].s && n.t < self.nodos[self.nodos.len() - 1].s {
                let t = inv.tau(n.t)?.redondear() as u64;
                nodos.push(Nodo { t, s: n.s });
            }
        }
        nodos.sort_by_key(|n| n.t);
        nodos.dedup_by_key(|n| n.t);
        // La composición de mapas válidos puede violar límites combinados:
        // se valida y se declara, no se recorta en silencio.
        Self::nuevo(nodos, limites)
    }
}

/// Inversa de la capa: el mapa que había antes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversaTau {
    pub mapa_previo: Option<MapaTau>,
}

/// Envuelve un mapa como capa con su métrica: error máximo de ida y vuelta
/// τ⁻¹(τ(t))−t sobre los nodos (0 exacto por construcción; se mide igual).
pub fn como_capa(mapa: MapaTau, mapa_previo: Option<MapaTau>) -> Capa<MapaTau, InversaTau> {
    let inv = mapa.inversa();
    let error = mapa
        .nodos()
        .iter()
        .map(|n| {
            let s = mapa.tau(n.t).map(|r| r.redondear()).unwrap_or(0);
            let vuelta = inv.tau(s as u64).map(|r| r.redondear()).unwrap_or(0);
            (vuelta - n.t as i128).unsigned_abs() as f64
        })
        .fold(0.0, f64::max);
    Capa {
        corriente: CorrienteId::TiempoPropio,
        explicacion: format!(
            "τ con {} nodos: {:.2} s de secuencia recorren {:.2} s de fuente; error de ida y vuelta {error} muestras",
            mapa.nodos().len(),
            mapa.duracion_secuencia() as f64 / 48_000.0,
            mapa.tiempo_propio_total() as f64 / 48_000.0
        ),
        metrica: error,
        datos: mapa,
        inversa: InversaTau { mapa_previo },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tau_exacto_e_inversa() {
        // Cámara lenta 0,5× durante 2 s de secuencia = 1 s de fuente.
        let m = MapaTau::rampa(0, 96_000, 0, 48_000, LimitesVelocidad::default()).unwrap();
        assert_eq!(m.tau(48_000).unwrap(), Racional::nuevo(24_000, 1));
        assert_eq!(m.velocidad(10).unwrap(), Racional::nuevo(1, 2));
        assert_eq!(m.tiempo_propio_total(), 48_000);
        let inv = m.inversa();
        assert_eq!(inv.tau(24_000).unwrap(), Racional::nuevo(48_000, 1));
        assert_eq!(como_capa(m, None).metrica, 0.0);
    }

    #[test]
    fn monotonía_y_limites_se_declaran() {
        let l = LimitesVelocidad::default();
        assert_eq!(
            MapaTau::nuevo(vec![Nodo { t: 0, s: 0 }, Nodo { t: 10, s: 0 }], l),
            Err(ErrorTau::NoMonotono)
        );
        // 10× supera el límite declarado de 4×.
        assert_eq!(
            MapaTau::rampa(0, 48_000, 0, 480_000, l),
            Err(ErrorTau::VelocidadFueraDeLimites)
        );
        assert_eq!(
            MapaTau::identidad(0, 100).tau(200),
            Err(ErrorTau::FueraDeRango)
        );
    }

    #[test]
    fn composicion_conserva_nodos() {
        let l = LimitesVelocidad::default();
        let lenta = MapaTau::rampa(0, 96_000, 0, 48_000, l).unwrap();
        let rapida = MapaTau::rampa(0, 48_000, 0, 96_000, l).unwrap();
        let id = lenta.componer(&rapida, l).unwrap();
        assert_eq!(id.tau(96_000).unwrap(), Racional::nuevo(96_000, 1));
        assert_eq!(id.tau(48_000).unwrap(), Racional::nuevo(48_000, 1));
    }
}
