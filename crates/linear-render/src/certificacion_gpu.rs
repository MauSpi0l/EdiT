//! Harness de certificación física GPU ejecutable (`edit-gpu-cert`).
//!
//! Detecta el adaptador real (wgpu: Vulkan/DX12/Metal), corre el
//! grafo residente por bandas sobre un patrón determinista
//! reproducible, mide la latencia por cuadro contra el presupuesto
//! 4K60 (16.67 ms), cuenta VRAM asignada contra el presupuesto del
//! adaptador, comprueba paridad numérica GPU↔CPU y paso de valores
//! HDR PQ/HLG por el grafo, y declara zero-copy D3D11/DXGI y monitor
//! HDR físico solo si se demuestran (hoy: abstención nombrada).
//!
//! Esquema v2 (fase3, cierre de brechas del harness v1):
//! - El veredicto ya no puede ser `CERTIFICADO` con p99 por encima
//!   del presupuesto: v1 solo exigía paridad+HDR y dejaba
//!   `cumple_4k60` como dato suelto. Ahora cada criterio es una
//!   puerta (`puertas[]`: CUMPLE/NO_CUMPLE/NOT_MEASURED + detalle)
//!   y el veredicto se deriva de ellas.
//! - Muestra mínima para afirmar p99: con 30 cuadros el p99 es el
//!   máximo (un pico condena o absuelve sin estadística). Certificar
//!   4K60 exige ≥[`MIN_CUADROS_CERT`] cuadros medidos; por debajo el
//!   resultado es `CERTIFICADO_PARCIAL` (medido, sin afirmar 4K60),
//!   salvo fallo sostenido (p95 > presupuesto), que sí condena.
//! - Resolución menor que 4K tampoco certifica 4K60: parcial.
//! - Cuadros descartados (latencia > presupuesto), fps sostenido,
//!   jitter p99−p50, min/media/max junto a p50/p95/p99.
//! - Puerta VRAM: asignada ≤ presupuesto (75 % de la total leída);
//!   sin presupuesto legible queda NOT_MEASURED y el veredicto baja
//!   a parcial, nunca se asume que cabe.
//! - Entorno reproducible (SO/arquitectura/backend/driver del
//!   adaptador) y recibo sha256 del informe canónico, para que el
//!   parte entre en la caché de evidencias y sea comparable entre
//!   máquinas y sesiones.
//! - Patrón por banda repetida: v1 materializaba fondo+capa 4K
//!   completos (~265 MB RAM); el grafo residente trabaja por bandas
//!   independientes, así que basta una banda determinista repetida
//!   (~31 MB a 3840×256) con el mismo trabajo por píxel.
//! - Calentamiento declarado y no medido (def. 10 cuadros).
//!
//! En una VM sin GPU física el informe es `NOT_MEASURED` con la
//! causa exacta (sin adaptador, adaptador software/CPU, compilación
//! sin feature `gpu`): jamás se certifica desde emulación. En
//! hardware real el mismo binario, sin cambiar código, produce
//! `CERTIFICADO` / `CERTIFICADO_PARCIAL` / `NO_CUMPLE` con cifras.

use crate::compositor::{Blend, Pixel};
use crate::gpu::Backend;
use crate::tiles::Provider;
use std::time::Instant;

/// Presupuesto de cuadro 4K60.
pub const PRESUPUESTO_4K60_MS: f64 = 1000.0 / 60.0;
/// Versión del esquema del informe.
pub const ESQUEMA_CERT: u32 = 2;
/// Cuadros mínimos para que un p99 afirme algo (≥1 cuadro esperado
/// por encima del percentil con margen; 120 = 2 s a 60 fps).
pub const MIN_CUADROS_CERT: usize = 120;
/// Tolerancia de paridad GPU↔CPU (f32 residente vs referencia CPU).
pub const TOL_PARIDAD: f32 = 1e-4;
/// Tolerancia del paso HDR PQ/HLG por el grafo.
pub const TOL_HDR: f64 = 1e-5;
/// Fracción máxima de cuadros descartados compatible con 4K60
/// sostenido (coherente con exigir p99 ≤ presupuesto).
pub const MAX_DESCARTADOS_PCT: f64 = 1.0;

#[derive(Clone, Copy, Debug)]
pub struct OpcionesCert {
    pub ancho: usize,
    pub alto: usize,
    pub cuadros: usize,
    /// Filas por banda residente (capacidad de superficie).
    pub banda_filas: usize,
    /// Cuadros de calentamiento no medidos antes de medir.
    pub calentamiento: usize,
}

