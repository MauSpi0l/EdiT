//! Planificador transversal de producción: el punto único donde
//! preview y export dejan de planificar cada uno por su lado.
//!
//! Une piezas que ya existían pero ningún camino de producción
//! consumía juntas:
//! - `ir_unificado::GrafoUnificado`: identidad tipada del trabajo
//!   (hash semántico, CSE/fusión vía `optimizar`, equivalencia
//!   preview/export verificable).
//! - `fisico::MuestreadorMemoria`: sensor de memoria libre real
//!   con histéresis → `PresupuestoDinamico` (RAM arena, hilos,
//!   tile, escala de preview; `final_escala` siempre 1.0).
//! - `planificador::Planificador`: Roofline CPU/GPU por etapa con
//!   plazo y presupuestos RAM/VRAM; la frontera RAM↔VRAM se
//!   cobra como copia salvo zero-copy D3D11/DXGI **demostrado**
//!   por un adaptador (ver [`EstadoZeroCopy`]).
//! - `adaptativo::pareto`: frente tiempo/memoria/energía bajo el
//!   presupuesto; se elige el candidato más rápido que cabe.
//! - `fisico::SelectorKernel`: ruta SIMD medida en esta CPU
//!   (banco real, una vez por proceso), no supuesta por jerarquía.
//! - `fisico::ColaTransversal`: una sola cola color/VFX/audio/
//!   render con prioridades, deadlines, aging, backpressure por
//!   capacidad/RAM/VRAM y cancelación generacional.
//!
//! Honestidad de frontera: sin sensor de memoria, sin RAPL o sin
//! adaptador D3D11 demostrado, el recibo dice `NOT_MEASURED` /
//! abstención nombrada; nunca se finge la medición.

use crate::adaptativo::{self, Candidato, Simd};
use crate::fisico::{
    ClaseTarea, ColaTransversal, Dominio, MemoriaLibre, MuestreadorMemoria, PresupuestoDinamico,
    SelectorKernel, TareaTransversal, leer_memoria_libre, leer_rapl,
};
use crate::ir_unificado::GrafoUnificado;
use crate::planificador::{ClaseOp, Costos, Planificador, Presupuesto as PresupuestoRuta, Subgrafo};
use serde::Serialize;
use std::sync::LazyLock;

/// Zero-copy D3D11/DXGI: solo existe si un adaptador lo demostró
/// (superficie compartida creada y leída sin `hwdownload`). La
/// ruta D3D11 actual de preview descarga a RAM (`hwdownload`),
/// así que producción pasa la abstención y la copia se cobra.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum EstadoZeroCopy {
    /// Adaptador que demostró superficie compartida sin copia.
    Demostrado { adaptador: String },
    /// Abstención nombrada: no hay demostración, hay copia.
    AbstencionSinAdaptadorDemostrado,
}

impl EstadoZeroCopy {
    pub fn demostrado(&self) -> bool {
        matches!(self, EstadoZeroCopy::Demostrado { .. })
    }
    pub fn descripcion(&self) -> String {
        match self {
            EstadoZeroCopy::Demostrado { adaptador } => {
                format!("zero-copy D3D11/DXGI demostrado por {adaptador}")
            }
            EstadoZeroCopy::AbstencionSinAdaptadorDemostrado => {
                "abstención zero-copy D3D11/DXGI: ningún adaptador demostró superficie \
                 compartida sin hwdownload; la transferencia se cobra como copia"
                    .into()
            }
        }
    }
}

/// Una etapa real del camino de producción (color, VFX, audio o
/// render) con su coste declarado para Roofline y su retención
/// RAM/VRAM para la admisión en cola.
#[derive(Clone, Debug, Serialize)]
pub struct EtapaProduccion {
    pub nombre: String,
    pub dominio: Dominio,
    pub clase: ClaseTarea,
    pub clase_op: ClaseOp,
    pub pixeles: u64,
    pub operaciones: u32,
    pub bytes_subida: u64,
    pub bytes_bajada: u64,
    pub ram_mib: u64,
    pub vram_mib: u64,
    /// Plazo relativo a la llegada (ns); `None` = sin deadline.
    pub plazo_ns: Option<u64>,
}

