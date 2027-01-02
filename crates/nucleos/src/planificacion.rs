//! Planificación de ejecución: modelo Roofline CPU/GPU y memoria
//! preasignada (arena). El schedule (tiling, fusión, work stealing, AVX2)
//! vive en [`crate::ejecucion`]; aquí se decide dónde corre cada núcleo y
//! con qué memoria, con números declarados en vez de intuición.

/// Capacidades declaradas de la máquina (se miden o se configuran; el
/// núcleo no las inventa).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Maquina {
    pub gflops_cpu: f64,
    pub gb_s_cpu: f64,
    pub gflops_gpu: f64,
    pub gb_s_gpu: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispositivo {
    Cpu,
    Gpu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CuelloBotella {
    Computo,
    Memoria,
}

/// Perfil de un núcleo: operaciones y bytes movidos por invocación.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerfilNucleo {
    pub flops: f64,
    pub bytes: f64,
}

impl PerfilNucleo {
    /// Intensidad aritmética (flops/byte): el eje x del Roofline.
    pub fn intensidad(&self) -> f64 {
        if self.bytes > 0.0 {
            self.flops / self.bytes
        } else {
            f64::INFINITY
        }
    }
}

/// Techo Roofline en GFLOPS alcanzables y cuello de botella:
/// `min(pico_cómputo, ancho_banda × intensidad)`.
pub fn techo_roofline(
    maquina: &Maquina,
    perfil: &PerfilNucleo,
    dispositivo: Dispositivo,
) -> (f64, CuelloBotella) {
    let (pico, banda) = match dispositivo {
        Dispositivo::Cpu => (maquina.gflops_cpu, maquina.gb_s_cpu),
        Dispositivo::Gpu => (maquina.gflops_gpu, maquina.gb_s_gpu),
    };
    let por_memoria = banda * perfil.intensidad();
    if por_memoria < pico {
        (por_memoria, CuelloBotella::Memoria)
    } else {
        (pico, CuelloBotella::Computo)
    }
}

/// Tiempo estimado (segundos) en cada dispositivo y recomendación: el de
/// menor tiempo; empate → CPU (sin transferencia ni latencia de lanzamiento).
pub fn recomendar(maquina: &Maquina, perfil: &PerfilNucleo) -> (Dispositivo, f64, f64) {
    let tiempo = |d: Dispositivo| {
        let (techo, _) = techo_roofline(maquina, perfil, d);
        if techo > 0.0 {
            perfil.flops / (techo * 1e9)
        } else {
            f64::INFINITY
        }
    };
    let (cpu, gpu) = (tiempo(Dispositivo::Cpu), tiempo(Dispositivo::Gpu));
    if gpu < cpu {
        (Dispositivo::Gpu, cpu, gpu)
    } else {
        (Dispositivo::Cpu, cpu, gpu)
    }
}

/// Arena FP32 preasignada: un solo buffer reservado al inicio;
/// las peticiones cortan rebanadas sin asignar. `reiniciar` rebobina para
/// el siguiente cuadro/trama. El pico usado se mide y se declara.
/// (No es `performance::adaptativo::ArenaBytes`, scratch de bytes
/// reutilizable: paquete D desambigua los dos conceptos.)
pub struct ArenaF32 {
    buffer: Vec<f32>,
    usado: usize,
    pico: usize,
}

impl ArenaF32 {
    pub fn nueva(capacidad: usize) -> Self {
        Self {
            buffer: vec![0.0; capacidad],
            usado: 0,
            pico: 0,
        }
    }
    /// Reserva `n` f32 puestos a cero; `None` si no cabe (declarado, sin
    /// asignación oculta de emergencia).
    pub fn reservar(&mut self, n: usize) -> Option<&mut [f32]> {
        if self.usado + n > self.buffer.len() {
            return None;
        }
        let inicio = self.usado;
        self.usado += n;
        self.pico = self.pico.max(self.usado);
        let rebanada = &mut self.buffer[inicio..inicio + n];
        rebanada.fill(0.0);
        Some(rebanada)
    }
    pub fn reiniciar(&mut self) {
        self.usado = 0;
    }
    pub fn capacidad(&self) -> usize {
        self.buffer.len()
    }
    pub fn usado(&self) -> usize {
        self.usado
    }
    /// Máximo usado histórico (para dimensionar la arena del siguiente run).
    pub fn pico(&self) -> usize {
        self.pico
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn maquina() -> Maquina {
        Maquina {
            gflops_cpu: 100.0,
            gb_s_cpu: 20.0,
            gflops_gpu: 10000.0,
            gb_s_gpu: 500.0,
        }
    }

    #[test]
    fn roofline_memoria_y_computo() {
        let m = maquina();
        // Intensidad 0.25 flop/byte (operación puntual): manda la memoria.
        let puntual = PerfilNucleo {
            flops: 1e9,
            bytes: 4e9,
        };
        assert_eq!(
            techo_roofline(&m, &puntual, Dispositivo::Cpu),
            (5.0, CuelloBotella::Memoria)
        );
        // Intensidad 100 (DCT/convolución reutilizando): manda el cómputo.
        let denso = PerfilNucleo {
            flops: 1e11,
            bytes: 1e9,
        };
        assert_eq!(
            techo_roofline(&m, &denso, Dispositivo::Cpu),
            (100.0, CuelloBotella::Computo)
        );
        // El núcleo denso va a GPU; uno diminuto con poca intensidad, a CPU
        // si la GPU declarada es débil en banda… aquí GPU gana en ambos
        // techos, así que se verifica el tiempo estimado coherente.
        let (disp, t_cpu, t_gpu) = recomendar(&m, &denso);
        assert_eq!(disp, Dispositivo::Gpu);
        assert!(t_gpu < t_cpu);
        assert!((t_cpu - 1.0).abs() < 1e-9, "1e11 flops a 100 GFLOPS = 1 s");
    }

    #[test]
    fn arena_preasingada_sin_asignar() {
        let mut arena = ArenaF32::nueva(1024);
        {
            let a = arena.reservar(600).unwrap();
            a[0] = 1.0;
            assert_eq!(a.len(), 600);
        }
        assert!(arena.reservar(500).is_none(), "no cabe: declarado");
        assert!(arena.reservar(424).is_some());
        assert_eq!(arena.pico(), 1024);
        arena.reiniciar();
        assert_eq!(arena.usado(), 0);
        let b = arena.reservar(10).unwrap();
        assert!(b.iter().all(|&v| v == 0.0), "rebanada a cero al reservar");
        assert_eq!(arena.pico(), 1024, "el pico histórico se conserva");
    }
}
