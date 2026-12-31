//! Persistent latest-request-wins frame session. A request
//! supersedes pending work.
//!
//! La cola de preview es la transversal de producción
//! (`douno_performance::produccion`): el estilo del compositor se
//! acuña como `GrafoUnificado` optimizado, el sensor físico fija
//! el presupuesto RAM y cada petición entra como tarea Render de
//! clase Preview con deadline de un intervalo de cuadro y
//! generación propia. Una petición nueva cancela generacional-
//! mente lo encolado anterior (latest-wins contado, no perdido en
//! silencio) y la admisión aplica backpressure por capacidad/RAM
//! en vez de encolar sin límite. El audio de preview vive en el
//! runtime del estudio; aquí no se finge una etapa de audio.

use crate::{Engine, compositor::Style};
use douno_core::{Project, Result};
use douno_performance::fisico::{ClaseTarea, Dominio};
use douno_performance::ir_unificado::{GrafoUnificado, NodoUnificado, OpCanonica};
use douno_performance::planificador::ClaseOp;
use douno_performance::produccion::{EntradaPlan, EtapaProduccion, PlanProduccion};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{BufRead, Write},
    path::Path,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

#[derive(Clone, Copy, Deserialize)]
struct Request {
    frame: u64,
    #[serde(default)]
    id: u64,
}

/// Grafo unificado del estilo de preview: fuente → color del
/// compositor → vecindad (blur) → composición (capas/motion) →
/// salida. Identidad tipada compartida con export: el mismo
/// estilo acuña el mismo hash en ambas rutas.
fn grafo_de_estilo(style: &Style) -> GrafoUnificado {
    let mut nodos = vec![NodoUnificado::nuevo(
        "fuente",
        OpCanonica::Fuente { huella: 0 },
        vec![],
    )];
    let mut actual = 0usize;
    fn empujar(nodos: &mut Vec<NodoUnificado>, nodo: NodoUnificado) -> usize {
        let indice = nodos.len();
        nodos.push(nodo);
        indice
    }
    if style.grade.is_some() || style.lut_cube.is_some() {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "grade_lut",
                OpCanonica::Lut {
                    tamano: 33,
                    huella: u64::from(style.grade.is_some())
                        + 2 * u64::from(style.lut_cube.is_some()),
                },
                vec![actual],
            ),
        );
    }
    for i in 0..style.color_layers.len() {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                format!("capa_color_{i}"),
                OpCanonica::Identidad,
                vec![actual],
            ),
        );
    }
    if style.blur > 0.0 {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "desenfoque",
                OpCanonica::Desenfoque {
                    radio: (style.blur.round() as u32).clamp(1, 64),
                },
                vec![actual],
            ),
        );
    }
    if !style.layers.is_empty() || !style.motion.layers.is_empty() {
        actual = empujar(
            &mut nodos,
            NodoUnificado::nuevo(
                "composicion",
                OpCanonica::Mezcla { peso: 0.5 },
                vec![actual, 0],
            ),
        );
    }
    actual = empujar(
        &mut nodos,
        NodoUnificado::nuevo("salida", OpCanonica::Salida, vec![actual]),
    );
    GrafoUnificado {
        salidas: vec![actual],
        nodos,
    }
}

struct State {
    plan: PlanProduccion,
    etapa_render: EtapaProduccion,
    ancho: u32,
    alto: u32,
    pendientes: BTreeMap<u64, Request>,
    closed: bool,
}

struct Queue {
    state: Mutex<State>,
    wake: Condvar,
    generation: AtomicU64,
    inicio: Instant,
}

impl Queue {
    fn new(style: &Style, ancho: u32, alto: u32, plazo_ns: u64) -> Result<Self> {
        let cuadro_mib =
            ((u64::from(ancho) * u64::from(alto) * 16).div_ceil(1024 * 1024)).max(1);
        let etapa = |nombre: &str, dominio: Dominio, clase_op: ClaseOp, operaciones: u32| {
            EtapaProduccion {
                nombre: nombre.into(),
                dominio,
                clase: ClaseTarea::Preview,
                clase_op,
                pixeles: u64::from(ancho) * u64::from(alto),
                operaciones,
                bytes_subida: u64::from(ancho) * u64::from(alto) * 16,
                bytes_bajada: u64::from(ancho) * u64::from(alto) * 16,
                ram_mib: cuadro_mib,
                vram_mib: 0,
                plazo_ns: Some(plazo_ns),
            }
        };
        let etapa_render = etapa("render_preview", Dominio::Render, ClaseOp::Salida, 3);
        let etapas = vec![
            etapa(
                "color_preview",
                Dominio::Color,
                ClaseOp::PuntualLineal,
                4 + style.color_layers.len() as u32,
            ),
            etapa(
                "vfx_preview",
                Dominio::Vfx,
                ClaseOp::VecindadLineal,
                2 + style.layers.len() as u32,
            ),
            etapa_render.clone(),
        ];
        let mut entrada = EntradaPlan::produccion(ancho, alto);
        // Capacidad para los tiles de un cuadro (tile mínimo del
        // presupuesto, 256): la cota que manda es RAM/VRAM del
        // sensor/adaptador, no un número fijo de peticiones.
        let tiles_max = (ancho.div_ceil(256) * alto.div_ceil(256)) as usize;
        entrada.capacidad_cola = tiles_max.saturating_add(2).max(8);
        let plan = PlanProduccion::construir(grafo_de_estilo(style), etapas, entrada).map_err(
            |e| -> Box<dyn std::error::Error + Send + Sync> {
                format!("abstención de preview: planificador transversal: {e}").into()
            },
        )?;
        Ok(Self {
            state: Mutex::new(State {
                plan,
                etapa_render,
                ancho,
                alto,
                pendientes: BTreeMap::new(),
                closed: false,
            }),
            wake: Condvar::new(),
            generation: AtomicU64::new(0),
            inicio: Instant::now(),
        })
    }

