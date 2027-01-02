//! Paquete 1 arquitectura integral: descriptor único sin pérdida + dominio
//! de color en el tipo. Escrito antes que la implementación (TDD).
use douno_core::Rational;
use douno_core::descriptor::*;
use douno_core::domain::*;
use douno_core::time::{RationalTime, Rounding};

fn video_stream() -> StreamDescriptor {
    StreamDescriptor {
        index: 0,
        kind: StreamKind::Video,
        codec: "hevc".into(),
        timebase: Rational {
            num: 90_000,
            den: 1,
        },
        start_pts: Some(126_000),
        duration_ticks: Some(324_000_000),
        video: Some(VideoGeometry {
            width: 1440,
            height: 1080,
            sar: Some(Rational { num: 4, den: 3 }),
            rotation_degrees: -90,
            field_order: FieldOrder::TopFirst,
            frame_rate: Some(Rational {
                num: 30000,
                den: 1001,
            }),
        }),
        audio: None,
        language: None,
    }
}

#[test]
fn pts_dts_racional_sin_degradar_a_48k() {
    // PTS en base 90 kHz que NO es representable exacto a 48 kHz.
    let t = PacketTiming {
        pts: Some(100_001),
        dts: Some(97_001),
        duration_ticks: Some(3_003),
        timebase: Rational {
            num: 90_000,
            den: 1,
        },
    };
    t.validate().unwrap();
    assert_eq!(t.reorder_offset_ticks().unwrap(), Some(3_000));
    let exact = t.pts_time().unwrap().unwrap();
    assert_eq!(
        exact,
        RationalTime::new(
            100_001,
            Rational {
                num: 90_000,
                den: 1
            }
        )
        .unwrap()
    );
    // Conversión exacta a 48 kHz: abstención nombrada, nunca truncado/clamp.
    assert_eq!(
        t.pts_exact(Rational {
            num: 48_000,
            den: 1
        }),
        Err(DescriptorError::InexactConversion)
    );
    // Conversión con redondeo: solo explícita y declarada.
    let rounded = t
        .pts_rounded(
            Rational {
                num: 48_000,
                den: 1,
            },
            Rounding::Floor,
        )
        .unwrap()
        .unwrap();
    assert_eq!(rounded.ticks, 53_333); // floor(100001*48000/90000)
    // Ida y vuelta en su propia base: identidad exacta, 1 h sin deriva.
    for pts in [0i64, 1, 3_003, 324_000_000, -90_000] {
        let p = PacketTiming {
            pts: Some(pts),
            dts: None,
            duration_ticks: None,
            timebase: Rational {
                num: 90_000,
                den: 1,
            },
        };
        assert_eq!(
            p.pts_exact(Rational {
                num: 90_000,
                den: 1
            })
            .unwrap()
            .unwrap()
            .ticks,
            pts
        );
    }
    // Audio 44,1 kHz conservado: no se normaliza a 48 kHz en el descriptor.
    let a = PacketTiming {
        pts: Some(44_101),
        dts: Some(44_101),
        duration_ticks: Some(1024),
        timebase: Rational {
            num: 44_100,
            den: 1,
        },
    };
    assert_eq!(
        a.pts_exact(Rational {
            num: 48_000,
            den: 1
        }),
        Err(DescriptorError::InexactConversion)
    );
}

#[test]
fn sar_rotacion_entrelazado_representados_no_rechazados() {
    let s = video_stream();
    s.validate().unwrap();
    let g = s.video.unwrap();
    assert_eq!(g.normalized_rotation(), 270);
    // 1440 * 4/3 = 1920 exacto, como racional reducido (sin flotante).
    assert_eq!(g.display_width_rational(), (1920, 1));
    assert_eq!(g.display_dimensions_rational(), ((1920, 1), (1080, 1)));
    // Rotación 90/270 intercambia ejes de presentación.
    assert_eq!(g.presented_dimensions_rational(), ((1080, 1), (1920, 1)));
    assert!(g.is_interlaced());
}

#[test]
fn descriptor_valida_y_se_abstiene_con_nombre() {
    let m = MediaDescriptor {
        schema: MEDIA_DESCRIPTOR_SCHEMA,
        container: "mov".into(),
        fingerprint: Some("abc123".into()),
        streams: vec![video_stream()],
        proxies: vec![],
    };
    m.validate().unwrap();
    let mut dup = m.clone();
    dup.streams.push(video_stream());
    assert_eq!(
        dup.validate(),
        Err(DescriptorError::DuplicateStreamIndex(0))
    );
    let mut bad = video_stream();
    bad.timebase = Rational { num: 0, den: 1 };
    assert!(matches!(
        bad.validate(),
        Err(DescriptorError::InvalidTimebase { .. })
    ));
    let mut neg = video_stream();
    neg.duration_ticks = Some(-1);
    assert_eq!(neg.validate(), Err(DescriptorError::NegativeDuration));
    // Vídeo sin geometría: abstención, no valores inventados.
    let mut nogeo = video_stream();
    nogeo.video = None;
    assert_eq!(nogeo.validate(), Err(DescriptorError::MissingVideoGeometry));
    // Serde ida y vuelta sin pérdida (SAR/rotación/entrelazado/PTS incluidos).
    let json = serde_json::to_string(&m).unwrap();
    let back: MediaDescriptor = serde_json::from_str(&json).unwrap();
    assert_eq!(back, m);
}

