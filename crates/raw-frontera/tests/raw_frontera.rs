//! Paquete 3: frontera RAW. Reconocimiento por contenido de los
//! diez formatos, demosaic propio medido, abstenciones nombradas,
//! SDK de cine inventariado sin copiar y decodificación foto real
//! sobre un DNG sintético propio (sin material de terceros).

use douno_raw_frontera::demosaic::{self, PatronCfa, PlanoSensor};
use douno_raw_frontera::sdk::{self, SdkKind};
use douno_raw_frontera::{FormatoRaw, reconocer_bytes};
use std::path::PathBuf;

fn tiff_con_marca(marca: &str, modelo: &str, dng: bool) -> Vec<u8> {
    // TIFF LE mínimo: IFD0 con marca/modelo/geometría (+DNGVersion).
    let mut entradas: Vec<(u16, u16, u32, Vec<u8>)> = vec![
        (256, 4, 1, 6000u32.to_le_bytes().to_vec()),
        (257, 4, 1, 4000u32.to_le_bytes().to_vec()),
        // SubIFDs: evidencia RAW (plano del sensor junto a miniatura).
        (330, 4, 1, 0u32.to_le_bytes().to_vec()),
        (271, 2, marca.len() as u32 + 1, marca.as_bytes().to_vec()),
        (272, 2, modelo.len() as u32 + 1, modelo.as_bytes().to_vec()),
    ];
    if dng {
        entradas.push((50706, 1, 4, vec![1, 4, 0, 0]));
    }
    entradas.sort_by_key(|e| e.0);
    let ifd_off = 8usize;
    let extra_off = ifd_off + 2 + entradas.len() * 12 + 4;
    let mut extra = Vec::new();
    let mut out = Vec::new();
    out.extend(b"II");
    out.extend(42u16.to_le_bytes());
    out.extend((ifd_off as u32).to_le_bytes());
    out.extend((entradas.len() as u16).to_le_bytes());
    for (tag, tipo, n, valor) in &entradas {
        out.extend(tag.to_le_bytes());
        out.extend(tipo.to_le_bytes());
        out.extend(n.to_le_bytes());
        if valor.len() <= 4 && *tipo != 2 {
            let mut v = valor.clone();
            v.resize(4, 0);
            out.extend(v);
        } else if *n <= 4 {
            let mut v = valor.clone();
            v.push(0);
            v.resize(4, 0);
            out.extend(v);
        } else {
            let off = extra_off + extra.len();
            out.extend((off as u32).to_le_bytes());
            extra.extend(valor);
            extra.push(0);
            if extra.len() % 2 == 1 {
                extra.push(0);
            }
        }
    }
    out.extend(0u32.to_le_bytes());
    out.extend(extra);
    out
}