impl EtapaProduccion {
    fn subgrafo(&self) -> Subgrafo {
        Subgrafo {
            pixeles: self.pixeles,
            operaciones: self.operaciones,
            clase: self.clase_op,
            bytes_subida: self.bytes_subida,
            bytes_bajada: self.bytes_bajada,
        }
    }
}

/// Entrada del plan. `memoria: None` = leer el sensor real del
/// SO; `Some` = muestra inyectada (tests/fixtures).
#[derive(Clone, Debug)]
pub struct EntradaPlan {
    pub ancho: u32,
    pub alto: u32,
    pub nucleos: usize,
    pub memoria: Option<MemoriaLibre>,
    /// Presupuesto VRAM declarado; `None` = sin GPU declarada
    /// (NOT_MEASURED: ninguna etapa puede retener VRAM).
    pub vram_max_mib: Option<u64>,
    pub gpu_disponible: bool,
    pub zero_copy: EstadoZeroCopy,
    pub capacidad_cola: usize,
}

impl EntradaPlan {
    /// Entrada de producción: sensor real, sin GPU/VRAM declarada
    /// y abstención zero-copy hasta que un adaptador demuestre.
    pub fn produccion(ancho: u32, alto: u32) -> Self {
        Self {
            ancho,
            alto,
            nucleos: std::thread::available_parallelism()
                .map(|v| v.get())
                .unwrap_or(1),
            memoria: None,
            vram_max_mib: None,
            gpu_disponible: false,
            zero_copy: EstadoZeroCopy::AbstencionSinAdaptadorDemostrado,
            capacidad_cola: 64,
        }
    }
}

/// Decisión Roofline de una etapa, tal como se ejecutará.
#[derive(Clone, Debug, Serialize)]
pub struct DecisionEtapa {
    pub nombre: String,
    pub dominio: Dominio,
    pub ruta: String,
    pub cuello: String,
    pub frontera: String,
    pub latencia_estimada_ns: f64,
    pub cumple_plazo: Option<bool>,
    pub motivo: String,
}

/// Recibo comprobable del plan: identidad del grafo, presupuestos
/// del sensor, Pareto elegido, SIMD medido y estado de la cola.
#[derive(Clone, Debug, Serialize)]
pub struct ReciboProduccion {
    pub grafo_hash: u64,
    pub grafo_hash_optimizado: u64,
    pub nodos_antes: usize,
    pub nodos_despues: usize,
    pub ruta_optimizacion: &'static str,
    pub presion: String,
    pub memoria_disponible_mib: Option<u64>,
    pub arena_mib: u64,
    pub cache_mib: u64,
    pub tile_px: u32,
    pub hilos: usize,
    pub preview_escala: f64,
    /// Invariante: 1.0. La presión degrada preview/tiempo, jamás
    /// la calidad final.
    pub final_escala: f64,
    pub vram_max_mib: Option<u64>,
    pub pareto_elegido: Option<Candidato>,
    pub pareto_frente: usize,
    pub simd_elegida: Simd,
    pub simd_cpu: String,
    pub zero_copy: String,
    /// `NOT_MEASURED` sin RAPL legible en esta máquina.
    pub energia: &'static str,
    pub decisiones: Vec<DecisionEtapa>,
    pub cola_admitidas: u64,
    pub cola_rechazadas: u64,
    pub cola_canceladas: u64,
    pub cola_servidas_por_dominio: [u64; 4],
}

/// Selector SIMD medido una vez por proceso (banco real corto).
fn selector_simd() -> &'static SelectorKernel {
    static SELECTOR: LazyLock<SelectorKernel> =
        LazyLock::new(|| SelectorKernel::medir(65_536, 3));
    &SELECTOR
}

/// Plan de producción listo para admitir trabajo en la cola.
pub struct PlanProduccion {
    pub grafo: GrafoUnificado,
    pub grafo_optimizado: GrafoUnificado,
    pub presupuesto: Option<PresupuestoDinamico>,
    pub etapas: Vec<EtapaProduccion>,
    pub decisiones: Vec<DecisionEtapa>,
    pub cola: ColaTransversal,
    entrada: EntradaPlan,
    pareto_elegido: Option<Candidato>,
    pareto_frente: usize,
    ruta_optimizacion: &'static str,
    nodos_antes: usize,
    siguiente_id: u64,
}