impl Default for OpcionesCert {
    fn default() -> Self {
        Self {
            ancho: 3840,
            alto: 2160,
            // 180 = 3 s a 60 fps: p99 con muestra suficiente.
            cuadros: 180,
            banda_filas: 256,
            calentamiento: 10,
        }
    }
}

/// Píxel del patrón determinista (rampa + damero), idéntico en
/// cualquier máquina para comparar bancos.
fn pixel_patron(ancho: usize, alto: usize, x: usize, y: usize, cuadro: u64) -> Pixel {
    let u = x as f32 / ancho.max(1) as f32;
    let w = y as f32 / alto.max(1) as f32;
    let damero = if (x / 64 + y / 64 + cuadro as usize) % 2 == 0 {
        0.25
    } else {
        0.0
    };
    Pixel {
        rgb: [u * 0.8 + damero, w * 0.8, (u + w) * 0.4],
        a: 1.0,
    }
}

/// Patrón completo determinista reproducible (sin RNG ni archivos).
pub fn patron(ancho: usize, alto: usize, cuadro: u64) -> Vec<Pixel> {
    let mut v = Vec::with_capacity(ancho * alto);
    for y in 0..alto {
        for x in 0..ancho {
            v.push(pixel_patron(ancho, alto, x, y, cuadro));
        }
    }
    v
}

/// Una banda del patrón (filas `y0..y0+filas` de la imagen
/// `ancho×alto`): el harness repite la primera banda en todas las
/// posiciones porque el grafo residente es independiente por banda.
fn patron_banda(ancho: usize, alto: usize, y0: usize, filas: usize, cuadro: u64) -> Vec<Pixel> {
    let mut v = Vec::with_capacity(ancho * filas);
    for y in y0..y0 + filas {
        for x in 0..ancho {
            v.push(pixel_patron(ancho, alto, x, y, cuadro));
        }
    }
    v
}

/// Estadísticas de latencia por cuadro (ms), puras y comprobables
/// sin GPU: la misma función juzga el banco real y los tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estadisticas {
    pub cuadros: usize,
    pub min_ms: f64,
    pub media_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    /// Cuadros por encima del presupuesto (descartados a 60 fps).
    pub descartados: usize,
}

impl Estadisticas {
    pub fn desde(tiempos_ms: &[f64]) -> Option<Self> {
        if tiempos_ms.is_empty() || tiempos_ms.iter().any(|t| !t.is_finite() || *t < 0.0) {
            return None;
        }
        let mut ordenados = tiempos_ms.to_vec();
        ordenados.sort_by(f64::total_cmp);
        let en = |q: f64| {
            let i = ((ordenados.len() as f64 * q).ceil() as usize).clamp(1, ordenados.len()) - 1;
            ordenados[i]
        };
        Some(Self {
            cuadros: ordenados.len(),
            min_ms: ordenados[0],
            media_ms: ordenados.iter().sum::<f64>() / ordenados.len() as f64,
            p50_ms: en(0.50),
            p95_ms: en(0.95),
            p99_ms: en(0.99),
            max_ms: ordenados[ordenados.len() - 1],
            descartados: ordenados
                .iter()
                .filter(|t| **t > PRESUPUESTO_4K60_MS)
                .count(),
        })
    }

    pub fn descartados_pct(&self) -> f64 {
        self.descartados as f64 * 100.0 / self.cuadros as f64
    }

    /// fps que sostiene la media medida (no el pico).
    pub fn fps_sostenido(&self) -> f64 {
        if self.media_ms > 0.0 {
            1000.0 / self.media_ms
        } else {
            0.0
        }
    }

    pub fn jitter_ms(&self) -> f64 {
        self.p99_ms - self.p50_ms
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "min": self.min_ms, "media": self.media_ms,
            "p50": self.p50_ms, "p95": self.p95_ms,
            "p99": self.p99_ms, "max": self.max_ms,
            "jitter_p99_p50": self.jitter_ms(),
        })
    }
}

/// Estado de una puerta de certificación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Puerta {
    Cumple,
    NoCumple,
    NotMeasured,
}

impl Puerta {
    fn as_str(self) -> &'static str {
        match self {
            Puerta::Cumple => "CUMPLE",
            Puerta::NoCumple => "NO_CUMPLE",
            Puerta::NotMeasured => "NOT_MEASURED",
        }
    }
}

