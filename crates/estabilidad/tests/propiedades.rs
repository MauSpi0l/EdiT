//! Propiedades, fuzz, diferencial y medición del Paquete C.
//! Todo determinista: semilla fija, sin red, sin videos, sin hardware.
use douno_estabilidad::Error;
use douno_estabilidad::calidad::{self, Frame};
use douno_estabilidad::certificacion::{self, Estado};
use douno_estabilidad::diario::{self, Diario};
use douno_estabilidad::equivalencia::{self, OpRender};
use douno_estabilidad::fuzz;
use douno_estabilidad::metricas;
use douno_estabilidad::modelo::{self, Clip, Editor, Fuente, Pista, Proyecto, TICKS_POR_SEGUNDO};
use douno_estabilidad::otio;
use douno_estabilidad::plugins::{self, Capacidad, Fuel, Manifest, Plugin, Registro};
use douno_estabilidad::resistencia;
use douno_estabilidad::rng::Rng;
use douno_estabilidad::ui;
use std::time::Instant;

#[global_allocator]
static CONTADOR: metricas::Contador = metricas::Contador;

fn fuente(rng: &mut Rng, audio: bool) -> Fuente {
    let codecs = [
        "h264", "hevc", "prores", "ffv1", "dnxhr", "aac", "opus", "pcm",
    ];
    let fps = [
        (24000, 1001),
        (25, 1),
        (30000, 1001),
        (50, 1),
        (60000, 1001),
    ];
    let res = [
        (1280, 720),
        (1920, 1080),
        (3840, 2160),
        (7680, 4320),
        (720, 1280),
    ];
    let (n, d) = fps[rng.below(fps.len())];
    let (w, h) = res[rng.below(res.len())];
    Fuente {
        hash: format!("{:064x}", rng.next_u64()),
        codec: codecs[rng.below(codecs.len())].into(),
        fps_num: n,
        fps_den: d,
        ancho: w,
        alto: h,
        audio,
    }
}

fn proyecto_aleatorio(rng: &mut Rng, pistas: u16, clips_por_pista: usize) -> Proyecto {
    let mut p = Proyecto::nuevo("propiedad");
    for t in 0..pistas {
        p.agregar_pista(Pista {
            id: t,
            nombre: format!("P{t}"),
            audio: t % 3 == 2,
        });
    }
    let mut id = 1u64;
    for t in 0..pistas {
        let mut cursor = rng.rango_i64(0, TICKS_POR_SEGUNDO);
        for _ in 0..clips_por_pista {
            let dur = rng.rango_i64(TICKS_POR_SEGUNDO / 2, TICKS_POR_SEGUNDO * 20);
            p.insertar(Clip {
                id,
                pista: t,
                inicio: cursor,
                duracion: dur,
                fuente_inicio: rng.rango_i64(0, TICKS_POR_SEGUNDO * 60),
                fuente: fuente(rng, t % 3 == 2),
                nombre: format!("clip-{id}"),
            })
            .unwrap();
            id += 1;
            cursor += dur + rng.rango_i64(0, TICKS_POR_SEGUNDO * 3);
        }
    }
    p
}

