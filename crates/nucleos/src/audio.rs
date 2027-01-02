//! Núcleo 2 — audio: FFT Cooley-Tukey, STFT/ISTFT, FIR/IIR, Wiener,
//! convolución particionada y phase vocoder. Muestras FP32, espectro como
//! pares (re, im). Sin normalizar en la directa (convención clásica); la
//! inversa divide por n, así `inversa(directa(x)) == x`.

/// Complejo como (real, imaginario).
pub type Complejo = (f32, f32);

/// FFT radix-2 Cooley-Tukey iterativa con twiddles precalculados en f64.
/// Es la única FFT del producto: `douno-audio-analysis` la re-exporta.
pub struct Fft {
    n: usize,
    invertido: Vec<usize>,
    twiddles: Vec<Complejo>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(
            n >= 2 && n.is_power_of_two(),
            "FFT radix-2: n potencia de 2"
        );
        let bits = n.trailing_zeros();
        let invertido = (0..n)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        let twiddles = (0..n / 2)
            .map(|k| {
                let a = -std::f64::consts::TAU * k as f64 / n as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .collect();
        Self {
            n,
            invertido,
            twiddles,
        }
    }

    pub fn tamano(&self) -> usize {
        self.n
    }

    /// Transformada directa, sin normalizar.
    pub fn forward(&self, x: &mut [Complejo]) {
        assert_eq!(x.len(), self.n);
        for i in 0..self.n {
            let j = self.invertido[i];
            if j > i {
                x.swap(i, j);
            }
        }
        let mut ancho = 2;
        while ancho <= self.n {
            let mitad = ancho / 2;
            let paso = self.n / ancho;
            for bloque in x.chunks_exact_mut(ancho) {
                for j in 0..mitad {
                    let (a, b) = bloque[j];
                    let (c, d) = bloque[j + mitad];
                    let (wr, wi) = self.twiddles[j * paso];
                    let (tr, ti) = (c * wr - d * wi, c * wi + d * wr);
                    bloque[j] = (a + tr, b + ti);
                    bloque[j + mitad] = (a - tr, b - ti);
                }
            }
            if ancho == self.n {
                break;
            }
            ancho *= 2;
        }
    }

    /// Inversa normalizada (divide por n) vía conjugación.
    pub fn inversa(&self, x: &mut [Complejo]) {
        for v in x.iter_mut() {
            v.1 = -v.1;
        }
        self.forward(x);
        let escala = 1.0 / self.n as f32;
        for v in x.iter_mut() {
            *v = (v.0 * escala, -v.1 * escala);
        }
    }
}

/// Ventana Hann periódica (denominador n): con salto n/4 suma constante.
pub fn ventana_hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// STFT: tramas de `ventana` muestras con salto `salto`, Hann periódica,
/// espectro completo (ventana bins). La señal se rellena con ceros al final
/// para cubrir la última trama parcial.
pub fn stft(x: &[f32], ventana: usize, salto: usize) -> Vec<Vec<Complejo>> {
    assert!(ventana >= 2 && ventana.is_power_of_two() && salto >= 1);
    let fft = Fft::new(ventana);
    let w = ventana_hann(ventana);
    let tramas = if x.is_empty() {
        0
    } else {
        (x.len() - 1) / salto + 1
    };
    (0..tramas)
        .map(|t| {
            let mut buf: Vec<Complejo> = (0..ventana)
                .map(|i| {
                    let s = x.get(t * salto + i).copied().unwrap_or(0.0);
                    (s * w[i], 0.0)
                })
                .collect();
            fft.forward(&mut buf);
            buf
        })
        .collect()
}

/// ISTFT por overlap-add con normalización WOLA (divide por la suma de
/// ventanas al cuadrado); reconstruye `longitud` muestras. Con salto
/// ventana/4 y Hann, `istft(stft(x)) == x` salvo bordes de relleno.
pub fn istft(tramas: &[Vec<Complejo>], ventana: usize, salto: usize, longitud: usize) -> Vec<f32> {
    let fft = Fft::new(ventana);
    let w = ventana_hann(ventana);
    let total = if tramas.is_empty() {
        0
    } else {
        (tramas.len() - 1) * salto + ventana
    };
    let mut out = vec![0.0f32; total];
    let mut norma = vec![0.0f32; total];
    for (t, trama) in tramas.iter().enumerate() {
        let mut buf = trama.clone();
        fft.inversa(&mut buf);
        for i in 0..ventana {
            out[t * salto + i] += buf[i].0 * w[i];
            norma[t * salto + i] += w[i] * w[i];
        }
    }
    for i in 0..total {
        if norma[i] > 1e-8 {
            out[i] /= norma[i];
        }
    }
    out.truncate(longitud);
    out.resize(longitud, 0.0);
    out
}

/// Convolución FIR directa (forma transpuesta no necesaria a este tamaño),
/// salida de la misma longitud que `x`, historia cero antes del inicio.
pub fn fir(x: &[f32], coeficientes: &[f32]) -> Vec<f32> {
    (0..x.len())
        .map(|n| {
            coeficientes
                .iter()
                .enumerate()
                .filter(|(k, _)| *k <= n)
                .map(|(k, &c)| c * x[n - k])
                .sum()
        })
        .collect()
}

/// FIR paso bajo por sinc ventaneado (Blackman). `corte` en ciclos/muestra
/// (0..0.5); `tomas` impar. Ganancia DC normalizada a 1.
pub fn disenar_fir_paso_bajo(corte: f32, tomas: usize) -> Vec<f32> {
    assert!(tomas % 2 == 1 && corte > 0.0 && corte < 0.5);
    let m = (tomas - 1) as f32 / 2.0;
    let mut h: Vec<f32> = (0..tomas)
        .map(|i| {
            let t = i as f32 - m;
            let sinc = if t == 0.0 {
                2.0 * corte
            } else {
                (std::f32::consts::TAU * corte * t).sin() / (std::f32::consts::PI * t)
            };
            let fase = std::f32::consts::TAU * i as f32 / (tomas - 1) as f32;
            let blackman = 0.42 - 0.5 * fase.cos() + 0.08 * (2.0 * fase).cos();
            sinc * blackman
        })
        .collect();
    let suma: f32 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= suma);
    h
}

