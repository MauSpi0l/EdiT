//! Predicción determinista de trayectoria para tracking (sin IA).
//!
//! Filtro de Kalman de velocidad constante con aceleración estimada
//! por diferencias, todo aritmética f64 reproducible: mismas
//! observaciones → misma predicción, bit a bit. La predicción lleva
//! confianza derivada de la innovación (residuo observación−predicho)
//! y se abstiene declarada cuando la innovación supera el umbral o
//! la oclusión se alarga: retiene la última posición aceptada y lo
//! dice, nunca inventa trayectoria.
//!
//! Sirve a máscaras que siguen, elementos que se meten siguiendo al
//! sujeto y estilos animados anclados a la trayectoria predicha.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observacion {
    pub cuadro: u64,
    pub centro: [f64; 2],
    /// Escala relativa del sujeto (1 = tamaño al marcar).
    pub escala: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Prediccion {
    pub cuadro: u64,
    pub centro: [f64; 2],
    pub escala: f64,
    /// 0..=1, derivada de innovación y cuadros sin observar.
    pub confianza: f64,
    /// true si es extrapolación sin observación en ese cuadro.
    pub extrapolada: bool,
}

#[derive(Clone, Debug)]
pub struct Predictor {
    // Estado por eje: [posición, velocidad, aceleración].
    estado: [[f64; 3]; 2],
    escala: f64,
    velocidad_escala: f64,
    ultimo_cuadro: u64,
    innovacion_ewma: f64,
    observaciones: u64,
    /// Umbral de innovación (fracción del cuadro) para abstenerse.
    pub umbral: f64,
    /// Cuadros máximos de extrapolación antes de abstenerse.
    pub max_extrapolacion: u64,
}

impl Predictor {
    pub fn new(primera: Observacion) -> Self {
        Self {
            estado: [[primera.centro[0], 0.0, 0.0], [primera.centro[1], 0.0, 0.0]],
            escala: primera.escala,
            velocidad_escala: 0.0,
            ultimo_cuadro: primera.cuadro,
            innovacion_ewma: 0.0,
            observaciones: 1,
            umbral: 0.08,
            max_extrapolacion: 24,
        }
    }

    fn propagar(&self, dt: f64) -> ([[f64; 3]; 2], f64) {
        let mut estado = self.estado;
        for eje in &mut estado {
            eje[0] += eje[1] * dt + 0.5 * eje[2] * dt * dt;
            eje[1] += eje[2] * dt;
        }
        (estado, self.escala + self.velocidad_escala * dt)
    }

    /// Incorpora una observación medida. Si la innovación supera el
    /// umbral (salto imposible: oclusión u objeto equivocado), se
    /// abstiene con motivo y el estado no se contamina.
    pub fn observar(&mut self, obs: Observacion) -> Result<Prediccion, String> {
        if obs.cuadro <= self.ultimo_cuadro {
            return Err("observación fuera de orden temporal".into());
        }
        if !obs.centro.iter().all(|v| v.is_finite()) || !(0.05..=20.0).contains(&obs.escala) {
            return Err("observación fuera de cotas".into());
        }
        let dt = (obs.cuadro - self.ultimo_cuadro) as f64;
        let (predicho, escala_predicha) = self.propagar(dt);
        let innovacion = ((obs.centro[0] - predicho[0][0]).powi(2)
            + (obs.centro[1] - predicho[1][0]).powi(2))
        .sqrt();
        // El umbral crece con dt: tras oclusión corta se acepta más.
        if innovacion > self.umbral * dt.sqrt() && self.observaciones >= 3 {
            return Err(format!(
                "innovación {innovacion:.3} sobre el umbral: posible oclusión, se retiene la trayectoria"
            ));
        }
        // Ganancias fijas deterministas (α-β-γ): posición sigue a la
        // medición, velocidad/aceleración aprenden del residuo.
        let (alfa, beta, gamma) = (0.85, 0.45, 0.12);
        for eje in 0..2 {
            let residuo = obs.centro[eje] - predicho[eje][0];
            self.estado[eje][0] = predicho[eje][0] + alfa * residuo;
            self.estado[eje][1] = predicho[eje][1] + beta * residuo / dt;
            self.estado[eje][2] = predicho[eje][2] + gamma * residuo / (dt * dt);
            // Aceleración acotada: sin explosión en trayectorias ruidosas.
            self.estado[eje][2] = self.estado[eje][2].clamp(-0.01, 0.01);
        }
        let residuo_escala = obs.escala - escala_predicha;
        self.escala = (escala_predicha + alfa * residuo_escala).clamp(0.05, 20.0);
        self.velocidad_escala += beta * residuo_escala / dt;
        self.innovacion_ewma = self.innovacion_ewma * 0.8 + innovacion * 0.2;
        self.ultimo_cuadro = obs.cuadro;
        self.observaciones += 1;
        Ok(self.prediccion_en(obs.cuadro, false))
    }