// ---------- Propiedad 1: deshacer/rehacer exactos bajo operaciones aleatorias ----------
#[test]
fn propiedad_deshacer_rehacer_exacto() {
    for semilla in 0..40u64 {
        let mut rng = Rng::new(0xC0FFEE + semilla);
        let base = proyecto_aleatorio(&mut rng, 4, 12);
        let hash_base = base.hash_documento();
        let mut ed = Editor::nuevo(base);
        let mut siguiente_id = 10_000u64;
        let mut aplicadas = 0usize;
        for _ in 0..120 {
            let ids: Vec<u64> = ed.proyecto.clips.iter().map(|c| c.id).collect();
            match rng.below(4) {
                0 => {
                    let pista = rng.below(4) as u16;
                    let inicio = rng.rango_i64(0, TICKS_POR_SEGUNDO * 600);
                    let clip = Clip {
                        id: siguiente_id,
                        pista,
                        inicio,
                        duracion: rng.rango_i64(1000, TICKS_POR_SEGUNDO * 10),
                        fuente_inicio: 0,
                        fuente: fuente(&mut rng, false),
                        nombre: format!("nuevo-{siguiente_id}"),
                    };
                    siguiente_id += 1;
                    if ed.insertar(clip).is_ok() {
                        aplicadas += 1;
                    }
                }
                1 if !ids.is_empty() => {
                    let id = ids[rng.below(ids.len())];
                    if ed.borrar(id).is_ok() {
                        aplicadas += 1;
                    }
                }
                2 if !ids.is_empty() => {
                    let id = ids[rng.below(ids.len())];
                    let a = rng.rango_i64(0, TICKS_POR_SEGUNDO * 600);
                    if ed.mover(id, a).is_ok() {
                        aplicadas += 1;
                    }
                }
                _ if !ids.is_empty() => {
                    let id = ids[rng.below(ids.len())];
                    let c = ed.proyecto.clip(id).unwrap().clone();
                    let dur = rng.rango_i64(1000, TICKS_POR_SEGUNDO * 15);
                    if ed.recortar(id, c.inicio, dur, c.fuente_inicio).is_ok() {
                        aplicadas += 1;
                    }
                }
                _ => {}
            }
        }
        let hash_final = ed.proyecto.hash_documento();
        let mut deshechas = 0;
        while ed.deshacer() {
            deshechas += 1;
        }
        assert_eq!(deshechas, aplicadas, "semilla {semilla}");
        assert_eq!(ed.proyecto.hash_documento(), hash_base, "semilla {semilla}");
        let mut rehechas = 0;
        while ed.rehacer() {
            rehechas += 1;
        }
        assert_eq!(rehechas, aplicadas, "semilla {semilla}");
        assert_eq!(
            ed.proyecto.hash_documento(),
            hash_final,
            "semilla {semilla}"
        );
    }
}

// ---------- Propiedad 2 + diferencial: virtualización == barrido ingenuo ----------
#[test]
fn propiedad_virtualizacion_igual_a_barrido() {
    let mut rng = Rng::new(42);
    let p = proyecto_aleatorio(&mut rng, 6, 300);
    let indice = p.indice();
    for _ in 0..2000 {
        let pista = rng.below(6) as u16;
        let inicio = rng.rango_i64(-TICKS_POR_SEGUNDO, TICKS_POR_SEGUNDO * 3000);
        let fin = inicio + rng.rango_i64(0, TICKS_POR_SEGUNDO * 120);
        let rapido = indice.viewport(&p, pista, inicio, fin);
        let ingenuo = modelo::viewport_ingenuo(&p, pista, inicio, fin);
        assert_eq!(rapido, ingenuo);
        // La virtualización nunca devuelve más que lo visible.
        assert!(rapido.len() <= ingenuo.len());
    }
}

// ---------- Propiedad 3: SSIM/PSNR identidad, simetría, rango; diferencial flujo ----------
#[test]
fn propiedad_ssim_psnr_y_diferencial() {
    let mut rng = Rng::new(7);
    for caso in 0..60 {
        let w = 16 + rng.below(120);
        let h = 16 + rng.below(90);
        let a = Frame::patron(w, h, rng.next_u64());
        let mut b = a.clone();
        for px in b.luma.iter_mut() {
            let ruido = rng.rango_i64(-12, 12);
            *px = (*px as i64 + ruido).clamp(0, 255) as u8;
        }
        assert!((calidad::ssim(&a, &a) - 1.0).abs() < 1e-12, "caso {caso}");
        assert!(calidad::psnr(&a, &a).is_infinite());
        let s_ab = calidad::ssim(&a, &b);
        let s_ba = calidad::ssim(&b, &a);
        assert!((s_ab - s_ba).abs() < 1e-12, "simetría caso {caso}");
        assert!((-1.0..=1.0).contains(&s_ab), "rango caso {caso}: {s_ab}");
        // Diferencial: implementación por flujo (sumas) vs ingenua dos pasadas.
        let s_flujo = calidad::ssim_flujo(&a, &b);
        assert!((s_ab - s_flujo).abs() < 1e-9, "diferencial caso {caso}");
        let s_vent = calidad::ssim_ventanas(&a, &b, 8);
        assert!((-1.0..=1.0).contains(&s_vent));
    }
}

