//! Campo de movimiento unificado: un solo cálculo de vectores (Lucas-Kanade
//! u Horn-Schunck, cacheado por contenido) alimenta tracking,
//! estabilización, interpolación, rotoscopia y codificación. Ningún
//! consumidor recalcula flujo por su cuenta.

use crate::video::{Plano, VectorMovimiento, muestra_bicubica};

/// Campo denso de vectores con dimensiones del plano origen.
#[derive(Clone, Debug, PartialEq)]
pub struct CampoMovimiento {
    pub ancho: usize,
    pub alto: usize,
    pub vectores: Vec<VectorMovimiento>,
}

impl CampoMovimiento {
    pub fn nuevo(ancho: usize, alto: usize, vectores: Vec<VectorMovimiento>) -> Option<Self> {
        (ancho > 0 && alto > 0 && vectores.len() == ancho * alto).then_some(Self {
            ancho,
            alto,
            vectores,
        })
    }
    pub fn en(&self, x: usize, y: usize) -> VectorMovimiento {
        self.vectores[y * self.ancho + x]
    }

    /// Estabilización: desplazamiento global ponderado por confianza; la
    /// corrección a aplicar es su negado. Sin confianza total → (0,0)
    /// declarado (no se estabiliza a ciegas).
    pub fn desplazamiento_global(&self) -> (f32, f32) {
        let (mut sx, mut sy, mut sw) = (0.0f64, 0.0f64, 0.0f64);
        for v in &self.vectores {
            let w = v.confianza as f64;
            sx += v.dx as f64 * w;
            sy += v.dy as f64 * w;
            sw += w;
        }
        if sw <= 1e-9 {
            (0.0, 0.0)
        } else {
            ((sx / sw) as f32, (sy / sw) as f32)
        }
    }

    /// Tracking: sigue un punto a través de una secuencia de campos
    /// (muestreo bilineal del vector en la posición actual). Devuelve la
    /// trayectoria incluyendo el punto inicial.
    pub fn seguir_punto(campos: &[CampoMovimiento], inicio: (f32, f32)) -> Vec<(f32, f32)> {
        let mut trayectoria = vec![inicio];
        let mut pos = inicio;
        for campo in campos {
            let v = campo.muestrear(pos.0, pos.1);
            pos = (pos.0 + v.0, pos.1 + v.1);
            trayectoria.push(pos);
        }
        trayectoria
    }

