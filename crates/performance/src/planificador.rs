//! Planificador automático por costo CPU/GPU (arquitectura 2026-12-28).
//!
//! CPU multihilo es la ruta universal (equipos modestos incluidos);
//! GPU es acelerador opcional por grafos completos residentes, nunca
//! por operación suelta con copia RAM↔VRAM en cada paso. El
//! planificador estima el costo de un subgrafo completo en cada ruta
//! (cómputo + transferencias + sincronización), aprende con EWMA de
//! mediciones reales y cambia de ruta solo con histéresis, para no
//! oscilar. Sin GPU disponible se abstiene de esa ruta con motivo
//! declarado; nunca sustituye en silencio ni baja calidad.
//!
//! Ley de Amdahl como criterio: solo se acelera lo que domina el
//! tiempo (memoria, decodificación, cachés, sincronización); acelerar
//! 8× el 70 % del trabajo mejora el total apenas ~2,5×.
//!
//! Predictivo (2026-12-28, escritorio): la estimación desglosa
//! cómputo, transferencia (ancho de banda efectivo), despacho y
//! memoria residente por clase de operación; la decisión respeta un
//! presupuesto explícito (plazo de fotograma y memoria máxima por
//! ruta) y, si ninguna ruta cumple el plazo, declara la escala de
//! vista que sí lo cumpliría en vez de bajar calidad en silencio.
//! Cada medición real se contrasta con lo predicho: el error medio
//! (MAPE) y su P95 quedan registrados con denominador, y el costo de
//! transferencia también aprende por EWMA. `Predictor` (Holt:
//! nivel + tendencia) anticipa la latencia del siguiente fotograma
//! para aligerar la vista antes de encadenar cuadros lentos.

use serde::Serialize;
use std::collections::VecDeque;

/// Ruta de ejecución elegida para un subgrafo de efectos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Ruta {
    /// CPU multihilo por bloques/tiles: siempre disponible.
    Cpu,
    /// GPU con el subgrafo residente completo (una subida, un readback).
    GpuResidente,
}

/// Clase de operación: decide el espacio de trabajo y la afinidad.
/// Mezclas, transparencias, desenfoques y HDR trabajan en luz lineal;
/// curvas/HSL/LUT en su dominio declarado; grano/dither en salida.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ClaseOp {
    /// Puntual fusionable (color, mezcla, transparencia): luz lineal.
    PuntualLineal,
    /// Vecindad (desenfoque, escalado): luz lineal, ping-pong residente.
    VecindadLineal,
    /// Dominio declarado no lineal (curvas, HSL, LUT): CPU salvo grafo grande.
    DominioDeclarado,
    /// Salida (grano, dither, conversión final): una sola vez, al final.
    Salida,
}

impl ClaseOp {
    /// Factor de costo por clase sobre el costo unitario medido:
    /// la vecindad paga halo y ping-pong; el dominio declarado paga
    /// conversiones de ida y vuelta en GPU; la salida es barata.
    fn factor(self, gpu: bool) -> f64 {
        match (self, gpu) {
            (ClaseOp::PuntualLineal, _) => 1.0,
            (ClaseOp::VecindadLineal, false) => 2.5,
            (ClaseOp::VecindadLineal, true) => 1.6,
            (ClaseOp::DominioDeclarado, false) => 1.3,
            (ClaseOp::DominioDeclarado, true) => 2.2,
            (ClaseOp::Salida, false) => 0.6,
            (ClaseOp::Salida, true) => 0.8,
        }
    }
    /// Planos f32×4 residentes simultáneos (ping-pong en vecindad).
    fn planos(self, gpu: bool) -> u64 {
        match self {
            ClaseOp::VecindadLineal => {
                if gpu {
                    2
                } else {
                    3
                }
            }
            _ => {
                if gpu {
                    1
                } else {
                    2
                }
            }
        }
    }
}

/// Descripción medible de un subgrafo candidato a planificar.
#[derive(Clone, Copy, Debug)]
pub struct Subgrafo {
    pub pixeles: u64,
    pub operaciones: u32,
    pub clase: ClaseOp,
    /// Bytes que habría que subir a VRAM si va a GPU (planos fuente).
    pub bytes_subida: u64,
    /// Bytes de readback al terminar el subgrafo (una sola vez).
    pub bytes_bajada: u64,
}