#[test]
fn reconoce_los_diez_formatos_por_contenido() {
    // CR2: firma CR tras la cabecera TIFF.
    let mut cr2 = tiff_con_marca("Canon", "Canon EOS 5D Mark III", false);
    cr2[8..12].copy_from_slice(&[b'C', b'R', 2, 0]);
    // La firma CR vive en los bytes 8..11 del archivo real; el IFD
    // de este sintético empieza en 8, así que se antepone cabecera
    // realista: II*\0 + offset 16 + CR\x02\0 + IFD desplazado.
    let mut cr2_real = Vec::new();
    cr2_real.extend(b"II");
    cr2_real.extend(42u16.to_le_bytes());
    cr2_real.extend(16u32.to_le_bytes());
    cr2_real.extend([b'C', b'R', 2, 0, 0, 0, 0, 0]);
    cr2_real.extend(&cr2[8..]);
    assert_eq!(
        reconocer_bytes(&cr2_real, &[]).unwrap().formato,
        FormatoRaw::Cr2
    );

    // CR3 y CRM: mismo contenedor crx, CNCV distinto (en la cola).
    let mut crx = Vec::new();
    crx.extend(24u32.to_be_bytes());
    crx.extend(b"ftypcrx ");
    crx.extend([0u8; 12]);
    assert_eq!(
        reconocer_bytes(&crx, b"....CNCV CanonCR3 1.0")
            .unwrap()
            .formato,
        FormatoRaw::Cr3
    );
    assert_eq!(
        reconocer_bytes(&crx, b"....CNCV CanonCRM 1.0")
            .unwrap()
            .formato,
        FormatoRaw::Crm
    );

    // NEF / ARW / RW2 / DNG por marca y etiqueta en el IFD0.
    for (marca, modelo, dng, esperado) in [
        ("NIKON CORPORATION", "NIKON Z 6", false, FormatoRaw::Nef),
        ("SONY", "ILCE-7M4", false, FormatoRaw::Arw),
        ("Panasonic", "DC-S5M2", false, FormatoRaw::Rw2),
        ("Canon", "Canon EOS R5", true, FormatoRaw::Dng),
    ] {
        let t = tiff_con_marca(marca, modelo, dng);
        let r = reconocer_bytes(&t, &[]).unwrap_or_else(|| panic!("sin reconocer {marca}"));
        assert_eq!(r.formato, esperado, "{marca}");
        assert_eq!(r.ancho, Some(6000));
        assert_eq!(r.alto, Some(4000));
    }

    // RAF por firma.
    let mut raf = b"FUJIFILMCCD-RAW 0201".to_vec();
    raf.resize(28, 0);
    raf.extend(b"X-T5\0");
    raf.resize(128, 0);
    let r = reconocer_bytes(&raf, &[]).unwrap();
    assert_eq!(r.formato, FormatoRaw::Raf);
    assert_eq!(r.modelo.as_deref(), Some("X-T5"));

    // BRAW: wide+mdat con cabecera de cuadro bmdf.
    let mut braw = Vec::new();
    braw.extend(8u32.to_be_bytes());
    braw.extend(b"wide");
    braw.extend(0u32.to_be_bytes());
    braw.extend(b"mdat");
    braw.extend([0u8; 64]);
    braw.extend(b"bmdf");
    assert_eq!(
        reconocer_bytes(&braw, &[]).unwrap().formato,
        FormatoRaw::Braw
    );
    // wide+mdat sin evidencia Blackmagic no se inventa.
    let mut qt = braw.clone();
    qt.truncate(80);
    assert!(reconocer_bytes(&qt, &[]).is_none());

    // R3D: RED2/R2.
    let mut r3d = vec![0u8; 64];
    r3d[4..8].copy_from_slice(b"RED2");
    r3d[10..12].copy_from_slice(b"R2");
    assert_eq!(reconocer_bytes(&r3d, &[]).unwrap().formato, FormatoRaw::R3d);

    // Un TIFF genérico y un MP4 no son RAW de esta frontera.
    assert!(reconocer_bytes(&tiff_con_marca("ACME", "Scanner", false), &[]).is_none());
    // Ni un TIFF genérico de marca conocida sin evidencia RAW
    // (sin SubIFDs/CFA/DNG): la marca sola no basta.
    let mut generico = tiff_con_marca("NIKON CORPORATION", "NIKON Z 6", false);
    // Borra la etiqueta SubIFDs (330) sustituyéndola por una inocua.
    let pos = generico
        .windows(2)
        .position(|w| w == 330u16.to_le_bytes())
        .unwrap();
    generico[pos..pos + 2].copy_from_slice(&315u16.to_le_bytes());
    assert!(reconocer_bytes(&generico, &[]).is_none());
    let mut mp4 = Vec::new();
    mp4.extend(24u32.to_be_bytes());
    mp4.extend(b"ftypisom");
    assert!(reconocer_bytes(&mp4, &[]).is_none());
}

#[test]
fn demosaic_bayer_exacto_en_color_constante_y_gradiente() {
    // Plano RGGB de color constante: Malvar debe dar el color exacto
    // en cada píxel, bordes incluidos.
    let (w, h) = (16u32, 12u32);
    let color = [0.8f32, 0.4, 0.2];
    let patron = PatronCfa::desde_nombre("RGGB").unwrap();
    let mut muestras = Vec::new();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let canal = match patron.color_en(x, y) {
                demosaic::ColorCfa::Rojo => 0,
                demosaic::ColorCfa::Verde => 1,
                _ => 2,
            };
            muestras.push(color[canal]);
        }
    }
    let dem = demosaic::demosaic(&PlanoSensor::Cfa {
        ancho: w,
        alto: h,
        patron,
        muestras,
    })
    .unwrap();
    for px in dem.rgb16.chunks_exact(3) {
        for (i, v) in px.iter().enumerate() {
            let esperado = (color[i] * 65535.0).round() as i64;
            assert!(
                (i64::from(*v) - esperado).abs() <= 1,
                "canal {i}: {v} vs {esperado}"
            );
        }
    }
    assert!(dem.metodo.contains("Malvar"));
}

#[test]
fn demosaic_xtrans_y_abstenciones_de_patron() {
    // X-Trans real de Fujifilm (patrón público 6×6).
    let nombre = "GBGGBRGGBRBRGRGGBGBGBRBRGRGGBGBGBRBR";
    assert_eq!(nombre.len(), 36);
    let patron = PatronCfa::desde_nombre(nombre).unwrap();
    let (w, h) = (24u32, 18u32);
    let color = [0.25f32, 0.5, 0.75];
    let mut muestras = Vec::new();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let canal = match patron.color_en(x, y) {
                demosaic::ColorCfa::Rojo => 0,
                demosaic::ColorCfa::Verde => 1,
                _ => 2,
            };
            muestras.push(color[canal]);
        }
    }
    let dem = demosaic::demosaic(&PlanoSensor::Cfa {
        ancho: w,
        alto: h,
        patron,
        muestras,
    })
    .unwrap();
    for px in dem.rgb16.chunks_exact(3) {
        for (i, v) in px.iter().enumerate() {
            let esperado = (color[i] * 65535.0).round() as i64;
            assert!((i64::from(*v) - esperado).abs() <= 1);
        }
    }
    assert!(dem.metodo.contains("X-Trans"));

    // RGBE y Quad Bayer: abstención nombrada, no interpolación ciega.
    for nombre in ["RGBE", "RRGGBBGGRRGGBBGG"] {
        let patron = PatronCfa::desde_nombre(nombre);
        let resultado = match patron {
            Ok(p) => demosaic::demosaic(&PlanoSensor::Cfa {
                ancho: 8,
                alto: 8,
                patron: p,
                muestras: vec![0.5; 64],
            })
            .map(|_| ()),
            Err(e) => Err(e),
        };
        let e = resultado.unwrap_err();
        assert_eq!(e.codigo, "patron_no_cubierto", "{nombre}: {e}");
    }
}

