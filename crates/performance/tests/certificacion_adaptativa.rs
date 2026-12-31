//! E2E certificación adaptativa: muestra real → presupuesto continuo
//! 2..32 GiB → candidatos medidos (trabajo determinista por semilla,
//! checksum idéntico entre tiles) → Pareto medido → matriz honesta →
//! JSON ida/vuelta + fuzz de mutaciones sin pánico. Sin videos, sin
//! red, sin hardware inventado: GPU/Metal/Vulkan/DX12 NOT_MEASURED.
use douno_performance::adaptativo::{
    candidato_medido, matriz_certificacion, muestra_real, pareto_medido,
    presupuesto_desde_disponible,
};
use douno_performance::telemetria::{GeneradorDeterminista, checksum_f32};
use std::time::Instant;

fn trabajo(tile_px: usize) -> (u64, f64) {
    let n = 512 * 512usize;
    let mut datos = vec![0.0f32; n];
    GeneradorDeterminista::nuevo(0xED17_2026_1230).llenar(&mut datos);
    let inicio = Instant::now();
    for trozo in datos.chunks_mut(tile_px * tile_px) {
        for v in trozo.iter_mut() {
            *v = *v * 1.1 + 0.01;
        }
    }
    (
        checksum_f32(&datos),
        inicio.elapsed().as_secs_f64() * 1000.0,
    )
}

#[test]
fn e2e_certificacion_adaptativa_reproducible() {
    // Muestra real de esta máquina e invariantes.
    let muestra = muestra_real();
    assert!(muestra.hardware.nucleos >= 1);
    assert_eq!(muestra.presupuesto.final_escala, 1.0);
    if let (Some(total), Some(lib)) = (muestra.total_mib, muestra.hardware.ram_disponible_mib) {
        assert!(lib <= total, "libre {lib} > total {total}");
        assert!(muestra.presupuesto.cache_mib <= lib / 2);
    }

    // Anclas 2..32 GiB libres: monótono, preview <=1, final =1.
    let mut cache_prev = 0;
    for gb in [2u64, 4, 6, 8, 12, 16, 24, 32] {
        let p = presupuesto_desde_disponible(Some(gb * 1024), 16);
        assert!(p.cache_mib >= cache_prev && p.preview_escala <= 1.0);
        assert_eq!(p.final_escala, 1.0);
        cache_prev = p.cache_mib;
    }

    // Candidatos medidos: mismo checksum sea cual sea el tile
    // (reproducibilidad), p95 real >0, energía NOT_MEASURED sin sensor.
    let mut candidatos = Vec::new();
    let mut checksum_ref = None;
    for tile in [256u32, 512, 1024] {
        let mut muestras = Vec::new();
        for _ in 0..7 {
            let (checksum, ms) = trabajo(tile as usize);
            assert_eq!(*checksum_ref.get_or_insert(checksum), checksum);
            muestras.push(ms);
        }
        let c = candidato_medido(tile, 1, 0.5, &muestras, 64.0, None).unwrap();
        assert!(c.tiempo_p95_ms > 0.0 && c.energia_j.is_none());
        candidatos.push(c);
    }
    let frente = pareto_medido(&candidatos, 1024.0);
    assert!(!frente.is_empty() && frente.iter().all(|c| c.final_escala == 1.0));

    // Matriz honesta: ninguna GPU/API medida desde detección.
    let matriz = matriz_certificacion();
    assert_eq!(matriz.len(), 10);
    assert!(
        matriz
            .iter()
            .filter(|f| f.api != "CPU")
            .all(|f| f.estado == "NOT_MEASURED")
    );

    // JSON ida/vuelta + fuzz determinista de mutaciones sin pánico.
    let informe = serde_json::json!({
        "muestra": muestra, "matriz": matriz, "pareto_medido": frente,
        "checksum_trabajo": format!("{:016x}", checksum_ref.unwrap()),
    });
    let texto = serde_json::to_string(&informe).unwrap();
    let vuelta: serde_json::Value = serde_json::from_str(&texto).unwrap();
    assert_eq!(vuelta["muestra"]["presupuesto"]["final_escala"], 1.0);
    let mut rng = GeneradorDeterminista::nuevo(7);
    let base = texto.as_bytes();
    let mut panicos = 0usize;
    for _ in 0..3000 {
        let mut mutado = base.to_vec();
        for _ in 0..1 + (rng.siguiente_u64() % 8) {
            let i = (rng.siguiente_u64() as usize) % mutado.len();
            mutado[i] ^= 1 << (rng.siguiente_u64() % 8);
        }
        if std::panic::catch_unwind(|| {
            let _ = serde_json::from_slice::<serde_json::Value>(&mutado);
        })
        .is_err()
        {
            panicos += 1;
        }
    }
    assert_eq!(panicos, 0);
}

#[test]
fn fisico_comparte_politica_y_conserva_trabajo_bajo_presion() {
    use douno_performance::fisico::*;
    let mut sensor = MuestreadorMemoria::nuevo();
    let mut cola = ColaTransversal::nueva(4, 0, 100);
    let tarea = TareaTransversal {
        id: 1,
        dominio: Dominio::Color,
        clase: ClaseTarea::Preview,
        llegada_ns: 0,
        deadline_ns: None,
        coste_estimado_ns: 1,
        memoria_mib: 32,
        generacion: 0,
        vram_mib: 0,
    };
    for libre in [9216, 63, 31, 1, 0] {
        sensor.observar(MemoriaLibre {
            total_mib: 16384,
            disponible_mib: libre,
            libre_mib: None,
            fuente: FuenteMemoria::NoDisponible,
            unificada: false,
        });
        let base = presupuesto_desde_disponible(Some(libre), 16);
        let p = sensor.presupuesto_dinamico(16).unwrap();
        assert!(base.cache_mib <= libre / 2 && base.arena_mib <= libre / 8);
        assert!(p.cache_mib <= base.cache_mib && p.arena_mib <= base.arena_mib);
        assert_eq!(p.final_escala, 1.0);
        cola.aplicar_presupuesto(&p);
        if libre == 9216 {
            assert_eq!(p.cache_mib, base.cache_mib);
            cola.empujar(tarea).unwrap();
        } else {
            assert!(cola.empujar(tarea).is_err());
        }
    }
    assert_eq!(cola.siguiente(100).unwrap().id, 1);
    assert!(cola.is_empty());
}