/// Biquad IIR (RBJ Audio EQ Cookbook), forma directa I, estado propio.
#[derive(Clone, Debug)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2], // a1, a2 (a0 normalizado a 1)
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn rbj(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: [
                (b[0] / a[0]) as f32,
                (b[1] / a[0]) as f32,
                (b[2] / a[0]) as f32,
            ],
            a: [(a[1] / a[0]) as f32, (a[2] / a[0]) as f32],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }
    /// Paso bajo Butterworth (Q = 1/√2) a `frecuencia` Hz, `muestreo` Hz.
    pub fn paso_bajo(frecuencia: f32, muestreo: f32) -> Self {
        let (cos, alfa) = Self::terminos(frecuencia, muestreo);
        Self::rbj(
            [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
            [1.0 + alfa, -2.0 * cos, 1.0 - alfa],
        )
    }
    /// Paso alto Butterworth (Q = 1/√2).
    pub fn paso_alto(frecuencia: f32, muestreo: f32) -> Self {
        let (cos, alfa) = Self::terminos(frecuencia, muestreo);
        Self::rbj(
            [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0],
            [1.0 + alfa, -2.0 * cos, 1.0 - alfa],
        )
    }
    fn terminos(frecuencia: f32, muestreo: f32) -> (f64, f64) {
        let w = std::f64::consts::TAU * frecuencia as f64 / muestreo as f64;
        (w.cos(), w.sin() / (2.0 * std::f64::consts::FRAC_1_SQRT_2))
    }
    pub fn procesar(&mut self, entrada: f32) -> f32 {
        let salida = self.b[0] * entrada + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [entrada, self.x[0]];
        self.y = [salida, self.y[0]];
        salida
    }
    pub fn procesar_bloque(&mut self, x: &[f32]) -> Vec<f32> {
        x.iter().map(|&v| self.procesar(v)).collect()
    }
}

