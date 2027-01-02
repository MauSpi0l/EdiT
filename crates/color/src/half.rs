//! FP16 real: IEEE 754 binary16 (1 signo, 5 exponente, 10 mantisa),
//! el formato de ACES2065-1/ACEScg y de `rgba16float` en GPU.
//!
//! Sustituye a la cuantización simulada sobre `f32` (16 B/px): un
//! píxel RGBA ocupa 8 B, la mitad de memoria y de tráfico RAM↔VRAM.
//! La conversión `f32 -> F16` redondea al más cercano, empates al par
//! (round-to-nearest-even), con subnormales, infinitos y NaN según
//! IEEE 754; `F16 -> f32` es exacta siempre.

use serde::{Deserialize, Serialize};

/// Medio flotante IEEE 754 binary16, almacenado como sus 16 bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(transparent)]
pub struct F16(u16);

impl F16 {
    pub const ZERO: Self = Self(0x0000);
    pub const ONE: Self = Self(0x3c00);
    /// Máximo finito: 65504.
    pub const MAX: Self = Self(0x7bff);
    /// Mínimo normal positivo: 2^-14.
    pub const MIN_NORMAL: Self = Self(0x0400);
    /// Mínimo subnormal positivo: 2^-24.
    pub const MIN_SUBNORMAL: Self = Self(0x0001);
    pub const INFINITY: Self = Self(0x7c00);
    pub const NEG_INFINITY: Self = Self(0xfc00);
    /// NaN canónico silencioso.
    pub const NAN: Self = Self(0x7e00);

    pub const fn from_bits(bits: u16) -> Self {
        Self(bits)
    }
    pub const fn to_bits(self) -> u16 {
        self.0
    }
    pub const fn is_nan(self) -> bool {
        self.0 & 0x7c00 == 0x7c00 && self.0 & 0x03ff != 0
    }
    pub const fn is_infinite(self) -> bool {
        self.0 & 0x7fff == 0x7c00
    }
    pub const fn is_finite(self) -> bool {
        self.0 & 0x7c00 != 0x7c00
    }

    /// Conversión con redondeo al más cercano, empates al par.
    /// Desborda a ±Inf desde 65520; por debajo de 2^-25 redondea a
    /// cero con signo; NaN conserva signo y se aquieta.
    pub fn from_f32(v: f32) -> Self {
        let x = v.to_bits();
        let sign = ((x >> 16) & 0x8000) as u16;
        let exp = ((x >> 23) & 0xff) as i32;
        let frac = x & 0x007f_ffff;
        if exp == 0xff {
            // Inf o NaN (NaN: aquietado, mantisa no nula).
            return Self(sign | 0x7c00 | if frac != 0 { 0x0200 } else { 0 });
        }
        let e = exp - 127 + 15; // exponente rebiasado a binary16
        if e >= 31 {
            return Self(sign | 0x7c00);
        }
        if e <= 0 {
            // Subnormal o cero: mantisa con bit implícito, desplazada.
            if e < -10 {
                return Self(sign);
            }
            let m = frac | 0x0080_0000;
            let shift = (14 - e) as u32; // bits a descartar: 13 + (1 - e)
            let mut half = m >> shift;
            let rest = m & ((1u32 << shift) - 1);
            let halfway = 1u32 << (shift - 1);
            if rest > halfway || (rest == halfway && half & 1 == 1) {
                half += 1;
            }
            return Self(sign | half as u16);
        }
        // Normal: descartar 13 bits de mantisa con RNE. El acarreo
        // puede subir el exponente (y desbordar a Inf en 65520).
        let mut half = ((e as u32) << 10) | (frac >> 13);
        let rest = frac & 0x1fff;
        if rest > 0x1000 || (rest == 0x1000 && half & 1 == 1) {
            half += 1;
        }
        Self(sign | half as u16)
    }

    /// Conversión exacta (todo binary16 es representable en binary32).
    pub fn to_f32(self) -> f32 {
        let sign = ((self.0 as u32 & 0x8000) << 16) as i32;
        let exp = (self.0 >> 10) & 0x1f;
        let frac = (self.0 & 0x03ff) as u32;
        let bits = match exp {
            0x1f => (sign as u32) | 0x7f80_0000 | (frac << 13),
            0 if frac == 0 => sign as u32,
            0 => {
                // Subnormal: normalizar desplazando hasta el bit implícito.
                let mut e = -14i32;
                let mut f = frac;
                while f & 0x0400 == 0 {
                    f <<= 1;
                    e -= 1;
                }
                (sign as u32) | (((e + 127) as u32) << 23) | ((f & 0x03ff) << 13)
            }
            _ => (sign as u32) | (((exp as u32) + 112) << 23) | (frac << 13),
        };
        f32::from_bits(bits)
    }
}

impl From<f32> for F16 {
    fn from(v: f32) -> Self {
        Self::from_f32(v)
    }
}
impl From<F16> for f32 {
    fn from(v: F16) -> Self {
        v.to_f32()
    }
}