/// Costos unitarios medidos o por defecto conservador (ns por píxel-op,
/// ns por byte transferido, costo fijo de despacho/sincronización).
#[derive(Clone, Copy, Debug)]
pub struct Costos {
    pub cpu_ns_px_op: f64,
    pub gpu_ns_px_op: f64,
    pub transferencia_ns_byte: f64,
    pub despacho_gpu_ns: f64,
    pub hilos_cpu: usize,
    /// Ancho de banda de memoria CPU (bytes/s) para el Roofline.
    pub ancho_banda_cpu_bytes_s: f64,
}

impl Default for Costos {
    fn default() -> Self {
        // Conservador: en preview pequeño la CPU gana y se queda.
        Self {
            cpu_ns_px_op: 2.0,
            gpu_ns_px_op: 0.15,
            transferencia_ns_byte: 0.08,
            despacho_gpu_ns: 60_000.0,
            hilos_cpu: 4,
            ancho_banda_cpu_bytes_s: 20e9,
        }
    }
}

/// Estimación desglosada de un subgrafo en cada ruta: latencia
/// (cómputo + transferencia + despacho), memoria residente y ancho
/// de banda efectivo que la transferencia exige.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Estimacion {
    pub cpu_ns: f64,
    pub gpu_ns: Option<f64>,
    pub computo_cpu_ns: f64,
    pub computo_gpu_ns: Option<f64>,
    /// Tiempo de subida+bajada a VRAM (0 si no hay ruta GPU).
    pub transferencia_ns: f64,
    pub despacho_ns: f64,
    pub memoria_cpu_bytes: u64,
    pub memoria_gpu_bytes: Option<u64>,
    /// Bytes/s que la frontera RAM↔VRAM debe sostener.
    pub ancho_banda_bytes_s: f64,
    /// Intensidad aritmética (ops/byte movido) y cuello Roofline
    /// de cada ruta.
    pub intensidad_aritmetica: f64,
    pub cuello_cpu: Cuello,
    pub cuello_gpu: Option<Cuello>,
    pub frontera: Frontera,
}

pub fn estimar(s: &Subgrafo, c: &Costos, gpu_disponible: bool) -> Estimacion {
    estimar_con(s, c, gpu_disponible, false)
}

pub fn estimar_con(
    s: &Subgrafo,
    c: &Costos,
    gpu_disponible: bool,
    zero_copy_dxgi: bool,
) -> Estimacion {
    let trabajo = s.pixeles as f64 * f64::from(s.operaciones.max(1));
    let hilos = c.hilos_cpu.max(1) as f64;
    // Amdahl interno CPU: fracción serial declarada 10 % (sincronización).
    let computo_cpu_ns = trabajo * c.cpu_ns_px_op * s.clase.factor(false) * (0.10 + 0.90 / hilos);
    let bytes = s.bytes_subida.saturating_add(s.bytes_bajada);
    let frontera = if gpu_disponible && zero_copy_dxgi {
        Frontera::ZeroCopyDxgi
    } else {
        Frontera::CopiaDeclarada
    };
    let transferencia_ns = if frontera == Frontera::ZeroCopyDxgi {
        0.0
    } else {
        bytes as f64 * c.transferencia_ns_byte
    };
    let (gpu_ns, computo_gpu_ns, memoria_gpu_bytes) = if gpu_disponible {
        let computo = trabajo * c.gpu_ns_px_op * s.clase.factor(true);
        (
            Some(computo + transferencia_ns + c.despacho_gpu_ns),
            Some(computo),
            Some(
                s.pixeles.saturating_mul(Precision::Fp32.bytes_per_pixel() * s.clase.planos(true))
                    + if frontera == Frontera::ZeroCopyDxgi {
                        0
                    } else {
                        bytes
                    },
            ),
        )
    } else {
        (None, None, None)
    };
    Estimacion {
        cpu_ns: computo_cpu_ns,
        gpu_ns,
        computo_cpu_ns,
        computo_gpu_ns,
        transferencia_ns: if gpu_disponible {
            transferencia_ns
        } else {
            0.0
        },
        despacho_ns: if gpu_disponible {
            c.despacho_gpu_ns
        } else {
            0.0
        },
        memoria_cpu_bytes: s.pixeles.saturating_mul(Precision::Fp32.bytes_per_pixel() * s.clase.planos(false)),
        memoria_gpu_bytes,
        ancho_banda_bytes_s: if transferencia_ns > 0.0 {
            bytes as f64 * 1e9 / transferencia_ns
        } else {
            0.0
        },
        intensidad_aritmetica: {
            let movidos = s.pixeles.saturating_mul(Precision::Fp32.bytes_per_pixel() * s.clase.planos(false));
            if movidos > 0 {
                trabajo / movidos as f64
            } else {
                0.0
            }
        },
        cuello_cpu: c
            .roofline_cpu()
            .evaluar(
                trabajo,
                s.pixeles.saturating_mul(Precision::Fp32.bytes_per_pixel() * s.clase.planos(false)),
            )
            .2,
        cuello_gpu: gpu_disponible.then(|| {
            if c.despacho_gpu_ns > computo_gpu_ns.unwrap_or(0.0) + transferencia_ns {
                Cuello::Latencia
            } else {
                c.roofline_gpu().evaluar(trabajo, bytes).2
            }
        }),
        frontera,
    }
}

