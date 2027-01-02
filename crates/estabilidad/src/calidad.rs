//! Regresión visual: SSIM/PSNR/MAE propios; VMAF con abstención nombrada
//! cuando no hay libvmaf (nunca un número inventado).
use crate::rng::Rng;

#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    pub ancho: usize,
    pub alto: usize,
    pub luma: Vec<u8>,
}

impl Frame {
    pub fn nuevo(ancho: usize, alto: usize, luma: Vec<u8>) -> Self {
        assert_eq!(luma.len(), ancho * alto);
        Frame { ancho, alto, luma }
    }
    /// Patrón sintético determinista con estructura (gradiente + bloques + ruido).
    pub fn patron(ancho: usize, alto: usize, semilla: u64) -> Self {
        let mut rng = Rng::new(semilla);
        let ruido: Vec<u8> = (0..ancho * alto)
            .map(|_| (rng.next_u64() % 24) as u8)
            .collect();
        let mut luma = vec![0u8; ancho * alto];
        for y in 0..alto {
            for x in 0..ancho {
                let gradiente = (x * 160 / ancho.max(1) + y * 60 / alto.max(1)) as i32;
                let bloque = if (x / 32 + y / 32) % 2 == 0 { 28 } else { -18 };
                let circulo = {
                    let dx = x as i32 - ancho as i32 / 2;
                    let dy = y as i32 - alto as i32 / 2;
                    if dx * dx + dy * dy < (ancho.min(alto) as i32 / 4).pow(2) {
                        45
                    } else {
                        0
                    }
                };
                luma[y * ancho + x] = (gradiente + bloque + circulo + ruido[y * ancho + x] as i32)
                    .clamp(0, 255) as u8;
            }
        }
        Frame { ancho, alto, luma }
    }
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in self
            .ancho
            .to_le_bytes()
            .iter()
            .chain(self.alto.to_le_bytes().iter())
            .chain(self.luma.iter())
        {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }
}

const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);

fn ssim_desde_estadisticas(
    n: f64,
    suma_a: f64,
    suma_b: f64,
    suma_aa: f64,
    suma_bb: f64,
    suma_ab: f64,
) -> f64 {
    if n == 0.0 {
        return 1.0;
    }
    let mu_a = suma_a / n;
    let mu_b = suma_b / n;
    let var_a = (suma_aa / n - mu_a * mu_a).max(0.0);
    let var_b = (suma_bb / n - mu_b * mu_b).max(0.0);
    let cov = suma_ab / n - mu_a * mu_b;
    ((2.0 * mu_a * mu_b + C1) * (2.0 * cov + C2))
        / ((mu_a * mu_a + mu_b * mu_b + C1) * (var_a + var_b + C2))
}

/// SSIM global, dos pasadas (referencia ingenua del diferencial).
pub fn ssim(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.ancho, a.alto), (b.ancho, b.alto));
    let n = a.luma.len() as f64;
    let mu_a = a.luma.iter().map(|&v| v as f64).sum::<f64>() / n;
    let mu_b = b.luma.iter().map(|&v| v as f64).sum::<f64>() / n;
    let (mut var_a, mut var_b, mut cov) = (0.0, 0.0, 0.0);
    for i in 0..a.luma.len() {
        let da = a.luma[i] as f64 - mu_a;
        let db = b.luma[i] as f64 - mu_b;
        var_a += da * da;
        var_b += db * db;
        cov += da * db;
    }
    let (var_a, var_b, cov) = (var_a / n, var_b / n, cov / n);
    ((2.0 * mu_a * mu_b + C1) * (2.0 * cov + C2))
        / ((mu_a * mu_a + mu_b * mu_b + C1) * (var_a + var_b + C2))
}

/// SSIM por flujo en una pasada (sumas crudas): ruta rápida del diferencial.
pub fn ssim_flujo(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.ancho, a.alto), (b.ancho, b.alto));
    let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for i in 0..a.luma.len() {
        let (x, y) = (a.luma[i] as f64, b.luma[i] as f64);
        sa += x;
        sb += y;
        saa += x * x;
        sbb += y * y;
        sab += x * y;
    }
    ssim_desde_estadisticas(a.luma.len() as f64, sa, sb, saa, sbb, sab)
}