    fn ahora_ns(&self) -> u64 {
        self.inicio.elapsed().as_nanos() as u64
    }

    fn submit(&self, r: Request) {
        let mut s = self.state.lock().unwrap();
        let g = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        // Latest-wins generacional: lo encolado anterior cae
        // contado en la cola transversal, no en silencio.
        s.plan.cancelar_anteriores_a(g);
        s.pendientes.clear();
        let etapa = s.etapa_render.clone();
        let (ancho, alto) = (s.ancho, s.alto);
        // Admisión por tiles del cuadro pedido (tile del
        // presupuesto dinámico): backpressure RAM/VRAM por tile,
        // atómica. Si no cabe, la petición no entra y queda
        // contada como rechazada en el recibo, sin cuadro parcial.
        if let Ok(tiles) = s.plan.admitir_tiles(&etapa, r.frame, ancho, alto, 0, g, self.ahora_ns())
            && let Some(primero) = tiles.first()
        {
            s.pendientes.insert(primero.id, r);
        }
        self.wake.notify_one();
    }

    fn close(&self) {
        let mut s = self.state.lock().unwrap();
        s.closed = true;
        self.wake.notify_all();
    }

    fn next(&self) -> Option<(u64, Request)> {
        let mut s = self.state.lock().unwrap();
        loop {
            if let Some(tarea) = s.plan.siguiente(self.ahora_ns()) {
                if let Some(r) = s.pendientes.remove(&tarea.id) {
                    // El cuadro se renderiza entero: los tiles
                    // restantes de su generación quedan servidos.
                    s.plan.completar_generacion(tarea.generacion);
                    return Some((tarea.generacion, r));
                }
                continue;
            }
            if s.closed {
                return None;
            }
            s = self.wake.wait(s).unwrap();
        }
    }

    fn current(&self, g: u64) -> bool {
        self.generation.load(Ordering::Acquire) == g
    }

    fn recibo(&self) -> douno_performance::produccion::ReciboProduccion {
        self.state.lock().unwrap().plan.recibo()
    }
}

fn emit(v: serde_json::Value) -> Result<()> {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    writeln!(out, "{v}")?;
    out.flush()?;
    Ok(())
}

