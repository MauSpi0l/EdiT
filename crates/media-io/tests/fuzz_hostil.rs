//! Paquete 3: gate G2 (fuzz 0 crashes) + gobernanza de corpus +
//! lógica del gate G4 (regresión p95/RSS >10% bloquea).
//!
//! Corrida dirigida por defecto (rápida, determinista). La corrida
//! larga nocturna es el ejemplo `banco_p95 fuzz <n>` vía
//! `scripts/ci-fuzz-bancos.sh`.

use douno_media_io::fuzz_bancos::{
    bancos_json, correr_bancos, correr_fuzz, corpus, manifiesto_json, percentil, plan,
    regresiones, rss_pico_kib, Banco, Mutacion, Prng, Split,
};

#[test]
fn corpus_gobernado_por_hash_contra_manifiesto() {
    let ruta = concat!(env!("CARGO_MANIFEST_DIR"), "/../../corpus/sintetico/manifest.json");
    let texto = std::fs::read_to_string(ruta)
        .unwrap_or_else(|e| panic!("manifiesto del corpus ilegible ({ruta}): {e}"));
    let manifiesto: serde_json::Value = serde_json::from_str(&texto).unwrap();
    let registradas = manifiesto["semillas"].as_array().expect("semillas[]");
    let semillas = corpus();
    assert_eq!(registradas.len(), semillas.len(), "nº de semillas");
    for (registrada, semilla) in registradas.iter().zip(&semillas) {
        assert_eq!(registrada["nombre"].as_str(), Some(semilla.nombre));
        assert_eq!(registrada["formato"].as_str(), Some(semilla.formato));
        assert_eq!(registrada["split"].as_str(), Some(semilla.split.nombre()));
        assert_eq!(registrada["bytes"].as_u64(), Some(semilla.datos.len() as u64));
        assert_eq!(
            registrada["sha256"].as_str(),
            Some(semilla.sha256().as_str()),
            "hash de {}: si el generador cambió a propósito, regenera el manifiesto con el ejemplo banco_p95 manifiesto",
            semilla.nombre
        );
    }
    // Splits reales: hay fuzz, banco y holdout (no todo en un saco).
    for split in [Split::Fuzz, Split::Banco, Split::Holdout] {
        assert!(semillas.iter().any(|s| s.split == split), "split {}", split.nombre());
    }
    // El manifiesto generado y el commiteado dicen lo mismo.
    let generado: serde_json::Value = serde_json::from_str(&manifiesto_json()).unwrap();
    assert_eq!(generado["semillas"], manifiesto["semillas"]);
}

#[test]
fn prng_y_plan_son_deterministas() {
    let mut a = Prng::nuevo(42);
    let mut b = Prng::nuevo(42);
    for _ in 0..1000 {
        assert_eq!(a.siguiente(), b.siguiente());
    }
    let semilla = &corpus()[0].datos;
    let p1 = plan(semilla, 50, 7);
    let p2 = plan(semilla, 50, 7);
    assert_eq!(p1, p2);
    // Todos los prefijos están: la frontera de truncado es exhaustiva.
    assert_eq!(p1.len(), semilla.len() + 1 + 50);
    assert_eq!(p1[0], Mutacion::Prefijo(0));
    assert_eq!(p1[semilla.len()], Mutacion::Prefijo(semilla.len()));
}

#[test]
fn fuzz_prefijos_y_mutaciones_sin_panicos() {
    // 300 mutaciones/semilla + todos los prefijos; parsers de
    // archivo submuestreados 1 de cada 7 casos del plan.
    let informe = correr_fuzz(300, 7);
    println!("{}", serde_json::to_string_pretty(&informe.a_json()).unwrap());
    assert!(informe.bytes.casos > 50_000, "casos bytes: {}", informe.bytes.casos);
    assert!(informe.archivo.casos > 1_000, "casos archivo: {}", informe.archivo.casos);
    assert_eq!(informe.bytes.panicos, 0, "hallazgos: {:?}", informe.bytes.hallazgos);
    assert_eq!(informe.archivo.panicos, 0, "hallazgos: {:?}", informe.archivo.hallazgos);
    assert_eq!(informe.bytes.error_sin_nombre, 0, "{:?}", informe.bytes.hallazgos);
    assert_eq!(informe.archivo.error_sin_nombre, 0, "{:?}", informe.archivo.hallazgos);
    // Determinismo de la corrida: mismos conteos al repetir en corto.
    let corto_a = correr_fuzz(20, 50);
    let corto_b = correr_fuzz(20, 50);
    assert_eq!(corto_a.bytes.casos, corto_b.bytes.casos);
    assert_eq!(corto_a.bytes.ok, corto_b.bytes.ok);
    assert_eq!(corto_a.archivo.casos, corto_b.archivo.casos);
}

