//! Audio en tiempo real: anillo SPSC sin bloqueos, convolución
//! particionada *streaming* sin asignaciones tras crear, FIR con estado y
//! procesador multicanal con automatización sample-accurate.
//!
//! Contrato RT: tras la construcción, `procesar*` no asigna, no bloquea y
//! no hace syscalls; el coste por bloque es acotado y declarado.

use crate::audio::{Biquad, Complejo, Fft};
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Anillo SPSC (un productor, un consumidor) de f32, capacidad potencia
/// de 2. Wait-free: push/pop son O(n) sin reintentos ni locks.
/// Índices monótonos (sin ambigüedad lleno/vacío), Acquire/Release.
pub struct AnilloSpsc {
    datos: UnsafeCell<Vec<f32>>,
    mascara: usize,
    cabeza: AtomicUsize, // próximo a leer (consumidor)
    cola: AtomicUsize,   // próximo a escribir (productor)
}

// SAFETY: el contrato SPSC (un hilo escribe, otro lee) + ordenación
// Acquire/Release sobre cabeza/cola garantiza que cada posición se lee
// solo tras publicarse y se reescribe solo tras liberarse.
unsafe impl Sync for AnilloSpsc {}
unsafe impl Send for AnilloSpsc {}

impl AnilloSpsc {
    pub fn nuevo(capacidad: usize) -> Self {
        assert!(capacidad >= 2 && capacidad.is_power_of_two());
        Self {
            datos: UnsafeCell::new(vec![0.0; capacidad]),
            mascara: capacidad - 1,
            cabeza: AtomicUsize::new(0),
            cola: AtomicUsize::new(0),
        }
    }
    pub fn capacidad(&self) -> usize {
        self.mascara + 1
    }
    pub fn disponibles(&self) -> usize {
        self.cola.load(Ordering::Acquire) - self.cabeza.load(Ordering::Acquire)
    }
    pub fn espacio_libre(&self) -> usize {
        self.capacidad() - self.disponibles()
    }
    /// Escribe hasta llenar; devuelve cuántas entraron (nunca bloquea).
    pub fn escribir(&self, muestras: &[f32]) -> usize {
        let cola = self.cola.load(Ordering::Relaxed);
        let cabeza = self.cabeza.load(Ordering::Acquire);
        let n = muestras.len().min(self.capacidad() - (cola - cabeza));
        // SAFETY: posiciones [cola, cola+n) libres según cabeza publicada.
        let datos = unsafe { &mut *self.datos.get() };
        for (i, &m) in muestras[..n].iter().enumerate() {
            datos[(cola + i) & self.mascara] = m;
        }
        self.cola.store(cola + n, Ordering::Release);
        n
    }
    /// Lee hasta vaciar; devuelve cuántas salieron (nunca bloquea).
    pub fn leer(&self, destino: &mut [f32]) -> usize {
        let cabeza = self.cabeza.load(Ordering::Relaxed);
        let cola = self.cola.load(Ordering::Acquire);
        let n = destino.len().min(cola - cabeza);
        // SAFETY: posiciones [cabeza, cabeza+n) publicadas por el productor.
        let datos = unsafe { &*self.datos.get() };
        for (i, d) in destino[..n].iter_mut().enumerate() {
            *d = datos[(cabeza + i) & self.mascara];
        }
        self.cabeza.store(cabeza + n, Ordering::Release);
        n
    }
}

/// Convolución particionada uniforme *streaming*: mismo algoritmo que
/// [`crate::audio::convolucion_particionada`] pero con estado y buffers
/// preasignados; cada bloque de `tam_bloque` entra y sale sin asignar.
/// Latencia algorítmica: 0 muestras extra sobre el bloque (la salida del
/// bloque k es la convolución hasta ese bloque, cola incluida al seguir
/// alimentando ceros).
pub struct ConvolucionRt {
    tam_bloque: usize,
    fft: Fft,
    espectros_h: Vec<Vec<Complejo>>,
    fdl: Vec<Vec<Complejo>>,
    cola_ola: Vec<f32>,
    scratch: Vec<Complejo>,
    suma: Vec<Complejo>,
    indice_fdl: usize,
}

impl ConvolucionRt {
    pub fn nuevo(h: &[f32], tam_bloque: usize) -> Self {
        assert!(tam_bloque >= 1 && tam_bloque.is_power_of_two() && !h.is_empty());
        let n = 2 * tam_bloque;
        let fft = Fft::new(n);
        let particiones = h.len().div_ceil(tam_bloque);
        let espectros_h = (0..particiones)
            .map(|p| {
                let mut buf = vec![(0.0, 0.0); n];
                for i in 0..tam_bloque {
                    if let Some(&v) = h.get(p * tam_bloque + i) {
                        buf[i].0 = v;
                    }
                }
                fft.forward(&mut buf);
                buf
            })
            .collect();
        Self {
            tam_bloque,
            fft,
            espectros_h,
            fdl: vec![vec![(0.0, 0.0); n]; particiones],
            cola_ola: vec![0.0; tam_bloque],
            scratch: vec![(0.0, 0.0); n],
            suma: vec![(0.0, 0.0); n],
            indice_fdl: 0,
        }
    }