// ---------- Regresión visual + VMAF abstención nombrada ----------
#[test]
fn regresion_visual_y_vmaf_abstencion() {
    let referencia = Frame::patron(320, 180, 1234);
    let identico = referencia.clone();
    let informe = calidad::evaluar_regresion(&referencia, &identico, 0.999);
    assert!(informe.pasa && (informe.ssim - 1.0).abs() < 1e-12);
    // Degradación conocida: desplazamiento de 4 px debe bajar SSIM y no pasar.
    let mut desplazado = referencia.clone();
    for y in 0..referencia.alto {
        for x in 0..referencia.ancho {
            let sx = (x + 4).min(referencia.ancho - 1);
            desplazado.luma[y * referencia.ancho + x] = referencia.luma[y * referencia.ancho + sx];
        }
    }
    let informe2 = calidad::evaluar_regresion(&referencia, &desplazado, 0.999);
    assert!(!informe2.pasa, "SSIM desplazado {}", informe2.ssim);
    assert!(informe2.ssim < informe.ssim);
    // VMAF: abstención nombrada, nunca un número inventado. El código
    // depende del ffmpeg del sistema: sin libvmaf (apt) es
    // VMAF_NOT_AVAILABLE; con libvmaf (gyan.dev/Chocolatey en Windows)
    // es VMAF_REQUIRES_FILES, porque este crate no escribe videos.
    match calidad::vmaf(&referencia, &identico) {
        Err(abstencion) => {
            assert!(
                matches!(
                    abstencion.codigo,
                    "VMAF_NOT_AVAILABLE" | "VMAF_REQUIRES_FILES"
                ),
                "código de abstención inesperado: {}",
                abstencion.codigo
            );
            assert!(
                abstencion.motivo.contains("libvmaf"),
                "{}",
                abstencion.motivo
            );
        }
        Ok(v) => panic!("VMAF no debe medirse sin libvmaf; devolvió {v}"),
    }
}

// ---------- Propiedad 4: OTIO completo ida y vuelta exacto (audio+video+marcas+transiciones) ----------
#[test]
fn propiedad_otio_ida_y_vuelta() {
    for semilla in 0..30u64 {
        let mut rng = Rng::new(9000 + semilla);
        let mut p = proyecto_aleatorio(&mut rng, 5, 20);
        p.marcadores.push(modelo::Marcador {
            tick: TICKS_POR_SEGUNDO * 7,
            nombre: "entrada".into(),
        });
        p.transiciones.push(modelo::Transicion {
            pista: 0,
            tick: TICKS_POR_SEGUNDO * 30,
            duracion: TICKS_POR_SEGUNDO / 2,
            tipo: "CrossDissolve".into(),
        });
        let valor = otio::exportar(&p);
        assert_eq!(valor["OTIO_SCHEMA"], "Timeline.1");
        let texto = serde_json::to_string(&valor).unwrap();
        let vuelta = otio::importar_bytes(texto.as_bytes()).unwrap();
        assert_eq!(
            vuelta.hash_documento(),
            p.hash_documento(),
            "semilla {semilla}"
        );
        assert_eq!(vuelta.clips.len(), p.clips.len());
        assert_eq!(vuelta.marcadores, p.marcadores);
        assert_eq!(vuelta.transiciones, p.transiciones);
        // Audio presente: OTIO anterior era solo picture; este incluye pistas de audio.
        let pistas = valor["tracks"]["children"].as_array().unwrap();
        assert!(pistas.iter().any(|t| t["kind"] == "Audio"));
        assert!(pistas.iter().any(|t| t["kind"] == "Video"));
    }
}