    /// Muestra bilineal del campo en coordenadas continuas (clamp a bordes).
    pub fn muestrear(&self, x: f32, y: f32) -> (f32, f32) {
        let cx = x.clamp(0.0, (self.ancho - 1) as f32);
        let cy = y.clamp(0.0, (self.alto - 1) as f32);
        let (x0, y0) = (cx.floor() as usize, cy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.ancho - 1), (y0 + 1).min(self.alto - 1));
        let (fx, fy) = (cx - x0 as f32, cy - y0 as f32);
        let mezcla = |a: f32, b: f32, c: f32, d: f32| {
            a * (1.0 - fx) * (1.0 - fy) + b * fx * (1.0 - fy) + c * (1.0 - fx) * fy + d * fx * fy
        };
        (
            mezcla(
                self.en(x0, y0).dx,
                self.en(x1, y0).dx,
                self.en(x0, y1).dx,
                self.en(x1, y1).dx,
            ),
            mezcla(
                self.en(x0, y0).dy,
                self.en(x1, y0).dy,
                self.en(x0, y1).dy,
                self.en(x1, y1).dy,
            ),
        )
    }

    /// Interpolación de cuadros: deforma `previo` hacia el instante
    /// fraccionario `t` (0 = previo, 1 = actual) por warping inverso
    /// bicúbico con el mismo campo.
    pub fn interpolar(&self, previo: &Plano, t: f32) -> Plano {
        assert_eq!((previo.ancho, previo.alto), (self.ancho, self.alto));
        let mut out = Plano::ceros(self.ancho, self.alto);
        for y in 0..self.alto {
            for x in 0..self.ancho {
                let v = self.en(x, y);
                out.datos[y * self.ancho + x] =
                    muestra_bicubica(previo, x as f32 - t * v.dx, y as f32 - t * v.dy);
            }
        }
        out
    }

    /// Rotoscopia: propaga una máscara (0..1) al cuadro siguiente deformando
    /// con el campo (t=1); la confianza modula: donde el flujo no es fiable
    /// la máscara se atenúa hacia 0 y el editor lo ve, no se inventa borde.
    pub fn propagar_mascara(&self, mascara: &Plano) -> Plano {
        let deformada = self.interpolar(mascara, 1.0);
        let mut out = deformada;
        for (i, v) in self.vectores.iter().enumerate() {
            out.datos[i] *= v.confianza;
        }
        out
    }

    /// Codificación: vectores por bloque (mediana por bloque de `bloque`×
    /// `bloque`, robusta a outliers) en orden raster, como los consume un
    /// codificador por bloques. Devuelve (columnas, filas, vectores).
    pub fn vectores_por_bloque(&self, bloque: usize) -> (usize, usize, Vec<(f32, f32)>) {
        assert!(bloque >= 1);
        let columnas = self.ancho.div_ceil(bloque);
        let filas = self.alto.div_ceil(bloque);
        let mediana = |mut valores: Vec<f32>| {
            valores.sort_by(f32::total_cmp);
            valores[valores.len() / 2]
        };
        let mut out = Vec::with_capacity(columnas * filas);
        for by in 0..filas {
            for bx in 0..columnas {
                let (mut dxs, mut dys) = (Vec::new(), Vec::new());
                for y in by * bloque..((by + 1) * bloque).min(self.alto) {
                    for x in bx * bloque..((bx + 1) * bloque).min(self.ancho) {
                        let v = self.en(x, y);
                        dxs.push(v.dx);
                        dys.push(v.dy);
                    }
                }
                out.push((mediana(dxs), mediana(dys)));
            }
        }
        (columnas, filas, out)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn campo_uniforme(dx: f32, dy: f32, confianza: f32) -> CampoMovimiento {
        CampoMovimiento::nuevo(
            32,
            24,
            vec![VectorMovimiento { dx, dy, confianza }; 32 * 24],
        )
        .unwrap()
    }

    #[test]
    fn un_campo_cinco_consumidores() {
        let campo = campo_uniforme(2.0, -1.0, 0.9);
        // Estabilización.
        let (gx, gy) = campo.desplazamiento_global();
        assert!((gx - 2.0).abs() < 1e-6 && (gy + 1.0).abs() < 1e-6);
        // Tracking: 3 campos → +6, -3.
        let trayectoria = CampoMovimiento::seguir_punto(
            &[campo.clone(), campo.clone(), campo.clone()],
            (10.0, 10.0),
        );
        assert_eq!(trayectoria.last(), Some(&(16.0, 7.0)));
        // Interpolación t=0.5 de un punto brillante: se mueve 1 px en x.
        let mut previo = Plano::ceros(32, 24);
        previo.datos[12 * 32 + 10] = 1.0;
        let mitad = campo.interpolar(&previo, 0.5);
        let argmax = mitad
            .datos
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(argmax % 32, 11);
        // Rotoscopia: máscara propagada y atenuada por confianza.
        let mascara = Plano::nuevo(32, 24, vec![1.0; 32 * 24]).unwrap();
        let propagada = campo.propagar_mascara(&mascara);
        assert!((propagada.en(16, 12) - 0.9).abs() < 1e-5);
        // Codificación: bloques 16×16 → 2×2 vectores (2,-1).
        let (columnas, filas, vectores) = campo.vectores_por_bloque(16);
        assert_eq!((columnas, filas), (2, 2));
        assert!(vectores.iter().all(|&v| v == (2.0, -1.0)));
        // Sin confianza: desplazamiento global cero declarado.
        assert_eq!(
            campo_uniforme(5.0, 5.0, 0.0).desplazamiento_global(),
            (0.0, 0.0)
        );
    }
}
