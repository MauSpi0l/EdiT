//! Ampliación 03:16: racional, Bézier/splines/IK, Event Sourcing,
//! plugins WASM aislados y bancos reproducibles.
use douno_estabilidad::bancos;
use douno_estabilidad::curvas::{self, Punto};
use douno_estabilidad::eventos::{Evento, TiendaEventos};
use douno_estabilidad::modelo::{Clip, Fuente, Pista, Proyecto, TICKS_POR_SEGUNDO};
use douno_estabilidad::racional::Racional;
use douno_estabilidad::rng::Rng;
use douno_estabilidad::wasm_plugin::PluginWasm;

// ---------- Aritmética racional exacta ----------
#[test]
fn racional_exacto_y_sin_deriva() {
    let fps = Racional::nuevo(24000, 1001).unwrap();
    assert_eq!(fps, Racional::nuevo(48000, 2002).unwrap(), "normaliza");
    // 8 h a 23.976: frames exactos sin deriva de float.
    let frames_8h = fps.mul(Racional::entero(8 * 3600)).unwrap();
    assert_eq!(frames_8h, Racional::nuevo(24000 * 28800, 1001).unwrap());
    // Ida y vuelta frame -> ticks 48k -> frame en los bordes de 8 h.
    for frame in [0i64, 1, 1001, 24000, 690_690, 690_691] {
        let ticks = Racional::entero(frame)
            .div(fps)
            .unwrap()
            .mul(Racional::entero(TICKS_POR_SEGUNDO))
            .unwrap();
        let vuelta = ticks
            .div(Racional::entero(TICKS_POR_SEGUNDO))
            .unwrap()
            .mul(fps)
            .unwrap();
        assert_eq!(vuelta, Racional::entero(frame), "frame {frame}");
    }
    // Propiedades de campo con valores aleatorios acotados.
    let mut rng = Rng::new(123);
    for _ in 0..2000 {
        let a = Racional::nuevo(rng.rango_i64(-1000, 1000), rng.rango_i64(1, 1000)).unwrap();
        let b = Racional::nuevo(rng.rango_i64(-1000, 1000), rng.rango_i64(1, 1000)).unwrap();
        assert_eq!(a.sumar(b).unwrap().restar(b).unwrap(), a);
        assert_eq!(a.sumar(b).unwrap(), b.sumar(a).unwrap());
        if b.num() != 0 {
            assert_eq!(a.mul(b).unwrap().div(b).unwrap(), a);
        }
        // Orden total coherente con el valor real.
        let cmp = a.cmp_racional(&b);
        let dif = a.restar(b).unwrap();
        assert_eq!(cmp, dif.num().cmp(&0));
    }
    // Overflow y denominador cero: error tipado, nunca wrap silencioso.
    assert!(Racional::nuevo(1, 0).is_err());
    assert!(
        Racional::entero(i64::MAX)
            .mul(Racional::entero(i64::MAX))
            .is_err()
    );
    assert!(Racional::entero(1).div(Racional::entero(0)).is_err());
    // Redondeo a entero documentado (mitad alejándose de cero).
    assert_eq!(Racional::nuevo(5, 2).unwrap().redondear(), 3);
    assert_eq!(Racional::nuevo(-5, 2).unwrap().redondear(), -3);
    assert_eq!(Racional::nuevo(7, 3).unwrap().redondear(), 2);
}

