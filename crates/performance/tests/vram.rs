//! Paquete 4: presupuesto VRAM con LRU, OOM por tile y recibo
//! NOT_MEASURED sin GPU física.
use douno_performance::planificador::Precision;
use douno_performance::vram::{
    EstadoMedicion, VramBudget, VramCache, VramError, hardware_receipt, plan_tiles,
};

#[test]
fn precision_bytes_reales_por_pixel() {
    assert_eq!(Precision::Fp16.bytes_per_pixel(), 8);
    assert_eq!(Precision::Fp32.bytes_per_pixel(), 16);
}

#[test]
fn cache_lru_desaloja_el_menos_reciente() {
    let mut c = VramCache::new(VramBudget::new(1000, 0));
    c.insert(1, 400, false).unwrap();
    c.insert(2, 400, false).unwrap();
    assert!(c.touch(1)); // 1 pasa a ser el más reciente
    let ev = c.insert(3, 400, false).unwrap();
    assert_eq!(ev.evicted, vec![2]);
    assert!(c.contains(1) && c.contains(3) && !c.contains(2));
    assert_eq!(c.used_bytes(), 800);
    assert!(c.peak_bytes() >= 800);
    assert!(!c.touch(99));
    let s = c.stats();
    assert_eq!(s.evictions, 1);
    assert_eq!(s.hits, 1);
    assert_eq!(s.misses, 1);
}

#[test]
fn cache_respeta_reserva_y_fijados_y_rechaza_exceso() {
    let mut c = VramCache::new(VramBudget::new(1000, 200)); // útiles: 800
    c.insert(1, 500, true).unwrap(); // fijado: no desalojable
    // 500 fijados + 400 > 800 y nada desalojable: error nombrado, sin tocar estado.
    match c.insert(2, 400, false) {
        Err(VramError::SinEspacio { needed, usable }) => {
            assert_eq!(needed, 400);
            assert_eq!(usable, 800);
        }
        otro => panic!("esperado SinEspacio, {otro:?}"),
    }
    assert!(c.contains(1) && !c.contains(2) && c.used_bytes() == 500);
    // Una entrada mayor que todo el presupuesto útil también se rechaza.
    assert!(matches!(
        c.insert(3, 801, false),
        Err(VramError::ExcedePresupuesto { .. })
    ));
    // Reinsertar el mismo id reemplaza su tamaño.
    c.insert(1, 300, true).unwrap();
    assert_eq!(c.used_bytes(), 300);
}

#[test]
fn plan_tiles_oom_por_tile() {
    // 3840x2160 RGBA16F x2 planos = 132.7 MB; presupuesto 64 MiB -> tiles.
    let p = plan_tiles(
        3840,
        2160,
        Precision::Fp16.bytes_per_pixel(),
        2,
        64 * 1024 * 1024,
        0,
    )
    .unwrap();
    assert!(p.bytes_per_tile <= 64 * 1024 * 1024, "{}", p.bytes_per_tile);
    assert!(p.rows > 1 && p.total_tiles() == p.cols * p.rows);
    assert_eq!(p.tile_w, 3840); // tiras de ancho completo si caben
    // FP32 ocupa el doble: el mismo presupuesto da tiles más bajos.
    let p32 = plan_tiles(
        3840,
        2160,
        Precision::Fp32.bytes_per_pixel(),
        2,
        64 * 1024 * 1024,
        0,
    )
    .unwrap();
    assert!(p32.tile_h < p.tile_h);
    eprintln!(
        "tiles 4K fp16: {}x{} ({} tiles, {} B/tile) vs fp32 tile_h={}",
        p.tile_w,
        p.tile_h,
        p.total_tiles(),
        p.bytes_per_tile,
        p32.tile_h
    );
    // Presupuesto ridículo: ni una fila con halo cabe -> error nombrado.
    assert!(matches!(
        plan_tiles(3840, 2160, 8, 2, 1024, 16),
        Err(VramError::TileNoCabe { .. })
    ));
    // Todo cabe: un solo tile.
    let uno = plan_tiles(640, 360, 8, 1, 64 * 1024 * 1024, 0).unwrap();
    assert_eq!(uno.total_tiles(), 1);
}

#[test]
fn recibo_sin_gpu_fisica_es_not_measured() {
    let r = hardware_receipt(VramBudget::new(8 * 1024 * 1024 * 1024, 0));
    assert_eq!(r.estado, EstadoMedicion::NotMeasured);
    assert!(r.peak_bytes.is_none());
    // El nombre serializado del estado es NOT_MEASURED (serde rename).
    assert_eq!(format!("{:?}", r.estado), "NotMeasured");
    // El recibo de contabilidad del caché sí lleva números, nombrados
    // como modelo, no como medición de hardware.
    let mut c = VramCache::new(VramBudget::new(1000, 0));
    c.insert(1, 400, false).unwrap();
    let rc = c.receipt();
    assert_eq!(rc.estado, EstadoMedicion::ModeloContable);
    assert_eq!(rc.peak_bytes, Some(400));
}
