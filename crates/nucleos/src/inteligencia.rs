//! Núcleo 5 — inteligencia sin IA: programación dinámica de Bellman,
//! correlación cruzada, flujo espectral/transitorios y Kalman. Nada de
//! modelos ni pesos aprendidos: óptimos exactos de costes declarados y
//! estadística clásica reproducible.

/// DP de Bellman (Viterbi): camino de coste mínimo sobre `tiempo × estados`.
/// `emision[t][s]` coste de estar en `s` en `t`; `transicion[a][b]` coste de
/// pasar de `a` a `b`; `inicial[s]` coste de arranque. Devuelve el camino
/// óptimo y su coste total. Empates: gana el estado de menor índice
/// (determinista). Coste O(T·S²).
pub fn bellman_dp(
    emision: &[Vec<f64>],
    transicion: &[Vec<f64>],
    inicial: &[f64],
) -> Option<(Vec<usize>, f64)> {
    let estados = inicial.len();
    if estados == 0
        || emision.is_empty()
        || transicion.len() != estados
        || transicion.iter().any(|f| f.len() != estados)
        || emision.iter().any(|f| f.len() != estados)
    {
        return None;
    }
    let mut coste: Vec<f64> = (0..estados).map(|s| inicial[s] + emision[0][s]).collect();
    let mut retro: Vec<Vec<usize>> = Vec::with_capacity(emision.len());
    retro.push((0..estados).collect());
    for emision_t in &emision[1..] {
        let mut nuevo = vec![f64::INFINITY; estados];
        let mut origen = vec![0usize; estados];
        for b in 0..estados {
            for a in 0..estados {
                let c = coste[a] + transicion[a][b];
                if c < nuevo[b] {
                    nuevo[b] = c;
                    origen[b] = a;
                }
            }
            nuevo[b] += emision_t[b];
        }
        coste = nuevo;
        retro.push(origen);
    }
    let (mut estado, total) = coste
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(b.1))
        .map(|(s, &c)| (s, c))?;
    let mut camino = vec![0usize; emision.len()];
    for t in (0..emision.len()).rev() {
        camino[t] = estado;
        estado = retro[t][estado];
    }
    Some((camino, total))
}

/// Correlación cruzada normalizada (Pearson por desplazamiento) entre `a` y
/// `b` para desplazamientos en `[-max, max]`: el desplazamiento `d` compara
/// `a[i]` con `b[i+d]` sobre el solape. Devuelve (d, r) con r en [-1, 1];
/// solape < 8 muestras o varianza cero → r = 0 declarado.
pub fn correlacion_cruzada(a: &[f32], b: &[f32], max_desplazamiento: usize) -> Vec<(i64, f64)> {
    let max = max_desplazamiento as i64;
    (-max..=max)
        .map(|d| {
            let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) =
                (0usize, 0f64, 0f64, 0f64, 0f64, 0f64);
            for (i, &va) in a.iter().enumerate() {
                let j = i as i64 + d;
                if j < 0 || j as usize >= b.len() {
                    continue;
                }
                let (va, vb) = (va as f64, b[j as usize] as f64);
                n += 1;
                sa += va;
                sb += vb;
                saa += va * va;
                sbb += vb * vb;
                sab += va * vb;
            }
            if n < 8 {
                return (d, 0.0);
            }
            let n = n as f64;
            let cov = sab - sa * sb / n;
            let var = (saa - sa * sa / n) * (sbb - sb * sb / n);
            (
                d,
                if var > 0.0 {
                    (cov / var.sqrt()).clamp(-1.0, 1.0)
                } else {
                    0.0
                },
            )
        })
        .collect()
}

/// Mejor desplazamiento con refinamiento parabólico submuestra sobre la
/// correlación: devuelve (desplazamiento fraccionario, r del pico).
pub fn mejor_desplazamiento(a: &[f32], b: &[f32], max_desplazamiento: usize) -> (f64, f64) {
    let curva = correlacion_cruzada(a, b, max_desplazamiento);
    let pico = curva
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.1.total_cmp(&y.1.1))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let (d, r) = curva[pico];
    if pico == 0 || pico + 1 >= curva.len() {
        return (d as f64, r);
    }
    let (rm, rp) = (curva[pico - 1].1, curva[pico + 1].1);
    let denominador = rm - 2.0 * r + rp;
    let fraccion = if denominador.abs() > 1e-12 {
        (0.5 * (rm - rp) / denominador).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    (d as f64 + fraccion, r)
}