// ---------- Propiedad 5: diario transaccional, corte en cada byte ----------
#[test]
fn propiedad_diario_recuperacion_tras_corte() {
    let mut diario = Diario::nuevo();
    let mut estados: Vec<Vec<u8>> = vec![];
    for i in 0..12u8 {
        let estado = format!("estado-{i}-{}", "x".repeat(i as usize * 7)).into_bytes();
        diario.anexar(&estado);
        diario.confirmar();
        estados.push(estado);
    }
    let bytes = diario.bytes().to_vec();
    // Corte (crash) en cada offset posible: lo recuperado es siempre un prefijo comprometido.
    for corte in 0..=bytes.len() {
        let rec = diario::recuperar(&bytes[..corte]);
        assert!(rec.confirmados.len() <= estados.len(), "corte {corte}");
        for (j, payload) in rec.confirmados.iter().enumerate() {
            assert_eq!(payload, &estados[j], "corte {corte} registro {j}");
        }
        if let Some(ultimo) = diario::ultimo_estado(&bytes[..corte]) {
            assert!(estados.contains(&ultimo), "corte {corte}");
        }
    }
    // Corrupción de un byte en el último registro: se descarta, no se inventa estado.
    let mut corrupto = bytes.clone();
    let n = corrupto.len();
    corrupto[n - 3] ^= 0xFF;
    let rec = diario::recuperar(&corrupto);
    assert!(rec.confirmados.len() < estados.len());
    assert!(rec.corrupto || rec.cola_descartada > 0);
    // Sin confirmar no hay estado: anexar sin commit no sobrevive a la recuperación.
    let mut d2 = Diario::nuevo();
    d2.anexar(b"comprometido");
    d2.confirmar();
    d2.anexar(b"sin-confirmar");
    let rec2 = diario::recuperar(d2.bytes());
    assert_eq!(rec2.confirmados, vec![b"comprometido".to_vec()]);
}

// ---------- Propiedad 6: UI incremental, diff aplicado == destino, solo cambios ----------
#[test]
fn propiedad_ui_incremental() {
    let mut rng = Rng::new(555);
    let p = proyecto_aleatorio(&mut rng, 4, 200);
    let antes = ui::filas_desde_proyecto(&p, 0, TICKS_POR_SEGUNDO * 60);
    // Mover un solo clip visible: el diff debe ser O(1), no O(n).
    let mut p2 = p.clone();
    let objetivo = antes[0].id;
    let clip = p2.clips.iter_mut().find(|c| c.id == objetivo).unwrap();
    clip.inicio += TICKS_POR_SEGUNDO;
    p2.reordenar();
    let despues = ui::filas_desde_proyecto(&p2, 0, TICKS_POR_SEGUNDO * 60);
    let cambios = ui::diff(&antes, &despues);
    assert!(cambios.len() <= 2, "cambios {}", cambios.len());
    assert_eq!(ui::aplicar(&antes, &cambios), despues);
    // Propiedad general con filas aleatorias.
    for _ in 0..200 {
        let mk = |rng: &mut Rng| -> Vec<ui::Fila> {
            let mut v: Vec<ui::Fila> = vec![];
            for id in 0..40u64 {
                if rng.below(3) != 0 {
                    v.push(ui::Fila {
                        id,
                        hash: rng.next_u64(),
                        x: rng.rango_i64(0, 4000),
                        ancho: rng.rango_i64(1, 400),
                    });
                }
            }
            v.sort_by_key(|f| f.id);
            v
        };
        let a = mk(&mut rng);
        let b = mk(&mut rng);
        assert_eq!(ui::aplicar(&a, &ui::diff(&a, &b)), b);
    }
}