/// PresupuestoRuta explícito de la decisión de ruta: plazo de
/// fotograma y memoria máxima admisible. `None` = sin límite
/// declarado. No es `adaptativo::PresupuestoRam` (RAM/caché/tile)
/// ni `douno_gen_audio::PresupuestoAudio` (segmentos): paquete D.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct PresupuestoRuta {
    pub plazo_ns: Option<f64>,
    pub memoria_cpu_max: Option<u64>,
    pub memoria_gpu_max: Option<u64>,
    /// La plataforma declara superficie compartida D3D11/DXGI
    /// (zero-copy). Sin declaración, la copia se cuenta.
    pub zero_copy_dxgi: bool,
}

impl PresupuestoRuta {
    /// Plazo de vista: fracción del intervalo de fotograma que el
    /// grafo puede ocupar (el resto es decodificación y presentación).
    /// Presupuesto VRAM equivalente (reserva declarada aparte);
    /// `None` si no hay límite GPU declarado.
    pub fn vram_budget(&self, reserved_bytes: u64) -> Option<crate::vram::VramBudget> {
        self.memoria_gpu_max
            .map(|cap| crate::vram::VramBudget::new(cap, reserved_bytes))
    }

    pub fn vista(fps: f64, fraccion: f64) -> Self {
        Self {
            plazo_ns: (fps > 0.0 && fraccion > 0.0).then(|| 1e9 / fps * fraccion),
            ..Self::default()
        }
    }
}

/// Cuello de botella según Roofline: techo = mín(pico de cómputo,
/// ancho de banda × intensidad aritmética). Si el despacho fijo
/// domina, el cuello es latencia y ni cómputo ni memoria mandan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Cuello {
    Computo,
    Memoria,
    Latencia,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Roofline {
    pub pico_ops_s: f64,
    pub ancho_banda_bytes_s: f64,
}

impl Roofline {
    /// (techo ops/s, intensidad ops/byte, cuello) para un trabajo.
    pub fn evaluar(&self, ops: f64, bytes: u64) -> (f64, f64, Cuello) {
        let intensidad = if bytes > 0 {
            ops / bytes as f64
        } else {
            f64::INFINITY
        };
        let techo_memoria = self.ancho_banda_bytes_s * intensidad;
        if self.pico_ops_s <= techo_memoria {
            (self.pico_ops_s, intensidad, Cuello::Computo)
        } else {
            (techo_memoria, intensidad, Cuello::Memoria)
        }
    }
}

impl Costos {
    pub fn roofline_cpu(&self) -> Roofline {
        Roofline {
            pico_ops_s: self.hilos_cpu.max(1) as f64 / self.cpu_ns_px_op.max(1e-9) * 1e9,
            ancho_banda_bytes_s: self.ancho_banda_cpu_bytes_s,
        }
    }
    pub fn roofline_gpu(&self) -> Roofline {
        Roofline {
            pico_ops_s: 1.0 / self.gpu_ns_px_op.max(1e-9) * 1e9,
            ancho_banda_bytes_s: 1.0 / self.transferencia_ns_byte.max(1e-9) * 1e9,
        }
    }
}

