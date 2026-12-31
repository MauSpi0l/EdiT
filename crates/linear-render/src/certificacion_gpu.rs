//! Harness de certificación GPU ejecutable (`edit-gpu-cert`).
//!
//! Detecta el adaptador real (wgpu: Vulkan/DX12/Metal), corre el
//! grafo residente por bandas sobre un patrón determinista
//! reproducible, mide p50/p95/p99 por cuadro contra el presupuesto
//! 4K60 (16.67 ms), cuenta VRAM asignada, comprueba paridad
//! numérica GPU↔CPU y paso de valores HDR PQ/HLG por el grafo, y
//! declara zero-copy D3D11/DXGI solo si una superficie compartida
//! se crea y se lee sin copia (hoy: abstención nombrada, la copia
//! se cobra).
//!
//! En una VM sin GPU física el informe es `NOT_MEASURED` con la
//! causa exacta (sin adaptador, adaptador software/CPU, compilación
//! sin feature `gpu`): jamás se certifica desde emulación. En
//! hardware real el mismo binario, sin cambiar código, produce
//! `CERTIFICADO` o `NO_CUMPLE` con las cifras medidas.

use crate::compositor::{Blend, Pixel};
use crate::gpu::Backend;
use crate::tiles::Provider;
use std::time::Instant;

/// Presupuesto de cuadro 4K60.
pub const PRESUPUESTO_4K60_MS: f64 = 1000.0 / 60.0;

#[derive(Clone, Copy, Debug)]
pub struct OpcionesCert {
    pub ancho: usize,
    pub alto: usize,
    pub cuadros: usize,
    /// Filas por banda residente (capacidad de superficie).
    pub banda_filas: usize,
}

impl Default for OpcionesCert {
    fn default() -> Self {
        Self {
            ancho: 3840,
            alto: 2160,
            cuadros: 30,
            banda_filas: 256,
        }
    }
}

/// Patrón determinista reproducible (sin RNG ni archivos): rampa
/// + damero, idéntico en cualquier máquina para comparar bancos.
pub fn patron(ancho: usize, alto: usize, cuadro: u64) -> Vec<Pixel> {
    let mut v = Vec::with_capacity(ancho * alto);
    for y in 0..alto {
        for x in 0..ancho {
            let u = x as f32 / ancho.max(1) as f32;
            let w = y as f32 / alto.max(1) as f32;
            let damero = if (x / 64 + y / 64 + cuadro as usize) % 2 == 0 {
                0.25
            } else {
                0.0
            };
            v.push(Pixel {
                rgb: [u * 0.8 + damero, w * 0.8, (u + w) * 0.4],
                a: 1.0,
            });
        }
    }
    v
}