    pub fn tam_bloque(&self) -> usize {
        self.tam_bloque
    }
    pub fn particiones(&self) -> usize {
        self.espectros_h.len()
    }
    /// Coste declarado por bloque: P·2B multiplicaciones complejas + 2 FFT.
    pub fn coste_por_bloque(&self) -> usize {
        self.particiones() * 2 * self.tam_bloque
    }

    /// Procesa exactamente un bloque. Sin asignaciones.
    pub fn procesar_bloque(&mut self, entrada: &[f32], salida: &mut [f32]) {
        assert_eq!(entrada.len(), self.tam_bloque);
        assert_eq!(salida.len(), self.tam_bloque);
        let (b, n) = (self.tam_bloque, 2 * self.tam_bloque);
        for v in self.scratch.iter_mut() {
            *v = (0.0, 0.0);
        }
        for i in 0..b {
            self.scratch[i].0 = entrada[i];
        }
        self.fft.forward(&mut self.scratch);
        // FDL circular: la partición p usa el espectro de hace p bloques.
        self.indice_fdl = (self.indice_fdl + self.fdl.len() - 1) % self.fdl.len();
        self.fdl[self.indice_fdl].copy_from_slice(&self.scratch);
        for v in self.suma.iter_mut() {
            *v = (0.0, 0.0);
        }
        for p in 0..self.espectros_h.len() {
            let espectro_x = &self.fdl[(self.indice_fdl + p) % self.fdl.len()];
            let espectro_h = &self.espectros_h[p];
            for k in 0..n {
                let (ar, ai) = espectro_x[k];
                let (br, bi) = espectro_h[k];
                self.suma[k].0 += ar * br - ai * bi;
                self.suma[k].1 += ar * bi + ai * br;
            }
        }
        self.fft.inversa(&mut self.suma);
        for i in 0..b {
            salida[i] = self.suma[i].0 + self.cola_ola[i];
            self.cola_ola[i] = self.suma[b + i].0;
        }
    }
}

/// FIR streaming con línea de retardo circular preasignada.
pub struct FirRt {
    coeficientes: Vec<f32>,
    historia: Vec<f32>,
    indice: usize,
}

impl FirRt {
    pub fn nuevo(coeficientes: Vec<f32>) -> Self {
        assert!(!coeficientes.is_empty());
        let historia = vec![0.0; coeficientes.len()];
        Self {
            coeficientes,
            historia,
            indice: 0,
        }
    }
    pub fn procesar(&mut self, x: f32) -> f32 {
        let n = self.coeficientes.len();
        self.historia[self.indice] = x;
        let mut suma = 0.0f32;
        for (k, &c) in self.coeficientes.iter().enumerate() {
            suma += c * self.historia[(self.indice + n - k) % n];
        }
        self.indice = (self.indice + 1) % n;
        suma
    }
    pub fn latencia_muestras(&self) -> usize {
        (self.coeficientes.len() - 1) / 2 // fase lineal si es simétrico
    }
}

/// Evento de automatización en muestra absoluta.
#[derive(Clone, Copy, Debug)]
pub struct EventoGanancia {
    pub muestra: u64,
    pub ganancia: f32,
}

/// Procesador multicanal entrelazado: biquad IIR por canal (estado
/// independiente) + ganancia automatizada sample-accurate (rampa lineal
/// entre eventos, aplicada en la muestra exacta aunque caiga a mitad de
/// bloque). Sin asignaciones tras crear.
pub struct ProcesadorMulticanal {
    canales: usize,
    filtros: Vec<Biquad>,
    ganancias_canal: Vec<f32>,
    eventos: Vec<EventoGanancia>,
    posicion: u64, // muestras por canal ya procesadas
    ganancia_actual: f32,
    proximo_evento: usize,
}