/// Precisión de la composición residente. FP16 es el formato nodal
/// HDR (mitad de memoria y ancho de banda, error de cuantización
/// acotado y medido); FP32 cuando la cadena acumula dominio
/// declarado o vecindad larga, donde el error se compone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Precision {
    Fp16,
    Fp32,
}

impl Precision {
    /// Bytes reales por píxel RGBA residente: FP16 es binary16
    /// (8 B/px, `rgba16float`), no cuantización simulada sobre f32.
    pub const fn bytes_per_pixel(self) -> u64 {
        match self {
            Precision::Fp16 => 8,
            Precision::Fp32 => 16,
        }
    }
    /// Memoria residente de `planos` planos de `pixeles` en esta
    /// precisión: la cifra que el presupuesto VRAM debe admitir.
    pub fn memoria_residente(self, pixeles: u64, planos: u64) -> u64 {
        pixeles.saturating_mul(self.bytes_per_pixel() * planos.max(1))
    }
}

pub fn elegir_precision(clase: ClaseOp, operaciones: u32, hdr: bool) -> Precision {
    match clase {
        ClaseOp::DominioDeclarado if operaciones > 4 => Precision::Fp32,
        ClaseOp::VecindadLineal if operaciones > 8 => Precision::Fp32,
        _ if hdr => Precision::Fp16,
        _ => Precision::Fp32,
    }
}

/// Frontera RAM↔VRAM declarada: copia contada por defecto;
/// zero-copy solo si la plataforma lo declara (superficie DXGI
/// compartida D3D11) y entonces la transferencia no se cobra ni
/// se esconde: queda nombrada en la decisión.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Frontera {
    CopiaDeclarada,
    ZeroCopyDxgi,
}

/// Mejora total según Amdahl: fracción `p` acelerada `s` veces.
pub fn amdahl(p: f64, s: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    if s <= 0.0 {
        return 1.0;
    }
    1.0 / ((1.0 - p) + p / s)
}

/// Decisión con motivo en lenguaje de editor (sin plomería en superficie).
#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub ruta: Ruta,
    pub estimacion: Estimacion,
    pub motivo: String,
    /// Latencia estimada de la ruta elegida (ns).
    pub latencia_ns: f64,
    /// Si hay plazo declarado: ¿la ruta elegida lo cumple?
    pub cumple_plazo: Option<bool>,
    /// Escala lineal de vista que cumpliría plazo/memoria (1 = tal cual).
    /// Declarada, nunca aplicada en silencio.
    pub escala_sugerida: f64,
}

/// Planificador con aprendizaje EWMA e histéresis anti-oscilación.
#[derive(Clone, Debug)]
pub struct Planificador {
    pub costos: Costos,
    pub gpu_disponible: bool,
    ruta_actual: Ruta,
    /// Ventaja mínima relativa para cambiar de ruta (histéresis).
    pub margen: f64,
    observaciones: u64,
    /// Errores relativos |predicho−real|/real, acotados a 128.
    errores: VecDeque<f64>,
}

impl Planificador {
    pub fn new(costos: Costos, gpu_disponible: bool) -> Self {
        Self {
            costos,
            gpu_disponible,
            ruta_actual: Ruta::Cpu,
            margen: 0.20,
            observaciones: 0,
            errores: VecDeque::new(),
        }
    }

    pub fn decidir(&mut self, s: &Subgrafo) -> Decision {
        self.decidir_con(s, &PresupuestoRuta::default())
    }