/// Entradas medidas del juicio (puras: el juicio no toca hardware).
#[derive(Clone, Copy, Debug)]
pub struct Medidas {
    pub ancho: usize,
    pub alto: usize,
    pub estadisticas: Estadisticas,
    pub paridad_error_max: f32,
    /// Error del paso HDR por el grafo; `None` = no medido.
    pub hdr_error_max: Option<f64>,
    pub vram_asignada_bytes: Option<u64>,
    pub vram_presupuesto_mib: Option<u64>,
}

/// Juicio completo: puertas por criterio + veredicto derivado.
/// `CERTIFICADO` exige todas las puertas CUMPLE (incluida 4K60 con
/// muestra y resolución suficientes); cualquier NO_CUMPLE condena;
/// NOT_MEASURED sin condena baja a `CERTIFICADO_PARCIAL`.
pub fn juzgar(m: &Medidas) -> (Vec<(&'static str, Puerta, String)>, &'static str, bool) {
    let e = &m.estadisticas;
    let es_4k = m.ancho >= 3840 && m.alto >= 2160;
    let muestra_ok = e.cuadros >= MIN_CUADROS_CERT;

    let paridad = if m.paridad_error_max <= TOL_PARIDAD {
        Puerta::Cumple
    } else {
        Puerta::NoCumple
    };
    let hdr = match m.hdr_error_max {
        Some(err) if err <= TOL_HDR => Puerta::Cumple,
        Some(_) => Puerta::NoCumple,
        None => Puerta::NotMeasured,
    };
    // Latencia: p95 por encima del presupuesto es fallo sostenido
    // y condena con cualquier muestra; p99 solo condena (o
    // certifica) con muestra suficiente y resolución 4K.
    let latencia = if e.p95_ms > PRESUPUESTO_4K60_MS {
        Puerta::NoCumple
    } else if !es_4k || !muestra_ok {
        Puerta::NotMeasured
    } else if e.p99_ms <= PRESUPUESTO_4K60_MS && e.descartados_pct() <= MAX_DESCARTADOS_PCT {
        Puerta::Cumple
    } else {
        Puerta::NoCumple
    };
    let vram = match (m.vram_asignada_bytes, m.vram_presupuesto_mib) {
        (Some(asignada), Some(presupuesto_mib)) => {
            if asignada <= presupuesto_mib * 1024 * 1024 {
                Puerta::Cumple
            } else {
                Puerta::NoCumple
            }
        }
        _ => Puerta::NotMeasured,
    };

    let puertas = vec![
        (
            "paridad_cpu",
            paridad,
            format!(
                "error_max={:.3e} tolerancia={:.0e}",
                m.paridad_error_max, TOL_PARIDAD
            ),
        ),
        (
            "hdr_grafo_pq_hlg",
            hdr,
            match m.hdr_error_max {
                Some(err) => format!("error_max={err:.3e} tolerancia={TOL_HDR:.0e}"),
                None => "paso HDR por el grafo no medido".into(),
            },
        ),
        (
            "latencia_4k60",
            latencia,
            if !es_4k {
                format!(
                    "resolucion {}x{} < 3840x2160: no afirma 4K60 (p99={:.3} ms)",
                    m.ancho, m.alto, e.p99_ms
                )
            } else if !muestra_ok {
                format!(
                    "muestra {} < {} cuadros: p99 sin estadistica (p50={:.3} p95={:.3} p99={:.3} ms)",
                    e.cuadros, MIN_CUADROS_CERT, e.p50_ms, e.p95_ms, e.p99_ms
                )
            } else {
                format!(
                    "p99={:.3} ms presupuesto={:.3} ms descartados={}/{} ({:.2}%)",
                    e.p99_ms,
                    PRESUPUESTO_4K60_MS,
                    e.descartados,
                    e.cuadros,
                    e.descartados_pct()
                )
            },
        ),
        (
            "vram_presupuesto",
            vram,
            match (m.vram_asignada_bytes, m.vram_presupuesto_mib) {
                (Some(a), Some(p)) => {
                    format!("asignada={a} B presupuesto={p} MiB (75% de la total leida)")
                }
                (Some(a), None) => {
                    format!("asignada={a} B; presupuesto no legible en este adaptador")
                }
                _ => "VRAM asignada no contada".into(),
            },
        ),
    ];

    let cumple_4k60 = latencia == Puerta::Cumple;
    let veredicto = if puertas.iter().any(|(_, p, _)| *p == Puerta::NoCumple) {
        "NO_CUMPLE"
    } else if puertas.iter().all(|(_, p, _)| *p == Puerta::Cumple) {
        "CERTIFICADO"
    } else {
        "CERTIFICADO_PARCIAL"
    };
    (puertas, veredicto, cumple_4k60)
}

fn puertas_json(puertas: &[(&str, Puerta, String)]) -> serde_json::Value {
    serde_json::Value::Array(
        puertas
            .iter()
            .map(|(nombre, estado, detalle)| {
                serde_json::json!({
                    "criterio": nombre,
                    "estado": estado.as_str(),
                    "detalle": detalle,
                })
            })
            .collect(),
    )
}

/// Entorno reproducible del parte: lo que hay que saber para
/// comparar dos certificaciones (o para saber que no son
/// comparables). Monitor HDR y zero-copy se declaran aparte.
fn entorno_json(adaptador: Option<&serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "so": std::env::consts::OS,
        "arquitectura": std::env::consts::ARCH,
        "backend": adaptador.and_then(|a| a["backend"].as_str()),
        "driver": adaptador.and_then(|a| a["driver"].as_str()),
        "driver_info": adaptador.and_then(|a| a["driver_info"].as_str()),
        "monitor_hdr_fisico": {
            "estado": "NOT_MEASURED",
            "causa": "este harness no enumera EDID ni presenta a pantalla; HDR certificado aqui = curvas PQ/HLG CPU + paso por el grafo, no el monitor",
        },
    })
}