impl PlanProduccion {
    /// Construye el plan: optimiza el grafo (CSE/fusión
    /// existentes), muestrea el sensor físico, decide cada etapa
    /// por Roofline bajo presupuesto y deja la cola transversal
    /// acotada por RAM arena + VRAM declarada.
    pub fn construir(
        grafo: GrafoUnificado,
        etapas: Vec<EtapaProduccion>,
        entrada: EntradaPlan,
    ) -> Result<Self, String> {
        let (grafo_optimizado, ruta_optimizacion, nodos_antes, _) = grafo.optimizar()?;
        let mut sensor = MuestreadorMemoria::nuevo();
        let muestra = match entrada.memoria {
            Some(m) => Some(m),
            None => leer_memoria_libre(),
        };
        let presupuesto = muestra.and_then(|m| {
            sensor.observar(m);
            sensor.presupuesto_dinamico(entrada.nucleos)
        });
        // Sin sensor: suelo conservador declarado (NOT_MEASURED en
        // el recibo), nunca un presupuesto inventado como medido.
        let arena_mib = presupuesto.map_or(64, |p| p.arena_mib);
        let hilos = presupuesto.map_or(1, |p| p.hilos).max(1);
        let vram_max = entrada.vram_max_mib.unwrap_or(0);

        let mut planificador = Planificador::new(
            Costos {
                hilos_cpu: hilos,
                ..Costos::default()
            },
            entrada.gpu_disponible,
        );
        let decisiones = etapas
            .iter()
            .map(|e| {
                let p = PresupuestoRuta {
                    plazo_ns: e.plazo_ns.map(|ns| ns as f64),
                    memoria_cpu_max: Some(arena_mib.saturating_mul(1024 * 1024)),
                    memoria_gpu_max: entrada.vram_max_mib.map(|m| m.saturating_mul(1024 * 1024)),
                    zero_copy_dxgi: entrada.zero_copy.demostrado(),
                };
                let d = planificador.decidir_con(&e.subgrafo(), &p);
                DecisionEtapa {
                    nombre: e.nombre.clone(),
                    dominio: e.dominio,
                    ruta: format!("{:?}", d.ruta),
                    cuello: format!("{:?}", d.estimacion.cuello_cpu),
                    frontera: format!("{:?}", d.estimacion.frontera),
                    latencia_estimada_ns: d.latencia_ns,
                    cumple_plazo: d.cumple_plazo,
                    motivo: d.motivo,
                }
            })
            .collect();

        // Pareto tiempo/memoria/energía bajo la arena del sensor.
        let ram_gb = muestra
            .map(|m| (m.disponible_mib / 1024).clamp(2, 64) as u32)
            .unwrap_or(2);
        let base = adaptativo::presupuesto(ram_gb, entrada.nucleos);
        let frente = adaptativo::pareto(
            &adaptativo::candidatos(&base, entrada.ancho, entrada.alto),
            arena_mib as f64,
        );
        let pareto_elegido = frente
            .iter()
            .copied()
            .min_by(|a, b| a.tiempo_ms.total_cmp(&b.tiempo_ms));

        Ok(Self {
            grafo,
            grafo_optimizado,
            presupuesto,
            etapas,
            decisiones,
            cola: ColaTransversal::con_presupuestos(
                entrada.capacidad_cola.max(1),
                arena_mib,
                vram_max,
                10_000_000,
            ),
            entrada,
            pareto_elegido,
            pareto_frente: frente.len(),
            ruta_optimizacion,
            nodos_antes,
            siguiente_id: 1,
        })
    }