    pub fn decidir_con(&mut self, s: &Subgrafo, p: &PresupuestoRuta) -> Decision {
        let est = estimar_con(s, &self.costos, self.gpu_disponible, p.zero_copy_dxgi);
        let cpu_ok = p
            .memoria_cpu_max
            .is_none_or(|max| est.memoria_cpu_bytes <= max);
        let gpu_ok = est.gpu_ns.is_some()
            && p.memoria_gpu_max
                .is_none_or(|max| est.memoria_gpu_bytes.is_some_and(|m| m <= max));
        let (ruta, motivo) = if !gpu_ok {
            let motivo = if est.gpu_ns.is_none() {
                "sin acelerador gráfico disponible: ruta universal"
            } else {
                "el grafo no cabe en la memoria gráfica: ruta universal"
            };
            (Ruta::Cpu, motivo.to_string())
        } else if !cpu_ok {
            (
                Ruta::GpuResidente,
                "el grafo no cabe en la memoria de trabajo: residente".to_string(),
            )
        } else {
            let gpu = est.gpu_ns.unwrap();
            // El plazo manda sobre la histéresis: si solo una ruta
            // llega a tiempo, esa es la ruta.
            match p.plazo_ns {
                Some(plazo) if gpu <= plazo && est.cpu_ns > plazo => (
                    Ruta::GpuResidente,
                    "solo el grafo residente llega al plazo del fotograma".to_string(),
                ),
                Some(plazo) if est.cpu_ns <= plazo && gpu > plazo => (
                    Ruta::Cpu,
                    "solo la ruta universal llega al plazo del fotograma".to_string(),
                ),
                _ => {
                    // Cambiar solo si la otra ruta gana por el margen.
                    let umbral = 1.0 - self.margen;
                    match self.ruta_actual {
                        Ruta::Cpu if gpu < est.cpu_ns * umbral => (
                            Ruta::GpuResidente,
                            "grafo completo residente: una subida y una bajada".to_string(),
                        ),
                        Ruta::GpuResidente if est.cpu_ns < gpu * umbral => (
                            Ruta::Cpu,
                            "el grafo es pequeño: la ruta universal gana".to_string(),
                        ),
                        actual => (actual, "se mantiene la ruta medida".to_string()),
                    }
                }
            }
        };
        self.ruta_actual = ruta;
        let motivo = if ruta == Ruta::GpuResidente && est.frontera == Frontera::ZeroCopyDxgi {
            format!("{motivo} · superficie compartida sin copia")
        } else {
            motivo
        };
        let latencia_ns = match ruta {
            Ruta::Cpu => est.cpu_ns,
            Ruta::GpuResidente => est.gpu_ns.unwrap_or(est.cpu_ns),
        };
        let cumple_plazo = p.plazo_ns.map(|plazo| latencia_ns <= plazo);
        // Escala que cumpliría: el costo crece con el área (escala²).
        let mut escala = 1.0f64;
        if let Some(plazo) = p.plazo_ns {
            if latencia_ns > plazo && latencia_ns > 0.0 {
                escala = escala.min((plazo / latencia_ns).sqrt());
            }
        }
        let memoria = match ruta {
            Ruta::Cpu => (est.memoria_cpu_bytes, p.memoria_cpu_max),
            Ruta::GpuResidente => (est.memoria_gpu_bytes.unwrap_or(0), p.memoria_gpu_max),
        };
        if let (bytes, Some(max)) = memoria {
            if bytes > max && bytes > 0 {
                escala = escala.min((max as f64 / bytes as f64).sqrt());
            }
        }
        Decision {
            ruta,
            estimacion: est,
            motivo,
            latencia_ns,
            cumple_plazo,
            escala_sugerida: escala.clamp(0.1, 1.0),
        }
    }