pub fn run(
    p: &Project,
    style: &Style,
    side: u32,
    budget: u64,
    assume: bool,
    out: &Path,
) -> Result<()> {
    let mut engine = if style.render.provider != crate::tiles::Provider::Cpu {
        Engine::new_tiled(p, style, Some(side), budget, assume)?
    } else {
        Engine::new(p, style, Some(side), budget, assume)?
    };
    std::fs::create_dir(out)?;
    let plazo_ns = (1_000_000_000u64 * u64::from(p.profile.fps.den.max(1)))
        / u64::from(p.profile.fps.num.max(1));
    let q = Queue::new(style, engine.width, engine.height, plazo_ns)?;
    let (w, h) = (engine.width, engine.height);
    emit(serde_json::json!({"type":"ready","width":w,"height":h,"frames":engine.end}))?;
    // Engine stays on worker; user input is read on the calling thread. No unbounded queue.
    std::thread::scope(|scope| -> Result<()> {
        let worker = scope.spawn(|| -> Result<()> {
            let mut rgb = Vec::new();
            let mut last = None;
            let mut policy = douno_performance::detect();
            policy.preview_max_side = side;
            let mut governor = douno_performance::Governor::new(policy);
            while let Some((g, r)) = q.next() {
                let started = Instant::now();
                let result = engine.frame_bytes(r.frame, true, &mut rgb, &|| !q.current(g));
                match result {
                    Ok(()) => {
                        if !q.current(g) {
                            continue;
                        }
                        let path = out.join(format!("frame-{g}.ppm"));
                        let mut file = std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(&path)?;
                        write!(file, "P6\n{w} {h}\n255\n")?;
                        file.write_all(&rgb)?;
                        drop(file);
                        let gate = q.state.lock().unwrap();
                        if !q.current(g) {
                            drop(gate);
                            let _ = std::fs::remove_file(path);
                            continue;
                        }
                        let elapsed = started.elapsed().as_secs_f64() * 1000.;
                        governor.observe(elapsed, 1000. / p.profile.fps.num as f64);
                        let recibo = gate.plan.recibo();
                        emit(serde_json::json!({"type":"frame","id":r.id,"generation":g,"frame":r.frame,"path":path,"elapsed_ms":elapsed,"recommended_preview_side":governor.policy.preview_max_side,"smoothed_latency_ms":governor.ewma_ms,"cache_hits":engine.cache.hits,"cache_bytes":engine.cache.used(),"cache_evictions":engine.cache.evictions,"planificador":{"grafo_hash":recibo.grafo_hash,"arena_mib":recibo.arena_mib,"presion":recibo.presion,"cola_admitidas":recibo.cola_admitidas,"cola_canceladas":recibo.cola_canceladas,"cola_rechazadas":recibo.cola_rechazadas,"cuadros_admitidos":recibo.cuadros_admitidos,"tiles_admitidos":recibo.tiles_admitidos,"tiles_servidos":recibo.tiles_servidos,"adaptador_gpu":recibo.adaptador_gpu,"simd_elegida":format!("{:?}",recibo.simd_elegida)}}))?;
                        drop(gate);
                        if let Some(old) = last.replace(path) {
                            let _ = std::fs::remove_file(old);
                        }
                    }
                    Err(e) => {
                        engine.reset_decoders();
                        if q.current(g) {
                            emit(serde_json::json!({"type":"error","id":r.id,"generation":g,"error":e.to_string()}))?;
                        }
                    }
                }
            }
            Ok(())
        });
        let input = std::io::stdin();
        let mut err = None;
        for line in input.lock().lines() {
            match line {
                Ok(l) => {
                    if l.trim().is_empty() {
                        continue;
                    }
                    if l.trim() == "quit" {
                        break;
                    }
                    match serde_json::from_str::<Request>(&l) {
                        Ok(r) => q.submit(r),
                        Err(e) => eprintln!("invalid request: {e}"),
                    }
                }
                Err(e) => {
                    err = Some(e);
                    break;
                }
            }
        }
        q.close();
        worker.join().map_err(|_| "scrub worker panicked")??;
        if let Some(e) = err {
            return Err(e.into());
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_pending() {
        let style = Style::default();
        let q = Queue::new(&style, 320, 180, 33_333_333).unwrap();
        q.submit(Request { frame: 1, id: 1 });
        q.submit(Request { frame: 9, id: 2 });
        let (g, r) = q.next().unwrap();
        assert_eq!(r.frame, 9);
        assert!(!q.current(g - 1));
        assert!(q.current(g));
        // La generación superada cayó contada por tiles en la
        // cola transversal; la servida completó sus tiles.
        let recibo = q.recibo();
        assert!(recibo.tiles_admitidos >= 2);
        assert_eq!(recibo.cola_admitidas, recibo.tiles_admitidos);
        assert_eq!(recibo.cola_canceladas * 2, recibo.tiles_admitidos);
        assert_eq!(recibo.tiles_servidos * 2, recibo.tiles_admitidos);
        assert_eq!(recibo.cuadros_admitidos, 2);
        assert_eq!(recibo.final_escala, 1.0);
        q.close();
        assert!(q.next().is_none());
    }

    #[test]
    fn backpressure_por_tiles_rechaza_sin_cuadro_parcial() {
        // Cuadro enorme: la retención por tiles supera cualquier
        // arena del sensor; la petición se rechaza contada y no
        // queda ningún tile encolado ni cuadro que servir.
        let style = Style::default();
        let q = Queue::new(&style, 16_384, 16_384, 33_333_333).unwrap();
        q.submit(Request { frame: 1, id: 1 });
        let recibo = q.recibo();
        assert_eq!(recibo.tiles_admitidos, 0);
        assert!(recibo.cola_rechazadas >= 1, "{recibo:?}");
        q.close();
        assert!(q.next().is_none());
    }

    #[test]
    fn grafo_de_estilo_cambia_con_el_color() {
        let base = grafo_de_estilo(&Style::default());
        let mut con_blur = Style::default();
        con_blur.blur = 2.0;
        assert_ne!(
            base.hash_semantico(),
            grafo_de_estilo(&con_blur).hash_semantico()
        );
        base.validar().unwrap();
    }
}