/// Ganancia Wiener por bin: ξ = max(|X|²/|N|² − 1, 0) (SNR a priori por
/// sustracción), G = ξ/(1+ξ), con suelo `suelo` contra ruido musical.
pub fn ganancia_wiener(magnitud: f32, magnitud_ruido: f32, suelo: f32) -> f32 {
    if magnitud_ruido <= 0.0 {
        return 1.0;
    }
    let xi = ((magnitud / magnitud_ruido).powi(2) - 1.0).max(0.0);
    (xi / (1.0 + xi)).max(suelo.clamp(0.0, 1.0))
}

/// Aplica Wiener a tramas STFT con perfil de ruido por bin (magnitud media
/// estimada en silencio por el llamador).
pub fn wiener(tramas: &mut [Vec<Complejo>], ruido_por_bin: &[f32], suelo: f32) {
    for trama in tramas.iter_mut() {
        for (k, bin) in trama.iter_mut().enumerate() {
            let mag = bin.0.hypot(bin.1);
            let g = ganancia_wiener(mag, ruido_por_bin.get(k).copied().unwrap_or(0.0), suelo);
            *bin = (bin.0 * g, bin.1 * g);
        }
    }
}

/// Convolución particionada uniforme (overlap-add en frecuencia con línea
/// de retardo de espectros): respuesta `h` partida en bloques de
/// `tam_bloque`, FFT de 2·bloque. Latencia algorítmica = un bloque; coste
/// por bloque O(P·n log n /P) amortizado frente a O(|h|) de la directa —
/// es la ruta para reverbs/impulsos largos en tiempo real. Salida de
/// longitud `x.len() + h.len() - 1` (cola completa).
pub fn convolucion_particionada(x: &[f32], h: &[f32], tam_bloque: usize) -> Vec<f32> {
    assert!(tam_bloque >= 1 && tam_bloque.is_power_of_two());
    if x.is_empty() || h.is_empty() {
        return Vec::new();
    }
    let b = tam_bloque;
    let n = 2 * b;
    let fft = Fft::new(n);
    let particiones = h.len().div_ceil(b);
    // Espectros de cada partición de h, rellenos a 2b.
    let espectros_h: Vec<Vec<Complejo>> = (0..particiones)
        .map(|p| {
            let mut buf = vec![(0.0, 0.0); n];
            for (i, destino) in buf.iter_mut().take(b).enumerate() {
                if let Some(&v) = h.get(p * b + i) {
                    destino.0 = v;
                }
            }
            fft.forward(&mut buf);
            buf
        })
        .collect();
    let bloques = (x.len() + h.len() - 1).div_ceil(b);
    // Línea de retardo: espectros de bloques de entrada recientes.
    let mut fdl: Vec<Vec<Complejo>> = vec![vec![(0.0, 0.0); n]; particiones];
    let mut cola = vec![0.0f32; b];
    let mut out = Vec::with_capacity(bloques * b);
    for bloque in 0..bloques {
        let mut buf = vec![(0.0, 0.0); n];
        for (i, destino) in buf.iter_mut().take(b).enumerate() {
            if let Some(&v) = x.get(bloque * b + i) {
                destino.0 = v;
            }
        }
        fft.forward(&mut buf);
        fdl.rotate_right(1);
        fdl[0] = buf;
        let mut suma = vec![(0.0f32, 0.0f32); n];
        for p in 0..particiones {
            for k in 0..n {
                let (ar, ai) = fdl[p][k];
                let (br, bi) = espectros_h[p][k];
                suma[k].0 += ar * br - ai * bi;
                suma[k].1 += ar * bi + ai * br;
            }
        }
        fft.inversa(&mut suma);
        for i in 0..b {
            out.push(suma[i].0 + cola[i]);
            cola[i] = suma[b + i].0;
        }
    }
    out.truncate(x.len() + h.len() - 1);
    out
}