fn percentiles(mut tiempos_ms: Vec<f64>) -> (f64, f64, f64) {
    tiempos_ms.sort_by(f64::total_cmp);
    let en = |q: f64| {
        let i = ((tiempos_ms.len() as f64 * q).ceil() as usize).clamp(1, tiempos_ms.len()) - 1;
        tiempos_ms[i]
    };
    (en(0.50), en(0.95), en(0.99))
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
    let cuadros = opciones.cuadros.clamp(1, 600);
    let banda = opciones.banda_filas.clamp(1, alto);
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

    // Grafo residente por bandas: fondo -> mezcla -> exposición.
    let fondo = patron(ancho, alto, 0);
    let capa: Vec<Pixel> = patron(ancho, alto, 1)
        .into_iter()
        .map(|p| Pixel {
            rgb: p.rgb.map(|v| v * 0.5),
            a: 0.6,
        })
        .collect();
    let correr_cuadro = |backend: &mut Backend| -> Result<Vec<Pixel>, String> {
        let mut salida = Vec::with_capacity(ancho * alto);
        let mut y = 0;
        while y < alto {
            let filas = banda.min(alto - y);
            let tramo = y * ancho..(y + filas) * ancho;
            backend
                .resident_begin(&fondo[tramo.clone()])
                .map_err(|e| e.to_string())?;
            backend
                .resident_push(&capa[tramo.clone()], Blend::Normal)
                .map_err(|e| e.to_string())?;
            backend
                .resident_exposure(1.25, 0.75)
                .map_err(|e| e.to_string())?;
            let mut banda_salida = vec![Pixel::default(); filas * ancho];
            backend
                .resident_finish(&mut banda_salida)
                .map_err(|e| e.to_string())?;
            salida.extend(banda_salida);
            y += filas;
        }
        Ok(salida)
    };

    // Calentamiento no medido + paridad contra CPU.
    let primera = match correr_cuadro(&mut backend) {
        Ok(v) => v,
        Err(e) => {
            return informe_not_measured(
                &opciones,
                format!("grafo residente falló en adaptador físico: {e}"),
                &adaptador_sistema,
            );
        }
    };
    let referencia = referencia_cpu(&fondo, &capa);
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
    let (p50, p95, p99) = percentiles(tiempos);
    let cumple_4k60 = ancho >= 3840 && alto >= 2160 && p99 <= PRESUPUESTO_4K60_MS;
    let paridad = error_max <= 1e-4;

    // HDR por el grafo: códigos PQ/HLG como valores residentes
    // con exposición neutra deben volver sin pérdida > 1e-5.
    let hdr_gpu = banco_hdr_gpu(&mut backend);

    serde_json::json!({
        "veredicto": if paridad && hdr_gpu["error_max"].as_f64().is_some_and(|e| e <= 1e-5) {
            "CERTIFICADO"
        } else {
            "NO_CUMPLE"
        },
        "adaptador": fisico,
        "adaptador_sistema": adaptador_sistema.descripcion(),
        "resolucion": [ancho, alto],
        "cuadros_medidos": cuadros,
        "banda_filas": banda,
        "latencia_cuadro_ms": {"p50": p50, "p95": p95, "p99": p99},
        "presupuesto_4k60_ms": PRESUPUESTO_4K60_MS,
        "cumple_4k60": cumple_4k60,
        "paridad_cpu_error_max": error_max,
        "vram_asignada_bytes": backend.vram_asignada_bytes(),
        "vram_presupuesto_mib": adaptador_sistema.vram_presupuesto_mib(),
        "despachos": backend.dispatches,
        "envios": backend.submits,
        "zero_copy_d3d11_dxgi": {
            "estado": "NOT_MEASURED",
            "causa": "ninguna superficie compartida D3D11/DXGI creada y leída sin copia por este harness; subida/bajada contadas en la latencia, copia cobrada en Roofline",
        },
        "hdr": {"cpu": banco_hdr_cpu(), "gpu": hdr_gpu},
        "patron": "determinista rampa+damero (reproducible sin archivos)",
    })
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
    serde_json::json!({
        "veredicto": "NOT_MEASURED",
        "causa": causa,
        "adaptador_sistema": adaptador_sistema.descripcion(),
        "resolucion": [opciones.ancho, opciones.alto],
        "cuadros_medidos": 0,
        "latencia_cuadro_ms": null,
        "presupuesto_4k60_ms": PRESUPUESTO_4K60_MS,
        "cumple_4k60": null,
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
        "como_certificar": "ejecutar este mismo binario (edit-gpu-cert, feature gpu) en hardware con GPU física NVIDIA/AMD/Intel/Apple; sin cambiar código produce CERTIFICADO/NO_CUMPLE",
        "patron": "determinista rampa+damero (reproducible sin archivos)",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harness_reporta_not_measured_o_certifica_sin_fingir() {
        // En VM sin GPU: NOT_MEASURED con causa. En hardware real
        // (CI con GPU): CERTIFICADO/NO_CUMPLE con latencias. Nunca
        // un veredicto sin cifras ni cifras sin adaptador físico.
        let informe = ejecutar(OpcionesCert {
            ancho: 640,
            alto: 360,
            cuadros: 3,
            banda_filas: 128,
        });
        match informe["veredicto"].as_str().unwrap() {
            "NOT_MEASURED" => {
                assert!(informe["causa"].as_str().is_some_and(|c| !c.is_empty()));
                assert!(informe["latencia_cuadro_ms"].is_null());
                assert_eq!(informe["zero_copy_d3d11_dxgi"]["estado"], "NOT_MEASURED");
            }
            "CERTIFICADO" | "NO_CUMPLE" => {
                assert!(informe["latencia_cuadro_ms"]["p99"].as_f64().unwrap() > 0.0);
                assert!(informe["adaptador"]["name"].as_str().is_some());
                assert!(informe["vram_asignada_bytes"].as_u64().unwrap() > 0);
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
    fn patron_reproducible_y_percentiles() {
        assert_eq!(patron(64, 64, 0), patron(64, 64, 0));
        assert_ne!(patron(64, 64, 0), patron(64, 64, 1));
        let (p50, p95, p99) = percentiles((1..=100).map(|i| i as f64).collect());
        assert_eq!((p50, p95, p99), (50.0, 95.0, 99.0));
    }
}