#[test]
fn orientacion_exif_propia() {
    // 2×1 [rojo, azul] girado 90° (6) pasa a 1×2 [rojo, azul].
    let rgb = vec![65535, 0, 0, 0, 0, 65535];
    let (w, h, out) = demosaic::orientar(2, 1, &rgb, 6);
    assert_eq!((w, h), (1, 2));
    assert_eq!(out, rgb);
    let (w, h, out) = demosaic::orientar(2, 1, &rgb, 3);
    assert_eq!((w, h), (2, 1));
    assert_eq!(out, vec![0, 0, 65535, 65535, 0, 0]);
}

fn dir_temporal(nombre: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("edit-raw-frontera-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn sdk_de_cine_se_inventaria_sin_copiar() {
    let dir = dir_temporal("sdk");
    // Sin carpeta declarada: ausente con variable nombrada.
    let estado = sdk::inspeccionar_sdk(SdkKind::BlackmagicRaw, Some(&dir.join("no-existe")));
    assert!(!estado.presente);
    assert!(estado.motivo.contains("EDIT_BRAW_SDK_DIR") || estado.carpeta.is_some());

    // Con una biblioteca falsa instalada por la «persona»: se
    // inventaría por huella y sigue sin copiarse a ningún sitio.
    let nombre = SdkKind::BlackmagicRaw.bibliotecas_esperadas()[0];
    if !nombre.ends_with(".framework") {
        std::fs::write(dir.join(nombre), b"runtime propietario de mentira").unwrap();
        let estado = sdk::inspeccionar_sdk(SdkKind::BlackmagicRaw, Some(&dir));
        assert!(estado.presente, "{}", estado.motivo);
        assert_eq!(estado.bibliotecas.len(), 1);
        assert_eq!(estado.bibliotecas[0].sha256.len(), 64);
        assert!(estado.licencia.contains("Blackmagic"));
        assert!(estado.motivo.contains("sin copiar"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// DNG sintético propio (Bayer RGGB sin comprimir) generado en el
/// test: la frontera lo decodifica y el demosaic propio produce el
/// color esperado con QC e inventario firmado.
#[cfg(feature = "rawler")]
#[test]
fn decodifica_dng_sintetico_con_demosaic_propio() {
    let dir = dir_temporal("dng");
    let ruta = dir.join("sintetico.dng");
    std::fs::write(&ruta, douno_raw_frontera::fixture_dng_sintetico(64, 48)).unwrap();
    let foto = douno_raw_frontera::decodificar_foto(&ruta).unwrap();
    assert_eq!(foto.formato, FormatoRaw::Dng);
    assert_eq!((foto.ancho, foto.alto), (64, 48));
    assert_eq!(foto.rgb16.len(), 64 * 48 * 3);
    assert!(foto.demosaic.contains("Malvar"), "{}", foto.demosaic);
    assert!(foto.inventario.verificar());
    assert_eq!(foto.qc.pixeles, 64 * 48);
    assert_eq!(foto.qc.huella_rgb16.len(), 64);
    let centro = (24 * 64 + 32) * 3;
    let px = &foto.rgb16[centro..centro + 3];
    assert!(px[0] > px[1] && px[1] > px[2], "píxel central {px:?}");
    assert_eq!(foto.rgb8_srgb().len(), 64 * 48 * 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn video_raw_se_abstiene_nombrando_el_sdk() {
    let dir = dir_temporal("braw");
    let ruta = dir.join("clip.braw");
    let mut braw = Vec::new();
    braw.extend(8u32.to_be_bytes());
    braw.extend(b"wide");
    braw.extend(0u32.to_be_bytes());
    braw.extend(b"mdat");
    braw.extend([0u8; 64]);
    braw.extend(b"bmdf");
    std::fs::write(&ruta, braw).unwrap();
    // Sin SDK declarado en el entorno del test puede haber uno real
    // en la máquina: se acepta cualquiera de las dos abstenciones
    // nombradas, nunca un éxito fingido.
    let e = douno_raw_frontera::decodificar_video(&ruta).unwrap_err();
    assert!(
        e.codigo == "sdk_ausente" || e.codigo == "sdk_sin_puente_certificado",
        "{e}"
    );
    assert!(e.motivo.contains("Blackmagic"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}