    /// Admite una etapa en la cola transversal con deadline y
    /// generación. `Err` = backpressure (capacidad/RAM/VRAM): el
    /// llamador drena o degrada declarado, no encola sin límite.
    pub fn admitir(
        &mut self,
        etapa: &EtapaProduccion,
        generacion: u64,
        ahora_ns: u64,
    ) -> Result<u64, String> {
        let id = self.siguiente_id;
        self.siguiente_id += 1;
        let coste = self
            .decisiones
            .iter()
            .find(|d| d.nombre == etapa.nombre)
            .map_or(0, |d| d.latencia_estimada_ns.max(0.0) as u64);
        self.cola
            .empujar(TareaTransversal {
                id,
                dominio: etapa.dominio,
                clase: etapa.clase,
                llegada_ns: ahora_ns,
                deadline_ns: etapa.plazo_ns.map(|p| ahora_ns.saturating_add(p)),
                coste_estimado_ns: coste,
                memoria_mib: etapa.ram_mib,
                generacion,
                vram_mib: etapa.vram_mib,
            })
            .map_err(|t| {
                format!(
                    "backpressure transversal: etapa {} ({:?}) rechazada \
                     (RAM {} MiB, VRAM {} MiB; presupuestos {:?})",
                    etapa.nombre,
                    t.dominio,
                    t.memoria_mib,
                    t.vram_mib,
                    self.cola.presupuestos()
                )
            })?;
        Ok(id)
    }

    /// Siguiente tarea según prioridad/deadline/aging.
    pub fn siguiente(&mut self, ahora_ns: u64) -> Option<TareaTransversal> {
        self.cola.siguiente(ahora_ns)
    }

    /// Cancela lo encolado de una generación (scrub superado).
    pub fn cancelar_generacion(&mut self, generacion: u64) -> usize {
        self.cola.cancelar_generacion(generacion)
    }