/// Sella el informe con su sha256 canónico (sin el propio recibo):
/// el parte entra tal cual en la caché de evidencias y dos partes
/// con el mismo recibo son el mismo parte.
fn sellar(mut informe: serde_json::Value) -> serde_json::Value {
    let canonico = serde_json::to_string(&informe).unwrap_or_default();
    let recibo = douno_core::evidencia_cache::sha256_hex(canonico.as_bytes());
    informe["recibo_sha256"] = serde_json::Value::String(recibo);
    informe
}

/// Referencia CPU del mismo grafo: mezcla normal de la capa sobre
/// el fondo + exposición residente (ganancia 1.25, fuerza 0.75).
fn referencia_cpu(fondo: &[Pixel], capa: &[Pixel]) -> Vec<Pixel> {
    fondo
        .iter()
        .zip(capa)
        .map(|(f, c)| {
            let mezclado = c.over(*f, Blend::Normal);
            let expect = crate::looks::gamut(mezclado.rgb.map(|x| x * 1.25));
            Pixel {
                rgb: std::array::from_fn(|i| {
                    mezclado.rgb[i] + 0.75 * (expect[i] - mezclado.rgb[i])
                }),
                a: mezclado.a,
            }
        })
        .collect()
}

/// Roundtrip CPU PQ/HLG del banco HDR (siempre medible; la parte
/// GPU se declara aparte y puede ser NOT_MEASURED).
fn banco_hdr_cpu() -> serde_json::Value {
    let mut error_pq = 0.0f64;
    for nits in [
        0.0, 0.1, 1.0, 10.0, 100.0, 203.0, 400.0, 1000.0, 4000.0, 10000.0,
    ] {
        let codigo = crate::hdr::pq_encode(nits);
        error_pq = error_pq.max((crate::hdr::pq_decode(codigo) - nits).abs());
    }
    let mut error_hlg = 0.0f64;
    for codigo in [0.0f64, 0.25, 0.5, 0.75, 1.0] {
        let escena = douno_color::advanced::hlg_scene(codigo as f32);
        let vuelta = douno_color::craft_full::hlg_oetf(escena);
        error_hlg = error_hlg.max((f64::from(vuelta) - codigo).abs());
    }
    serde_json::json!({
        "pq_roundtrip_max_error_nits": error_pq,
        "hlg_roundtrip_max_error_codigo": error_hlg,
        "alcance": "CPU: curvas PQ (ST 2084) y HLG (BT.2100) del banco; monitor físico HDR no medido por este harness",
    })
}