/// Flujo espectral: suma por trama de incrementos positivos de log-magnitud
/// (la función de onset clásica). Primera trama = 0. `magnitudes[t][k]`.
pub fn flujo_espectral(magnitudes: &[Vec<f32>]) -> Vec<f32> {
    let mut flujo = Vec::with_capacity(magnitudes.len());
    let mut previo: Option<Vec<f32>> = None;
    for trama in magnitudes {
        let log: Vec<f32> = trama.iter().map(|m| (1.0 + m.abs()).ln()).collect();
        flujo.push(match &previo {
            None => 0.0,
            Some(p) => log
                .iter()
                .zip(p.iter().chain(std::iter::repeat(&0.0)))
                .map(|(a, b)| (a - b).max(0.0))
                .sum(),
        });
        previo = Some(log);
    }
    flujo
}

/// Transitorios: picos locales del flujo que superan `factor` veces la
/// mediana móvil (±`ventana` tramas) más un suelo absoluto. Devuelve
/// índices de trama, con distancia mínima de `ventana` entre aceptados
/// (gana el pico mayor).
pub fn transitorios(flujo: &[f32], ventana: usize, factor: f32) -> Vec<usize> {
    let mut candidatos: Vec<usize> = (1..flujo.len().saturating_sub(1))
        .filter(|&i| flujo[i] >= flujo[i - 1] && flujo[i] >= flujo[i + 1] && flujo[i] > 0.0)
        .filter(|&i| {
            let desde = i.saturating_sub(ventana);
            let hasta = (i + ventana + 1).min(flujo.len());
            let mut entorno: Vec<f32> = flujo[desde..hasta].to_vec();
            entorno.sort_by(f32::total_cmp);
            let mediana = entorno[entorno.len() / 2];
            flujo[i] > factor * mediana + 1e-6
        })
        .collect();
    candidatos.sort_by(|&a, &b| flujo[b].total_cmp(&flujo[a]));
    let mut aceptados: Vec<usize> = Vec::new();
    for c in candidatos {
        if aceptados.iter().all(|&a| a.abs_diff(c) > ventana) {
            aceptados.push(c);
        }
    }
    aceptados.sort_unstable();
    aceptados
}

/// Kalman de velocidad constante 1D: estado [posición, velocidad],
/// covarianza 2×2, ruido de proceso `q` (densidad espectral de aceleración)
/// y de medida `r`. Determinista f64.
#[derive(Clone, Debug)]
pub struct KalmanVelocidadConstante {
    estado: [f64; 2],
    covarianza: [[f64; 2]; 2],
    q: f64,
    r: f64,
}

