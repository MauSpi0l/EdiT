//! Equivalencia edición/preview/export: el mismo grafo y el mismo documento;
//! a igual resolución preview == export bit a bit; a resolución reducida se
//! mide SSIM/MAE contra el export reducido (nunca se asume).
use crate::calidad::{self, Frame};
use crate::modelo::Proyecto;

#[derive(Clone, Debug)]
pub enum OpRender {
    Ganancia(f32),
    Gamma(f32),
    Vineta(f32),
    /// Rectángulo de título en coordenadas normalizadas: escala con el frame.
    Titulo {
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        valor: u8,
    },
}

pub fn evaluar(fuente: &Frame, ops: &[OpRender]) -> Frame {
    let mut frame = fuente.clone();
    for op in ops {
        match *op {
            OpRender::Ganancia(g) => {
                for px in frame.luma.iter_mut() {
                    *px = (*px as f32 * g).clamp(0.0, 255.0) as u8;
                }
            }
            OpRender::Gamma(gamma) => {
                for px in frame.luma.iter_mut() {
                    let v = *px as f32 / 255.0;
                    *px = (v.powf(gamma) * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
            OpRender::Vineta(fuerza) => {
                let (cx, cy) = (frame.ancho as f32 / 2.0, frame.alto as f32 / 2.0);
                let radio = (cx * cx + cy * cy).sqrt();
                for y in 0..frame.alto {
                    for x in 0..frame.ancho {
                        let dx = x as f32 - cx;
                        let dy = y as f32 - cy;
                        let d = (dx * dx + dy * dy).sqrt() / radio;
                        let factor = 1.0 - fuerza * d * d;
                        let i = y * frame.ancho + x;
                        frame.luma[i] = (frame.luma[i] as f32 * factor).clamp(0.0, 255.0) as u8;
                    }
                }
            }
            OpRender::Titulo {
                x,
                y,
                ancho,
                alto,
                valor,
            } => {
                let x0 = (x * frame.ancho as f32) as usize;
                let y0 = (y * frame.alto as f32) as usize;
                let x1 = ((x + ancho) * frame.ancho as f32) as usize;
                let y1 = ((y + alto) * frame.alto as f32) as usize;
                for yy in y0.min(frame.alto)..y1.min(frame.alto) {
                    for xx in x0.min(frame.ancho)..x1.min(frame.ancho) {
                        frame.luma[yy * frame.ancho + xx] = valor;
                    }
                }
            }
        }
    }
    frame
}

/// Reducción por promedio de caja (factor entero).
pub fn reducir(fuente: &Frame, factor: usize) -> Frame {
    let factor = factor.max(1);
    let ancho = (fuente.ancho / factor).max(1);
    let alto = (fuente.alto / factor).max(1);
    let mut luma = vec![0u8; ancho * alto];
    for y in 0..alto {
        for x in 0..ancho {
            let mut suma = 0u32;
            let mut cuenta = 0u32;
            for dy in 0..factor {
                for dx in 0..factor {
                    let sx = x * factor + dx;
                    let sy = y * factor + dy;
                    if sx < fuente.ancho && sy < fuente.alto {
                        suma += fuente.luma[sy * fuente.ancho + sx] as u32;
                        cuenta += 1;
                    }
                }
            }
            luma[y * ancho + x] = (suma / cuenta.max(1)) as u8;
        }
    }
    Frame { ancho, alto, luma }
}

#[derive(Clone, Debug)]
pub struct InformeEquivalencia {
    pub hash_edicion: u64,
    pub hash_preview: u64,
    pub hash_export: u64,
    pub exacto_misma_resolucion: bool,
    pub ssim_preview_vs_export: f64,
    pub mae_preview_vs_export: f64,
}

pub fn verificar(
    proyecto: &Proyecto,
    fuente: &Frame,
    ops: &[OpRender],
    factor_preview: usize,
) -> InformeEquivalencia {
    let export = evaluar(fuente, ops);
    let preview_misma = evaluar(fuente, ops);
    let preview = evaluar(&reducir(fuente, factor_preview), ops);
    let export_reducido = reducir(&export, factor_preview);
    InformeEquivalencia {
        hash_edicion: proyecto.hash_documento(),
        hash_preview: preview.hash(),
        hash_export: export.hash(),
        exacto_misma_resolucion: preview_misma == export,
        ssim_preview_vs_export: calidad::ssim(&preview, &export_reducido),
        mae_preview_vs_export: calidad::mae(&preview, &export_reducido),
    }
}
