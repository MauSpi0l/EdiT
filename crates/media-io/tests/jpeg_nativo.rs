//! JPEG nativo desde la superficie del editor: probe/gris/RGB/proxy
//! de foto con el motor nuestro, y paridad medida contra FFmpeg
//! (solo referencia de medición en el gate, nunca en producto).
//!
//! Fixtures incrustados (130×86, degradado sintético determinista,
//! generados con libjpeg vía PIL): progresivo 4:2:0 con
//! aproximación sucesiva, baseline 4:2:2 con marcadores de
//! reinicio cada 4 MCU y gris. El gate genera además baseline
//! 4:4:4/4:2:2/4:2:0/gris con FFmpeg y compara píxel a píxel:
//! `cargo test -p douno-media-io --test jpeg_nativo -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::process::Command;

use douno_media_io::jpeg::jpeg_decodificar_rgb;
use douno_media_io::motor::{Motor, Operacion, Solicitud, decidir, gris5, probe_nativo, video_rgb};

// Fixtures en base64 dentro de la prueba (sin binarios en el árbol,
// para que el snapshot UTF-8 del PR lleve la prueba completa).
fn b64(texto: &str) -> Vec<u8> {
    let mut tabla = [255u8; 256];
    for (i, c) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        .iter()
        .enumerate()
    {
        tabla[*c as usize] = i as u8;
    }
    let mut salida = Vec::new();
    let mut acumulador = 0u32;
    let mut bits = 0;
    for &c in texto.as_bytes() {
        if c == b'=' || c.is_ascii_whitespace() { continue; }
        acumulador = (acumulador << 6) | u32::from(tabla[c as usize]);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            salida.push((acumulador >> bits) as u8);
        }
    }
    salida
}
fn progresivo() -> Vec<u8> { b64(PROGRESIVO_B64) }
fn reinicio() -> Vec<u8> { b64(REINICIO_B64) }
fn gris() -> Vec<u8> { b64(GRIS_B64) }
const PROGRESIVO_B64: &str = "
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
";
const REINICIO_B64: &str = "
/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAQDAwMDAgQDAwMEBAQFBgoGBgUFBgwICQcKDgwPDg4M
DQ0PERYTDxAVEQ0NExoTFRcYGRkZDxIbHRsYHRYYGRj/2wBDAQQEBAYFBgsGBgsYEA0QGBgYGBgY
GBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBj/wAARCABWAIIDASEA
AhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQA
AAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3
ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWm
p6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEA
AwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSEx
BhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElK
U1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3
uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/90ABAAE/9oADAMBAAIRAxEA
PwD3GDUVii+9WbquuhYm+ev5Ey/CudRH0XAWDc6cTyjxZ4gyr/P+teDeLNWaRn+av3zg/CcvKfpu
a4Hlo3seT6nK00zc03TLFpZ1471+8YSSp0j8QzmapVWeveDdCLyR/JX0h4H8PgLGSn6V8LxJjbJm
+U5hbS5//9D6c8PaOscKZWunkgWKDp2r8plXc6p6ub4h1KTOJ8R3qxRtzXifizXAhf56/VeEsM5t
H8/cQ4R1KrPHNd8QfvG+f9a5KTWWkl+9X9D5Pg+Wmj6bgbActaLsaOn3DSuOTXaaVaNLjivYrNU0
f2twu1Swy9D/0Yl0lto+TtRX9H/WUf1Q8YdxNroVD89czq/iDKN8/wCtf5u5RgveTPy3w6y+9GLs
eY+ItWaQN81eV63K00jV+5cNUVBI/QOI6Cp0Gcx9gaWb7tdX4e0IvMnyV+izxPJSP5Q4rxihWaP/
0sPwV4fw0Z2V9FeENIWOOPK18jxFjOZs+OyfH80rXPV9PgWKAcdqq6verFA2D2r47Ap1Kp93OLq0
jxvxlrYRZPnr558YeIMvJh6/oTgrBX5WfnOb5fed7Hj+ray0kzYeqVncNLMOc1/QmBoKFJH0XCeG
VOqj/9PyXw5aNK6cV7H4a0RnCEpX9H5riFC5++5VilTw53i+H/kHydvSivlfr3mczzHzPG7jxATn
56wr7VmkB+av4zyvCcrR7Ph7geXDxOW1CRpSa524sGlc8V+m5VJU0j0eN5qlQZ//1Pn6x0IvIDsr
0Lw34fxIhKfpUYvG2hY/NONMwtXkrnt3hLSFj2HbXtGgQJFEvFfmmb1nOTODhnEOpUR0z3qxQdcc
Vw/ibWwkT/PTyPDc9VH71l+EdSijwDxt4g/1nz+tfPvinWWklf56/p/gvB2jE+bzjAcrvY//1fkO
a4aW4PPeuj8P2jSzLx3r+tG1TpHJkzVKoj3HwZojOY/kr6A8KeH/AN2nyfpX5rn2Ms2j9aw2YWoW
uegLoI2D5O1FfF/XfM8l5h5nwANWaQ/eqxHK0tfgGHoqB+98GUFTwyP/1vKEsWl7Vah0Iuw+SvkK
GJUEf0J4k4xQoSN3TvD+GB2V3mh6OsbLlaMTjOZH+fHGWP5sS1c9M0OFYgvGK7a0vViiHNfL4hOp
M93gWLq1IlfUtcCQkB68t8V+IMo/z/rX2HDWCvNH9bZLl96Cdj//1/OPF+ss7ON9eOazctLM3Oea
/dOFaChBH1HEuGVO5QsbRpZxxnmvUvCGiGSVMpX2OYYjkpH5zRxSp1T6O8D+H+I/kr3/AMNaKEhT
KV+MZ9jLzaPtcNmF6VrnYjTl2j5aK+U9uzk+ss//0PnTTJWlYd67nSLFpdvFfnuIkqZ/XmQTVLDI
7XTtDLgHZXRWvh/AB2V5bxtnY/FfFPMLUpK5rW2kLHj5K2bSBYscCto1uc/gHiTEOpi36m5bXqxA
c1Yk1sIn3666GG55H674ZYR1JxZ//9HttX8QfIwD/rXmHiTWWcP89a8N4O0kf0Rk2A5cMnY8k1+5
aV25rjZbRpZulfveS2pwR+XcctUlI39C0UvMp2V7f4K8P/PH8np2p51jLQZ/PlbMLVrXPo3wZooR
I8pXselWixQKcdq/GM1xDnUZ9rlWKdSCP//S+6t6560V02ZNmfkx4ZsGlZPlr2Xw1oRdUOyvx/Ns
TyXP6kwWMUMMem6X4fxGp2VtDSFjT7tfKLGc0j+ePFDH80JalS4hWIHgVj3N6sRPNfU5anUsfxZm
EXVxfzP/09mbXAn8dZ1x4g4ID/rXz+X4K9nY8Dwoy+8ouxgahrJkU/PXIancNLu5NfpGTUFCx/ae
Dwyp4T5HKXdo0rng0y10VnlHyV+k4TEckD+b/EzFKnzHeeHPD/7xPkr2/wAIaKqbMpXh51jLxaP5
WrZhfEWuf//U+p/DlosUScV2a3KwwYz2rrrXqVT5XhdurFFBtUXcfm70V3rDM+/+qM/PHwXoRcxk
pXvvhfw/iNDs/Sv5nz7G2kz9bhmFqFrnotppCxwj5ag1CBYozwK+awdZzqH4B4hYh1FI/9XvNcvV
hDc4rznV9cCMw31+ccPYZzSP5ehhHUxXzOSu/EGXID/rVE6y0h+9X6pgMHZI/rrwpwHLyuwouWl7
0v2RpR0r6fC2pn9VYhqlg/kSR6IXYHZW1p/h/wCcfJ+lezHGWifxl4r5haUlc//W1tC0VUZfkr1P
QLRYgvFfYZhiHM/k2jinUxXzPQLC5WKMc0++1kRwnD142FoOdRH9McB4Z1IROXfXx5jfP3or6xYI
/Yll3keE+CPD+FjJT07V7v4f0dY4VOyv4SzzGc02efRx/NStc//X+qJYFhg6dq4fxHerFG3OK/lP
I06lRHi8XxdVM8U8Va2ELjfXj+ueIP3jAPX9F8LYK8Uz8owWX3xKdjlpNZZ5eGrRsLlpWHNfqFOg
oRP618NsMqcYnZaXaNLt4rsNP0QuB8lctXEKDP2zO8UqeEfof//Q0LXw/wAD5P0rZtdFCYO2voI4
y5+e+K+YXqTVzfsrRYscV0dncrEBzVO9Q/nzJm6uLXqaJ1lY4/v1har4g/dsBJXsZXg7zTP7X8N8
BzU4uxyD68fMb5+9FfcLBH7ksv8AI//R9Z8IaOscafLXqlhAsMA4r+NMxrOdQ78rxDqQRS1i9WKB
ua8Y8Za4EWT56+x4Uw7nNHmZ5hHUiz568X+IPnk+f9a8j1XWWkmbD1/UvC+DtTR8Vg8By11oVrK4
aWYc16F4ctGlZOK+wxbVOB/RnBTVKKP/0qHhvRS6p8lem6V4f+Rfkox2MtI/oLibMLYZq/Q6GPRQ
iAlKjltFiB4rPCYhzZ/BviZinUqyM+a5WHPNUZNZWP8Ajr7LA0HOx+c8J4Z1MUvUoXHiDggPWBqG
tl1Pz19zleCs0f6AeGuX2oxdj//TzW1Jtx+bvRX9LrDo/rP6qj6U0GFYol4ro5L1YYOuK/yUadSq
fyfwvF1YI4PxPrYSJ/nr5/8AG3iD/WAPX7BwZgryifU5jl94XsfP3ijWWeV8NXBSXLyz9e9f1FkV
DkpI+FeGVOqf/9T5R8P2jSypxXuPg3RDIY/kr6zOsQoRZ+g8O4pU4o998LeH/wB2nyV6bp+ihIR8
lfk+Oxl6h08TZheg1ckvLRYozxXF6zcrEG5r2ckvUkj+MuOL1azPP9W1lYyw31yV54g+Y4f9a/ZM
nwd0jDgbAc2Ji7H/1edfWy54eomvGl75r+jMHh1Cx+9cAYRU8PEZhj60V7N0fpOh9TWlyYohgVW1
PVZFhOAelf5LYKip1Fc/lTgXDqdONzynxZrM2x+teA+MNUlZn61+9cG4VLlP0rMsHFUj/9b461i4
eSZsk1QsYPMnGTX3WA9ykis0/d1ND1Twfpcbyx5Ir6O8D6NFiPp2r4/iPEtJnp5RjJI9+8NaTEsK
dOldkLZI4MgDpX5NWrOVU6M8xEp0mctr03lxtgV474p1ORN+Aa/R+FaSnJH828S0VOq7n//X5LXt
ZmEjda4+fVpWkPWv3vJcKlBH5XwJgoqvFk1pdySMMk10+nR+ZjJr6OUeRaH9ycJRVPDKxuixXaOR
RWHtmfRvEM//2Q==
";
const GRIS_B64: &str = "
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
";


