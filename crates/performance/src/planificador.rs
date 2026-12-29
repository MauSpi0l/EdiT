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

use serde::Serialize;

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
        }
    }
}

/// Estimación de costo total (ns) de un subgrafo en cada ruta.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Estimacion {
    pub cpu_ns: f64,
    pub gpu_ns: Option<f64>,
}

pub fn estimar(s: &Subgrafo, c: &Costos, gpu_disponible: bool) -> Estimacion {
    let trabajo = s.pixeles as f64 * f64::from(s.operaciones.max(1));
    let hilos = c.hilos_cpu.max(1) as f64;
    // Amdahl interno CPU: fracción serial declarada 10 % (sincronización).
    let cpu_ns = trabajo * c.cpu_ns_px_op * (0.10 + 0.90 / hilos);
    let gpu_ns = if gpu_disponible {
        Some(
            trabajo * c.gpu_ns_px_op
                + (s.bytes_subida + s.bytes_bajada) as f64 * c.transferencia_ns_byte
                + c.despacho_gpu_ns,
        )
    } else {
        None
    };
    Estimacion { cpu_ns, gpu_ns }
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
}

impl Planificador {
    pub fn new(costos: Costos, gpu_disponible: bool) -> Self {
        Self {
            costos,
            gpu_disponible,
            ruta_actual: Ruta::Cpu,
            margen: 0.20,
            observaciones: 0,
        }
    }

    pub fn decidir(&mut self, s: &Subgrafo) -> Decision {
        let est = estimar(s, &self.costos, self.gpu_disponible);
        let (ruta, motivo) = match est.gpu_ns {
            None => (
                Ruta::Cpu,
                "sin acelerador gráfico disponible: ruta universal".to_string(),
            ),
            Some(gpu) => {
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
        };
        self.ruta_actual = ruta;
        Decision {
            ruta,
            estimacion: est,
            motivo,
        }
    }

    /// Aprende de una medición real (EWMA α=0,15, como el Governor).
    pub fn observar(&mut self, s: &Subgrafo, ruta: Ruta, ns_real: f64) {
        if !ns_real.is_finite() || ns_real <= 0.0 || s.pixeles == 0 {
            return;
        }
        let trabajo = s.pixeles as f64 * f64::from(s.operaciones.max(1));
        let alpha = 0.15;
        match ruta {
            Ruta::Cpu => {
                let hilos = self.costos.hilos_cpu.max(1) as f64;
                let unitario = ns_real / (trabajo * (0.10 + 0.90 / hilos));
                self.costos.cpu_ns_px_op =
                    self.costos.cpu_ns_px_op * (1.0 - alpha) + unitario * alpha;
            }
            Ruta::GpuResidente => {
                let fijo = (s.bytes_subida + s.bytes_bajada) as f64
                    * self.costos.transferencia_ns_byte
                    + self.costos.despacho_gpu_ns;
                let unitario = ((ns_real - fijo).max(0.0)) / trabajo;
                self.costos.gpu_ns_px_op =
                    self.costos.gpu_ns_px_op * (1.0 - alpha) + unitario * alpha;
            }
        }
        self.observaciones += 1;
    }

    pub fn observaciones(&self) -> u64 {
        self.observaciones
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
}