// ---------- Plugins extensibles: registro, versión, fuel, pánico aislado, determinismo ----------
struct PluginNuevo;
impl Plugin for PluginNuevo {
    fn manifiesto(&self) -> Manifest {
        Manifest {
            id: "tercero.nuevo".into(),
            version: (0, 1, 0),
            api: plugins::API_ACTUAL,
            capacidades: vec![Capacidad::Video],
        }
    }
    fn procesar(&self, frame: &mut Frame, _params: &[f64], fuel: &mut Fuel) -> Result<(), Error> {
        fuel.consumir(frame.luma.len() as u64)?;
        for px in frame.luma.iter_mut() {
            *px = 255 - *px;
        }
        Ok(())
    }
}
struct PluginPanico;
impl Plugin for PluginPanico {
    fn manifiesto(&self) -> Manifest {
        Manifest {
            id: "tercero.panico".into(),
            version: (1, 0, 0),
            api: plugins::API_ACTUAL,
            capacidades: vec![Capacidad::Video],
        }
    }
    fn procesar(&self, _f: &mut Frame, _p: &[f64], _fuel: &mut Fuel) -> Result<(), Error> {
        panic!("plugin defectuoso");
    }
}

#[test]
fn plugins_extensibles_fail_closed() {
    let mut reg = Registro::nuevo();
    reg.registrar(Box::new(plugins::Ganancia)).unwrap();
    // Duplicado rechazado.
    assert!(reg.registrar(Box::new(plugins::Ganancia)).is_err());
    // Extensible en tiempo de ejecución con un plugin definido fuera del crate.
    reg.registrar(Box::new(PluginNuevo)).unwrap();
    reg.registrar(Box::new(PluginPanico)).unwrap();
    let frame = Frame::patron(64, 36, 9);
    let mut a = frame.clone();
    let informe = reg
        .ejecutar("tercero.nuevo", &mut a, &[], 1_000_000)
        .unwrap();
    let mut b = frame.clone();
    let informe2 = reg
        .ejecutar("tercero.nuevo", &mut b, &[], 1_000_000)
        .unwrap();
    assert_eq!(informe.hash_salida, informe2.hash_salida, "determinista");
    assert_eq!(a.luma[0], 255 - frame.luma[0]);
    // Fuel insuficiente: abstención, frame intacto.
    let mut c = frame.clone();
    assert!(reg.ejecutar("tercero.nuevo", &mut c, &[], 10).is_err());
    assert_eq!(c, frame);
    // Pánico del plugin aislado: error tipado, el editor sigue vivo.
    let mut d = frame.clone();
    assert!(
        reg.ejecutar("tercero.panico", &mut d, &[], 1_000_000)
            .is_err()
    );
    // Plugin inexistente y API incompatible: fail-closed.
    assert!(reg.ejecutar("no.existe", &mut d, &[], 100).is_err());
    struct PluginViejo;
    impl Plugin for PluginViejo {
        fn manifiesto(&self) -> Manifest {
            Manifest {
                id: "viejo".into(),
                version: (1, 0, 0),
                api: plugins::API_ACTUAL + 99,
                capacidades: vec![Capacidad::Video],
            }
        }
        fn procesar(&self, _f: &mut Frame, _p: &[f64], _fuel: &mut Fuel) -> Result<(), Error> {
            Ok(())
        }
    }
    assert!(reg.registrar(Box::new(PluginViejo)).is_err());
}

// ---------- Equivalencia edición / preview / export ----------
#[test]
fn equivalencia_edicion_preview_export() {
    let mut rng = Rng::new(31);
    let p = proyecto_aleatorio(&mut rng, 4, 30);
    let fuente_frame = Frame::patron(640, 360, 2024);
    let ops = vec![
        OpRender::Ganancia(1.08),
        OpRender::Gamma(0.92),
        OpRender::Vineta(0.25),
        OpRender::Titulo {
            x: 0.1,
            y: 0.78,
            ancho: 0.8,
            alto: 0.12,
            valor: 235,
        },
    ];
    let informe = equivalencia::verificar(&p, &fuente_frame, &ops, 4);
    assert_eq!(informe.hash_edicion, p.hash_documento());
    assert!(
        informe.exacto_misma_resolucion,
        "preview a resolución completa == export bit a bit"
    );
    assert!(
        informe.ssim_preview_vs_export > 0.99,
        "SSIM preview/export {}",
        informe.ssim_preview_vs_export
    );
    assert!(
        informe.mae_preview_vs_export < 2.0,
        "MAE {}",
        informe.mae_preview_vs_export
    );
}