impl KalmanVelocidadConstante {
    pub fn nuevo(posicion: f64, velocidad: f64, q: f64, r: f64) -> Self {
        Self {
            estado: [posicion, velocidad],
            covarianza: [[1.0, 0.0], [0.0, 1.0]],
            q,
            r,
        }
    }
    pub fn posicion(&self) -> f64 {
        self.estado[0]
    }
    pub fn velocidad(&self) -> f64 {
        self.estado[1]
    }
    /// Predice `dt` adelante sin medida (extrapolación con incertidumbre
    /// creciente declarada en la covarianza).
    pub fn predecir(&mut self, dt: f64) {
        self.estado[0] += self.estado[1] * dt;
        // P = F·P·Fᵀ + Q, F = [[1, dt], [0, 1]],
        // Q = q·[[dt⁴/4, dt³/2], [dt³/2, dt²]] (aceleración blanca).
        let [[p00, p01], [p10, p11]] = self.covarianza;
        let (dt2, dt3, dt4) = (dt * dt, dt * dt * dt, dt * dt * dt * dt);
        self.covarianza = [
            [
                p00 + dt * (p10 + p01) + dt2 * p11 + self.q * dt4 / 4.0,
                p01 + dt * p11 + self.q * dt3 / 2.0,
            ],
            [p10 + dt * p11 + self.q * dt3 / 2.0, p11 + self.q * dt2],
        ];
    }
    /// Actualiza con una medida de posición; devuelve la innovación
    /// (medida − predicción), la señal de abstención de los llamadores.
    pub fn actualizar(&mut self, medida: f64) -> f64 {
        let innovacion = medida - self.estado[0];
        let s = self.covarianza[0][0] + self.r;
        let k = [self.covarianza[0][0] / s, self.covarianza[1][0] / s];
        self.estado[0] += k[0] * innovacion;
        self.estado[1] += k[1] * innovacion;
        let [[p00, p01], [p10, p11]] = self.covarianza;
        self.covarianza = [
            [(1.0 - k[0]) * p00, (1.0 - k[0]) * p01],
            [p10 - k[1] * p00, p11 - k[1] * p01],
        ];
        innovacion
    }
    /// Desviación típica de la posición estimada.
    pub fn incertidumbre(&self) -> f64 {
        self.covarianza[0][0].max(0.0).sqrt()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn bellman_camino_optimo_conocido() {
        // Dos estados; emisión favorece alternar, transición penaliza cambiar.
        let emision = vec![
            vec![0.0, 5.0],
            vec![5.0, 0.0],
            vec![0.0, 5.0],
            vec![5.0, 0.0],
        ];
        let transicion = vec![vec![0.0, 1.0], vec![1.0, 0.0]];
        let (camino, coste) = bellman_dp(&emision, &transicion, &[0.0, 0.0]).unwrap();
        assert_eq!(camino, vec![0, 1, 0, 1]);
        assert_eq!(coste, 3.0);
        // Transición cara (10): quedarse en 0 cuesta 0+5+0+5=10 < alternar 30.
        let cara = vec![vec![0.0, 10.0], vec![10.0, 0.0]];
        let (camino, coste) = bellman_dp(&emision, &cara, &[0.0, 0.0]).unwrap();
        assert_eq!(camino, vec![0, 0, 0, 0]);
        assert_eq!(coste, 10.0);
        assert!(bellman_dp(&[], &transicion, &[0.0]).is_none());
    }

    #[test]
    fn correlacion_recupera_desplazamiento() {
        let mut semilla = 12345u32;
        let ruido: Vec<f32> = (0..2000)
            .map(|_| {
                semilla ^= semilla << 13;
                semilla ^= semilla >> 17;
                semilla ^= semilla << 5;
                semilla as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        // b = a retardada 37: b[i+37] = a[i] → desplazamiento +37.
        let mut b = vec![0.0f32; 37];
        b.extend_from_slice(&ruido);
        let (d, r) = mejor_desplazamiento(&ruido, &b, 100);
        assert!((d - 37.0).abs() < 0.5, "d={d}");
        assert!(r > 0.99, "r={r}");
        // Anticorrelación: r = -1 en d=0.
        let neg: Vec<f32> = ruido.iter().map(|v| -v).collect();
        let curva = correlacion_cruzada(&ruido, &neg, 2);
        assert!((curva[2].1 + 1.0).abs() < 1e-6);
    }

    #[test]
    fn flujo_y_transitorios() {
        // Magnitud constante con dos ataques en las tramas 10 y 30.
        let magnitudes: Vec<Vec<f32>> = (0..50)
            .map(|t| {
                let nivel = if t == 10 || t == 30 { 10.0 } else { 0.1 };
                vec![nivel; 16]
            })
            .collect();
        let flujo = flujo_espectral(&magnitudes);
        assert_eq!(flujo[0], 0.0);
        assert!(flujo[10] > 10.0 && flujo[30] > 10.0);
        assert_eq!(transitorios(&flujo, 5, 3.0), vec![10, 30]);
    }

    #[test]
    fn kalman_sigue_rampa_y_extrapola() {
        let mut k = KalmanVelocidadConstante::nuevo(0.0, 0.0, 0.01, 0.001);
        for t in 1..=100 {
            k.predecir(1.0);
            k.actualizar(2.0 * t as f64); // velocidad verdadera 2
        }
        assert!((k.posicion() - 200.0).abs() < 0.5, "pos={}", k.posicion());
        assert!((k.velocidad() - 2.0).abs() < 0.05, "vel={}", k.velocidad());
        let antes = k.incertidumbre();
        k.predecir(10.0);
        assert!((k.posicion() - 220.0).abs() < 1.0);
        assert!(
            k.incertidumbre() > antes,
            "la incertidumbre crece sin medida"
        );
    }
}

/// Optimización multiobjetivo de corrientes: frente de Pareto de puntos
/// con objetivos a minimizar (calidad, coste, latencia…). Devuelve los
/// índices no dominados: ningún otro punto es mejor o igual en todo y
/// estrictamente mejor en algo. La elección final entre el frente es del
/// editor o de las preferencias locales, no de un peso oculto.
pub fn frente_pareto(puntos: &[Vec<f64>]) -> Vec<usize> {
    let domina = |a: &[f64], b: &[f64]| {
        a.iter().zip(b).all(|(x, y)| x <= y) && a.iter().zip(b).any(|(x, y)| x < y)
    };
    (0..puntos.len())
        .filter(|&i| !(0..puntos.len()).any(|j| j != i && domina(&puntos[j], &puntos[i])))
        .collect()
}

/// Escalarización ponderada explícita (cuando el editor sí declara pesos):
/// índice del punto de menor suma ponderada, pesos normalizados por el
/// llamador. Empates: menor índice.
pub fn mejor_ponderado(puntos: &[Vec<f64>], pesos: &[f64]) -> Option<usize> {
    puntos
        .iter()
        .enumerate()
        .min_by(|a, b| {
            let coste = |p: &[f64]| p.iter().zip(pesos).map(|(x, w)| x * w).sum::<f64>();
            coste(a.1).total_cmp(&coste(b.1))
        })
        .map(|(i, _)| i)
}

/// Aprendizaje local de preferencias sin IA: conteo de elecciones del
/// editor con decaimiento exponencial y suavizado de Laplace. Vive en el
/// equipo, es inspeccionable (son conteos, no pesos de una red) y se puede
/// borrar. Probabilidad estimada de elegir cada opción.
#[derive(Clone, Debug)]
pub struct PreferenciasLocales {
    conteos: Vec<f64>,
    decaimiento: f64,
}

impl PreferenciasLocales {
    pub fn nuevas(opciones: usize, decaimiento: f64) -> Self {
        Self {
            conteos: vec![0.0; opciones],
            decaimiento: decaimiento.clamp(0.0, 1.0),
        }
    }
    /// Registra una elección: decae la historia y suma 1 a la elegida.
    pub fn registrar(&mut self, elegida: usize) {
        for c in &mut self.conteos {
            *c *= self.decaimiento;
        }
        if let Some(c) = self.conteos.get_mut(elegida) {
            *c += 1.0;
        }
    }
    /// Probabilidades con suavizado de Laplace (α=1): sin historia, uniforme.
    pub fn probabilidades(&self) -> Vec<f64> {
        let total: f64 = self.conteos.iter().sum::<f64>() + self.conteos.len() as f64;
        self.conteos.iter().map(|c| (c + 1.0) / total).collect()
    }
    /// Opción más probable según la historia local.
    pub fn preferida(&self) -> Option<usize> {
        self.conteos
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
    }
    pub fn conteos(&self) -> &[f64] {
        &self.conteos
    }
}

#[cfg(test)]
mod pruebas_arquitectura {
    use super::*;

    #[test]
    fn pareto_y_ponderado() {
        // (coste, error): 0 y 3 dominados por 1 y 2 respectivamente… 3=(5,5)
        // dominado por todos; 0=(1,10), 1=(2,4), 2=(4,2) son el frente.
        let puntos = vec![
            vec![1.0, 10.0],
            vec![2.0, 4.0],
            vec![4.0, 2.0],
            vec![5.0, 5.0],
        ];
        assert_eq!(frente_pareto(&puntos), vec![0, 1, 2]);
        assert_eq!(mejor_ponderado(&puntos, &[1.0, 0.0]), Some(0));
        assert_eq!(mejor_ponderado(&puntos, &[0.0, 1.0]), Some(2));
        assert_eq!(mejor_ponderado(&puntos, &[0.5, 0.5]), Some(1));
    }

    #[test]
    fn preferencias_locales_sin_ia() {
        let mut p = PreferenciasLocales::nuevas(3, 0.9);
        assert!(
            p.probabilidades()
                .iter()
                .all(|&v| (v - 1.0 / 3.0).abs() < 1e-12)
        );
        for _ in 0..10 {
            p.registrar(1);
        }
        assert_eq!(p.preferida(), Some(1));
        assert!(p.probabilidades()[1] > 0.6);
        // El decaimiento permite cambiar de gusto: elecciones recientes mandan.
        for _ in 0..30 {
            p.registrar(2);
        }
        assert_eq!(p.preferida(), Some(2));
        let suma: f64 = p.probabilidades().iter().sum();
        assert!((suma - 1.0).abs() < 1e-12);
    }
}