// ---------- Bézier, splines, IK ----------
#[test]
fn bezier_y_splines_propiedades() {
    let p = [
        Punto::new(0.0, 0.0),
        Punto::new(1.0, 2.0),
        Punto::new(3.0, 2.0),
        Punto::new(4.0, 0.0),
    ];
    assert_eq!(curvas::bezier_cubica(p, 0.0), p[0]);
    assert_eq!(curvas::bezier_cubica(p, 1.0), p[3]);
    // Simetría de la curva simétrica.
    let a = curvas::bezier_cubica(p, 0.25);
    let b = curvas::bezier_cubica(p, 0.75);
    assert!((a.x + b.x - 4.0).abs() < 1e-12 && (a.y - b.y).abs() < 1e-12);
    // de Casteljau: partir en t y evaluar mitades == curva original.
    let (izq, der) = curvas::bezier_partir(p, 0.4);
    for t in [0.0, 0.3, 0.7, 1.0] {
        let original = curvas::bezier_cubica(p, t * 0.4);
        let mitad = curvas::bezier_cubica(izq, t);
        assert!(original.distancia(mitad) < 1e-9, "izq t={t}");
        let original2 = curvas::bezier_cubica(p, 0.4 + t * 0.6);
        let mitad2 = curvas::bezier_cubica(der, t);
        assert!(original2.distancia(mitad2) < 1e-9, "der t={t}");
    }
    // Longitud de arco entre la cuerda y el polígono de control.
    let arco = curvas::bezier_longitud(p, 64);
    assert!(arco > 4.0 && arco < 8.0, "arco {arco}");
    // Catmull-Rom pasa por los puntos de control interiores.
    let puntos = [
        Punto::new(0.0, 0.0),
        Punto::new(1.0, 1.0),
        Punto::new(2.0, 0.0),
        Punto::new(3.0, 1.0),
        Punto::new(4.0, 0.0),
    ];
    for i in 1..puntos.len() - 2 {
        let en_nudo = curvas::catmull_rom(&puntos, i as f64);
        assert!(en_nudo.distancia(puntos[i]) < 1e-12, "nudo {i}");
    }
    // Easing Bézier (CSS): extremos y monotonía.
    assert_eq!(curvas::easing_bezier(0.42, 0.0, 0.58, 1.0, 0.0), 0.0);
    assert_eq!(curvas::easing_bezier(0.42, 0.0, 0.58, 1.0, 1.0), 1.0);
    let mut anterior = 0.0;
    for i in 1..=20 {
        let y = curvas::easing_bezier(0.42, 0.0, 0.58, 1.0, i as f64 / 20.0);
        assert!(y >= anterior, "monótona en {i}");
        anterior = y;
    }
}

#[test]
fn ik_dos_huesos_y_fabrik() {
    // Dos huesos: alcanza el objetivo y conserva longitudes.
    let base = Punto::new(0.0, 0.0);
    let objetivo = Punto::new(1.5, 1.0);
    let (codo, mano) = curvas::ik_dos_huesos(base, 1.2, 1.2, objetivo, true);
    assert!(mano.distancia(objetivo) < 1e-9);
    assert!((base.distancia(codo) - 1.2).abs() < 1e-9);
    assert!((codo.distancia(mano) - 1.2).abs() < 1e-9);
    // Objetivo inalcanzable: extensión máxima hacia él, sin NaN.
    let lejos = Punto::new(10.0, 0.0);
    let (codo2, mano2) = curvas::ik_dos_huesos(base, 1.0, 1.0, lejos, true);
    assert!((mano2.distancia(base) - 2.0).abs() < 1e-9);
    assert!(codo2.x.is_finite() && mano2.x.is_finite());
    // FABRIK: cadena de 5 huesos alcanza y conserva longitudes.
    let mut cadena: Vec<Punto> = (0..6).map(|i| Punto::new(i as f64 * 0.5, 0.0)).collect();
    let objetivo3 = Punto::new(1.0, 1.8);
    let iteraciones = curvas::fabrik(&mut cadena, objetivo3, 1e-6, 100);
    assert!(iteraciones <= 100);
    assert!(cadena[5].distancia(objetivo3) < 1e-4, "{:?}", cadena[5]);
    assert_eq!(cadena[0], Punto::new(0.0, 0.0), "base fija");
    for i in 0..5 {
        assert!(
            (cadena[i].distancia(cadena[i + 1]) - 0.5).abs() < 1e-6,
            "hueso {i}"
        );
    }
}

// ---------- Event Sourcing con snapshots ----------
fn clip(id: u64, pista: u16, inicio: i64) -> Clip {
    Clip {
        id,
        pista,
        inicio,
        duracion: TICKS_POR_SEGUNDO * 5,
        fuente_inicio: 0,
        fuente: Fuente {
            hash: format!("{id:064x}"),
            codec: "hevc".into(),
            fps_num: 25,
            fps_den: 1,
            ancho: 1920,
            alto: 1080,
            audio: false,
        },
        nombre: format!("clip-{id}"),
    }
}

