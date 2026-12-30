//! Paquete 4: FP16 real (IEEE 754 binary16) y ACES verdadero
//! (AP0/AP1 + RRT/ODT), contra vectores de referencia publicados.
use douno_color::aces;
use douno_color::half::{F16, HalfBuffer, Rgba16f, measure_roundtrip};

#[test]
fn f16_bits_de_referencia() {
    // Vectores IEEE 754 binary16 conocidos.
    let casos: [(f32, u16); 12] = [
        (0.0, 0x0000),
        (-0.0, 0x8000),
        (1.0, 0x3c00),
        (-2.0, 0xc000),
        (0.5, 0x3800),
        (65504.0, 0x7bff), // máximo finito
        (65520.0, 0x7c00), // umbral RNE -> +Inf
        (f32::INFINITY, 0x7c00),
        (f32::NEG_INFINITY, 0xfc00),
        (6.103515625e-5, 0x0400), // 2^-14, mínimo normal
        (5.9604645e-8, 0x0001),   // 2^-24, mínimo subnormal
        (3.0e-8, 0x0001),         // > 2^-25: redondea al subnormal
    ];
    for (v, bits) in casos {
        assert_eq!(F16::from_f32(v).to_bits(), bits, "from_f32({v})");
    }
    assert!(F16::from_f32(f32::NAN).is_nan());
    assert_eq!(F16::from_bits(0x7bff).to_f32(), 65504.0);
    assert_eq!(F16::from_bits(0x0001).to_f32(), 5.9604645e-8);
    assert_eq!(
        F16::from_bits(0x8000).to_f32().to_bits(),
        (-0.0f32).to_bits()
    );
}

#[test]
fn f16_redondeo_al_par_mas_cercano() {
    // 1 + 2^-11 es el punto medio entre 1.0 (par) y 1+2^-10: va al par.
    assert_eq!(F16::from_f32(1.0 + 2f32.powi(-11)).to_bits(), 0x3c00);
    // 1 + 3*2^-11 es el punto medio entre 1+2^-10 (impar) y 1+2^-9 (par).
    assert_eq!(F16::from_f32(1.0 + 3.0 * 2f32.powi(-11)).to_bits(), 0x3c02);
    // Ida y vuelta exacta para todo patrón finito muestreado.
    for bits in (0u32..=0x7bff).step_by(37) {
        let h = F16::from_bits(bits as u16);
        assert_eq!(F16::from_f32(h.to_f32()).to_bits(), bits as u16);
    }
}

#[test]
fn rgba16f_ocho_bytes_por_pixel_y_trafico() {
    assert_eq!(std::mem::size_of::<Rgba16f>(), 8);
    assert_eq!(std::mem::size_of::<F16>(), 2);
    let buf = HalfBuffer::from_f32_slice(4, 2, &[0.18f32; 32]).unwrap();
    assert_eq!(buf.bytes(), 4 * 2 * 8);
    assert_eq!(buf.bytes_fp32(), 4 * 2 * 16);
    assert!((buf.traffic_ratio_vs_fp32() - 2.0).abs() < 1e-12);
    let le = buf.to_le_bytes();
    assert_eq!(le.len(), 64);
    let back = HalfBuffer::from_le_bytes(4, 2, &le).unwrap();
    assert_eq!(back.to_f32_vec(), buf.to_f32_vec());
    assert!(HalfBuffer::from_f32_slice(4, 2, &[0.0; 3]).is_none());
}

#[test]
fn gate_de_error_fp16() {
    // Muestras lineales HDR en [0, 4]: error <= media ulp del tramo.
    let muestras: Vec<f32> = (0..=4096).map(|i| i as f32 / 1024.0).collect();
    let e = measure_roundtrip(&muestras);
    assert_eq!(e.n, 4097);
    assert!(e.max_abs <= 0.001, "max_abs {}", e.max_abs);
    assert!(e.p99_abs <= e.max_abs);
    assert!(e.within(0.001));
    assert!(!e.within(1e-9));
    eprintln!(
        "FP16 [0,4] max_abs={:.6} p99_abs={:.6} max_rel={:.6}",
        e.max_abs, e.p99_abs, e.max_rel
    );
}