fn temp(nombre: &str, bytes: &[u8]) -> PathBuf {
    use std::io::{ErrorKind, Write};
    use std::sync::atomic::{AtomicU64, Ordering};
    // Dos hilos pueden observar el mismo instante en Windows. Reservar
    // en exclusiva protege también contra residuos de un PID reutilizado.
    static SIGUIENTE: AtomicU64 = AtomicU64::new(0);
    loop {
        let id = SIGUIENTE.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "jpeg-nativo-{}-{id}-{nombre}", std::process::id()
        ));
        match std::fs::File::create_new(&p) {
            Ok(mut archivo) => {
                archivo.write_all(bytes).unwrap();
                return p;
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("No se pudo reservar {p:?}: {e}"),
        }
    }
}

#[test]
fn fixtures_decodifican_con_su_tabla() {
    let p = jpeg_decodificar_rgb(&progresivo()).unwrap();
    assert_eq!((p.ancho, p.alto), (130, 86));
    assert!(p.progresivo && p.muestreo == "4:2:0", "{}", p.muestreo);
    assert_eq!(p.rgb.len(), 130 * 86 * 3);
    let r = jpeg_decodificar_rgb(&reinicio()).unwrap();
    assert!(!r.progresivo && r.muestreo == "4:2:2", "{}", r.muestreo);
    let g = jpeg_decodificar_rgb(&gris()).unwrap();
    assert_eq!(g.muestreo, "gris");
    assert!(g.rgb.chunks_exact(3).all(|p| p[0] == p[1] && p[1] == p[2]));
    // Truncado a mitad de barrido: error exacto, no imagen a medias.
    let e = jpeg_decodificar_rgb(&progresivo()[..progresivo().len() / 2])
        .unwrap_err()
        .to_string();
    assert!(e.contains("JPEG"), "{e}");
}