#[test]
fn event_sourcing_snapshot_igual_a_replay() {
    let mut base = Proyecto::nuevo("eventos");
    for t in 0..3u16 {
        base.agregar_pista(Pista {
            id: t,
            nombre: format!("P{t}"),
            audio: t == 2,
        });
    }
    let mut tienda = TiendaEventos::nueva(base, 25); // snapshot cada 25 eventos
    let mut rng = Rng::new(2024);
    let mut siguiente = 1u64;
    for _ in 0..300 {
        let ids: Vec<u64> = tienda.proyecto().clips.iter().map(|c| c.id).collect();
        let evento = match rng.below(4) {
            0 => {
                let e = Evento::Insertar(clip(
                    siguiente,
                    rng.below(3) as u16,
                    rng.rango_i64(0, TICKS_POR_SEGUNDO * 300),
                ));
                siguiente += 1;
                e
            }
            1 if !ids.is_empty() => Evento::Borrar(ids[rng.below(ids.len())]),
            2 if !ids.is_empty() => Evento::Mover {
                id: ids[rng.below(ids.len())],
                a: rng.rango_i64(0, TICKS_POR_SEGUNDO * 300),
            },
            _ => Evento::Marcador {
                tick: rng.rango_i64(0, TICKS_POR_SEGUNDO * 300),
                nombre: "m".into(),
            },
        };
        tienda.anexar(evento).unwrap();
    }
    assert_eq!(tienda.seq(), 300);
    assert!(tienda.snapshots() >= 10, "snapshots {}", tienda.snapshots());
    // Reconstruir desde el último snapshot + cola == estado vivo == replay total.
    let desde_snapshot = tienda.reconstruir_desde_snapshot().unwrap();
    assert_eq!(
        desde_snapshot.hash_documento(),
        tienda.proyecto().hash_documento()
    );
    let replay_total = tienda.reconstruir_desde_cero().unwrap();
    assert_eq!(
        replay_total.hash_documento(),
        tienda.proyecto().hash_documento()
    );
    // Viaje en el tiempo: estado en seq k == replay de los primeros k eventos.
    for k in [0u64, 1, 24, 25, 26, 137, 299, 300] {
        let en_k = tienda.estado_en(k).unwrap();
        let manual = tienda.reconstruir_hasta(k).unwrap();
        assert_eq!(en_k.hash_documento(), manual.hash_documento(), "seq {k}");
    }
    assert!(tienda.estado_en(301).is_err());
    // Snapshot corrupto detectado por hash, no aplicado en silencio.
    assert!(tienda.verificar_snapshot().is_ok());
    tienda.corromper_snapshot_para_prueba();
    assert!(tienda.verificar_snapshot().is_err());
    assert!(tienda.reconstruir_desde_snapshot().is_err());
}

// ---------- Plugins WASM aislados ----------
fn leb_u(mut v: u64) -> Vec<u8> {
    let mut salida = vec![];
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        salida.push(b);
        if v == 0 {
            break;
        }
    }
    salida
}
fn seccion(id: u8, contenido: &[u8]) -> Vec<u8> {
    let mut s = vec![id];
    s.extend(leb_u(contenido.len() as u64));
    s.extend_from_slice(contenido);
    s
}
fn nombre(s: &str) -> Vec<u8> {
    let mut v = leb_u(s.len() as u64);
    v.extend_from_slice(s.as_bytes());
    v
}