/// Ejecuta la certificación y devuelve el informe JSON completo.
/// Nunca entra en pánico por ausencia de GPU: eso es un resultado.
pub fn ejecutar(opciones: OpcionesCert) -> serde_json::Value {
    let ancho = opciones.ancho.max(2);
    let alto = opciones.alto.max(2);
    let cuadros = opciones.cuadros.clamp(1, 3600);
    let banda = opciones.banda_filas.clamp(1, alto);
    let calentamiento = opciones.calentamiento.min(600);
    let capacidad = ancho * banda;
    let adaptador_sistema = douno_performance::fisico::detectar_adaptador();

    let mut backend = match Backend::new(Provider::Auto, capacidad) {
        Ok(b) => b,
        Err(e) => {
            return informe_not_measured(
                &opciones,
                format!("backend residente no creado: {e}"),
                &adaptador_sistema,
            );
        }
    };
    let Some(fisico) = backend.physical_adapter() else {
        let causa = match backend.adapter_report() {
            Some(r) => format!(
                "adaptador no físico ({} / {}): software o CPU, no certifica",
                r["name"], r["device_type"]
            ),
            None => backend
                .abstencion()
                .unwrap_or("sin adaptador gráfico real")
                .to_string(),
        };
        return informe_not_measured(&opciones, causa, &adaptador_sistema);
    };

    // Banda determinista repetida: mismo trabajo por píxel que el
    // cuadro completo sin materializar fondo+capa enteros.
    let fondo_banda = patron_banda(ancho, alto, 0, banda, 0);
    let capa_banda: Vec<Pixel> = patron_banda(ancho, alto, 0, banda, 1)
        .into_iter()
        .map(|p| Pixel {
            rgb: p.rgb.map(|v| v * 0.5),
            a: 0.6,
        })
        .collect();
    let bandas = alto.div_ceil(banda);
    let correr_cuadro = |backend: &mut Backend| -> Result<Vec<Pixel>, String> {
        let mut primera_banda = Vec::new();
        let mut y = 0;
        while y < alto {
            let filas = banda.min(alto - y);
            let n = filas * ancho;
            backend
                .resident_begin(&fondo_banda[..n])
                .map_err(|e| e.to_string())?;
            backend
                .resident_push(&capa_banda[..n], Blend::Normal)
                .map_err(|e| e.to_string())?;
            backend
                .resident_exposure(1.25, 0.75)
                .map_err(|e| e.to_string())?;
            let mut banda_salida = vec![Pixel::default(); n];
            backend
                .resident_finish(&mut banda_salida)
                .map_err(|e| e.to_string())?;
            if y == 0 {
                primera_banda = banda_salida;
            }
            y += filas;
        }
        Ok(primera_banda)
    };

    // Calentamiento no medido; la primera banda del último cuadro
    // de calentamiento (o de uno extra si calentamiento=0) da la
    // paridad contra CPU.
    let mut primera = None;
    for _ in 0..calentamiento.max(1) {
        match correr_cuadro(&mut backend) {
            Ok(v) => primera = Some(v),
            Err(e) => {
                return informe_not_measured(
                    &opciones,
                    format!("grafo residente falló en adaptador físico: {e}"),
                    &adaptador_sistema,
                );
            }
        }
    }
    let primera = primera.expect("al menos un cuadro de calentamiento");
    let referencia = referencia_cpu(&fondo_banda, &capa_banda);
    let error_max = primera
        .iter()
        .zip(&referencia)
        .flat_map(|(a, b)| (0..3).map(move |i| (a.rgb[i] - b.rgb[i]).abs()))
        .fold(0.0f32, f32::max);

    let mut tiempos = Vec::with_capacity(cuadros);
    for _ in 0..cuadros {
        let t0 = Instant::now();
        if let Err(e) = correr_cuadro(&mut backend) {
            return informe_not_measured(
                &opciones,
                format!("grafo residente falló midiendo: {e}"),
                &adaptador_sistema,
            );
        }
        tiempos.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let estadisticas = Estadisticas::desde(&tiempos).expect("tiempos medidos finitos");

    // HDR por el grafo: códigos PQ/HLG como valores residentes
    // con exposición neutra deben volver sin pérdida > 1e-5.
    let hdr_gpu = banco_hdr_gpu(&mut backend);
    let medidas = Medidas {
        ancho,
        alto,
        estadisticas,
        paridad_error_max: error_max,
        hdr_error_max: hdr_gpu["error_max"].as_f64(),
        vram_asignada_bytes: backend.vram_asignada_bytes(),
        vram_presupuesto_mib: adaptador_sistema.vram_presupuesto_mib(),
    };
    let (puertas, veredicto, cumple_4k60) = juzgar(&medidas);

    sellar(serde_json::json!({
        "esquema": ESQUEMA_CERT,
        "veredicto": veredicto,
        "puertas": puertas_json(&puertas),
        "entorno": entorno_json(Some(&fisico)),
        "adaptador": fisico,
        "adaptador_sistema": adaptador_sistema.descripcion(),
        "resolucion": [ancho, alto],
        "cuadros_medidos": cuadros,
        "cuadros_calentamiento": calentamiento,
        "min_cuadros_cert": MIN_CUADROS_CERT,
        "banda_filas": banda,
        "bandas_por_cuadro": bandas,
        "latencia_cuadro_ms": estadisticas.json(),
        "presupuesto_4k60_ms": PRESUPUESTO_4K60_MS,
        "cumple_4k60": cumple_4k60,
        "cuadros_descartados": estadisticas.descartados,
        "descartados_pct": estadisticas.descartados_pct(),
        "fps_sostenido": estadisticas.fps_sostenido(),
        "paridad_cpu_error_max": error_max,
        "vram_asignada_bytes": medidas.vram_asignada_bytes,
        "vram_presupuesto_mib": medidas.vram_presupuesto_mib,
        "despachos": backend.dispatches,
        "envios": backend.submits,
        "zero_copy_d3d11_dxgi": {
            "estado": "NOT_MEASURED",
            "causa": "ninguna superficie compartida D3D11/DXGI creada y leída sin copia por este harness; subida/bajada contadas en la latencia, copia cobrada en Roofline",
        },
        "hdr": {"cpu": banco_hdr_cpu(), "gpu": hdr_gpu},
        "patron": "determinista rampa+damero por banda repetida (reproducible sin archivos; memoria de patron = una banda)",
        "memoria_patron_bytes": (fondo_banda.len() + capa_banda.len()) * std::mem::size_of::<Pixel>(),
    }))
}

fn banco_hdr_gpu(backend: &mut Backend) -> serde_json::Value {
    let codigos: Vec<f32> = [0.0f64, 0.1, 1.0, 100.0, 203.0, 1000.0, 4000.0, 10000.0]
        .iter()
        .map(|n| crate::hdr::pq_encode(*n) as f32)
        .chain([0.0, 0.25, 0.5, 0.75, 1.0])
        .collect();
    let entrada: Vec<Pixel> = codigos
        .iter()
        .map(|c| Pixel {
            rgb: [*c; 3],
            a: 1.0,
        })
        .collect();
    let resultado = (|| -> Result<Vec<Pixel>, String> {
        backend
            .resident_begin(&entrada)
            .map_err(|e| e.to_string())?;
        backend
            .resident_exposure(1.0, 0.0)
            .map_err(|e| e.to_string())?;
        let mut salida = vec![Pixel::default(); entrada.len()];
        backend
            .resident_finish(&mut salida)
            .map_err(|e| e.to_string())?;
        Ok(salida)
    })();
    match resultado {
        Ok(salida) => {
            let error = entrada
                .iter()
                .zip(&salida)
                .flat_map(|(a, b)| (0..3).map(move |i| (a.rgb[i] - b.rgb[i]).abs()))
                .fold(0.0f32, f32::max);
            serde_json::json!({
                "estado": "MEDIDO_EN_HARDWARE",
                "valores_pq_hlg": codigos.len(),
                "error_max": error,
            })
        }
        Err(e) => serde_json::json!({
            "estado": "NOT_MEASURED",
            "causa": format!("paso HDR por grafo residente falló: {e}"),
            "error_max": null,
        }),
    }
}

fn informe_not_measured(
    opciones: &OpcionesCert,
    causa: String,
    adaptador_sistema: &douno_performance::fisico::EstadoAdaptador,
) -> serde_json::Value {
    sellar(serde_json::json!({
        "esquema": ESQUEMA_CERT,
        "veredicto": "NOT_MEASURED",
        "causa": causa,
        "puertas": [
            {"criterio": "adaptador_fisico", "estado": "NOT_MEASURED",
             "detalle": "sin GPU fisica utilizable en este entorno; ninguna puerta medida"},
            {"criterio": "paridad_cpu", "estado": "NOT_MEASURED", "detalle": "sin grafo residente que comparar"},
            {"criterio": "hdr_grafo_pq_hlg", "estado": "NOT_MEASURED", "detalle": "sin GPU fisica; banco HDR CPU si medido"},
            {"criterio": "latencia_4k60", "estado": "NOT_MEASURED", "detalle": "sin latencias de hardware"},
            {"criterio": "vram_presupuesto", "estado": "NOT_MEASURED", "detalle": "sin asignaciones GPU que contar"},
        ],
        "entorno": entorno_json(None),
        "adaptador_sistema": adaptador_sistema.descripcion(),
        "resolucion": [opciones.ancho, opciones.alto],
        "cuadros_medidos": 0,
        "cuadros_calentamiento": opciones.calentamiento,
        "min_cuadros_cert": MIN_CUADROS_CERT,
        "latencia_cuadro_ms": null,
        "presupuesto_4k60_ms": PRESUPUESTO_4K60_MS,
        "cumple_4k60": null,
        "cuadros_descartados": null,
        "fps_sostenido": null,
        "paridad_cpu_error_max": null,
        "vram_asignada_bytes": null,
        "vram_presupuesto_mib": adaptador_sistema.vram_presupuesto_mib(),
        "zero_copy_d3d11_dxgi": {
            "estado": "NOT_MEASURED",
            "causa": "sin adaptador físico que demuestre superficie compartida D3D11/DXGI sin copia; la transferencia se cobra como copia",
        },
        "hdr": {
            "cpu": banco_hdr_cpu(),
            "gpu": {"estado": "NOT_MEASURED", "causa": "sin GPU física en este entorno"},
        },
        "como_certificar": "ejecutar este mismo binario (edit-gpu-cert, feature gpu) en hardware con GPU física NVIDIA/AMD/Intel/Apple a 3840x2160 con >=120 cuadros; sin cambiar código produce CERTIFICADO/CERTIFICADO_PARCIAL/NO_CUMPLE con puertas por criterio",
        "patron": "determinista rampa+damero por banda repetida (reproducible sin archivos)",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn medidas_base(tiempos: &[f64]) -> Medidas {
        Medidas {
            ancho: 3840,
            alto: 2160,
            estadisticas: Estadisticas::desde(tiempos).unwrap(),
            paridad_error_max: 1e-6,
            hdr_error_max: Some(1e-7),
            vram_asignada_bytes: Some(64 * 1024 * 1024),
            vram_presupuesto_mib: Some(6144),
        }
    }

    #[test]
    fn harness_reporta_not_measured_o_certifica_sin_fingir() {
        // En VM sin GPU: NOT_MEASURED con causa y puertas. En
        // hardware real: veredicto derivado de puertas con cifras.
        // Nunca un veredicto sin cifras ni cifras sin adaptador.
        let informe = ejecutar(OpcionesCert {
            ancho: 640,
            alto: 360,
            cuadros: 3,
            banda_filas: 128,
            calentamiento: 1,
        });
        assert_eq!(informe["esquema"], ESQUEMA_CERT);
        assert_eq!(informe["recibo_sha256"].as_str().unwrap().len(), 64);
        assert!(informe["entorno"]["so"].as_str().is_some());
        assert_eq!(
            informe["entorno"]["monitor_hdr_fisico"]["estado"],
            "NOT_MEASURED"
        );
        match informe["veredicto"].as_str().unwrap() {
            "NOT_MEASURED" => {
                assert!(informe["causa"].as_str().is_some_and(|c| !c.is_empty()));
                assert!(informe["latencia_cuadro_ms"].is_null());
                assert_eq!(informe["zero_copy_d3d11_dxgi"]["estado"], "NOT_MEASURED");
                assert!(
                    informe["puertas"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|p| p["estado"] == "NOT_MEASURED")
                );
            }
            "CERTIFICADO" | "CERTIFICADO_PARCIAL" | "NO_CUMPLE" => {
                assert!(informe["latencia_cuadro_ms"]["p99"].as_f64().unwrap() > 0.0);
                assert!(informe["adaptador"]["name"].as_str().is_some());
                assert!(informe["vram_asignada_bytes"].as_u64().unwrap() > 0);
                // 640x360 con 3 cuadros jamás certifica 4K60.
                assert_ne!(informe["veredicto"], "CERTIFICADO");
                assert_eq!(informe["cumple_4k60"], false);
            }
            otro => panic!("veredicto desconocido: {otro}"),
        }
        // El banco HDR CPU siempre mide de verdad.
        assert!(
            informe["hdr"]["cpu"]["pq_roundtrip_max_error_nits"]
                .as_f64()
                .unwrap()
                < 1e-6
        );
        assert!(
            informe["hdr"]["cpu"]["hlg_roundtrip_max_error_codigo"]
                .as_f64()
                .unwrap()
                < 1e-5
        );
    }

    #[test]
    fn patron_reproducible_y_estadisticas() {
        assert_eq!(patron(64, 64, 0), patron(64, 64, 0));
        assert_ne!(patron(64, 64, 0), patron(64, 64, 1));
        // La banda repetida es exactamente el tramo del patrón.
        assert_eq!(
            patron_banda(64, 64, 0, 16, 0).as_slice(),
            &patron(64, 64, 0)[..64 * 16]
        );
        let e = Estadisticas::desde(&(1..=100).map(|i| i as f64).collect::<Vec<_>>()).unwrap();
        assert_eq!((e.p50_ms, e.p95_ms, e.p99_ms), (50.0, 95.0, 99.0));
        assert_eq!(e.descartados, 84); // > 16.667 ms
        assert!(Estadisticas::desde(&[]).is_none());
        assert!(Estadisticas::desde(&[f64::NAN]).is_none());
    }

    #[test]
    fn veredicto_no_certifica_con_p99_fuera_de_presupuesto() {
        // Regresión v1: paridad+HDR bien pero p99 lento a 4K con
        // muestra suficiente => NO_CUMPLE, nunca CERTIFICADO.
        let lentos = vec![20.0; 180];
        let (_, veredicto, cumple) = juzgar(&medidas_base(&lentos));
        assert_eq!(veredicto, "NO_CUMPLE");
        assert!(!cumple);

        // Todo dentro: CERTIFICADO y cumple_4k60.
        let rapidos = vec![10.0; 180];
        let (puertas, veredicto, cumple) = juzgar(&medidas_base(&rapidos));
        assert_eq!(veredicto, "CERTIFICADO");
        assert!(cumple);
        assert!(puertas.iter().all(|(_, p, _)| *p == Puerta::Cumple));
    }

    #[test]
    fn muestra_corta_o_resolucion_menor_es_parcial_no_certificado() {
        // Rápido pero 30 cuadros: p99 sin estadística => parcial.
        let (_, veredicto, cumple) = juzgar(&medidas_base(&vec![10.0; 30]));
        assert_eq!(veredicto, "CERTIFICADO_PARCIAL");
        assert!(!cumple);

        // Rápido y con muestra, pero 1080p: no afirma 4K60.
        let mut m = medidas_base(&vec![10.0; 180]);
        m.ancho = 1920;
        m.alto = 1080;
        let (_, veredicto, _) = juzgar(&m);
        assert_eq!(veredicto, "CERTIFICADO_PARCIAL");

        // Fallo sostenido (p95 lento) condena aun con muestra corta.
        let (_, veredicto, _) = juzgar(&medidas_base(&vec![20.0; 30]));
        assert_eq!(veredicto, "NO_CUMPLE");
    }

    #[test]
    fn puertas_vram_hdr_y_paridad_condenan_o_bajan_a_parcial() {
        let rapidos = vec![10.0; 180];
        // VRAM sobre presupuesto: NO_CUMPLE.
        let mut m = medidas_base(&rapidos);
        m.vram_asignada_bytes = Some(8192 * 1024 * 1024);
        assert_eq!(juzgar(&m).1, "NO_CUMPLE");
        // Presupuesto VRAM ilegible: parcial, no se asume que cabe.
        let mut m = medidas_base(&rapidos);
        m.vram_presupuesto_mib = None;
        assert_eq!(juzgar(&m).1, "CERTIFICADO_PARCIAL");
        // HDR no medido: parcial; HDR fuera de tolerancia: condena.
        let mut m = medidas_base(&rapidos);
        m.hdr_error_max = None;
        assert_eq!(juzgar(&m).1, "CERTIFICADO_PARCIAL");
        let mut m = medidas_base(&rapidos);
        m.hdr_error_max = Some(1e-3);
        assert_eq!(juzgar(&m).1, "NO_CUMPLE");
        // Paridad fuera de tolerancia: condena.
        let mut m = medidas_base(&rapidos);
        m.paridad_error_max = 1e-2;
        assert_eq!(juzgar(&m).1, "NO_CUMPLE");
        // Descartados >1% con p99 en presupuesto imposible por
        // construcción; 2 picos de 180 (1.11%) => p99 = pico.
        let mut tiempos = vec![10.0; 178];
        tiempos.extend([30.0, 30.0]);
        let e = Estadisticas::desde(&tiempos).unwrap();
        assert_eq!(e.descartados, 2);
        assert_eq!(juzgar(&medidas_base(&tiempos)).1, "NO_CUMPLE");
    }

    #[test]
    fn recibo_sha256_sella_el_informe() {
        let informe = sellar(serde_json::json!({"veredicto": "NOT_MEASURED", "n": 1}));
        let recibo = informe["recibo_sha256"].as_str().unwrap().to_string();
        assert_eq!(recibo.len(), 64);
        // Mismo contenido => mismo recibo; distinto => distinto.
        let otro = sellar(serde_json::json!({"veredicto": "NOT_MEASURED", "n": 1}));
        assert_eq!(otro["recibo_sha256"], recibo);
        let distinto = sellar(serde_json::json!({"veredicto": "NO_CUMPLE", "n": 1}));
        assert_ne!(distinto["recibo_sha256"], recibo);
    }
}