    /// Aprende de una medición real (EWMA α=0,15, como el Governor) y
    /// registra el error de lo que se había predicho para esa ruta.
    pub fn observar(&mut self, s: &Subgrafo, ruta: Ruta, ns_real: f64) {
        if !ns_real.is_finite() || ns_real <= 0.0 || s.pixeles == 0 {
            return;
        }
        let predicho = estimar(s, &self.costos, self.gpu_disponible);
        let predicho = match ruta {
            Ruta::Cpu => predicho.cpu_ns,
            Ruta::GpuResidente => predicho.gpu_ns.unwrap_or(predicho.cpu_ns),
        };
        if self.errores.len() == 128 {
            self.errores.pop_front();
        }
        self.errores.push_back((predicho - ns_real).abs() / ns_real);
        let trabajo = s.pixeles as f64 * f64::from(s.operaciones.max(1));
        let alpha = 0.15;
        match ruta {
            Ruta::Cpu => {
                let hilos = self.costos.hilos_cpu.max(1) as f64;
                let unitario = ns_real / (trabajo * s.clase.factor(false) * (0.10 + 0.90 / hilos));
                self.costos.cpu_ns_px_op =
                    self.costos.cpu_ns_px_op * (1.0 - alpha) + unitario * alpha;
            }
            Ruta::GpuResidente => {
                let bytes = (s.bytes_subida + s.bytes_bajada) as f64;
                // Cómputo y transferencia comparten el residuo: cada
                // uno aprende con α/2 para no contar el error dos veces.
                let fijo = bytes * self.costos.transferencia_ns_byte + self.costos.despacho_gpu_ns;
                let unitario = ((ns_real - fijo).max(0.0)) / (trabajo * s.clase.factor(true));
                self.costos.gpu_ns_px_op =
                    self.costos.gpu_ns_px_op * (1.0 - alpha / 2.0) + unitario * (alpha / 2.0);
                if bytes > 0.0 {
                    let computo = trabajo * self.costos.gpu_ns_px_op * s.clase.factor(true);
                    let por_byte = ((ns_real - computo - self.costos.despacho_gpu_ns).max(0.0)
                        / bytes)
                        .clamp(0.001, 10.0);
                    self.costos.transferencia_ns_byte = self.costos.transferencia_ns_byte
                        * (1.0 - alpha / 2.0)
                        + por_byte * (alpha / 2.0);
                }
            }
        }
        self.observaciones += 1;
    }

    pub fn observaciones(&self) -> u64 {
        self.observaciones
    }

    /// Precisión medida: (muestras, error medio relativo, error P95).
    pub fn precision(&self) -> Option<(usize, f64, f64)> {
        resumen_errores(&self.errores)
    }
}

fn resumen_errores(errores: &VecDeque<f64>) -> Option<(usize, f64, f64)> {
    if errores.is_empty() {
        return None;
    }
    let mut ordenados: Vec<f64> = errores.iter().copied().collect();
    ordenados.sort_by(f64::total_cmp);
    let medio = ordenados.iter().sum::<f64>() / ordenados.len() as f64;
    let p95 = ordenados[(ordenados.len() * 95).div_ceil(100) - 1];
    Some((ordenados.len(), medio, p95))
}

/// Predictor de latencia del siguiente fotograma (Holt: nivel +
/// tendencia). Sirve para aligerar la vista antes de encadenar
/// cuadros lentos, no después. Error registrado con denominador.
#[derive(Clone, Debug, Default)]
pub struct Predictor {
    nivel: Option<f64>,
    tendencia: f64,
    errores: VecDeque<f64>,
    pub observaciones: u64,
}

impl Predictor {
    pub fn observar(&mut self, ms: f64) {
        if !ms.is_finite() || ms < 0.0 {
            return;
        }
        if let Some(predicho) = self.predecir() {
            if ms > 0.0 {
                if self.errores.len() == 128 {
                    self.errores.pop_front();
                }
                self.errores.push_back((predicho - ms).abs() / ms);
            }
        }
        match self.nivel {
            None => self.nivel = Some(ms),
            Some(nivel) => {
                let nuevo = 0.35 * ms + 0.65 * (nivel + self.tendencia);
                self.tendencia = 0.15 * (nuevo - nivel) + 0.85 * self.tendencia;
                self.nivel = Some(nuevo);
            }
        }
        self.observaciones += 1;
    }

    pub fn predecir(&self) -> Option<f64> {
        self.nivel.map(|n| (n + self.tendencia).max(0.0))
    }