/// SSIM medio por ventanas cuadradas (regresión visual localizada).
pub fn ssim_ventanas(a: &Frame, b: &Frame, ventana: usize) -> f64 {
    assert_eq!((a.ancho, a.alto), (b.ancho, b.alto));
    let ventana = ventana.max(1);
    let (mut suma, mut cuenta) = (0.0, 0usize);
    let mut y0 = 0;
    while y0 < a.alto {
        let mut x0 = 0;
        while x0 < a.ancho {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab, mut n) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            for y in y0..(y0 + ventana).min(a.alto) {
                for x in x0..(x0 + ventana).min(a.ancho) {
                    let i = y * a.ancho + x;
                    let (va, vb) = (a.luma[i] as f64, b.luma[i] as f64);
                    sa += va;
                    sb += vb;
                    saa += va * va;
                    sbb += vb * vb;
                    sab += va * vb;
                    n += 1.0;
                }
            }
            suma += ssim_desde_estadisticas(n, sa, sb, saa, sbb, sab);
            cuenta += 1;
            x0 += ventana;
        }
        y0 += ventana;
    }
    if cuenta == 0 {
        1.0
    } else {
        suma / cuenta as f64
    }
}

pub fn psnr(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.ancho, a.alto), (b.ancho, b.alto));
    let mse = a
        .luma
        .iter()
        .zip(b.luma.iter())
        .map(|(&x, &y)| {
            let d = x as f64 - y as f64;
            d * d
        })
        .sum::<f64>()
        / a.luma.len() as f64;
    if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

pub fn mae(a: &Frame, b: &Frame) -> f64 {
    assert_eq!((a.ancho, a.alto), (b.ancho, b.alto));
    a.luma
        .iter()
        .zip(b.luma.iter())
        .map(|(&x, &y)| (x as f64 - y as f64).abs())
        .sum::<f64>()
        / a.luma.len() as f64
}

#[derive(Clone, Debug)]
pub struct Abstencion {
    pub codigo: &'static str,
    pub motivo: String,
}

/// ¿Hay filtro libvmaf en el ffmpeg del sistema? Se comprueba una vez.
fn hay_libvmaf() -> bool {
    use std::sync::OnceLock;
    static HAY: OnceLock<bool> = OnceLock::new();
    *HAY.get_or_init(|| {
        std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-filters"])
            .output()
            .map(|salida| {
                String::from_utf8_lossy(&salida.stdout)
                    .lines()
                    .any(|l| l.split_whitespace().nth(1) == Some("libvmaf"))
            })
            .unwrap_or(false)
    })
}

/// VMAF: solo se mide si libvmaf existe; en caso contrario abstención nombrada.
pub fn vmaf(_a: &Frame, _b: &Frame) -> Result<f64, Abstencion> {
    if !hay_libvmaf() {
        return Err(Abstencion {
            codigo: "VMAF_NOT_AVAILABLE",
            motivo: "ffmpeg del sistema sin filtro libvmaf (solo vmafmotion); \
                     VMAF NOT_MEASURED, se reporta SSIM/PSNR propios"
                .into(),
        });
    }
    // Con libvmaf presente la medición real va por el filtro sobre archivos;
    // este crate no escribe videos, así que también se abstiene nombrando la vía.
    Err(Abstencion {
        codigo: "VMAF_REQUIRES_FILES",
        motivo: "libvmaf presente pero la medición exige archivos de video; \
                 fuera del alcance sin-videos de este paquete"
            .into(),
    })
}

#[derive(Clone, Debug)]
pub struct InformeVisual {
    pub ssim: f64,
    pub ssim_ventanas: f64,
    pub psnr: f64,
    pub mae: f64,
    pub hash_referencia: u64,
    pub hash_actual: u64,
    pub pasa: bool,
}

pub fn evaluar_regresion(referencia: &Frame, actual: &Frame, umbral_ssim: f64) -> InformeVisual {
    let s = ssim_ventanas(referencia, actual, 8);
    InformeVisual {
        ssim: ssim(referencia, actual),
        ssim_ventanas: s,
        psnr: psnr(referencia, actual),
        mae: mae(referencia, actual),
        hash_referencia: referencia.hash(),
        hash_actual: actual.hash(),
        pasa: s >= umbral_ssim,
    }
}