impl ProcesadorMulticanal {
    pub fn nuevo(canales: usize, filtro: Biquad) -> Self {
        assert!(canales >= 1);
        Self {
            canales,
            filtros: vec![filtro; canales],
            ganancias_canal: vec![1.0; canales],
            eventos: Vec::new(),
            posicion: 0,
            ganancia_actual: 1.0,
            proximo_evento: 0,
        }
    }
    pub fn canales(&self) -> usize {
        self.canales
    }
    pub fn posicion(&self) -> u64 {
        self.posicion
    }
    pub fn fijar_ganancia_canal(&mut self, canal: usize, ganancia: f32) {
        self.ganancias_canal[canal] = ganancia;
    }
    /// Sustituye la automatización (ordenada por muestra; se ordena aquí,
    /// fuera del camino RT).
    pub fn fijar_automatizacion(&mut self, mut eventos: Vec<EventoGanancia>) {
        eventos.sort_by_key(|e| e.muestra);
        self.eventos = eventos;
        self.proximo_evento = 0;
        // Ganancia vigente en la posición actual según la nueva curva.
        self.ganancia_actual = self.ganancia_en(self.posicion);
        while self.proximo_evento < self.eventos.len()
            && self.eventos[self.proximo_evento].muestra <= self.posicion
        {
            self.proximo_evento += 1;
        }
    }
    fn ganancia_en(&self, muestra: u64) -> f32 {
        let mut previa = EventoGanancia {
            muestra: 0,
            ganancia: 1.0,
        };
        for e in &self.eventos {
            if e.muestra <= muestra {
                previa = *e;
            } else {
                if e.muestra == previa.muestra {
                    return e.ganancia;
                }
                let t = (muestra - previa.muestra) as f32 / (e.muestra - previa.muestra) as f32;
                return previa.ganancia + t * (e.ganancia - previa.ganancia);
            }
        }
        previa.ganancia
    }
    /// Procesa in-place un bloque entrelazado (len múltiplo de canales).
    pub fn procesar(&mut self, entrelazado: &mut [f32]) {
        assert_eq!(entrelazado.len() % self.canales, 0);
        let tramas = entrelazado.len() / self.canales;
        for trama in 0..tramas {
            // Sample-accurate: la ganancia de ESTA muestra, no del bloque.
            let g = if self.eventos.is_empty() {
                self.ganancia_actual
            } else {
                self.ganancia_en(self.posicion)
            };
            for c in 0..self.canales {
                let i = trama * self.canales + c;
                entrelazado[i] =
                    self.filtros[c].procesar(entrelazado[i]) * g * self.ganancias_canal[c];
            }
            self.posicion += 1;
        }
        self.ganancia_actual = self.ganancia_en(self.posicion);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::audio::{convolucion_particionada, fir};
    use std::time::Instant;

    #[test]
    fn anillo_spsc_entre_hilos_sin_perder() {
        let anillo = std::sync::Arc::new(AnilloSpsc::nuevo(1024));
        let total = 200_000usize;
        let productor = {
            let a = anillo.clone();
            std::thread::spawn(move || {
                let mut enviados = 0;
                while enviados < total {
                    let lote: Vec<f32> = (enviados..(enviados + 256).min(total))
                        .map(|i| i as f32)
                        .collect();
                    enviados += a.escribir(&lote);
                    std::hint::spin_loop();
                }
            })
        };
        let mut recibidos = Vec::with_capacity(total);
        let mut buf = [0.0f32; 512];
        while recibidos.len() < total {
            let n = anillo.leer(&mut buf);
            recibidos.extend_from_slice(&buf[..n]);
            if n == 0 {
                std::hint::spin_loop();
            }
        }
        productor.join().unwrap();
        assert!(recibidos.iter().enumerate().all(|(i, &v)| v == i as f32));
        println!("SPSC: {total} muestras entre hilos, orden exacto, capacidad 1024");
    }

    #[test]
    fn convolucion_rt_iguala_offline_y_directa() {
        // Impulso largo determinista + señal pseudoaleatoria.
        let h: Vec<f32> = (0..5000)
            .map(|i| ((i as f32 * 0.37).sin()) * (-(i as f32) / 900.0).exp() * 0.05)
            .collect();
        let x: Vec<f32> = (0..8192)
            .map(|i| (((i * 2654435761usize) >> 8) % 1000) as f32 / 500.0 - 1.0)
            .collect();
        let bloque = 256;
        let mut rt = ConvolucionRt::nuevo(&h, bloque);
        let mut salida_rt = Vec::new();
        let t = Instant::now();
        let mut buf = vec![0.0f32; bloque];
        for trozo in x.chunks(bloque) {
            rt.procesar_bloque(trozo, &mut buf);
            salida_rt.extend_from_slice(&buf);
        }
        // Cola: seguir con ceros hasta cubrir h.
        let ceros = vec![0.0f32; bloque];
        while salida_rt.len() < x.len() + h.len() - 1 {
            rt.procesar_bloque(&ceros, &mut buf);
            salida_rt.extend_from_slice(&buf);
        }
        let ms = t.elapsed().as_secs_f64() * 1e3;
        salida_rt.truncate(x.len() + h.len() - 1);
        let offline = convolucion_particionada(&x, &h, bloque);
        let max_dif = salida_rt
            .iter()
            .zip(&offline)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        println!(
            "conv RT: {} particiones, coste/bloque={}, {ms:.2} ms para {} bloques, dif. máx vs offline={max_dif:.3e}",
            rt.particiones(),
            rt.coste_por_bloque(),
            salida_rt.len() / bloque
        );
        assert!(max_dif < 1e-4, "dif {max_dif}");
        // Contra directa en un tramo corto (verdad independiente).
        let directa: Vec<f32> = (0..2000)
            .map(|n| (0..=n.min(h.len() - 1)).map(|k| x[n - k] * h[k]).sum())
            .collect();
        let dif_directa = salida_rt[..2000]
            .iter()
            .zip(&directa)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(dif_directa < 1e-3, "dif directa {dif_directa}");
    }

    #[test]
    fn multicanal_sample_accurate_y_fir_rt() {
        // 2 canales, filtro paso bajo muy abierto (≈identidad a DC) y rampa
        // de ganancia 1→0 entre muestras 100 y 200, bloques de 64: el cero
        // debe caer exacto en la muestra 200, no al borde del bloque.
        let mut p = ProcesadorMulticanal::nuevo(2, Biquad::paso_bajo(19_000.0, 48_000.0));
        p.fijar_automatizacion(vec![
            EventoGanancia {
                muestra: 100,
                ganancia: 1.0,
            },
            EventoGanancia {
                muestra: 200,
                ganancia: 0.0,
            },
        ]);
        let mut datos = vec![1.0f32; 320 * 2];
        for trozo in datos.chunks_mut(64 * 2) {
            p.procesar(trozo);
        }
        assert_eq!(p.posicion(), 320);
        // Tras asentar el filtro, canal 0 ≈ ganancia de esa muestra.
        let en = |m: usize| datos[m * 2];
        println!(
            "ganancia efectiva: m99={:.3} m150={:.3} m200={:.4} m300={:.4}",
            en(99),
            en(150),
            en(200),
            en(300)
        );
        assert!((en(99) - 1.0).abs() < 0.05);
        assert!((en(150) - 0.5).abs() < 0.05);
        assert!(en(200).abs() < 0.02);
        assert!(en(300).abs() < 0.02);
        // Independencia de canales: ganancia de canal 1 a 0 no toca el 0.
        let mut q = ProcesadorMulticanal::nuevo(2, Biquad::paso_bajo(19_000.0, 48_000.0));
        q.fijar_ganancia_canal(1, 0.0);
        let mut d = vec![1.0f32; 200 * 2];
        q.procesar(&mut d);
        assert!(d[199 * 2] > 0.9 && d[199 * 2 + 1] == 0.0);
        // FIR RT = FIR offline.
        let coef: Vec<f32> = (0..31)
            .map(|i| 1.0 / 31.0 * (1.0 + (i as f32 * 0.2).sin() * 0.1))
            .collect();
        let x: Vec<f32> = (0..500).map(|i| (i as f32 * 0.05).sin()).collect();
        let mut f = FirRt::nuevo(coef.clone());
        let rt: Vec<f32> = x.iter().map(|&v| f.procesar(v)).collect();
        let offline = fir(&x, &coef);
        let dif = rt
            .iter()
            .zip(&offline)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(dif < 1e-6, "FIR RT dif {dif}");
    }

    #[test]
    fn fft_ida_y_vuelta_y_parseval() {
        // Medición del núcleo FFT existente (contrato del paquete).
        let n = 4096;
        let fft = Fft::new(n);
        let mut x: Vec<Complejo> = (0..n)
            .map(|i| {
                (
                    (i as f32 * 0.11).sin() + 0.5 * (i as f32 * 0.031).cos(),
                    0.0,
                )
            })
            .collect();
        let energia_t: f64 = x.iter().map(|v| (v.0 as f64).powi(2)).sum();
        let original = x.clone();
        let t = Instant::now();
        for _ in 0..100 {
            fft.forward(&mut x);
            fft.inversa(&mut x);
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / 100.0;
        let dif = x
            .iter()
            .zip(&original)
            .map(|(a, b)| (a.0 - b.0).abs())
            .fold(0.0f32, f32::max);
        fft.forward(&mut x);
        let energia_f: f64 = x
            .iter()
            .map(|v| (v.0 as f64).powi(2) + (v.1 as f64).powi(2))
            .sum::<f64>()
            / n as f64;
        println!(
            "FFT {n}: ida+vuelta {us:.1} µs, dif={dif:.3e}, Parseval {energia_t:.4} vs {energia_f:.4}"
        );
        assert!(dif < 1e-4);
        assert!((energia_t - energia_f).abs() / energia_t < 1e-4);
    }
}
