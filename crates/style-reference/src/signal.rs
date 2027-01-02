//! Interfaz por señal: frames RGB24 y PCM ya decodificados.
//!
//! El analizador no depende de FFmpeg ni de ningún códec: quien lo alimenta
//! (media-io / linear-render en producción, material sintético en pruebas)
//! entrega píxeles y muestras. Todo el cálculo es determinista y offline.

use serde::{Deserialize, Serialize};

/// Fracción exacta (fps, aspecto). Se normaliza al construir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rational {
    pub num: u32,
    pub den: u32,
}

impl Rational {
    pub fn new(num: u32, den: u32) -> Self {
        if num == 0 || den == 0 {
            return Self { num: 0, den: 1 };
        }
        let g = gcd(num, den);
        Self {
            num: num / g,
            den: den / g,
        }
    }
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Un frame RGB24 empaquetado: `rgb.len() == width * height * 3`.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    pub rgb: &'a [u8],
}

/// Vídeo decodificado a cadencia constante.
#[derive(Debug, Clone, Copy)]
pub struct VideoSignal<'a> {
    pub width: u32,
    pub height: u32,
    pub fps: Rational,
    pub frames: &'a [Frame<'a>],
}

impl VideoSignal<'_> {
    pub fn duration_s(&self) -> f64 {
        if self.fps.num == 0 {
            0.0
        } else {
            self.frames.len() as f64 / self.fps.as_f64()
        }
    }
    pub fn aspect(&self) -> Rational {
        Rational::new(self.width, self.height)
    }
}

/// PCM f32 entrelazado en [-1, 1] nominal.
#[derive(Debug, Clone, Copy)]
pub struct AudioSignal<'a> {
    pub sample_rate: u32,
    pub channels: u16,
    pub pcm: &'a [f32],
}

impl AudioSignal<'_> {
    pub fn duration_s(&self) -> f64 {
        if self.sample_rate == 0 || self.channels == 0 {
            0.0
        } else {
            self.pcm.len() as f64 / (self.sample_rate as f64 * self.channels as f64)
        }
    }
}

/// Color sRGB normalizado 0..=1 por canal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb {
    pub fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b }
    }
    /// Luma Rec.709 sobre valores sRGB (aproximación de señal, no lineal).
    pub fn luma(self) -> f64 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
    /// Saturación HSV (max-min)/max, 0 si negro.
    pub fn saturation(self) -> f64 {
        let max = self.r.max(self.g).max(self.b);
        let min = self.r.min(self.g).min(self.b);
        if max <= f64::EPSILON {
            0.0
        } else {
            (max - min) / max
        }
    }
    pub fn distance(self, other: Rgb) -> f64 {
        let (dr, dg, db) = (self.r - other.r, self.g - other.g, self.b - other.b);
        (dr * dr + dg * dg + db * db).sqrt()
    }
    pub fn clamp01(self) -> Self {
        Self::new(
            self.r.clamp(0.0, 1.0),
            self.g.clamp(0.0, 1.0),
            self.b.clamp(0.0, 1.0),
        )
    }
    /// sRGB -> CIE Lab (D65), para distancias de paleta perceptuales (ΔE76).
    pub fn to_lab(self) -> [f64; 3] {
        fn lin(c: f64) -> f64 {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        let (r, g, b) = (lin(self.r), lin(self.g), lin(self.b));
        let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
        fn f(t: f64) -> f64 {
            if t > 0.008856 {
                t.cbrt()
            } else {
                7.787 * t + 16.0 / 116.0
            }
        }
        let (fx, fy, fz) = (f(x), f(y), f(z));
        [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
    }
    pub fn delta_e(self, other: Rgb) -> f64 {
        let (a, b) = (self.to_lab(), other.to_lab());
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }
}

/// Entrada de paleta: color representativo y peso (fracción de píxeles).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PaletteEntry {
    pub color: Rgb,
    pub weight: f64,
}