#[test]
fn regresion_jpeg_tabla_huffman_fuera_de_rango_no_panica() {
    // Hallazgo de la corrida larga (2000 mutaciones/semilla): el SOS
    // mutado en el byte 141 declara tabla Huffman 15 y el decoder
    // panica por índice en vez de abstenerse nombrado.
    let semilla = corpus()
        .into_iter()
        .find(|s| s.nombre == "jpeg-cabecera")
        .unwrap()
        .datos;
    for mutacion in [
        Mutacion::CampoLongitud { pos: 141, valor: 0xFFFF_FFFF, grande: true },
        Mutacion::CampoLongitud { pos: 141, valor: 0x7FFF_FFFF, grande: false },
        Mutacion::Relleno { pos: 141, largo: 12, byte: 0xFF },
        Mutacion::Relleno { pos: 141, largo: 11, byte: 0xFF },
    ] {
        let datos = mutacion.aplicar(&semilla);
        let err = douno_media_io::jpeg::jpeg_decodificar_rgb(&datos)
            .expect_err("tabla Huffman inexistente: abstención, no imagen");
        assert!(!err.to_string().trim().is_empty(), "{mutacion:?}");
    }
}

#[test]
fn percentil_nearest_rank() {
    let m: Vec<u64> = (1..=100).collect();
    assert_eq!(percentil(&m, 50.0), 50);
    assert_eq!(percentil(&m, 95.0), 95);
    assert_eq!(percentil(&m, 99.0), 99);
    assert_eq!(percentil(&[], 95.0), 0);
    assert_eq!(percentil(&[7], 99.0), 7);
}

#[test]
fn gate_regresion_mas_10_por_ciento_bloquea() {
    let base = bancos_json(&[Banco {
        nombre: "x",
        muestras_ns: vec![100; 30],
        rss_pico_kib: Some(1000),
    }]);
    let igual = bancos_json(&[Banco {
        nombre: "x",
        muestras_ns: vec![110; 30], // +10% exacto: pasa
        rss_pico_kib: Some(1100),
    }]);
    assert!(regresiones(&base, &igual).is_empty());
    let peor_latencia = bancos_json(&[Banco {
        nombre: "x",
        muestras_ns: vec![111; 30],
        rss_pico_kib: Some(1000),
    }]);
    let r = regresiones(&base, &peor_latencia);
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].contains("p95"), "{r:?}");
    let peor_rss = bancos_json(&[Banco {
        nombre: "x",
        muestras_ns: vec![100; 30],
        rss_pico_kib: Some(2000),
    }]);
    let r = regresiones(&base, &peor_rss);
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].contains("RSS"), "{r:?}");
    // Banco que desaparece: se nombra, no pasa en silencio.
    let vacio = bancos_json(&[]);
    assert_eq!(regresiones(&base, &vacio).len(), 1);
}

#[test]
fn banco_emite_json_crudo_con_p95_p99_y_rss() {
    let bancos = correr_bancos(30);
    assert_eq!(bancos.len(), 5);
    for b in &bancos {
        assert_eq!(b.muestras_ns.len(), 30);
        assert!(b.p99_ns() >= b.p95_ns() && b.p95_ns() >= b.mediana_ns());
    }
    let json = bancos_json(&bancos);
    assert_eq!(json["resultados"].as_array().unwrap().len(), 5);
    assert!(json["maquina"]["so"].is_string());
    #[cfg(target_os = "linux")]
    assert!(rss_pico_kib().is_some_and(|k| k > 0), "VmHWM en Linux");
    // Contra sí mismo no hay regresión.
    assert!(regresiones(&json, &json).is_empty());
}