    pub fn recibo(&self) -> ReciboProduccion {
        let selector = selector_simd();
        ReciboProduccion {
            grafo_hash: self.grafo.hash_semantico(),
            grafo_hash_optimizado: self.grafo_optimizado.hash_semantico(),
            nodos_antes: self.nodos_antes,
            nodos_despues: self.grafo_optimizado.nodos.len(),
            ruta_optimizacion: self.ruta_optimizacion,
            presion: self
                .presupuesto
                .map_or("NOT_MEASURED".into(), |p| format!("{:?}", p.presion)),
            memoria_disponible_mib: self.presupuesto.map(|p| p.continuo.disponible_mib).flatten(),
            arena_mib: self.cola.presupuestos().0,
            cache_mib: self.presupuesto.map_or(0, |p| p.cache_mib),
            tile_px: self.presupuesto.map_or(256, |p| p.tile_px),
            hilos: self.presupuesto.map_or(1, |p| p.hilos),
            preview_escala: self.presupuesto.map_or(0.25, |p| p.preview_escala),
            final_escala: self.presupuesto.map_or(1.0, |p| p.final_escala),
            vram_max_mib: self.entrada.vram_max_mib,
            pareto_elegido: self.pareto_elegido,
            pareto_frente: self.pareto_frente,
            simd_elegida: selector.ruta_elegida,
            simd_cpu: selector.cpu.clone(),
            zero_copy: self.entrada.zero_copy.descripcion(),
            energia: if leer_rapl().is_some() {
                "RAPL"
            } else {
                "NOT_MEASURED"
            },
            decisiones: self.decisiones.clone(),
            cola_admitidas: self.cola.admitidas,
            cola_rechazadas: self.cola.rechazadas,
            cola_canceladas: self.cola.canceladas,
            cola_servidas_por_dominio: self.cola.servidas_por_dominio,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fisico::FuenteMemoria;
    use crate::ir_unificado::{NodoUnificado, OpCanonica};

    fn grafo_con_cse() -> GrafoUnificado {
        // Dos ganancias idénticas sobre la misma fuente: CSE debe
        // fundirlas al optimizar; la mezcla consume ambas salidas.
        GrafoUnificado {
            nodos: vec![
                NodoUnificado::nuevo("fuente", OpCanonica::Fuente { huella: 7 }, vec![]),
                NodoUnificado::nuevo("g1", OpCanonica::Ganancia([1.1, 1.0, 0.9]), vec![0]),
                NodoUnificado::nuevo("g2", OpCanonica::Ganancia([1.1, 1.0, 0.9]), vec![0]),
                NodoUnificado::nuevo("mezcla", OpCanonica::Mezcla { peso: 0.5 }, vec![1, 2]),
                NodoUnificado::nuevo("salida", OpCanonica::Salida, vec![3]),
            ],
            salidas: vec![4],
        }
    }

    fn etapa(nombre: &str, dominio: Dominio, clase: ClaseTarea, ram: u64) -> EtapaProduccion {
        EtapaProduccion {
            nombre: nombre.into(),
            dominio,
            clase,
            clase_op: ClaseOp::PuntualLineal,
            pixeles: 1920 * 1080,
            operaciones: 4,
            bytes_subida: 1920 * 1080 * 16,
            bytes_bajada: 1920 * 1080 * 16,
            ram_mib: ram,
            vram_mib: 0,
            plazo_ns: Some(16_666_667),
        }
    }

    fn entrada(memoria_mib: u64) -> EntradaPlan {
        EntradaPlan {
            ancho: 1920,
            alto: 1080,
            nucleos: 8,
            memoria: Some(MemoriaLibre {
                total_mib: 16_384,
                disponible_mib: memoria_mib,
                libre_mib: None,
                fuente: FuenteMemoria::ProcMeminfo,
                unificada: false,
            }),
            vram_max_mib: None,
            gpu_disponible: false,
            zero_copy: EstadoZeroCopy::AbstencionSinAdaptadorDemostrado,
            capacidad_cola: 8,
        }
    }

    #[test]
    fn plan_optimiza_grafo_y_decide_por_roofline() {
        let plan = PlanProduccion::construir(
            grafo_con_cse(),
            vec![
                etapa("color", Dominio::Color, ClaseTarea::Preview, 32),
                etapa("audio", Dominio::Audio, ClaseTarea::TiempoReal, 8),
            ],
            entrada(12_288),
        )
        .unwrap();
        let r = plan.recibo();
        assert_eq!(r.nodos_antes, 5);
        assert!(r.nodos_despues < 5, "CSE/fusión: {r:?}");
        assert_eq!(r.final_escala, 1.0);
        assert_eq!(r.decisiones.len(), 2);
        assert!(r.decisiones.iter().all(|d| d.ruta == "Cpu"));
        assert!(r.zero_copy.contains("abstención zero-copy"));
        assert!(r.pareto_frente >= 1 && r.pareto_elegido.is_some());
    }

    #[test]
    fn cola_ordena_audio_rt_y_cancela_generacion() {
        let mut plan = PlanProduccion::construir(
            grafo_con_cse(),
            vec![
                etapa("render", Dominio::Render, ClaseTarea::Fondo, 16),
                etapa("color", Dominio::Color, ClaseTarea::Preview, 16),
                etapa("audio", Dominio::Audio, ClaseTarea::TiempoReal, 16),
            ],
            entrada(12_288),
        )
        .unwrap();
        let etapas = plan.etapas.clone();
        for e in &etapas {
            plan.admitir(e, 1, 0).unwrap();
        }
        // Generación superada: cae lo encolado de la gen 1 que no
        // sea audio RT ya servido; primero sale audio.
        let primera = plan.siguiente(0).unwrap();
        assert_eq!(primera.dominio, Dominio::Audio);
        assert_eq!(plan.cancelar_generacion(1), 2);
        assert!(plan.siguiente(0).is_none());
        let r = plan.recibo();
        assert_eq!(r.cola_admitidas, 3);
        assert_eq!(r.cola_canceladas, 2);
        assert_eq!(r.cola_servidas_por_dominio[0], 1);
    }

    #[test]
    fn backpressure_ram_y_vram_sin_declarar() {
        // Arena pequeña por presión: etapa que no cabe se rechaza
        // nombrada; VRAM sin declarar = 0, retener VRAM rechaza.
        let mut plan = PlanProduccion::construir(
            grafo_con_cse(),
            vec![etapa("color", Dominio::Color, ClaseTarea::Preview, 4)],
            entrada(512),
        )
        .unwrap();
        let mut grande = etapa("vfx", Dominio::Vfx, ClaseTarea::Preview, 100_000);
        let err = plan.admitir(&grande, 0, 0).unwrap_err();
        assert!(err.contains("backpressure"), "{err}");
        grande.ram_mib = 1;
        grande.vram_mib = 64;
        assert!(plan.admitir(&grande, 0, 0).is_err());
        assert_eq!(plan.recibo().cola_rechazadas, 2);
        assert_eq!(plan.recibo().final_escala, 1.0);
    }
}
