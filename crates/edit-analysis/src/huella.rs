//! Huella profunda de plano y adaptación entre escenas, determinista
//! sin IA (prioridad de Mau 2026-12-28 20:29, tras los códecs).
//!
//! Cada plano se resume en señal medible: histograma de luminancia,
//! paleta dominante, composición por zonas 3×3, densidad de bordes,
//! velocidad de la toma por block-matching y efectos detectables por
//! señal (congelado, fundido, destello, paneo, zoom). Con dos huellas
//! se mide la distancia entre planos por componentes y se propone un
//! plan de adaptación —igualar velocidad, acercar paleta y composición,
//! efectos sugeridos— con motivos medidos. Nada se aplica aquí: el
//! plan entra al editor por el journal, con digest y undo.

use crate::proposal::{Proposal, Reason};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct RgbFrame<'a> {
    pub width: usize,
    pub height: usize,
    /// RGB8 entrelazado, `width * height * 3` bytes.
    pub rgb: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorPaleta {
    pub rgb: [u8; 3],
    /// Fracción del plano que ocupa, 0..=1.
    pub peso: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EfectoSenal {
    Congelado,
    FundidoEntrada,
    FundidoSalida,
    Destello,
    PaneoHorizontal,
    PaneoVertical,
    ZoomAcercamiento,
    ZoomAlejamiento,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EfectoDetectado {
    pub efecto: EfectoSenal,
    /// Valor medido que lo sostiene (fracción, px/cuadro, escala…).
    pub medida: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HuellaPlano {
    pub frames: usize,
    pub histograma_luma: [f64; 16],
    pub paleta: Vec<ColorPaleta>,
    /// Luminancia media por zona 3×3 (fila mayor), 0..=1.
    pub zonas_luma: [f64; 9],
    /// Color medio por zona 3×3, 0..=1 por canal.
    pub zonas_color: [[f64; 3]; 9],
    pub luminancia_media: f64,
    pub saturacion_media: f64,
    /// Fracción de píxeles con borde fuerte, 0..=1.
    pub densidad_bordes: f64,
    /// Velocidad dominante de la toma, px/cuadro en el cuadro dado.
    pub velocidad_px: f64,
    /// Dirección dominante en radianes (0 = derecha, π/2 = abajo).
    pub direccion_rad: f64,
    /// Energía de movimiento: diferencia media entre cuadros, 0..=1.
    pub energia_movimiento: f64,
    pub efectos: Vec<EfectoDetectado>,
}

fn luma(px: &[u8]) -> f64 {
    (0.2126 * px[0] as f64 + 0.7152 * px[1] as f64 + 0.0722 * px[2] as f64) / 255.0
}

fn validar(frames: &[RgbFrame<'_>]) -> Result<(usize, usize), Proposal<HuellaPlano>> {
    if frames.is_empty() {
        return Err(Proposal::abstain(
            Reason::new("sin_cuadros", "el plano no trae cuadros que medir"),
            vec![],
        ));
    }
    let (w, h) = (frames[0].width, frames[0].height);
    if w < 8
        || h < 8
        || frames
            .iter()
            .any(|f| f.width != w || f.height != h || f.rgb.len() != w * h * 3)
    {
        return Err(Proposal::abstain(
            Reason::new(
                "geometria_invalida",
                "todos los cuadros deben compartir tamaño ≥8×8 y traer RGB completo",
            ),
            vec![],
        ));
    }
    Ok((w, h))
}

/// Velocidad dominante por block-matching: rejilla de bloques 8×8,
/// búsqueda ±6 px en el cuadro siguiente, mediana de vectores con
/// error bajo. Devuelve (vx, vy) en px/cuadro.
fn velocidad(frames: &[RgbFrame<'_>], w: usize, h: usize) -> (f64, f64) {
    if frames.len() < 2 {
        return (0.0, 0.0);
    }
    let gris = |f: &RgbFrame<'_>| -> Vec<f64> {
        f.rgb.chunks_exact(3).map(luma).collect()
    };
    let mut vectores: Vec<(f64, f64)> = Vec::new();
    // Muestra hasta 8 pares repartidos: coste acotado en planos largos.
    let paso = (frames.len() - 1).div_ceil(8).max(1);
    let mut i = 0;
    while i + 1 < frames.len() {
        let (a, b) = (gris(&frames[i]), gris(&frames[i + 1]));
        let mut by = 8;
        while by + 8 < h {
            let mut bx = 8;
            while bx + 8 < w {
                // Solo bloques con textura: sin gradiente no hay señal.
                // Apertura: un borde vertical mide dx, no dy; la
                // búsqueda se restringe a la dirección con gradiente.
                let (mut grad_x, mut grad_y) = (0.0, 0.0);
                for y in by..by + 8 {
                    for x in bx..bx + 8 {
                        if x > bx {
                            grad_x += (a[y * w + x] - a[y * w + x - 1]).abs();
                        }
                        if y > by {
                            grad_y += (a[y * w + x] - a[(y - 1) * w + x]).abs();
                        }
                    }
                }
                if grad_x + grad_y > 0.5 {
                    let error_en = |dx: i32, dy: i32| {
                        let mut err = 0.0;
                        for y in 0..8i32 {
                            for x in 0..8i32 {
                                let px = (bx as i32 + x + dx) as usize;
                                let py = (by as i32 + y + dy) as usize;
                                err += (a[(by + y as usize) * w + bx + x as usize]
                                    - b[py * w + px])
                                    .abs();
                            }
                        }
                        err
                    };
                    let err0 = error_en(0, 0);
                    // Entre casi-empates gana el vector menor: un fondo
                    // plano «casa» con cualquier desplazamiento y no
                    // debe inventar velocidad.
                    let (mut mejor, mut bv) = (f64::MAX, (0i32, 0i32));
                    let rango_x = if grad_x > 0.25 { -6..=6 } else { 0..=0 };
                    let rango_y = if grad_y > 0.25 { -6..=6 } else { 0..=0 };
                    for dy in rango_y {
                        for dx in rango_x.clone() {
                            let err = error_en(dx, dy);
                            let mag = dx * dx + dy * dy;
                            let mag_mejor = bv.0 * bv.0 + bv.1 * bv.1;
                            if err < mejor * 0.9 || (err < mejor * 1.1 && mag < mag_mejor) {
                                if err < mejor {
                                    mejor = err;
                                }
                                bv = (dx, dy);
                            }
                        }
                    }
                    // Solo cuenta si moverse explica el bloque mucho
                    // mejor que quedarse quieto.
                    if mejor < 3.0 && mejor < err0 * 0.5 {
                        vectores.push((bv.0 as f64, bv.1 as f64));
                    } else if err0 < 0.5 {
                        vectores.push((0.0, 0.0));
                    }
                }
                bx += 16;
            }
            by += 16;
        }
        i += paso;
    }
    if vectores.is_empty() {
        return (0.0, 0.0);
    }
    // Moda del vector completo: la mediana por componente mezcla
    // vectores distintos y fabrica diagonales que nadie midió.
    let mut conteo: std::collections::BTreeMap<(i32, i32), usize> = Default::default();
    for v in &vectores {
        *conteo.entry((v.0 as i32, v.1 as i32)).or_default() += 1;
    }
    let ((vx, vy), _) = conteo
        .into_iter()
        .max_by_key(|(_, n)| *n)
        .unwrap_or(((0, 0), 0));
    (vx as f64, vy as f64)
}

/// Huella completa de un plano. Se abstiene con motivo si no hay
/// señal medible; nunca inventa valores.
pub fn huella_plano(frames: &[RgbFrame<'_>]) -> Proposal<HuellaPlano> {
    let (w, h) = match validar(frames) {
        Ok(v) => v,
        Err(p) => return p,
    };
    let n = (w * h) as f64;
    let mut hist = [0f64; 16];
    // Paleta: cubos de color 4 bits/canal, centroides reales.
    let mut cubos: std::collections::BTreeMap<u16, (f64, [f64; 3])> = Default::default();
    let mut zonas_luma = [0f64; 9];
    let mut zonas_color = [[0f64; 3]; 9];
    let mut zona_n = [0f64; 9];
    let (mut lum_sum, mut sat_sum, mut bordes) = (0.0, 0.0, 0.0);
    // Cuadro representativo: el central, para paleta/zonas/bordes.
    let rep = &frames[frames.len() / 2];
    for y in 0..h {
        for x in 0..w {
            let px = &rep.rgb[(y * w + x) * 3..][..3];
            let l = luma(px);
            hist[(l * 15.999) as usize] += 1.0;
            lum_sum += l;
            let (mx, mn) = (
                px.iter().max().copied().unwrap() as f64,
                px.iter().min().copied().unwrap() as f64,
            );
            sat_sum += if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            let clave = ((px[0] as u16 >> 4) << 8) | ((px[1] as u16 >> 4) << 4) | (px[2] as u16 >> 4);
            let e = cubos.entry(clave).or_default();
            e.0 += 1.0;
            for c in 0..3 {
                e.1[c] += px[c] as f64;
            }
            let zona = (y * 3 / h) * 3 + (x * 3 / w);
            zonas_luma[zona] += l;
            zona_n[zona] += 1.0;
            for c in 0..3 {
                zonas_color[zona][c] += px[c] as f64 / 255.0;
            }
            if x + 1 < w {
                let der = luma(&rep.rgb[(y * w + x + 1) * 3..][..3]);
                if (l - der).abs() > 0.18 {
                    bordes += 1.0;
                }
            }
        }
    }
    for v in &mut hist {
        *v /= n;
    }
    for z in 0..9 {
        zonas_luma[z] /= zona_n[z].max(1.0);
        for c in 0..3 {
            zonas_color[z][c] /= zona_n[z].max(1.0);
        }
    }
    let mut paleta: Vec<ColorPaleta> = cubos
        .values()
        .map(|(cuenta, suma)| ColorPaleta {
            rgb: suma.map(|s| (s / cuenta).round() as u8),
            peso: cuenta / n,
        })
        .collect();
    paleta.sort_by(|a, b| b.peso.total_cmp(&a.peso));
    paleta.truncate(5);

    // Movimiento y efectos por señal sobre la serie completa.
    let lum_media: Vec<f64> = frames
        .iter()
        .map(|f| f.rgb.chunks_exact(3).map(luma).sum::<f64>() / n)
        .collect();
    let mut energia = 0.0;
    let mut pares = 0usize;
    let mut congelados = 0usize;
    for par in frames.windows(2) {
        let d: f64 = par[0]
            .rgb
            .iter()
            .zip(par[1].rgb)
            .map(|(a, b)| a.abs_diff(*b) as f64 / 255.0)
            .sum::<f64>()
            / (n * 3.0);
        energia += d;
        pares += 1;
        if d < 0.0005 {
            congelados += 1;
        }
    }
    let energia_movimiento = if pares > 0 { energia / pares as f64 } else { 0.0 };
    let (vx, vy) = velocidad(frames, w, h);
    let velocidad_px = (vx * vx + vy * vy).sqrt();

    let mut efectos = Vec::new();
    if pares > 0 && congelados as f64 / pares as f64 > 0.9 {
        efectos.push(EfectoDetectado {
            efecto: EfectoSenal::Congelado,
            medida: congelados as f64 / pares as f64,
        });
    }
    if lum_media.len() >= 6 {
        let ini = lum_media[..3].iter().sum::<f64>() / 3.0;
        let fin = lum_media[lum_media.len() - 3..].iter().sum::<f64>() / 3.0;
        let medio = lum_media[lum_media.len() / 2];
        if medio - ini > 0.25 {
            efectos.push(EfectoDetectado {
                efecto: EfectoSenal::FundidoEntrada,
                medida: medio - ini,
            });
        }
        if medio - fin > 0.25 {
            efectos.push(EfectoDetectado {
                efecto: EfectoSenal::FundidoSalida,
                medida: medio - fin,
            });
        }
        // Destello: pico de luminancia breve contra vecinos.
        for i in 1..lum_media.len() - 1 {
            if lum_media[i] - lum_media[i - 1].max(lum_media[i + 1]) > 0.3 {
                efectos.push(EfectoDetectado {
                    efecto: EfectoSenal::Destello,
                    medida: lum_media[i],
                });
                break;
            }
        }
    }
    if vx.abs() >= 1.0 && vx.abs() > vy.abs() * 2.0 {
        efectos.push(EfectoDetectado {
            efecto: EfectoSenal::PaneoHorizontal,
            medida: vx,
        });
    }
    if vy.abs() >= 1.0 && vy.abs() > vx.abs() * 2.0 {
        efectos.push(EfectoDetectado {
            efecto: EfectoSenal::PaneoVertical,
            medida: vy,
        });
    }
    // Zoom: la densidad de bordes crece/decrece de forma sostenida
    // entre el primer y el último tercio sin paneo dominante.
    if frames.len() >= 9 && velocidad_px < 1.0 {
        let bordes_de = |f: &RgbFrame<'_>| {
            let mut b = 0.0;
            for y in 0..h {
                for x in 0..w - 1 {
                    let l = luma(&f.rgb[(y * w + x) * 3..][..3]);
                    let r = luma(&f.rgb[(y * w + x + 1) * 3..][..3]);
                    if (l - r).abs() > 0.18 {
                        b += 1.0;
                    }
                }
            }
            b / n
        };
        let b0 = bordes_de(&frames[frames.len() / 6]);
        let b1 = bordes_de(&frames[frames.len() * 5 / 6]);
        if b0 > 0.005 && b1 / b0 > 1.6 {
            efectos.push(EfectoDetectado {
                efecto: EfectoSenal::ZoomAcercamiento,
                medida: b1 / b0,
            });
        } else if b1 > 0.005 && b0 / b1 > 1.6 {
            efectos.push(EfectoDetectado {
                efecto: EfectoSenal::ZoomAlejamiento,
                medida: b0 / b1,
            });
        }
    }

    let huella = HuellaPlano {
        frames: frames.len(),
        histograma_luma: hist,
        paleta,
        zonas_luma,
        zonas_color,
        luminancia_media: lum_sum / n,
        saturacion_media: sat_sum / n,
        densidad_bordes: bordes / n,
        velocidad_px,
        direccion_rad: vy.atan2(vx),
        energia_movimiento,
        efectos,
    };
    Proposal::propose(
        huella.clone(),
        0.9,
        vec![
            Reason::measured(
                "velocidad_toma",
                format!("velocidad dominante {velocidad_px:.2} px/cuadro"),
                velocidad_px,
            ),
            Reason::measured(
                "paleta",
                format!("{} colores dominantes medidos", huella.paleta.len()),
                huella.paleta.len() as f64,
            ),
            Reason::measured(
                "efectos_senal",
                format!("{} efectos detectables por señal", huella.efectos.len()),
                huella.efectos.len() as f64,
            ),
        ],
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DistanciaPlanos {
    pub total: f64,
    pub paleta: f64,
    pub composicion: f64,
    pub luminancia: f64,
    pub movimiento: f64,
}

/// Distancia medible entre dos planos, por componentes en 0..=1.
/// Menor = más parecido. Pesos declarados: paleta .35, composición
/// .30, luminancia .15, movimiento .20.
pub fn distancia(a: &HuellaPlano, b: &HuellaPlano) -> DistanciaPlanos {
    let paleta = {
        // Transporte voraz entre paletas ponderadas.
        let mut resto: Vec<(ColorPaleta, f64)> =
            b.paleta.iter().map(|c| (*c, c.peso)).collect();
        let mut coste = 0.0;
        for ca in &a.paleta {
            let mut queda = ca.peso;
            while queda > 1e-9 {
                let Some((i, _)) = resto
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, p))| *p > 1e-9)
                    .min_by(|(_, (x, _)), (_, (y, _))| {
                        let d = |c: &ColorPaleta| {
                            (0..3)
                                .map(|k| (ca.rgb[k] as f64 - c.rgb[k] as f64).powi(2))
                                .sum::<f64>()
                        };
                        d(x).total_cmp(&d(y))
                    })
                else {
                    break;
                };
                let toma = queda.min(resto[i].1);
                let d = ((0..3)
                    .map(|k| (ca.rgb[k] as f64 - resto[i].0.rgb[k] as f64).powi(2))
                    .sum::<f64>()
                    / 3.0)
                    .sqrt()
                    / 255.0;
                coste += toma * d;
                resto[i].1 -= toma;
                queda -= toma;
            }
        }
        coste.clamp(0.0, 1.0)
    };
    let composicion = (0..9)
        .map(|z| (a.zonas_luma[z] - b.zonas_luma[z]).abs())
        .sum::<f64>()
        / 9.0;
    let luminancia = (a.luminancia_media - b.luminancia_media).abs();
    let movimiento = ((a.velocidad_px - b.velocidad_px).abs() / 6.0).clamp(0.0, 1.0);
    DistanciaPlanos {
        total: 0.35 * paleta + 0.30 * composicion + 0.15 * luminancia + 0.20 * movimiento,
        paleta,
        composicion,
        luminancia,
        movimiento,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanAdaptacion {
    /// Factor de velocidad para igualar la toma destino (τ del plano).
    pub factor_velocidad: f64,
    /// Ganancia por canal para acercar la paleta media al destino.
    pub ganancia_rgb: [f64; 3],
    /// Desplazamiento de composición sugerido, fracción de cuadro.
    pub desplazamiento: [f64; 2],
    /// Efectos del editor sugeridos, en lenguaje de editor.
    pub efectos: Vec<String>,
    pub distancia_antes: DistanciaPlanos,
}

/// Plan para adaptar el plano origen al destino: igualar velocidad,
/// acercar paleta y composición, y nombrar los efectos necesarios.
/// Se abstiene si la velocidad origen no es medible y el destino se
/// mueve: igualar a ciegas sería inventar.
pub fn plan_adaptacion(origen: &HuellaPlano, destino: &HuellaPlano) -> Proposal<PlanAdaptacion> {
    if origen.velocidad_px < 0.05 && destino.velocidad_px >= 0.5 {
        return Proposal::abstain(
            Reason::new(
                "velocidad_origen_no_medible",
                format!(
                    "el plano origen no se mueve de forma medible ({:.2} px/cuadro) y el destino sí ({:.2}); no se iguala a ciegas",
                    origen.velocidad_px, destino.velocidad_px
                ),
            ),
            vec![],
        );
    }
    let factor_velocidad = if origen.velocidad_px < 0.05 {
        1.0
    } else {
        (destino.velocidad_px / origen.velocidad_px).clamp(0.1, 8.0)
    };
    let media = |h: &HuellaPlano| {
        let mut m = [0.0; 3];
        for c in &h.paleta {
            for k in 0..3 {
                m[k] += c.rgb[k] as f64 / 255.0 * c.peso;
            }
        }
        m
    };
    let (mo, md) = (media(origen), media(destino));
    let ganancia_rgb = [0, 1, 2].map(|k| {
        if mo[k] > 0.02 {
            (md[k] / mo[k]).clamp(0.25, 4.0)
        } else {
            1.0
        }
    });
    // Centro de masa luminoso por zonas: desplazamiento que acerca
    // la composición origen a la destino.
    let centro = |h: &HuellaPlano| {
        let (mut x, mut y, mut s) = (0.0, 0.0, 0.0);
        for z in 0..9 {
            let peso = h.zonas_luma[z];
            x += peso * ((z % 3) as f64 - 1.0) / 3.0;
            y += peso * ((z / 3) as f64 - 1.0) / 3.0;
            s += peso;
        }
        if s > 0.0 { [x / s, y / s] } else { [0.0, 0.0] }
    };
    let (co, cd) = (centro(origen), centro(destino));
    let desplazamiento = [cd[0] - co[0], cd[1] - co[1]];
    let mut efectos = Vec::new();
    if (factor_velocidad - 1.0).abs() > 0.05 {
        efectos.push(format!(
            "velocidad ×{factor_velocidad:.2} en el tiempo propio del plano"
        ));
    }
    if ganancia_rgb.iter().any(|g| (g - 1.0).abs() > 0.05) {
        efectos.push("capa de color que acerca la paleta a la del plano destino".into());
    }
    if desplazamiento.iter().any(|d| d.abs() > 0.03) {
        efectos.push("reencuadre medido hacia la composición destino".into());
    }
    for e in &destino.efectos {
        let nombre = match e.efecto {
            EfectoSenal::FundidoEntrada => "fundido de entrada como el destino",
            EfectoSenal::FundidoSalida => "fundido de salida como el destino",
            EfectoSenal::PaneoHorizontal => "paneo horizontal como el destino",
            EfectoSenal::PaneoVertical => "paneo vertical como el destino",
            EfectoSenal::ZoomAcercamiento => "acercamiento como el destino",
            EfectoSenal::ZoomAlejamiento => "alejamiento como el destino",
            EfectoSenal::Congelado => "congelar como el destino",
            EfectoSenal::Destello => "destello como el destino",
        };
        if !efectos.iter().any(|x: &String| x == nombre) {
            efectos.push(nombre.into());
        }
    }
    let distancia_antes = distancia(origen, destino);
    Proposal::propose(
        PlanAdaptacion {
            factor_velocidad,
            ganancia_rgb,
            desplazamiento,
            efectos: efectos.clone(),
            distancia_antes,
        },
        0.85,
        vec![
            Reason::measured(
                "distancia_planos",
                format!("distancia total {:.3} antes de adaptar", distancia_antes.total),
                distancia_antes.total,
            ),
            Reason::measured(
                "factor_velocidad",
                format!(
                    "velocidad origen {:.2} → destino {:.2} px/cuadro: factor ×{factor_velocidad:.2}",
                    origen.velocidad_px, destino.velocidad_px
                ),
                factor_velocidad,
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 96;
    const H: usize = 54;

    fn cuadro(f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        let mut v = Vec::with_capacity(W * H * 3);
        for y in 0..H {
            for x in 0..W {
                v.extend_from_slice(&f(x, y));
            }
        }
        v
    }

    fn frames(owned: &[Vec<u8>]) -> Vec<RgbFrame<'_>> {
        owned
            .iter()
            .map(|rgb| RgbFrame { width: W, height: H, rgb })
            .collect()
    }

    /// Cuadrado claro moviéndose a `vx` px/cuadro sobre fondo oscuro.
    fn toma_movil(vx: i32, fondo: [u8; 3], cuadro_rgb: [u8; 3], n: usize) -> Vec<Vec<u8>> {
        (0..n)
            .map(|i| {
                let cx = 10 + vx * i as i32;
                cuadro(|x, y| {
                    if (x as i32 - cx).abs() < 8 && (y as i32 - 27).abs() < 8 {
                        cuadro_rgb
                    } else {
                        fondo
                    }
                })
            })
            .collect()
    }

    #[test]
    fn huella_mide_paleta_zonas_y_velocidad() {
        let owned = toma_movil(2, [20, 20, 30], [230, 200, 160], 12);
        let h = huella_plano(&frames(&owned)).payload.unwrap();
        assert!(h.paleta[0].peso > 0.8, "{:?}", h.paleta);
        assert!((h.velocidad_px - 2.0).abs() < 0.6, "vel {}", h.velocidad_px);
        assert!(h.efectos.iter().any(|e| e.efecto == EfectoSenal::PaneoHorizontal));
        // Alguna zona central es más luminosa que las esquinas.
        assert!(h.zonas_luma[3..6].iter().any(|z| *z > h.zonas_luma[0]));
    }

    #[test]
    fn similitud_ordena_planos() {
        let a = huella_plano(&frames(&toma_movil(2, [20, 20, 30], [230, 200, 160], 12)))
            .payload
            .unwrap();
        let parecida = huella_plano(&frames(&toma_movil(2, [25, 22, 34], [225, 198, 158], 12)))
            .payload
            .unwrap();
        let distinta = huella_plano(&frames(&toma_movil(0, [200, 220, 240], [10, 10, 10], 12)))
            .payload
            .unwrap();
        assert!(distancia(&a, &parecida).total < distancia(&a, &distinta).total);
        assert!(distancia(&a, &a).total < 1e-9);
    }

    #[test]
    fn adaptacion_iguala_velocidad_y_paleta() {
        let origen = huella_plano(&frames(&toma_movil(1, [20, 20, 30], [230, 200, 160], 16)))
            .payload
            .unwrap();
        let destino = huella_plano(&frames(&toma_movil(3, [60, 40, 30], [240, 210, 170], 8)))
            .payload
            .unwrap();
        let plan = plan_adaptacion(&origen, &destino).payload.unwrap();
        assert!(
            (plan.factor_velocidad - 3.0).abs() < 0.9,
            "factor {}",
            plan.factor_velocidad
        );
        assert!(plan.efectos.iter().any(|e| e.contains("velocidad")));
    }

    #[test]
    fn efectos_fundido_congelado_destello() {
        // Fundido de entrada: luminancia crece 0→alto.
        let fundido: Vec<Vec<u8>> = (0..20)
            .map(|i| {
                let v = (i * 12).min(220) as u8;
                cuadro(|_, _| [v, v, v])
            })
            .collect();
        let h = huella_plano(&frames(&fundido)).payload.unwrap();
        assert!(h.efectos.iter().any(|e| e.efecto == EfectoSenal::FundidoEntrada), "{:?}", h.efectos);
        // Congelado.
        let fijo = vec![cuadro(|x, _| [(x * 2) as u8, 80, 80]); 10];
        let h = huella_plano(&frames(&fijo)).payload.unwrap();
        assert!(h.efectos.iter().any(|e| e.efecto == EfectoSenal::Congelado));
        // Destello en un cuadro.
        let mut destello = vec![cuadro(|_, _| [40, 40, 40]); 11];
        destello[5] = cuadro(|_, _| [250, 250, 250]);
        let h = huella_plano(&frames(&destello)).payload.unwrap();
        assert!(h.efectos.iter().any(|e| e.efecto == EfectoSenal::Destello));
    }

    #[test]
    fn abstenciones_honestas() {
        assert!(!huella_plano(&[]).is_proposed());
        let fijo = huella_plano(&frames(&vec![cuadro(|_, _| [90, 90, 90]); 10]))
            .payload
            .unwrap();
        let movil = huella_plano(&frames(&toma_movil(3, [20, 20, 30], [230, 200, 160], 8)))
            .payload
            .unwrap();
        let plan = plan_adaptacion(&fijo, &movil);
        assert!(!plan.is_proposed());
        assert_eq!(plan.abstention.unwrap().code, "velocidad_origen_no_medible");
    }
}
