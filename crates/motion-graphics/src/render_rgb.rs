//! Render de una [`Scene`] a cuadro RGB8 sRGB, fotograma a fotograma.
//!
//! La escena compone en luz lineal (contrato del crate); aquí se hace
//! la única conversión de salida lineal → sRGB8, para que cualquier
//! llamador (composición desde imagen, anuncios, revisión) obtenga el
//! mismo cuadro sin reimplementar la rasterización ni la curva.

use crate::Scene;

/// Lineal 0..=1 → sRGB 0..=1 (IEC 61966-2-1).
pub fn lineal_a_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// sRGB 0..=1 → lineal 0..=1 (inversa exacta de [`lineal_a_srgb`]).
pub fn srgb_a_lineal(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

impl Scene {
    /// Rasteriza el fotograma `frame` a RGB8 sRGB entrelazado
    /// (`ancho * alto * 3` bytes) sobre fondo opaco `fondo_lineal`.
    /// Determinista: mismo documento y fotograma, mismos bytes.
    pub fn render_rgb(
        &self,
        ancho: usize,
        alto: usize,
        frame: u64,
        fondo_lineal: [f32; 3],
    ) -> Result<Vec<u8>, String> {
        if ancho == 0 || alto == 0 || ancho.checked_mul(alto).is_none_or(|n| n > 16_777_216) {
            return Err("geometria de render invalida o sobre el presupuesto".into());
        }
        self.validate()?;
        let preparado = self.prepare(frame);
        let bg = [fondo_lineal[0], fondo_lineal[1], fondo_lineal[2], 1.0];
        let mut salida = vec![0u8; ancho * alto * 3];
        for y in 0..alto {
            for x in 0..ancho {
                let px = preparado.pixel(x, y, ancho, alto, bg);
                let a = px[3].clamp(0.0, 1.0);
                // Despremultiplica contra el fondo opaco: con a=1 es
                // identidad; con a<1 el fondo ya viene compuesto.
                let base = (y * ancho + x) * 3;
                for c in 0..3 {
                    let lineal = if a > 0.0 { px[c] / a } else { fondo_lineal[c] };
                    salida[base + c] = (lineal_a_srgb(lineal) * 255.0).round() as u8;
                }
            }
        }
        Ok(salida)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Blend, Layer, Paint, Scalar, Shape};

    #[test]
    fn curva_srgb_ida_y_vuelta() {
        for v in [0.0f32, 0.01, 0.18, 0.5, 0.9, 1.0] {
            assert!((srgb_a_lineal(lineal_a_srgb(v)) - v).abs() < 1e-5, "{v}");
        }
        assert_eq!(lineal_a_srgb(0.0), 0.0);
        assert!((lineal_a_srgb(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn render_rgb_rectangulo_sobre_fondo() {
        let escena = Scene {
            layers: vec![Layer {
                id: "placa".into(),
                start: 0,
                end: 10,
                shape: Shape::RoundedRect { radius: 0.0 },
                paint: Paint::Solid {
                    rgb: [1.0, 0.0, 0.0],
                },
                x: Scalar::Constant(0.0),
                y: Scalar::Constant(0.0),
                width: Scalar::Constant(0.5),
                height: Scalar::Constant(0.5),
                rotation: Scalar::Constant(0.0),
                opacity: Scalar::Constant(1.0),
                blend: Blend::Normal,
            }],
            ..Default::default()
        };
        let cuadro = escena.render_rgb(32, 32, 0, [0.0, 0.0, 1.0]).unwrap();
        let centro = &cuadro[(16 * 32 + 16) * 3..][..3];
        let esquina = &cuadro[0..3];
        assert_eq!(centro, [255, 0, 0]);
        assert_eq!(esquina, [0, 0, 255]);
        // Fuera de rango temporal: solo fondo.
        let vacio = escena.render_rgb(32, 32, 10, [0.0, 0.0, 1.0]).unwrap();
        assert!(vacio.chunks_exact(3).all(|p| p == [0, 0, 255]));
        assert!(escena.render_rgb(0, 32, 0, [0.0; 3]).is_err());
    }
}