/// Phase vocoder (Laroche): estira la duración por `factor` (>1 más largo,
/// <1 más corto) sin cambiar el tono. STFT Hann ventana/salto dados; la
/// fase de síntesis avanza con la frecuencia verdadera estimada por bin.
pub fn estirar_fase(x: &[f32], factor: f32, ventana: usize, salto: usize) -> Vec<f32> {
    assert!(factor > 0.0 && factor.is_finite());
    let analisis = stft(x, ventana, salto);
    if analisis.len() < 2 {
        return x.to_vec();
    }
    let bins = ventana;
    let tramas_salida = ((analisis.len() as f32 - 1.0) * factor).round() as usize + 1;
    let avance_esperado: Vec<f32> = (0..bins)
        .map(|k| std::f32::consts::TAU * salto as f32 * k as f32 / ventana as f32)
        .collect();
    let mut fase_sintesis: Vec<f32> = analisis[0].iter().map(|c| c.1.atan2(c.0)).collect();
    let mut sintesis: Vec<Vec<Complejo>> = Vec::with_capacity(tramas_salida);
    for t in 0..tramas_salida {
        let posicion = t as f32 / factor;
        let i = (posicion.floor() as usize).min(analisis.len() - 2);
        let frac = posicion - i as f32;
        let mut trama = vec![(0.0, 0.0); bins];
        for k in 0..bins {
            let (a, b) = (analisis[i][k], analisis[i + 1][k]);
            let mag = a.0.hypot(a.1) * (1.0 - frac) + b.0.hypot(b.1) * frac;
            trama[k] = (mag * fase_sintesis[k].cos(), mag * fase_sintesis[k].sin());
        }
        sintesis.push(trama);
        // Avance de fase: el salto de síntesis es el mismo `salto` que el
        // de análisis, así que la fase avanza la frecuencia verdadera por
        // salto completa (eso conserva el tono); lo que se estira es la
        // trayectoria de magnitudes, que se lee a 1/factor.
        for k in 0..bins {
            let (a, b) = (analisis[i][k], analisis[i + 1][k]);
            let mut delta = b.1.atan2(b.0) - a.1.atan2(a.0) - avance_esperado[k];
            delta -= std::f32::consts::TAU * (delta / std::f32::consts::TAU).round();
            fase_sintesis[k] += avance_esperado[k] + delta;
        }
    }
    let longitud = (x.len() as f32 * factor).round() as usize;
    istft(&sintesis, ventana, salto, longitud)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn seno(n: usize, ciclos: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * ciclos * i as f32 / n as f32).sin())
            .collect()
    }

    #[test]
    fn fft_impulso_y_dft_conocida() {
        let mut x = vec![(0.0, 0.0); 16];
        x[0] = (1.0, 0.0);
        Fft::new(16).forward(&mut x);
        assert!(
            x.iter()
                .all(|&(r, i)| (r - 1.0).abs() < 1e-6 && i.abs() < 1e-6)
        );
        // Coseno en bin 3 de 64: magnitud 32 en bins 3 y 61, resto ~0.
        let mut y: Vec<Complejo> = (0..64)
            .map(|i| ((std::f32::consts::TAU * 3.0 * i as f32 / 64.0).cos(), 0.0))
            .collect();
        let fft = Fft::new(64);
        fft.forward(&mut y);
        assert!((y[3].0.hypot(y[3].1) - 32.0).abs() < 1e-3);
        assert!((y[61].0.hypot(y[61].1) - 32.0).abs() < 1e-3);
        assert!(y[10].0.hypot(y[10].1) < 1e-3);
        fft.inversa(&mut y);
        assert!((y[0].0 - 1.0).abs() < 1e-5 && y[0].1.abs() < 1e-5);
    }

    #[test]
    fn stft_istft_reconstruye() {
        let x: Vec<f32> = (0..8192)
            .map(|i| (i as f32 * 0.11).sin() * 0.6 + (i as f32 * 0.031).cos() * 0.4)
            .collect();
        let tramas = stft(&x, 1024, 256);
        let y = istft(&tramas, 1024, 256, x.len());
        // Interior exacto; en los bordes la ventana Hann vale ~0 y la
        // normalización WOLA no puede recuperar lo que la ventana anuló
        // (declarado: el llamador rellena si necesita los bordes).
        let error = x[1024..7168]
            .iter()
            .zip(&y[1024..7168])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(error < 1e-4, "error {error}");
    }

    #[test]
    fn fir_e_iir_respuesta_conocida() {
        // FIR media móvil de 2: escalón -> [0.5, 1, 1, ...]
        let y = fir(&[1.0, 1.0, 1.0], &[0.5, 0.5]);
        assert_eq!(y, vec![0.5, 1.0, 1.0]);
        let h = disenar_fir_paso_bajo(0.1, 63);
        assert!((h.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        // Paso bajo biquad: DC pasa con ganancia 1; Nyquist se atenúa fuerte.
        let mut lp = Biquad::paso_bajo(1000.0, 48000.0);
        let dc = lp.procesar_bloque(&vec![1.0; 4000]);
        assert!((dc[3999] - 1.0).abs() < 1e-3);
        let mut lp2 = Biquad::paso_bajo(1000.0, 48000.0);
        let nyq: Vec<f32> = (0..4000)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        let salida = lp2.procesar_bloque(&nyq);
        assert!(salida[3999].abs() < 0.01);
        let mut hp = Biquad::paso_alto(1000.0, 48000.0);
        assert!(hp.procesar_bloque(&vec![1.0; 4000])[3999].abs() < 1e-3);
    }

    #[test]
    fn wiener_ganancias() {
        assert_eq!(ganancia_wiener(1.0, 0.0, 0.0), 1.0);
        // |X|=|N| -> ξ=0 -> G=suelo. |X|=√2|N| -> ξ=1 -> G=0.5.
        assert!((ganancia_wiener(1.0, 1.0, 0.05) - 0.05).abs() < 1e-6);
        assert!((ganancia_wiener(std::f32::consts::SQRT_2, 1.0, 0.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn particionada_iguala_directa() {
        let x: Vec<f32> = (0..5000)
            .map(|i| ((i * 31) % 97) as f32 / 97.0 - 0.5)
            .collect();
        let h: Vec<f32> = (0..1500)
            .map(|i| (-(i as f32) / 300.0).exp() * (i as f32 * 0.2).sin())
            .collect();
        let particionada = convolucion_particionada(&x, &h, 256);
        assert_eq!(particionada.len(), x.len() + h.len() - 1);
        for n in [0, 100, 255, 256, 1000, 4999, 6000, 6498] {
            let directo: f32 = (0..h.len())
                .filter(|&k| k <= n && n - k < x.len())
                .map(|k| h[k] * x[n - k])
                .sum();
            assert!((particionada[n] - directo).abs() < 1e-3, "n={n}");
        }
    }

    #[test]
    fn phase_vocoder_dobla_duracion_y_conserva_tono() {
        let x = seno(16384, 64.0); // periodo 256 muestras
        let y = estirar_fase(&x, 2.0, 1024, 256);
        assert_eq!(y.len(), 32768);
        // Frecuencia dominante por cruces por cero en el interior: el
        // periodo se conserva (256) aunque la duración se duplique.
        let interior = &y[4096..28672];
        let cruces = interior
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        let esperado = interior.len() / 256;
        assert!(
            (cruces as i64 - esperado as i64).abs() <= 2,
            "cruces {cruces} vs {esperado}"
        );
        let rms = (interior.iter().map(|v| v * v).sum::<f32>() / interior.len() as f32).sqrt();
        assert!(
            (rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.1,
            "rms {rms}"
        );
    }
}

/// STFT multirresolución: la misma señal analizada a varias ventanas
/// (graves con ventana larga, transitorios con corta), salto ventana/4 en
/// cada escala. Devuelve (ventana, tramas) en el orden pedido.
pub fn stft_multirresolucion(x: &[f32], ventanas: &[usize]) -> Vec<(usize, Vec<Vec<Complejo>>)> {
    ventanas.iter().map(|&v| (v, stft(x, v, v / 4))).collect()
}

/// Latencia algorítmica declarada de una etapa DSP, en muestras: lo que la
/// sincronización debe compensar, sin medirlo a posteriori.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatenciaDsp {
    pub muestras: usize,
}

impl LatenciaDsp {
    /// STFT/ISTFT con ventana `v`: la primera trama completa exige v
    /// muestras; con salto s el retardo de grupo práctico es v − s.
    pub fn stft(ventana: usize, salto: usize) -> Self {
        Self {
            muestras: ventana.saturating_sub(salto),
        }
    }
    /// Convolución particionada: un bloque.
    pub fn convolucion_particionada(tam_bloque: usize) -> Self {
        Self {
            muestras: tam_bloque,
        }
    }
    /// FIR lineal de `tomas` coeficientes: retardo de grupo (tomas−1)/2.
    pub fn fir(tomas: usize) -> Self {
        Self {
            muestras: tomas.saturating_sub(1) / 2,
        }
    }
    pub fn segundos(&self, muestreo: u32) -> f64 {
        self.muestras as f64 / muestreo as f64
    }
    /// Latencia de la cadena completa: suma de etapas.
    pub fn cadena(etapas: &[LatenciaDsp]) -> Self {
        Self {
            muestras: etapas.iter().map(|e| e.muestras).sum(),
        }
    }
}

/// Estimación adaptativa de ruido por bin (estadística de mínimos
/// simplificada): percentil bajo de la magnitud a lo largo de las tramas,
/// el suelo que el Wiener adaptativo usa sin tramo de silencio declarado.
pub fn estimar_ruido(tramas: &[Vec<Complejo>], percentil: f32) -> Vec<f32> {
    if tramas.is_empty() {
        return Vec::new();
    }
    let bins = tramas[0].len();
    (0..bins)
        .map(|k| {
            let mut magnitudes: Vec<f32> = tramas.iter().map(|t| t[k].0.hypot(t[k].1)).collect();
            magnitudes.sort_by(f32::total_cmp);
            let indice =
                ((magnitudes.len() - 1) as f32 * percentil.clamp(0.0, 1.0)).round() as usize;
            magnitudes[indice]
        })
        .collect()
}

/// WSOLA: estira duración por `factor` en el dominio temporal buscando,
/// dentro de `tolerancia` muestras, el desplazamiento que mejor correlaciona
/// el solape (continuidad de forma de onda). Complementa al phase vocoder:
/// mejor en transitorios y voz, peor en polifonía — el llamador elige o
/// combina por corriente, declarado.
pub fn wsola(x: &[f32], factor: f32, ventana: usize, salto: usize, tolerancia: usize) -> Vec<f32> {
    assert!(factor > 0.0 && ventana >= 2 && salto >= 1 && salto < ventana);
    let longitud_salida = (x.len() as f32 * factor).round() as usize;
    let mut out = vec![0.0f32; longitud_salida + ventana];
    let mut norma = vec![0.0f32; longitud_salida + ventana];
    let w = ventana_hann(ventana);
    let solape = ventana - salto;
    let mut posicion_salida = 0usize;
    while posicion_salida < longitud_salida {
        let nominal = (posicion_salida as f32 / factor) as i64;
        // Busca el desplazamiento que maximiza la correlación del solape
        // con lo ya sintetizado (solo si ya hay solape que casar).
        let mut mejor = nominal;
        if posicion_salida > 0 && solape > 0 {
            let mut mejor_corr = f32::MIN;
            for delta in -(tolerancia as i64)..=(tolerancia as i64) {
                let candidato = nominal + delta;
                if candidato < 0 || candidato as usize + solape > x.len() {
                    continue;
                }
                let corr: f32 = (0..solape)
                    .map(|i| out[posicion_salida + i] * x[candidato as usize + i])
                    .sum();
                if corr > mejor_corr {
                    mejor_corr = corr;
                    mejor = candidato;
                }
            }
        }
        for i in 0..ventana {
            let indice = mejor + i as i64;
            let muestra = if indice < 0 || indice as usize >= x.len() {
                0.0
            } else {
                x[indice as usize]
            };
            out[posicion_salida + i] += muestra * w[i];
            norma[posicion_salida + i] += w[i];
        }
        posicion_salida += salto;
    }
    for i in 0..out.len() {
        if norma[i] > 1e-6 {
            out[i] /= norma[i];
        }
    }
    out.truncate(longitud_salida);
    out
}

#[cfg(test)]
mod pruebas_arquitectura {
    use super::*;

    fn seno(n: usize, ciclos: f32) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * ciclos * i as f32 / n as f32).sin())
            .collect()
    }

    #[test]
    fn multirresolucion_y_latencia() {
        let x = seno(8192, 32.0);
        let escalas = stft_multirresolucion(&x, &[256, 1024, 4096]);
        assert_eq!(
            escalas.iter().map(|(v, _)| *v).collect::<Vec<_>>(),
            vec![256, 1024, 4096]
        );
        assert!(escalas[0].1.len() > escalas[2].1.len());
        assert_eq!(LatenciaDsp::stft(1024, 256).muestras, 768);
        assert_eq!(LatenciaDsp::convolucion_particionada(256).muestras, 256);
        assert_eq!(LatenciaDsp::fir(63).muestras, 31);
        let cadena = LatenciaDsp::cadena(&[
            LatenciaDsp::stft(1024, 256),
            LatenciaDsp::convolucion_particionada(256),
        ]);
        assert_eq!(cadena.muestras, 1024);
        assert!((cadena.segundos(48000) - 1024.0 / 48000.0).abs() < 1e-12);
    }

    #[test]
    fn ruido_adaptativo_y_wsola() {
        // Señal con ataques: el percentil bajo estima el suelo, no el ataque.
        let mut x = vec![0.01f32; 16384];
        for i in (0..16384).step_by(4096) {
            x[i..i + 512].iter_mut().for_each(|v| *v = 1.0);
        }
        let tramas = stft(&x, 1024, 256);
        let ruido = estimar_ruido(&tramas, 0.1);
        let maximo: Vec<f32> = (0..1024)
            .map(|k| {
                tramas
                    .iter()
                    .map(|t| t[k].0.hypot(t[k].1))
                    .fold(0.0, f32::max)
            })
            .collect();
        assert!(ruido.iter().zip(&maximo).all(|(r, m)| r <= m));

        let tono = seno(16384, 64.0); // periodo 256
        let y = wsola(&tono, 2.0, 1024, 256, 128);
        assert_eq!(y.len(), 32768);
        let interior = &y[4096..28672];
        let cruces = interior
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        assert!((cruces as i64 - 96).abs() <= 3, "cruces {cruces}");
        let rms = (interior.iter().map(|v| v * v).sum::<f32>() / interior.len() as f32).sqrt();
        assert!(
            (rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.15,
            "rms {rms}"
        );
    }
}