/// Módulo WASM real (ensamblado a mano): exporta memoria y
/// `procesar(ptr,len)->i32` que invierte cada byte en memoria lineal.
fn modulo_inversor() -> Vec<u8> {
    let mut m = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    // Tipo: (i32,i32)->i32
    m.extend(seccion(1, &[1, 0x60, 2, 0x7f, 0x7f, 1, 0x7f]));
    // Función 0 de tipo 0
    m.extend(seccion(3, &[1, 0]));
    // Memoria: 1 página
    m.extend(seccion(5, &[1, 0x00, 1]));
    // Exportaciones: memory, procesar
    let mut exp = vec![2];
    exp.extend(nombre("memory"));
    exp.extend([2, 0]);
    exp.extend(nombre("procesar"));
    exp.extend([0, 0]);
    m.extend(seccion(7, &exp));
    // Código
    let mut cuerpo: Vec<u8> = vec![1, 1, 0x7f]; // 1 grupo de locales: 1×i32 (i)
    cuerpo.extend([
        0x02, 0x40, // block
        0x03, 0x40, // loop
        0x20, 0x02, // local.get i
        0x20, 0x01, // local.get len
        0x4e, // i32.ge_s
        0x0d, 0x01, // br_if 1 (salir)
        0x20, 0x00, 0x20, 0x02, 0x6a, // ptr+i
        0x20, 0x00, 0x20, 0x02, 0x6a, // ptr+i
        0x2c, 0x00, 0x00, // i32.load8_u
        0x41, 0x7f, // i32.const -1 (0xff en LEB con signo: -1)
        0x73, // i32.xor -> 255-v para v en 0..=255
        0x3a, 0x00, 0x00, // i32.store8
        0x20, 0x02, 0x41, 0x01, 0x6a, 0x21, 0x02, // i++
        0x0c, 0x00, // br 0
        0x0b, // end loop
        0x0b, // end block
        0x41, 0x00, // i32.const 0
        0x0b, // end func
    ]);
    let mut codigo = vec![1];
    codigo.extend(leb_u(cuerpo.len() as u64));
    codigo.extend(cuerpo);
    m.extend(seccion(10, &codigo));
    m
}

#[test]
fn plugin_wasm_aislado() {
    let modulo = modulo_inversor();
    let plugin = PluginWasm::cargar(&modulo).unwrap();
    let mut datos: Vec<u8> = (0..=255u8).collect();
    let informe = plugin.procesar(&mut datos, 1_000_000).unwrap();
    for (i, &b) in datos.iter().enumerate() {
        assert_eq!(b, 255 - i as u8);
    }
    assert!(informe.instrucciones > 256);
    // Fuel insuficiente: trap nombrado y datos intactos (copia de trabajo).
    let mut datos2 = vec![10u8, 20, 30, 40];
    let original = datos2.clone();
    assert!(plugin.procesar(&mut datos2, 5).is_err());
    assert_eq!(datos2, original);
    // Aislamiento: un módulo con imports se rechaza al cargar (sin acceso al host).
    let mut con_import = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    con_import.extend(seccion(1, &[1, 0x60, 0, 0]));
    let mut imp = vec![1];
    imp.extend(nombre("env"));
    imp.extend(nombre("secreto"));
    imp.extend([0, 0]);
    con_import.extend(seccion(2, &imp));
    assert!(PluginWasm::cargar(&con_import).is_err());
    // Módulos corruptos/adversarios: error tipado, nunca pánico.
    assert!(PluginWasm::cargar(b"").is_err());
    assert!(PluginWasm::cargar(b"\0asm").is_err());
    assert!(PluginWasm::cargar(&[0xff; 64]).is_err());
    let mut rng = Rng::new(8);
    for _ in 0..500 {
        let mutado = douno_estabilidad::fuzz::mutar(&mut rng, &modulo);
        if let Ok(p) = PluginWasm::cargar(&mutado) {
            let mut d = vec![1u8, 2, 3];
            let _ = p.procesar(&mut d, 10_000); // puede fallar, no colgar ni panicar
        }
    }
}

// ---------- Bancos reproducibles ----------
#[test]
fn bancos_reproducibles() {
    let a = bancos::ejecutar();
    let b = bancos::ejecutar();
    // Checksums idénticos entre ejecuciones; tiempos presentes p50/p95/p99.
    assert_eq!(a["checksums"], b["checksums"]);
    for nombre in [
        "viewport_8h",
        "ssim_1080p",
        "otio_8h",
        "bezier_ik",
        "wasm_inversor",
    ] {
        let banco = &a["bancos"][nombre];
        assert!(banco["p50_us"].as_f64().unwrap() > 0.0, "{nombre}");
        assert!(banco["p95_us"].as_f64().unwrap() >= banco["p50_us"].as_f64().unwrap());
        assert!(banco["p99_us"].as_f64().unwrap() >= banco["p95_us"].as_f64().unwrap());
        assert!(banco["n"].as_u64().unwrap() >= 5, "{nombre}");
    }
    assert_eq!(a["semilla"], 20261230);
    assert_ne!(a["checksums"]["wasm_inversor"], "0000000000000000");
    println!("BANCOS {}", serde_json::to_string_pretty(&a).unwrap());
}