    fn prediccion_en(&self, cuadro: u64, extrapolada: bool) -> Prediccion {
        let dt = cuadro.saturating_sub(self.ultimo_cuadro) as f64;
        let (estado, escala) = if extrapolada {
            self.propagar(dt)
        } else {
            (self.estado, self.escala)
        };
        let confianza = (1.0 / (1.0 + self.innovacion_ewma * 40.0))
            * (-dt / (self.max_extrapolacion as f64)).exp();
        Prediccion {
            cuadro,
            centro: [estado[0][0], estado[1][0]],
            escala: escala.clamp(0.05, 20.0),
            confianza: confianza.clamp(0.0, 1.0),
            extrapolada,
        }
    }

    /// Predice un cuadro futuro (oclusión, elemento que sigue,
    /// estilo anclado). Más allá del máximo, abstención declarada.
    pub fn predecir(&self, cuadro: u64) -> Result<Prediccion, String> {
        if cuadro < self.ultimo_cuadro {
            return Err("predicción hacia el pasado: usa las observaciones".into());
        }
        let dt = cuadro - self.ultimo_cuadro;
        if dt > self.max_extrapolacion {
            return Err(format!(
                "extrapolación de {dt} cuadros sobre el máximo {}: se retiene la última posición",
                self.max_extrapolacion
            ));
        }
        Ok(self.prediccion_en(cuadro, dt > 0))
    }

    pub fn ultimo_cuadro(&self) -> u64 {
        self.ultimo_cuadro
    }
}

/// Elemento que sigue la trayectoria: desplazamiento y escala
/// relativos al sujeto, evaluados por cuadro con la confianza de
/// la predicción (si la predicción se abstiene, el elemento se
/// retiene y el motivo viaja con el resultado).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seguidor {
    pub desplazamiento: [f64; 2],
    pub escala_relativa: f64,
}
impl Seguidor {
    pub fn en(&self, prediccion: &Prediccion) -> ([f64; 2], f64) {
        (
            [
                prediccion.centro[0] + self.desplazamiento[0] * prediccion.escala,
                prediccion.centro[1] + self.desplazamiento[1] * prediccion.escala,
            ],
            self.escala_relativa * prediccion.escala,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(cuadro: u64, x: f64, y: f64) -> Observacion {
        Observacion {
            cuadro,
            centro: [x, y],
            escala: 1.0,
        }
    }

    #[test]
    fn sigue_velocidad_constante_y_predice_oclusiones() {
        let mut p = Predictor::new(obs(0, 0.1, 0.5));
        for f in 1..=20u64 {
            p.observar(obs(f, 0.1 + 0.01 * f as f64, 0.5)).unwrap();
        }
        // Oclusión de 10 cuadros: la predicción continúa la recta.
        let pred = p.predecir(30).unwrap();
        assert!(pred.extrapolada);
        assert!((pred.centro[0] - 0.4).abs() < 0.01, "{:?}", pred.centro);
        assert!(pred.confianza > 0.3 && pred.confianza < 1.0);
    }

    #[test]
    fn aceleracion_se_aprende_sin_explotar() {
        let mut p = Predictor::new(obs(0, 0.0, 0.0));
        for f in 1..=30u64 {
            let t = f as f64;
            p.observar(obs(f, 0.0005 * t * t, 0.0)).unwrap();
        }
        let pred = p.predecir(35).unwrap();
        let esperado = 0.0005 * 35.0f64.powi(2);
        assert!(
            (pred.centro[0] - esperado).abs() < 0.05,
            "{} vs {esperado}",
            pred.centro[0]
        );
    }

    #[test]
    fn salto_imposible_se_abstiene_sin_contaminar() {
        let mut p = Predictor::new(obs(0, 0.5, 0.5));
        for f in 1..=10u64 {
            p.observar(obs(f, 0.5, 0.5)).unwrap();
        }
        let err = p.observar(obs(11, 0.95, 0.05)).unwrap_err();
        assert!(err.contains("oclusión"));
        // El estado sigue en el sujeto real.
        let pred = p.predecir(11).unwrap();
        assert!((pred.centro[0] - 0.5).abs() < 0.01);
    }

    #[test]
    fn extrapolacion_larga_se_abstiene_declarada() {
        let p = Predictor::new(obs(0, 0.5, 0.5));
        assert!(p.predecir(100).unwrap_err().contains("máximo"));
    }

    #[test]
    fn seguidor_mete_elemento_sobre_la_trayectoria() {
        let mut p = Predictor::new(obs(0, 0.2, 0.8));
        for f in 1..=10u64 {
            p.observar(Observacion {
                cuadro: f,
                centro: [0.2 + 0.02 * f as f64, 0.8],
                escala: 1.0 + 0.01 * f as f64,
            })
            .unwrap();
        }
        let seguidor = Seguidor {
            desplazamiento: [0.0, -0.1],
            escala_relativa: 0.5,
        };
        let (centro, escala) = seguidor.en(&p.predecir(12).unwrap());
        assert!(centro[0] > 0.4 && centro[1] < 0.8);
        assert!(escala > 0.5);
    }

    #[test]
    fn determinista_mismas_observaciones_misma_prediccion() {
        let correr = || {
            let mut p = Predictor::new(obs(0, 0.1, 0.2));
            for f in 1..=15u64 {
                p.observar(obs(f, 0.1 + 0.005 * f as f64, 0.2 + 0.002 * f as f64))
                    .unwrap();
            }
            p.predecir(20).unwrap()
        };
        assert_eq!(correr(), correr());
    }
}