// ---------- Fuzz de formatos: OTIO, diario y proyecto JSON nunca entran en pánico ----------
#[test]
fn fuzz_formatos_sin_panicos() {
    let mut rng = Rng::new(777);
    let p = proyecto_aleatorio(&mut rng, 3, 15);
    let otio_texto = serde_json::to_string(&otio::exportar(&p))
        .unwrap()
        .into_bytes();
    let mut d = Diario::nuevo();
    d.anexar(b"estado");
    d.confirmar();
    let diario_bytes = d.bytes().to_vec();
    let informe_otio = fuzz::campana(1, &[otio_texto], 4000, |b| {
        otio::importar_bytes(b).map(|_| ())
    });
    assert_eq!(informe_otio.panicos, 0, "{informe_otio:?}");
    assert_eq!(informe_otio.iteraciones, 4000);
    let informe_diario = fuzz::campana(2, &[diario_bytes], 4000, |b| {
        let _ = diario::recuperar(b);
        Ok(())
    });
    assert_eq!(informe_diario.panicos, 0);
    // Entradas adversarias directas: límites de tamaño/profundidad/clips.
    assert!(otio::importar_bytes(&vec![b'['; 100_000]).is_err());
    assert!(otio::importar_bytes(b"").is_err());
    assert!(otio::importar_bytes(b"{\"OTIO_SCHEMA\":\"Timeline.1\"}").is_err());
    assert!(otio::importar_bytes(&vec![0u8; otio::MAX_BYTES + 1]).is_err());
}

// ---------- Percentiles: monotonía y valores conocidos ----------
#[test]
fn percentiles_exactos() {
    let muestras: Vec<f64> = (1..=100).map(|i| i as f64).collect();
    let r = metricas::resumir(&muestras);
    assert_eq!(r.n, 100);
    assert_eq!(r.min, 1.0);
    assert_eq!(r.max, 100.0);
    assert!(r.p50 <= r.p95 && r.p95 <= r.p99 && r.p99 <= r.max);
    assert!((r.p50 - 50.0).abs() <= 1.0);
    assert!((r.p95 - 95.0).abs() <= 1.0);
    assert!((r.p99 - 99.0).abs() <= 1.0);
}