/// Píxel RGBA en binary16: 8 B, layout `rgba16float`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[repr(C)]
pub struct Rgba16f {
    pub px: [F16; 4],
}

impl Rgba16f {
    pub const BYTES: usize = 8;
    pub fn from_f32(px: [f32; 4]) -> Self {
        Self {
            px: px.map(F16::from_f32),
        }
    }
    pub fn to_f32(self) -> [f32; 4] {
        self.px.map(F16::to_f32)
    }
    pub fn to_le_bytes(self) -> [u8; 8] {
        let mut out = [0u8; 8];
        for (i, c) in self.px.iter().enumerate() {
            out[2 * i..2 * i + 2].copy_from_slice(&c.to_bits().to_le_bytes());
        }
        out
    }
    pub fn from_le_bytes(b: [u8; 8]) -> Self {
        let mut px = [F16::ZERO; 4];
        for (i, c) in px.iter_mut().enumerate() {
            *c = F16::from_bits(u16::from_le_bytes([b[2 * i], b[2 * i + 1]]));
        }
        Self { px }
    }
}

/// Plano residente RGBA16F: la memoria real que ocuparía en VRAM.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HalfBuffer {
    pub width: u32,
    pub height: u32,
    pub data: Vec<Rgba16f>,
}

impl HalfBuffer {
    pub fn from_f32_slice(width: u32, height: u32, rgba: &[f32]) -> Option<Self> {
        let n = (width as usize).checked_mul(height as usize)?;
        if rgba.len() != n.checked_mul(4)? {
            return None;
        }
        Some(Self {
            width,
            height,
            data: rgba
                .chunks_exact(4)
                .map(|c| Rgba16f::from_f32([c[0], c[1], c[2], c[3]]))
                .collect(),
        })
    }
    pub fn from_le_bytes(width: u32, height: u32, bytes: &[u8]) -> Option<Self> {
        let n = (width as usize).checked_mul(height as usize)?;
        if bytes.len() != n.checked_mul(Rgba16f::BYTES)? {
            return None;
        }
        Some(Self {
            width,
            height,
            data: bytes
                .chunks_exact(8)
                .map(|c| Rgba16f::from_le_bytes(c.try_into().unwrap()))
                .collect(),
        })
    }
    /// Bytes reales del plano: 8 B/px.
    pub fn bytes(&self) -> u64 {
        self.data.len() as u64 * Rgba16f::BYTES as u64
    }
    /// Bytes que ocuparía el mismo plano en FP32: 16 B/px.
    pub fn bytes_fp32(&self) -> u64 {
        self.data.len() as u64 * 16
    }
    /// Reducción de tráfico frente a FP32 (2.0 = la mitad de bytes).
    pub fn traffic_ratio_vs_fp32(&self) -> f64 {
        if self.data.is_empty() {
            1.0
        } else {
            self.bytes_fp32() as f64 / self.bytes() as f64
        }
    }
    pub fn to_le_bytes(&self) -> Vec<u8> {
        self.data.iter().flat_map(|p| p.to_le_bytes()).collect()
    }
    pub fn to_f32_vec(&self) -> Vec<f32> {
        self.data.iter().flat_map(|p| p.to_f32()).collect()
    }
}

/// Error medido de ida y vuelta f32 -> F16 -> f32 sobre muestras.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct HalfError {
    pub n: usize,
    pub max_abs: f64,
    pub p99_abs: f64,
    pub max_rel: f64,
    /// Muestras no finitas o desbordadas a Inf (fuera del gate).
    pub nonfinite: usize,
}

impl HalfError {
    /// Gate: pasa si no hay desbordes y el error máximo cabe en `tol`.
    pub fn within(&self, tol: f64) -> bool {
        self.nonfinite == 0 && self.max_abs <= tol
    }
}

pub fn measure_roundtrip(samples: &[f32]) -> HalfError {
    let mut abs: Vec<f64> = Vec::with_capacity(samples.len());
    let (mut max_rel, mut nonfinite) = (0.0f64, 0usize);
    for &v in samples {
        let back = F16::from_f32(v).to_f32();
        if !v.is_finite() || !back.is_finite() {
            nonfinite += 1;
            continue;
        }
        let err = (back as f64 - v as f64).abs();
        abs.push(err);
        if v != 0.0 {
            max_rel = max_rel.max(err / (v as f64).abs());
        }
    }
    abs.sort_by(f64::total_cmp);
    let pick = |q: f64| {
        if abs.is_empty() {
            0.0
        } else {
            abs[((abs.len() - 1) as f64 * q).round() as usize]
        }
    };
    HalfError {
        n: samples.len(),
        max_abs: abs.last().copied().unwrap_or(0.0),
        p99_abs: pick(0.99),
        max_rel,
        nonfinite,
    }
}