    /// Precisión medida: (muestras, error medio relativo, error P95).
    pub fn precision(&self) -> Option<(usize, f64, f64)> {
        resumen_errores(&self.errores)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subgrafo(pixeles: u64, ops: u32) -> Subgrafo {
        Subgrafo {
            pixeles,
            operaciones: ops,
            clase: ClaseOp::PuntualLineal,
            bytes_subida: pixeles * 16,
            bytes_bajada: pixeles * 16,
        }
    }

    #[test]
    fn sin_gpu_abstencion_declarada_cpu_universal() {
        let mut p = Planificador::new(Costos::default(), false);
        let d = p.decidir(&subgrafo(1920 * 1080, 8));
        assert_eq!(d.ruta, Ruta::Cpu);
        assert!(d.estimacion.gpu_ns.is_none());
        assert!(d.motivo.contains("ruta universal"));
    }

    #[test]
    fn preview_pequeno_cpu_grafo_grande_gpu_residente() {
        let mut p = Planificador::new(Costos::default(), true);
        // 320×180, 2 ops: despacho+transferencia no amortizan.
        assert_eq!(p.decidir(&subgrafo(320 * 180, 2)).ruta, Ruta::Cpu);
        // 4K, 12 ops fusionadas: el grafo residente gana de sobra.
        assert_eq!(
            p.decidir(&subgrafo(3840 * 2160, 12)).ruta,
            Ruta::GpuResidente
        );
    }

    #[test]
    fn histeresis_no_oscila_en_la_frontera() {
        let mut p = Planificador::new(Costos::default(), true);
        let s = subgrafo(1280 * 720, 4);
        let primera = p.decidir(&s).ruta;
        for _ in 0..20 {
            assert_eq!(p.decidir(&s).ruta, primera);
        }
    }

    #[test]
    fn amdahl_ejemplo_de_mau() {
        // Acelerar 8× el 70 % del trabajo: apenas ~2,58× total.
        assert!((amdahl(0.70, 8.0) - 2.5806).abs() < 0.001);
        assert_eq!(amdahl(0.0, 100.0), 1.0);
    }

    #[test]
    fn ewma_aprende_de_mediciones() {
        let mut p = Planificador::new(Costos::default(), true);
        let antes = p.costos.cpu_ns_px_op;
        let s = subgrafo(1_000_000, 4);
        // CPU real mucho más lenta que el defecto: el costo sube.
        for _ in 0..30 {
            p.observar(&s, Ruta::Cpu, 40_000_000.0);
        }
        assert!(p.costos.cpu_ns_px_op > antes * 2.0);
        assert_eq!(p.observaciones(), 30);
    }

    #[test]
    fn clase_y_memoria_entran_en_la_estimacion() {
        let c = Costos::default();
        let puntual = estimar(&subgrafo(1920 * 1080, 4), &c, true);
        let mut s = subgrafo(1920 * 1080, 4);
        s.clase = ClaseOp::VecindadLineal;
        let vecindad = estimar(&s, &c, true);
        assert!(vecindad.cpu_ns > puntual.cpu_ns * 2.0);
        assert!(vecindad.memoria_cpu_bytes > puntual.memoria_cpu_bytes);
        assert!(vecindad.memoria_gpu_bytes > puntual.memoria_gpu_bytes);
        // Desglose coherente: latencia = cómputo + transferencia + despacho.
        let gpu = puntual.gpu_ns.unwrap();
        let suma = puntual.computo_gpu_ns.unwrap() + puntual.transferencia_ns + puntual.despacho_ns;
        assert!((gpu - suma).abs() < 1.0);
        assert!(puntual.ancho_banda_bytes_s > 1e9);
    }

    #[test]
    fn presupuesto_memoria_y_plazo_deciden_con_escala_declarada() {
        let s = subgrafo(3840 * 2160, 12);
        let mut p = Planificador::new(Costos::default(), true);
        // Sin presupuesto el grafo grande va residente…
        assert_eq!(p.decidir(&s).ruta, Ruta::GpuResidente);
        // …pero si no cabe en VRAM, ruta universal con motivo.
        let memoria = PresupuestoRuta {
            memoria_gpu_max: Some(1024 * 1024),
            ..PresupuestoRuta::default()
        };
        let d = p.decidir_con(&s, &memoria);
        assert_eq!(d.ruta, Ruta::Cpu);
        assert!(d.motivo.contains("memoria gráfica"));
        // Plazo imposible para ambas: menor latencia + escala < 1.
        let plazo = PresupuestoRuta {
            plazo_ns: Some(1_000_000.0),
            ..PresupuestoRuta::default()
        };
        let d = p.decidir_con(&s, &plazo);
        assert_eq!(d.cumple_plazo, Some(false));
        assert!(d.escala_sugerida < 1.0 && d.escala_sugerida >= 0.1);
        // A esa escala el área cae con escala² y el plazo se cumple
        // en el modelo (denominador: latencia estimada original).
        assert!(d.latencia_ns * d.escala_sugerida.powi(2) <= 1_000_000.0 * 1.01);
        // Plazo de vista 30 fps al 50 %: 16,7 ms.
        let vista = PresupuestoRuta::vista(30.0, 0.5);
        assert!((vista.plazo_ns.unwrap() - 16_666_667.0).abs() < 1.0);
    }

    #[test]
    fn precision_y_transferencia_aprenden_con_denominador() {
        let mut p = Planificador::new(Costos::default(), true);
        let s = subgrafo(1920 * 1080, 8);
        let transferencia_antes = p.costos.transferencia_ns_byte;
        // Realidad sintética declarada: transferencia 4× más lenta.
        let real = |p: &Planificador| {
            let e = estimar(&s, &p.costos, true);
            e.computo_gpu_ns.unwrap() + e.transferencia_ns * 4.0 + e.despacho_ns
        };
        let mut primer_error = None;
        for _ in 0..40 {
            let r = real(&Planificador::new(Costos::default(), true));
            p.observar(&s, Ruta::GpuResidente, r);
            if primer_error.is_none() {
                primer_error = p.precision().map(|(_, medio, _)| medio);
            }
        }
        assert!(p.costos.transferencia_ns_byte > transferencia_antes * 1.5);
        let (n, medio, p95) = p.precision().unwrap();
        assert_eq!(n, 40);
        assert!(medio < primer_error.unwrap());
        assert!(p95 >= medio);
    }

    #[test]
    fn roofline_clasifica_cuello_y_zero_copy_se_declara() {
        let c = Costos::default();
        // Pocas ops por byte: manda la memoria. Muchas: el cómputo.
        let (_, intensidad, cuello) = c.roofline_cpu().evaluar(1e6, 16_000_000);
        assert!(intensidad < 1.0);
        assert_eq!(cuello, Cuello::Memoria);
        let (_, _, cuello) = c.roofline_cpu().evaluar(1e9, 16_000_000);
        assert_eq!(cuello, Cuello::Computo);
        // Grafo pequeño en GPU: el despacho domina = latencia.
        let e = estimar(&subgrafo(160 * 90, 1), &c, true);
        assert_eq!(e.cuello_gpu, Some(Cuello::Latencia));
        assert_eq!(e.frontera, Frontera::CopiaDeclarada);
        // Zero-copy declarado: transferencia cero, nombrada.
        let mut p = Planificador::new(c, true);
        let presupuesto = PresupuestoRuta {
            zero_copy_dxgi: true,
            ..PresupuestoRuta::default()
        };
        let d = p.decidir_con(&subgrafo(3840 * 2160, 12), &presupuesto);
        assert_eq!(d.ruta, Ruta::GpuResidente);
        assert_eq!(d.estimacion.transferencia_ns, 0.0);
        assert_eq!(d.estimacion.frontera, Frontera::ZeroCopyDxgi);
        assert!(d.motivo.contains("sin copia"));
        // Precisión nodal: FP16 en HDR, FP32 si el error se compone.
        assert_eq!(
            elegir_precision(ClaseOp::PuntualLineal, 3, true),
            Precision::Fp16
        );
        assert_eq!(
            elegir_precision(ClaseOp::DominioDeclarado, 9, true),
            Precision::Fp32
        );
        assert_eq!(
            elegir_precision(ClaseOp::PuntualLineal, 3, false),
            Precision::Fp32
        );
    }

    #[test]
    fn predictor_anticipa_tendencia_y_mide_su_error() {
        let mut p = Predictor::default();
        assert!(p.predecir().is_none());
        // Serie creciente 10,12,14,…: la predicción debe ir por
        // delante del último valor, no detrás como una media plana.
        for i in 0..20 {
            p.observar(10.0 + 2.0 * i as f64);
        }
        let predicho = p.predecir().unwrap();
        assert!(predicho > 48.0, "predicho {predicho}");
        let (n, medio, _) = p.precision().unwrap();
        assert_eq!(n, 19);
        assert!(medio < 0.15, "error medio {medio}");
        // Serie plana: predice el nivel.
        let mut q = Predictor::default();
        for _ in 0..10 {
            q.observar(33.0);
        }
        assert!((q.predecir().unwrap() - 33.0).abs() < 1.0);
    }
}