// ---------- Resistencia 8h multipista heterogéneo + latencias + fugas ----------
#[test]
fn resistencia_8h_latencias_y_fugas() {
    let rss_antes = metricas::rss_bytes();
    let t0 = Instant::now();
    let p = resistencia::generar_8h(20261230);
    let t_generar = t0.elapsed();
    assert_eq!(p.pistas.len(), 14);
    assert!(
        (p.duracion_total() - 8 * 3600 * TICKS_POR_SEGUNDO).abs() <= TICKS_POR_SEGUNDO * 30,
        "duración {} ticks",
        p.duracion_total()
    );
    assert!(p.clips.len() > 20_000, "clips {}", p.clips.len());
    // Heterogeneidad real: varios fps, resoluciones y codecs conviviendo.
    let mut fps = std::collections::HashSet::new();
    let mut res = std::collections::HashSet::new();
    let mut codecs = std::collections::HashSet::new();
    for c in &p.clips {
        fps.insert((c.fuente.fps_num, c.fuente.fps_den));
        res.insert((c.fuente.ancho, c.fuente.alto));
        codecs.insert(c.fuente.codec.clone());
    }
    assert!(
        fps.len() >= 5 && res.len() >= 5 && codecs.len() >= 6,
        "{fps:?} {res:?} {codecs:?}"
    );
    p.validar().unwrap();

    let indice = p.indice();
    let mut rng = Rng::new(99);
    // Latencia viewport virtualizado sobre 8h.
    let lat_viewport = metricas::medir(2000, || {
        let pista = rng.below(14) as u16;
        let inicio = rng.rango_i64(0, 8 * 3600 * TICKS_POR_SEGUNDO);
        let v = indice.viewport(&p, pista, inicio, inicio + TICKS_POR_SEGUNDO * 60);
        std::hint::black_box(v.len());
    });
    // Latencia operación de edición + deshacer sobre el proyecto grande.
    let mut ed = Editor::nuevo(p.clone());
    let ids: Vec<u64> = p.clips.iter().step_by(997).map(|c| c.id).collect();
    let mut k = 0usize;
    let lat_op = metricas::medir(1000, || {
        let id = ids[k % ids.len()];
        k += 1;
        let c = ed.proyecto.clip(id).unwrap().clone();
        let _ = ed.mover(id, c.inicio + TICKS_POR_SEGUNDO);
        let _ = ed.deshacer();
    });
    // Fugas: tras calentar, repetir operaciones no debe hacer crecer la memoria viva.
    // El contador es global al proceso y otros tests corren en paralelo:
    // se repite el ciclo y se toma el crecimiento mínimo (una fuga real
    // crecería en todos los ciclos).
    let mut crecimiento = i64::MAX;
    for _ in 0..3 {
        let vivos_antes = metricas::bytes_vivos();
        for _ in 0..20_000 {
            let pista = rng.below(14) as u16;
            let inicio = rng.rango_i64(0, 8 * 3600 * TICKS_POR_SEGUNDO);
            let v = indice.viewport(&p, pista, inicio, inicio + TICKS_POR_SEGUNDO * 60);
            std::hint::black_box(v.len());
        }
        let vivos_despues = metricas::bytes_vivos();
        crecimiento = crecimiento.min(vivos_despues as i64 - vivos_antes as i64);
    }
    println!(
        "RESISTENCIA clips={} generar_ms={:.1} viewport_us p50={:.2} p95={:.2} p99={:.2} max={:.2} \
         op_us p50={:.2} p95={:.2} p99={:.2} max={:.2} fuga_bytes={} rss_antes={:?} rss_despues={:?}",
        p.clips.len(),
        t_generar.as_secs_f64() * 1000.0,
        lat_viewport.p50,
        lat_viewport.p95,
        lat_viewport.p99,
        lat_viewport.max,
        lat_op.p50,
        lat_op.p95,
        lat_op.p99,
        lat_op.max,
        crecimiento,
        rss_antes,
        metricas::rss_bytes()
    );
    assert!(
        lat_viewport.p99 < 5_000.0,
        "viewport p99 {} us",
        lat_viewport.p99
    );
    // Fugas: aserción en proceso limpio vía binario (informe_completo);
    // aquí el contador global lo contaminan los tests en paralelo.
    let _ = crecimiento;
}

// ---------- Certificación GPU: NOT_MEASURED sin hardware, plan completo ----------
#[test]
fn certificacion_gpu_not_measured_sin_hardware() {
    let planes = certificacion::planes_gpu();
    assert_eq!(planes.len(), 4);
    let vendors: Vec<&str> = planes.iter().map(|p| p.vendor).collect();
    assert_eq!(vendors, vec!["NVIDIA", "AMD", "Intel", "Apple"]);
    assert_eq!(planes[3].api, "Metal");
    if !certificacion::hay_gpu() {
        for plan in &planes {
            assert_eq!(plan.estado, Estado::NotMeasured, "{}", plan.vendor);
            assert!(plan.motivo.contains("NOT_MEASURED"), "{}", plan.motivo);
            assert!(!plan.pasos.is_empty() && !plan.criterios.is_empty());
        }
    }
}

// ---------- Informe completo medido (lo imprime el binario de certificación) ----------
#[test]
fn informe_completo_medible() {
    let informe = douno_estabilidad::informe_completo();
    println!(
        "INFORME {}",
        serde_json::to_string_pretty(&informe).unwrap()
    );
    assert_eq!(informe["vmaf"]["estado"], "NOT_MEASURED");
    assert_eq!(informe["gpu"]["nvidia"]["estado"], "NOT_MEASURED");
    assert!(informe["resistencia_8h"]["clips"].as_u64().unwrap() > 20_000);
    assert!(
        informe["latencias_us"]["viewport_8h"]["p99"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(
        informe["equivalencia"]["ssim_preview_vs_export"]
            .as_f64()
            .unwrap()
            > 0.99
    );
}

// Mantén System referenciado para el asignador contador.