#[test]
fn proxy_y_relink_en_el_descriptor() {
    let mut m = MediaDescriptor {
        schema: MEDIA_DESCRIPTOR_SCHEMA,
        container: "mov".into(),
        fingerprint: Some("src-fp".into()),
        streams: vec![video_stream()],
        proxies: vec![],
    };
    let proxy = ProxyAttachment {
        proxy_id: "p1".into(),
        path: "proxy/p1.mov".into(),
        source_stream_index: 0,
        source_fingerprint: "src-fp".into(),
        scale: Rational { num: 1, den: 4 },
    };
    m.attach_proxy(proxy.clone()).unwrap();
    assert_eq!(
        m.attach_proxy(proxy),
        Err(DescriptorError::DuplicateProxyId("p1".into()))
    );
    let mut wrong = ProxyAttachment {
        proxy_id: "p2".into(),
        path: "x.mov".into(),
        source_stream_index: 0,
        source_fingerprint: "otra".into(),
        scale: Rational { num: 1, den: 2 },
    };
    assert!(matches!(
        m.attach_proxy(wrong.clone()),
        Err(DescriptorError::ProxyFingerprintMismatch { .. })
    ));
    wrong.source_fingerprint = "src-fp".into();
    wrong.source_stream_index = 7;
    assert_eq!(
        m.attach_proxy(wrong),
        Err(DescriptorError::ProxyStreamMissing(7))
    );
    m.validate().unwrap();
}

#[test]
fn unidades_no_se_mezclan_en_el_tipo() {
    // Tipado estático: sumar solo dentro de la misma unidad.
    let a = Luminance::<Absolute10000>::new(0.5);
    let b = Luminance::<Absolute10000>::new(0.25);
    assert_eq!((a + b).value(), 0.75);
    // 1.0 en 10000 nits = 10000/203 en blanco de referencia 203: explícito.
    let rw = Luminance::<Absolute10000>::new(1.0)
        .convert::<ReferenceWhite203>(None)
        .unwrap();
    assert!((rw.value() - 10000.0 / 203.0).abs() < 1e-9);
    assert!((rw.convert::<Absolute10000>(None).unwrap().value() - 1.0).abs() < 1e-12);
    // Relativo -> absoluto sin blanco declarado: abstención nombrada.
    assert_eq!(
        Luminance::<RelativeLinear>::new(1.0).convert::<Absolute10000>(None),
        Err(DomainError::ReferenceWhiteUndeclared)
    );
    let abs = Luminance::<RelativeLinear>::new(1.0)
        .convert::<Absolute10000>(Some(203.0))
        .unwrap();
    assert!((abs.value() - 203.0 / 10000.0).abs() < 1e-12);
}

#[test]
fn dominio_runtime_rechaza_mezcla_y_convierte_solo_explicito() {
    let hdr = Domain {
        gamut: Gamut::Rec2020,
        units: Units::Absolute10000,
        alpha: AlphaMode::Premultiplied,
        precision: Precision::F32,
    };
    let sdr = Domain {
        gamut: Gamut::Rec709,
        units: Units::RelativeLinear,
        alpha: AlphaMode::Straight,
        precision: Precision::F32,
    };
    let x = TaggedRgb {
        rgb: [0.5, 0.25, 0.125],
        alpha: 1.0,
        domain: hdr,
    };
    let y = TaggedRgb {
        rgb: [1.0, 1.0, 1.0],
        alpha: 1.0,
        domain: sdr,
    };
    assert!(matches!(x.add(&y), Err(DomainError::DomainMismatch { .. })));
    assert_eq!(x.add(&x).unwrap().rgb, [1.0, 0.5, 0.25]);
    // Conversión de unidades explícita conserva gama/alfa/precisión.
    let conv = x.convert_units(Units::ReferenceWhite203, None).unwrap();
    assert_eq!(conv.domain.units, Units::ReferenceWhite203);
    assert_eq!(conv.domain.gamut, Gamut::Rec2020);
    assert!((conv.rgb[0] - 0.5 * 10000.0 / 203.0).abs() < 1e-9);
    // Relativo -> 10000 sin blanco: abstención.
    assert_eq!(
        y.convert_units(Units::Absolute10000, None),
        Err(DomainError::ReferenceWhiteUndeclared)
    );
    // Alfa: premultiplicar/despremultiplicar explícito; alfa 0 se abstiene.
    let straight = TaggedRgb {
        rgb: [1.0, 0.5, 0.0],
        alpha: 0.5,
        domain: sdr,
    };
    let prem = straight.premultiply().unwrap();
    assert_eq!(prem.rgb, [0.5, 0.25, 0.0]);
    assert_eq!(prem.domain.alpha, AlphaMode::Premultiplied);
    assert_eq!(prem.unpremultiply().unwrap().rgb, [1.0, 0.5, 0.0]);
    let zero = TaggedRgb { alpha: 0.0, ..prem };
    assert_eq!(
        zero.unpremultiply(),
        Err(DomainError::UnpremultiplyZeroAlpha)
    );
    // Presets del contrato.
    assert_eq!(Domain::REC709_RELATIVE.units, Units::RelativeLinear);
    assert_eq!(Domain::REC2020_PQ_10000.units, Units::Absolute10000);
}