#[test]
fn aces_matrices_ap0_ap1_de_referencia() {
    // Matriz publicada AP0->AP1 (ACES / SMPTE RP 177), tol 1e-6.
    let referencia = [
        [1.4514393161, -0.2365107469, -0.2149285693],
        [-0.0765537734, 1.1762296998, -0.0996759264],
        [0.0083161484, -0.0060324498, 0.9977163014],
    ];
    let m = aces::ap0_to_ap1();
    for i in 0..3 {
        for j in 0..3 {
            assert!(
                (m[i][j] - referencia[i][j]).abs() < 1e-6,
                "m[{i}][{j}]={}",
                m[i][j]
            );
        }
    }
    // Neutro AP0 sigue neutro en AP1 y la inversa deshace.
    let ap1 = aces::ap0_rgb_to_ap1([0.18, 0.18, 0.18]);
    assert!(ap1.iter().all(|v| (v - 0.18).abs() < 1e-6), "{ap1:?}");
    let x = [0.4, 0.1, 0.02];
    let vuelta = aces::ap1_rgb_to_ap0(aces::ap0_rgb_to_ap1(x));
    for i in 0..3 {
        assert!((vuelta[i] - x[i]).abs() < 1e-6);
    }
}

#[test]
fn aces_curvas_rrt_odt_anclas_de_referencia() {
    // Anclas del spline segmentado ACES: gris medio 0.18 -> 4.8 (OCES),
    // extremos del rango RRT y del ODT de 48 nits.
    assert!((aces::rrt_tonescale(0.18) - 4.8).abs() < 1e-3);
    assert!((aces::rrt_tonescale(0.18 * 2f64.powi(-15)) - 0.0001).abs() < 1e-6);
    assert!((aces::rrt_tonescale(0.18 * 2f64.powi(18)) - 10000.0).abs() < 1.0);
    assert!((aces::odt48_tonescale(4.8) - 4.8).abs() < 1e-3);
    assert!((aces::odt48_tonescale(aces::rrt_tonescale(0.18 * 2f64.powf(6.5))) - 48.0).abs() < 2.0);
    // Monótona creciente en todo el rango útil.
    let mut prev = 0.0;
    for stop in -12..=12 {
        let y = aces::rrt_tonescale(0.18 * 2f64.powi(stop));
        assert!(y > prev, "stop {stop}: {y} <= {prev}");
        prev = y;
    }
}

#[test]
fn aces_rrt_odt_completo_neutro_y_color() {
    // Gris medio AP0 -> OCES neutro 4.8 exacto (sin glow/red en neutro).
    let oces = aces::rrt([0.18, 0.18, 0.18]);
    assert!(oces.iter().all(|v| (v - 4.8).abs() < 1e-3), "{oces:?}");
    // Salida sRGB codificada: neutro, en rango, gris medio ~0.36.
    let srgb = aces::aces_ap0_to_srgb_display([0.18, 0.18, 0.18]);
    assert!(srgb.iter().all(|v| (0.0..=1.0).contains(v)), "{srgb:?}");
    assert!((srgb[0] - srgb[1]).abs() < 1e-4 && (srgb[1] - srgb[2]).abs() < 1e-4);
    assert!(
        (0.30..0.42).contains(&srgb[0]),
        "gris medio sRGB {}",
        srgb[0]
    );
    eprintln!("ACES gris medio sRGB codificado: {:.4}", srgb[0]);
    // Negro y blanco extremo acotados; color saturado sin NaN.
    assert!(
        aces::aces_ap0_to_srgb_display([0.0; 3])
            .iter()
            .all(|v| *v >= 0.0 && *v < 0.05)
    );
    let hi = aces::aces_ap0_to_srgb_display([64.0, 64.0, 64.0]);
    assert!(hi.iter().all(|v| (0.9..=1.0).contains(v)), "{hi:?}");
    let rojo = aces::aces_ap0_to_srgb_display([0.5, 0.02, 0.01]);
    assert!(rojo.iter().all(|v| v.is_finite()) && rojo[0] > rojo[1]);
}

#[test]
fn narkowicz_nombrada_como_aproximacion_no_aces() {
    // La curva ajustada de Narkowicz sigue disponible con su nombre;
    // no es el RRT/ODT y difiere de él de forma medible.
    let n = aces::narkowicz_fitted(0.18);
    assert!((n - 0.2669).abs() < 1e-3, "{n}");
    let real = aces::aces_ap0_to_srgb_display([0.18; 3])[0];
    assert!((n - real).abs() > 0.03, "narkowicz {n} vs ACES {real}");
}