#[test]
fn foto_jpeg_desde_la_superficie_del_editor() {
    let foto = temp("foto.jpg", &progresivo());
    // Probe nativo completo (no solo cabecera).
    let probe = probe_nativo(&foto).unwrap();
    assert_eq!(probe.formato, "jpeg");
    assert_eq!((probe.ancho, probe.alto), (Some(130), Some(86)));
    assert!(!probe.solo_cabecera && probe.cuadros == Some(1));
    // Auto resuelve nuestro sin excepción en toda la superficie.
    for op in [
        Operacion::Probe,
        Operacion::Gris5,
        Operacion::ProxyPreview,
        Operacion::VideoRgb,
    ] {
        let d = decidir(op, &foto, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Nativo, "{op:?}: {}", d.motivo);
        assert!(!d.excepcion, "{op:?}");
    }
    let d = decidir(Operacion::Probe, &foto, Solicitud::Solo(Motor::Nativo)).unwrap();
    assert!(
        d.motivo.contains("JPEG") && d.motivo.contains("130×86"),
        "{}",
        d.motivo
    );
    // Gris y RGB nativos: un cuadro de foto.
    let gris = gris5(&foto, Solicitud::Solo(Motor::Nativo)).unwrap();
    assert_eq!(gris.len(), 96 * 54);
    let (rgb, d) = video_rgb(&foto, Solicitud::Solo(Motor::Nativo), 64, 36, 5).unwrap();
    assert_eq!(d.motor, Motor::Nativo);
    assert_eq!(rgb.len(), 64 * 36 * 3);
    // Sin sonido: abstención exacta.
    let err = decidir(
        Operacion::AudioMono48,
        &foto,
        Solicitud::Solo(Motor::Nativo),
    )
    .unwrap_err();
    assert!(err.motivo.contains("no lleva sonido"), "{}", err.motivo);
    std::fs::remove_file(foto).unwrap();
}

#[test]
fn proxy_de_foto_jpeg_nativo() {
    use douno_core::{Asset, ClipMap, SCHEMA};
    use douno_media_io::preview::{Spec, build_proxy};
    let foto = temp("foto.jpg", &reinicio());
    let hash = douno_media_io::hash(&foto).unwrap();
    let asset = Asset {
        id: hash.clone(),
        path: foto.clone(),
        map: ClipMap {
            schema: SCHEMA,
            hash,
            analyzer: "test".into(),
            duration: 96_000, // 2 s
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: false,
        },
    };
    let root = temp("cache", b"");
    std::fs::remove_file(&root).unwrap();
    let proxy = build_proxy(
        &root,
        &asset,
        Spec {
            width: 96,
            height: 54,
            fps: 30,
        },
        1 << 22,
    )
    .unwrap();
    let reader = douno_media_io::native::Y4m::open(&proxy).unwrap();
    assert_eq!(
        (reader.width, reader.height, reader.frame_count()),
        (96, 54, 60)
    );
    drop(reader);
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_file(foto).unwrap();
}

fn ffmpeg_rgb(path: &Path) -> Vec<u8> {
    let o = Command::new(std::env::var_os("DOUNO_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

/// Paridad medida: MAE y diferencia máxima contra FFmpeg por
/// variante. En 4:4:4/gris la IDCT flotante casa a ±3 niveles.
/// Con croma submuestreado, FFmpeg sobremuestrea con otra fase que
/// libjpeg (la referencia JPEG): medido 2026-12-28, libjpeg contra
/// FFmpeg da MAE 3,73 (4:2:2 testsrc2) y 5,65 (4:2:0), mientras
/// este decodificador contra libjpeg da MAE ≤ 0,19 en todas las
/// variantes de la tabla. El gate exige por tanto el rango de
/// libjpeg contra FFmpeg, no un imposible ±1.
fn paridad(nombre: &str, path: &Path) -> (f64, u8) {
    let datos = std::fs::read(path).unwrap();
    let nuestro = jpeg_decodificar_rgb(&datos).unwrap();
    let referencia = ffmpeg_rgb(path);
    assert_eq!(nuestro.rgb.len(), referencia.len(), "{nombre}");
    let (mut suma, mut max) = (0u64, 0u8);
    for (a, b) in nuestro.rgb.iter().zip(&referencia) {
        let d = a.abs_diff(*b);
        suma += u64::from(d);
        max = max.max(d);
    }
    let mae = suma as f64 / nuestro.rgb.len() as f64;
    println!(
        "PARIDAD JPEG {nombre}: {}×{} {} progresivo={} MAE={mae:.3} max={max} (sobre 255)",
        nuestro.ancho, nuestro.alto, nuestro.muestreo, nuestro.progresivo
    );
    (mae, max)
}

#[test]
#[ignore = "gate de paridad con FFmpeg como referencia de medición"]
fn paridad_jpeg_contra_ffmpeg() {
    let dir = std::env::temp_dir().join(format!("jpeg-paridad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Baseline generado por FFmpeg en cada muestreo de la tabla.
    for (nombre, pix_fmt) in [
        ("444", "yuvj444p"),
        ("422", "yuvj422p"),
        ("420", "yuvj420p"),
        ("gris", "gray"),
    ] {
        let path = dir.join(format!("base{nombre}.jpg"));
        let o = Command::new(std::env::var_os("DOUNO_FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=130x86:rate=1",
                "-frames:v",
                "1",
                "-pix_fmt",
                pix_fmt,
                "-q:v",
                "3",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let (mae, max) = paridad(&format!("baseline {nombre}"), &path);
        if nombre == "444" || nombre == "gris" {
            assert!(mae < 0.1 && max <= 3, "{nombre}: MAE {mae} max {max}");
        } else {
            assert!(mae < 6.0, "{nombre}: MAE {mae} max {max}");
        }
    }
    // Fixtures libjpeg: progresivo con aproximación sucesiva,
    // reinicio y gris.
    for (nombre, bytes) in [
        ("progresivo 420", progresivo()),
        ("reinicio 422", reinicio()),
        ("gris libjpeg", gris()),
    ] {
        let path = dir.join("fixture.jpg");
        std::fs::write(&path, bytes).unwrap();
        let (mae, max) = paridad(nombre, &path);
        assert!(mae < 3.0 && max <= 16, "{nombre}: MAE {mae} max {max}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
