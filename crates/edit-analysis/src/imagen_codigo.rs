//! Imagen → código/composición editable → cuadro y secuencia (Paquete 6,
//! ampliación de Mau 2026-12-29). Determinista por señal, sin IA en el
//! producto: misma imagen y misma configuración, mismo documento.
//!
//! Cadena completa, cada paso medible:
//! 1. **Paleta con pesos** por median-cut determinista sobre el RGB.
//! 2. **Segmentación en capas** por color (asignación al centroide más
//!    cercano en Lab) y bordes (componentes conexos 4-vecinos por
//!    etiqueta; regiones bajo el área mínima se absorben y se cuentan).
//! 3. **Silueta/contorno poligonal** de cada región: aristas dirigidas
//!    del borde píxel a píxel encadenadas en lazos, simplificadas con
//!    Douglas–Peucker cerrado con ε declarado.
//! 4. **Documento declarativo propio tipo código**: texto canónico
//!    (`a_codigo`/`desde_codigo`, ida y vuelta exacta), capas nombradas
//!    con transformación editable, digest FNV-1a del texto canónico y
//!    journal con undo/redo exactos por digest.
//! 5. **Render** reutilizando el motor existente: el documento se
//!    convierte a `Scene` de motion-graphics (capas `Path` + `Solid`
//!    en luz lineal) y se rasteriza con `Scene::render_rgb`; la
//!    secuencia muestrea fotogramas en tiempo propio τ(t) (mapa lineal
//!    a trozos declarado, con congelado y aceleración exactos en los
//!    nudos), con entrada escalonada opcional de capas.
//! 6. **Fidelidad medida** antes/después (PSNR y ΔE CIE76 medio/p95
//!    contra el original) e **inventario** conserva/transforma/abstiene
//!    con cantidades: lo que la señal no sostiene (semántica, texto,
//!    alfa, profundidad, detalle bajo el área mínima) se declara, no
//!    se inventa.
//!
//! Frontera honesta: esto vectoriza color y silueta; no reconoce
//! objetos ni personas, no separa oclusiones semánticas y aplana
//! textura/gradiente a bandas de paleta. La fidelidad medida dice
//! cuánto se pierde en cada imagen concreta.

use crate::huella::{ColorPaleta, RgbFrame};
use crate::proposal::{Proposal, Reason};
use douno_motion_graphics::render_rgb::srgb_a_lineal;
use douno_motion_graphics::{Blend, Key, Layer, Paint, Scalar, Scene, Shape};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Configuración declarada de la transformación. Todo umbral que
/// afecta al resultado vive aquí y entra en el inventario.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigImagen {
    /// Colores de paleta pedidos (median-cut), 1..=32.
    pub max_colores: usize,
    /// Área mínima de región en píxeles; lo menor se absorbe en el
    /// vecino dominante y se cuenta como detalle no conservado.
    pub area_minima_px: usize,
    /// ε de Douglas–Peucker en píxeles del lienzo original.
    pub epsilon_contorno_px: f64,
    /// Tope de capas del documento (límite de escena motion: 256,
    /// una se reserva para el fondo).
    pub max_capas: usize,
}

impl Default for ConfigImagen {
    fn default() -> Self {
        Self {
            max_colores: 12,
            area_minima_px: 24,
            epsilon_contorno_px: 1.0,
            max_capas: 160,
        }
    }
}

/// Transformación editable de una capa. Desplazamientos en fracción
/// del lienzo (dx sobre ancho, dy sobre alto); escala uniforme;
/// rotación en grados; opacidad 0..=1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transformacion {
    pub dx: f64,
    pub dy: f64,
    pub escala: f64,
    pub rotacion_grados: f64,
    pub opacidad: f64,
}

impl Default for Transformacion {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            escala: 1.0,
            rotacion_grados: 0.0,
            opacidad: 1.0,
        }
    }
}

/// Una capa nombrada del documento: región segmentada con su silueta
/// poligonal en coordenadas normalizadas del lienzo (x/ancho, y/alto,
/// cuantizadas a 1e-6 para que el código sea ida y vuelta exacta).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CapaImagen {
    pub nombre: String,
    pub color_rgb: [u8; 3],
    /// Fracción del lienzo que ocupa la región, 0..=1.
    pub peso: f64,
    pub area_px: usize,
    /// [x, y, ancho, alto] en píxeles del lienzo original.
    pub bbox_px: [usize; 4],
    /// Centroide en coordenadas normalizadas del lienzo.
    pub centroide: [f64; 2],
    /// Contorno exterior simplificado, normalizado al lienzo.
    pub contorno: Vec<[f64; 2]>,
    /// Lazos interiores (huecos/islas) medidos y no modelados como
    /// agujero: los cubren las capas superiores por orden de pintado.
    pub lazos_interiores: usize,
    pub transformacion: Transformacion,
}

/// Documento declarativo editable: la «imagen en código» de EdiT.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentoImagen {
    pub version: u32,
    pub ancho: usize,
    pub alto: usize,
    pub paleta: Vec<ColorPaleta>,
    /// Orden de pintado: fondo primero, detalle después.
    pub capas: Vec<CapaImagen>,
}

/// Fidelidad medida del render contra el original.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fidelidad {
    /// PSNR en dB sobre RGB8; 99.0 = idéntico (techo declarado).
    pub psnr_db: f64,
    pub delta_e_medio: f64,
    pub delta_e_p95: f64,
    /// Error absoluto medio por canal, 0..=255.
    pub mae: f64,
}

/// Inventario honesto de la transformación, con cantidades medidas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Inventario {
    pub conserva: Vec<String>,
    pub transforma: Vec<String>,
    pub abstiene: Vec<String>,
}

/// Resultado completo de imagen → documento, con su medición.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResultadoImagen {
    pub documento: DocumentoImagen,
    pub fidelidad: Fidelidad,
    pub inventario: Inventario,
    /// Píxeles absorbidos por área mínima (detalle no conservado).
    pub pixeles_absorbidos: usize,
    /// Densidad de bordes fuertes del original, 0..=1 (señal huella).
    pub densidad_bordes: f64,
}

fn cuantiza(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// sRGB8 → Lab (D65), para asignar por ΔE y medir fidelidad.
fn lab(rgb: [u8; 3]) -> [f64; 3] {
    let lin = |c: u8| srgb_a_lineal(c as f32 / 255.0) as f64;
    let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| {
        if t > 0.008_856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn delta_e(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (lab(a), lab(b));
    (0..3).map(|i| (la[i] - lb[i]).powi(2)).sum::<f64>().sqrt()
}

/// Median-cut determinista: cajas partidas por el canal de mayor
/// rango en la mediana; desempates por orden fijo (canal, caja).
/// Devuelve centroides reales ordenados por peso descendente.
fn paleta_median_cut(rgb: &[u8], max_colores: usize) -> Vec<[u8; 3]> {
    // Histograma exacto primero: imágenes planas dan paleta exacta.
    let mut hist: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    for px in rgb.chunks_exact(3) {
        *hist.entry([px[0], px[1], px[2]]).or_default() += 1;
    }
    if hist.len() <= max_colores {
        let mut colores: Vec<([u8; 3], usize)> = hist.into_iter().collect();
        colores.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        return colores.into_iter().map(|(c, _)| c).collect();
    }
    // Caja = lista de (color, cuenta) del histograma.
    type Caja = Vec<([u8; 3], usize)>;
    let mut cajas: Vec<Caja> = vec![hist.into_iter().collect()];
    while cajas.len() < max_colores {
        // Caja a partir: mayor población con rango > 0; desempate
        // por mayor rango y luego menor índice (determinista).
        let mut mejor: Option<(usize, usize, usize, u8)> = None; // (pob, rango, idx, canal)
        for (i, caja) in cajas.iter().enumerate() {
            let pob: usize = caja.iter().map(|c| c.1).sum();
            let (mut mn, mut mx) = ([255u8; 3], [0u8; 3]);
            for (c, _) in caja {
                for k in 0..3 {
                    mn[k] = mn[k].min(c[k]);
                    mx[k] = mx[k].max(c[k]);
                }
            }
            let (canal, rango) = (0..3)
                .map(|k| (k, mx[k] - mn[k]))
                .max_by_key(|&(_, r)| r)
                .unwrap();
            if rango == 0 {
                continue;
            }
            let cand = (pob, rango as usize, i, canal as u8);
            if mejor.is_none_or(|m| (cand.0, cand.1) > (m.0, m.1)) {
                mejor = Some(cand);
            }
        }
        let Some((pob, _, idx, canal)) = mejor else {
            break;
        };
        let mut caja = cajas.remove(idx);
        caja.sort_by(|a, b| {
            a.0[canal as usize]
                .cmp(&b.0[canal as usize])
                .then(a.0.cmp(&b.0))
        });
        // Corte en la mediana ponderada por población.
        let (mut acum, mut corte) = (0usize, caja.len() / 2);
        for (i, c) in caja.iter().enumerate() {
            acum += c.1;
            if acum * 2 >= pob {
                corte = (i + 1).clamp(1, caja.len() - 1);
                break;
            }
        }
        let derecha = caja.split_off(corte);
        cajas.push(caja);
        cajas.push(derecha);
    }
    let mut centroides: Vec<([u8; 3], usize)> = cajas
        .iter()
        .map(|caja| {
            let pob: usize = caja.iter().map(|c| c.1).sum();
            let mut suma = [0f64; 3];
            for (c, n) in caja {
                for k in 0..3 {
                    suma[k] += c[k] as f64 * *n as f64;
                }
            }
            (suma.map(|s| (s / pob as f64).round() as u8), pob)
        })
        .collect();
    centroides.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    centroides.dedup_by(|a, b| a.0 == b.0);
    let mut centros: Vec<[u8; 3]> = centroides.into_iter().map(|(c, _)| c).collect();
    // Refinado de Lloyd determinista: asignar por ΔE (Lab) y mover
    // cada centroide a la media RGB de sus píxeles, 8 iteraciones
    // sobre una muestra con paso fijo (≤200k píxeles). Median-cut
    // solo parte el cubo; Lloyd centra la paleta en la imagen real
    // y sube el PSNR medido sin perder determinismo.
    let total = rgb.len() / 3;
    let paso = (total / 200_000).max(1);
    let muestra: Vec<[u8; 3]> = rgb
        .chunks_exact(3)
        .step_by(paso)
        .map(|px| [px[0], px[1], px[2]])
        .collect();
    for _ in 0..8 {
        let labs: Vec<[f64; 3]> = centros.iter().map(|c| lab(*c)).collect();
        let mut sumas = vec![[0f64; 3]; centros.len()];
        let mut cuentas = vec![0usize; centros.len()];
        for px in &muestra {
            let lp = lab(*px);
            let (mut mejor, mut dmin) = (0usize, f64::MAX);
            for (i, lc) in labs.iter().enumerate() {
                let d: f64 = (0..3).map(|k| (lp[k] - lc[k]).powi(2)).sum();
                if d < dmin {
                    dmin = d;
                    mejor = i;
                }
            }
            cuentas[mejor] += 1;
            for k in 0..3 {
                sumas[mejor][k] += px[k] as f64;
            }
        }
        let mut movio = false;
        for i in 0..centros.len() {
            if cuentas[i] > 0 {
                let nuevo = sumas[i].map(|v| (v / cuentas[i] as f64).round() as u8);
                if nuevo != centros[i] {
                    centros[i] = nuevo;
                    movio = true;
                }
            }
        }
        if !movio {
            break;
        }
    }
    centros.sort();
    centros.dedup();
    centros
}

struct Region {
    etiqueta: usize,
    pixeles: Vec<usize>,
}

/// Componentes conexos 4-vecinos sobre la etiqueta por píxel.
fn regiones(etiquetas: &[usize], w: usize, h: usize) -> Vec<Region> {
    let mut visto = vec![false; w * h];
    let mut salida = Vec::new();
    for inicio in 0..w * h {
        if visto[inicio] {
            continue;
        }
        let etiqueta = etiquetas[inicio];
        let mut pixeles = Vec::new();
        let mut cola = VecDeque::from([inicio]);
        visto[inicio] = true;
        while let Some(p) = cola.pop_front() {
            pixeles.push(p);
            let (x, y) = (p % w, p / w);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let q = ny * w + nx;
                    if !visto[q] && etiquetas[q] == etiqueta {
                        visto[q] = true;
                        cola.push_back(q);
                    }
                }
            }
        }
        salida.push(Region { etiqueta, pixeles });
    }
    salida
}

/// Lazos de borde de una región: aristas dirigidas sobre la rejilla de
/// esquinas de píxel (interior a la derecha en y-hacia-abajo), encade-
/// nadas determinísticamente. Devuelve lazos ordenados por longitud.
fn lazos_borde(region: &Region, w: usize, h: usize) -> Vec<Vec<[f64; 2]>> {
    let dentro: BTreeSet<usize> = region.pixeles.iter().copied().collect();
    let es_dentro = |x: i64, y: i64| -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < w
            && (y as usize) < h
            && dentro.contains(&(y as usize * w + x as usize))
    };
    // Arista: (desde, hasta) en esquinas; mapa desde → destinos.
    let mut aristas: BTreeMap<(i64, i64), Vec<(i64, i64)>> = BTreeMap::new();
    let mut total = 0usize;
    for &p in &region.pixeles {
        let (x, y) = ((p % w) as i64, (p / w) as i64);
        // Superior: (x,y)→(x+1,y); derecha: (x+1,y)→(x+1,y+1);
        // inferior: (x+1,y+1)→(x,y+1); izquierda: (x,y+1)→(x,y).
        let lados = [
            ((x, y), (x + 1, y), (x, y - 1)),
            ((x + 1, y), (x + 1, y + 1), (x + 1, y)),
            ((x + 1, y + 1), (x, y + 1), (x, y + 1)),
            ((x, y + 1), (x, y), (x - 1, y)),
        ];
        for (desde, hasta, vecino) in lados {
            if !es_dentro(vecino.0, vecino.1) {
                aristas.entry(desde).or_default().push(hasta);
                total += 1;
            }
        }
    }
    for destinos in aristas.values_mut() {
        destinos.sort_unstable();
    }
    let mut lazos = Vec::new();
    let mut usadas = 0usize;
    while usadas < total {
        // Arranca en la menor esquina con aristas restantes.
        let Some((&inicio, _)) = aristas.iter().find(|(_, d)| !d.is_empty()) else {
            break;
        };
        let mut lazo = vec![inicio];
        let mut actual = inicio;
        let mut direccion: Option<(i64, i64)> = None;
        loop {
            let destinos = aristas.get_mut(&actual).unwrap();
            if destinos.is_empty() {
                break;
            }
            // En pinzamientos (varias salidas) prefiere girar a la
            // derecha, luego recto, izquierda, atrás: mantiene el
            // lazo exterior separado de los interiores.
            let elegir = |destinos: &Vec<(i64, i64)>| -> usize {
                let Some(d) = direccion else { return 0 };
                let prioridad = |hacia: (i64, i64)| {
                    let v = (hacia.0 - actual.0, hacia.1 - actual.1);
                    // Giro en y-hacia-abajo: derecha = (dy,-dx) rotado…
                    // producto cruzado z = d.x*v.y - d.y*v.x.
                    let cruz = d.0 * v.1 - d.1 * v.0;
                    let punto = d.0 * v.0 + d.1 * v.1;
                    match (cruz, punto) {
                        (1, 0) => 0,  // derecha (interior pegado)
                        (0, 1) => 1,  // recto
                        (-1, 0) => 2, // izquierda
                        _ => 3,       // atrás
                    }
                };
                (0..destinos.len())
                    .min_by_key(|&i| prioridad(destinos[i]))
                    .unwrap()
            };
            let idx = elegir(destinos);
            let siguiente = destinos.remove(idx);
            usadas += 1;
            direccion = Some((siguiente.0 - actual.0, siguiente.1 - actual.1));
            actual = siguiente;
            if actual == inicio {
                break;
            }
            lazo.push(actual);
            if lazo.len() > total + 1 {
                break; // defensivo: nunca debería ocurrir
            }
        }
        if lazo.len() >= 4 {
            lazos.push(
                lazo.into_iter()
                    .map(|(x, y)| [x as f64, y as f64])
                    .collect::<Vec<_>>(),
            );
        }
    }
    lazos.sort_by_key(|l| std::cmp::Reverse(l.len()));
    lazos
}

/// Douglas–Peucker sobre cadena abierta.
fn simplifica_cadena(puntos: &[[f64; 2]], epsilon: f64) -> Vec<[f64; 2]> {
    if puntos.len() <= 2 {
        return puntos.to_vec();
    }
    let (a, b) = (puntos[0], puntos[puntos.len() - 1]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let norma = (dx * dx + dy * dy).sqrt();
    let (mut peor, mut dist_max) = (0usize, 0f64);
    for (i, p) in puntos.iter().enumerate().skip(1).take(puntos.len() - 2) {
        let d = if norma == 0.0 {
            ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt()
        } else {
            ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / norma
        };
        if d > dist_max {
            dist_max = d;
            peor = i;
        }
    }
    if dist_max <= epsilon {
        return vec![a, b];
    }
    let mut izq = simplifica_cadena(&puntos[..=peor], epsilon);
    let der = simplifica_cadena(&puntos[peor..], epsilon);
    izq.extend_from_slice(&der[1..]);
    izq
}

/// Simplifica un lazo cerrado: parte por el punto más lejano del
/// primero y simplifica ambas cadenas. Garantiza ≥3 puntos.
fn simplifica_lazo(lazo: &[[f64; 2]], epsilon: f64) -> Vec<[f64; 2]> {
    if lazo.len() <= 4 {
        return lazo.to_vec();
    }
    let origen = lazo[0];
    let (mut lejos, mut dmax) = (0usize, 0f64);
    for (i, p) in lazo.iter().enumerate() {
        let d = (p[0] - origen[0]).powi(2) + (p[1] - origen[1]).powi(2);
        if d > dmax {
            dmax = d;
            lejos = i;
        }
    }
    let cadena_a: Vec<[f64; 2]> = lazo[..=lejos].to_vec();
    let mut cadena_b: Vec<[f64; 2]> = lazo[lejos..].to_vec();
    cadena_b.push(origen);
    let mut salida = simplifica_cadena(&cadena_a, epsilon);
    let b = simplifica_cadena(&cadena_b, epsilon);
    salida.extend_from_slice(&b[1..b.len() - 1]);
    // Quita colineales/duplicados residuales sin bajar de 3 puntos.
    salida.dedup();
    if salida.len() < 3 {
        return lazo.to_vec();
    }
    salida
}

/// Imagen RGB8 → documento editable con fidelidad e inventario
/// medidos. Se abstiene con motivo si la geometría no es válida; la
/// pérdida (textura, gradiente, detalle fino) no abstiene: se mide
/// en PSNR/ΔE y se declara en el inventario.
pub fn imagen_a_documento(imagen: RgbFrame<'_>, config: ConfigImagen) -> Proposal<ResultadoImagen> {
    let (w, h) = (imagen.width, imagen.height);
    if w < 8 || h < 8 || imagen.rgb.len() != w * h * 3 || w > h * 8 {
        // w > 8h excede el rango de capa de la escena motion
        // (ancho ≤8 unidades de alto): abstención declarada, no
        // recorte silencioso del lienzo.
        return Proposal::abstain(
            Reason::new(
                "geometria_invalida",
                "la imagen debe ser ≥8×8 y traer RGB8 completo",
            ),
            vec![],
        );
    }
    let config = ConfigImagen {
        max_colores: config.max_colores.clamp(1, 32),
        area_minima_px: config.area_minima_px.max(1),
        epsilon_contorno_px: config.epsilon_contorno_px.clamp(0.0, 16.0),
        max_capas: config.max_capas.clamp(1, 255),
    };
    let n = w * h;
    let centroides = paleta_median_cut(imagen.rgb, config.max_colores);
    let labs: Vec<[f64; 3]> = centroides.iter().map(|c| lab(*c)).collect();
    // Asignación por ΔE al centroide más cercano (desempate: menor
    // índice, paleta ordenada por peso).
    let mut etiquetas = vec![0usize; n];
    let mut cuentas = vec![0usize; centroides.len()];
    let mut bordes = 0usize;
    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            let px = [
                imagen.rgb[p * 3],
                imagen.rgb[p * 3 + 1],
                imagen.rgb[p * 3 + 2],
            ];
            let lp = lab(px);
            let (mut mejor, mut dmin) = (0usize, f64::MAX);
            for (i, lc) in labs.iter().enumerate() {
                let d: f64 = (0..3).map(|k| (lp[k] - lc[k]).powi(2)).sum();
                if d < dmin {
                    dmin = d;
                    mejor = i;
                }
            }
            etiquetas[p] = mejor;
            cuentas[mejor] += 1;
            if x + 1 < w {
                let q = &imagen.rgb[(p + 1) * 3..][..3];
                let luma = |c: &[u8]| {
                    (0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64) / 255.0
                };
                if (luma(&imagen.rgb[p * 3..][..3]) - luma(q)).abs() > 0.18 {
                    bordes += 1;
                }
            }
        }
    }
    let mut paleta: Vec<ColorPaleta> = centroides
        .iter()
        .enumerate()
        .filter(|(i, _)| cuentas[*i] > 0)
        .map(|(i, c)| ColorPaleta {
            rgb: *c,
            peso: cuantiza(cuentas[i] as f64 / n as f64),
        })
        .collect();
    // Peso descendente: paleta[0] es el color dominante (fondo).
    paleta.sort_by(|a, b| b.peso.total_cmp(&a.peso).then(a.rgb.cmp(&b.rgb)));

    // Regiones conexas; las de área mínima se absorben: sus píxeles
    // no generan capa (los pinta el fondo o la capa vecina inferior)
    // y se cuentan como detalle no conservado.
    let mut regs = regiones(&etiquetas, w, h);
    // Si hay más regiones que capas, sube el área mínima efectiva
    // hasta caber (determinista, declarado en el inventario).
    let mut area_minima_efectiva = config.area_minima_px;
    loop {
        let grandes = regs
            .iter()
            .filter(|r| r.pixeles.len() >= area_minima_efectiva)
            .count();
        if grandes <= config.max_capas || area_minima_efectiva >= n {
            break;
        }
        area_minima_efectiva = (area_minima_efectiva * 2).min(n);
    }
    let mut absorbidos = 0usize;
    regs.retain(|r| {
        if r.pixeles.len() >= area_minima_efectiva {
            true
        } else {
            absorbidos += r.pixeles.len();
            false
        }
    });
    // Orden de pintado: área descendente (fondo y masas primero).
    regs.sort_by(|a, b| {
        b.pixeles
            .len()
            .cmp(&a.pixeles.len())
            .then(a.etiqueta.cmp(&b.etiqueta))
            .then(a.pixeles[0].cmp(&b.pixeles[0]))
    });

    let mut capas: Vec<CapaImagen> = Vec::with_capacity(regs.len() + 1);
    // Fondo: color dominante a lienzo completo; garantiza cobertura
    // donde la absorción o la simplificación dejen hueco.
    let dominante = paleta.first().map(|c| c.rgb).unwrap_or([0, 0, 0]);
    capas.push(CapaImagen {
        nombre: "fondo".into(),
        color_rgb: dominante,
        peso: 1.0,
        area_px: n,
        bbox_px: [0, 0, w, h],
        centroide: [0.5, 0.5],
        contorno: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        lazos_interiores: 0,
        transformacion: Transformacion::default(),
    });
    let mut puntos_totales = 0usize;
    let mut lazos_interiores_total = 0usize;
    for (i, region) in regs.iter().enumerate() {
        let lazos = lazos_borde(region, w, h);
        let Some(exterior) = lazos.first() else {
            continue;
        };
        lazos_interiores_total += lazos.len() - 1;
        // ε crece si el contorno supera el presupuesto por capa.
        let mut epsilon = config.epsilon_contorno_px;
        let mut contorno_px = simplifica_lazo(exterior, epsilon);
        while contorno_px.len() > 512 && epsilon < 64.0 {
            epsilon *= 2.0;
            contorno_px = simplifica_lazo(exterior, epsilon);
        }
        puntos_totales += contorno_px.len();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
        let (mut sx, mut sy) = (0f64, 0f64);
        for &p in &region.pixeles {
            let (x, y) = (p % w, p / w);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            sx += x as f64 + 0.5;
            sy += y as f64 + 0.5;
        }
        let area = region.pixeles.len();
        capas.push(CapaImagen {
            nombre: format!("capa_{:02}", i + 1),
            color_rgb: centroides[region.etiqueta],
            peso: cuantiza(area as f64 / n as f64),
            area_px: area,
            bbox_px: [min_x, min_y, max_x - min_x + 1, max_y - min_y + 1],
            centroide: [
                cuantiza(sx / area as f64 / w as f64),
                cuantiza(sy / area as f64 / h as f64),
            ],
            contorno: contorno_px
                .iter()
                .map(|p| [cuantiza(p[0] / w as f64), cuantiza(p[1] / h as f64)])
                .collect(),
            lazos_interiores: lazos.len() - 1,
            transformacion: Transformacion::default(),
        });
    }

    let documento = DocumentoImagen {
        version: 1,
        ancho: w,
        alto: h,
        paleta,
        capas,
    };
    // Fidelidad medida: render del documento contra el original.
    let render = documento.render_cuadro(1, 0).unwrap_or_default();
    let fidelidad = medir_fidelidad(imagen.rgb, &render);
    let densidad_bordes = bordes as f64 / n as f64;
    let inventario = Inventario {
        conserva: vec![
            format!(
                "paleta de {} colores con pesos (suma {:.3})",
                documento.paleta.len(),
                documento.paleta.iter().map(|c| c.peso).sum::<f64>()
            ),
            format!(
                "{} capas nombradas con silueta poligonal ({} puntos de contorno en total)",
                documento.capas.len(),
                puntos_totales
            ),
            format!(
                "orden de pintado por área y centroides medidos; densidad de bordes {:.3}",
                densidad_bordes
            ),
        ],
        transforma: vec![
            "textura y gradiente → color plano de paleta por región (bandas)".into(),
            format!(
                "borde píxel a píxel → polígono Douglas–Peucker ε={:.2}px",
                config.epsilon_contorno_px
            ),
            format!(
                "{} lazos interiores (huecos/islas) → cubiertos por capas superiores, no agujero vectorial",
                lazos_interiores_total
            ),
        ],
        abstiene: vec![
            format!(
                "detalle bajo {}px de área: {} píxeles absorbidos ({:.2}% del lienzo)",
                area_minima_efectiva,
                absorbidos,
                100.0 * absorbidos as f64 / n as f64
            ),
            "semántica: no reconoce objetos, personas ni texto; capas por color y conexión, no por significado".into(),
            "alfa y profundidad: la entrada RGB no los trae; no se inventan".into(),
        ],
    };
    let confianza = (fidelidad.psnr_db / 40.0).clamp(0.05, 0.98);
    Proposal::propose(
        ResultadoImagen {
            documento,
            fidelidad,
            inventario,
            pixeles_absorbidos: absorbidos,
            densidad_bordes,
        },
        confianza,
        vec![
            Reason::measured(
                "fidelidad_psnr",
                format!(
                    "PSNR {:.2} dB, ΔE medio {:.2}",
                    fidelidad.psnr_db, fidelidad.delta_e_medio
                ),
                fidelidad.psnr_db,
            ),
            Reason::measured(
                "capas",
                "capas segmentadas por color y conexión",
                regs.len() as f64,
            ),
            Reason::measured(
                "absorbidos",
                "píxeles bajo el área mínima",
                absorbidos as f64,
            ),
        ],
    )
}

/// PSNR y ΔE CIE76 entre dos RGB8 del mismo tamaño.
pub fn medir_fidelidad(original: &[u8], render: &[u8]) -> Fidelidad {
    let n = original.len().min(render.len());
    if n == 0 || !n.is_multiple_of(3) {
        return Fidelidad {
            psnr_db: 0.0,
            delta_e_medio: f64::INFINITY,
            delta_e_p95: f64::INFINITY,
            mae: 255.0,
        };
    }
    let (mut mse, mut mae) = (0f64, 0f64);
    let mut des: Vec<f64> = Vec::with_capacity(n / 3);
    for i in (0..n).step_by(3) {
        let a = [original[i], original[i + 1], original[i + 2]];
        let b = [render[i], render[i + 1], render[i + 2]];
        for k in 0..3 {
            let d = a[k] as f64 - b[k] as f64;
            mse += d * d;
            mae += d.abs();
        }
        des.push(delta_e(a, b));
    }
    mse /= n as f64;
    mae /= n as f64;
    let psnr_db = if mse == 0.0 {
        99.0
    } else {
        (10.0 * (255.0f64.powi(2) / mse).log10()).min(99.0)
    };
    des.sort_by(|a, b| a.total_cmp(b));
    let p95 = des[((des.len() as f64 * 0.95) as usize).min(des.len() - 1)];
    Fidelidad {
        psnr_db,
        delta_e_medio: des.iter().sum::<f64>() / des.len() as f64,
        delta_e_p95: p95,
        mae,
    }
}

fn hex_rgb(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn desde_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

impl DocumentoImagen {
    /// Texto declarativo canónico tipo código: una línea por capa,
    /// campos nombrados, flotantes a 6 decimales. Es el formato de
    /// intercambio editable y la entrada del digest.
    pub fn a_codigo(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "documento_imagen v{} lienzo={}x{}\n",
            self.version, self.ancho, self.alto
        ));
        let paleta: Vec<String> = self
            .paleta
            .iter()
            .map(|c| format!("{}:{:.6}", hex_rgb(c.rgb), c.peso))
            .collect();
        s.push_str(&format!("paleta {}\n", paleta.join(",")));
        for capa in &self.capas {
            let t = &capa.transformacion;
            let contorno: Vec<String> = capa
                .contorno
                .iter()
                .map(|p| format!("({:.6},{:.6})", p[0], p[1]))
                .collect();
            s.push_str(&format!(
                "capa {} color={} peso={:.6} area={} bbox={},{},{},{} centroide={:.6},{:.6} lazos={} dx={:.6} dy={:.6} escala={:.6} rotacion={:.6} opacidad={:.6} contorno={}\n",
                capa.nombre,
                hex_rgb(capa.color_rgb),
                capa.peso,
                capa.area_px,
                capa.bbox_px[0],
                capa.bbox_px[1],
                capa.bbox_px[2],
                capa.bbox_px[3],
                capa.centroide[0],
                capa.centroide[1],
                capa.lazos_interiores,
                t.dx,
                t.dy,
                t.escala,
                t.rotacion_grados,
                t.opacidad,
                contorno.join(";")
            ));
        }
        s
    }

    /// Inversa exacta de [`DocumentoImagen::a_codigo`]: el documento
    /// recuperado produce el mismo texto y el mismo digest.
    pub fn desde_codigo(texto: &str) -> Result<Self, String> {
        let mut lineas = texto.lines();
        let cabecera = lineas.next().ok_or("documento vacio")?;
        let mut partes = cabecera.split_whitespace();
        if partes.next() != Some("documento_imagen") {
            return Err("cabecera documento_imagen ausente".into());
        }
        let version: u32 = partes
            .next()
            .and_then(|v| v.strip_prefix('v'))
            .and_then(|v| v.parse().ok())
            .ok_or("version invalida")?;
        if version != 1 {
            return Err(format!("version {version} no soportada"));
        }
        let lienzo = partes
            .next()
            .and_then(|v| v.strip_prefix("lienzo="))
            .ok_or("lienzo ausente")?;
        let (ancho, alto) = lienzo
            .split_once('x')
            .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
            .ok_or("lienzo invalido")?;
        let linea_paleta = lineas.next().ok_or("paleta ausente")?;
        let paleta_txt = linea_paleta
            .strip_prefix("paleta ")
            .ok_or("linea paleta invalida")?;
        let mut paleta = Vec::new();
        if !paleta_txt.is_empty() {
            for entrada in paleta_txt.split(',') {
                let (color, peso) = entrada.split_once(':').ok_or("entrada paleta invalida")?;
                paleta.push(ColorPaleta {
                    rgb: desde_hex(color).ok_or("color paleta invalido")?,
                    peso: peso.parse().map_err(|_| "peso paleta invalido")?,
                });
            }
        }
        let mut capas = Vec::new();
        for linea in lineas {
            if linea.trim().is_empty() {
                continue;
            }
            capas.push(parsea_capa(linea)?);
        }
        let documento = Self {
            version,
            ancho,
            alto,
            paleta,
            capas,
        };
        documento.validar()?;
        Ok(documento)
    }

    /// Invariantes del documento editable (nombres únicos y seguros
    /// para el formato código, contornos ≥3, rangos finitos).
    pub fn validar(&self) -> Result<(), String> {
        if self.ancho < 8 || self.alto < 8 || self.capas.is_empty() || self.capas.len() > 256 {
            return Err("lienzo o numero de capas fuera de rango".into());
        }
        let mut nombres = BTreeSet::new();
        for capa in &self.capas {
            if capa.nombre.is_empty()
                || !capa
                    .nombre
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                || !nombres.insert(&capa.nombre)
            {
                return Err(format!(
                    "nombre de capa invalido o duplicado: {}",
                    capa.nombre
                ));
            }
            if capa.contorno.len() < 3
                || capa
                    .contorno
                    .iter()
                    .flatten()
                    .any(|v| !v.is_finite() || !(-0.5..=1.5).contains(v))
            {
                return Err(format!("contorno invalido en {}", capa.nombre));
            }
            let t = &capa.transformacion;
            if ![t.dx, t.dy, t.escala, t.rotacion_grados, t.opacidad]
                .iter()
                .all(|v| v.is_finite())
                || !(0.01..=16.0).contains(&t.escala)
                || !(0.0..=1.0).contains(&t.opacidad)
            {
                return Err(format!("transformacion invalida en {}", capa.nombre));
            }
        }
        Ok(())
    }

    /// Digest FNV-1a de 64 bits del texto canónico, en hex. Dos
    /// documentos con el mismo digest son el mismo código.
    pub fn digest(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.a_codigo().bytes() {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    /// Convierte el documento a la escena del motor motion-graphics:
    /// cada capa es un `Path` (silueta) con `Solid` en luz lineal,
    /// centrada en su bbox con la transformación aplicada. Con
    /// `entrada`, las capas aparecen escalonadas (opacidad y
    /// desplazamiento) en tiempo de escena; sin ella, el cuadro es
    /// la imagen reconstruida en cualquier fotograma.
    pub fn a_escena(&self, duracion_frames: u64, entrada: Option<EntradaCapas>) -> Scene {
        let (w, h) = (self.ancho as f64, self.alto as f64);
        let aspecto = w / h;
        let mut capas = Vec::with_capacity(self.capas.len());
        for (i, capa) in self.capas.iter().enumerate() {
            let [bx, by, bw, bh] = capa.bbox_px.map(|v| v as f64);
            // Centro y tamaño en unidades de alto de lienzo (contrato
            // motion): x crece desde el centro, y hacia abajo.
            let cx = ((bx + bw / 2.0) / w - 0.5) * aspecto + capa.transformacion.dx * aspecto;
            let cy = (by + bh / 2.0) / h - 0.5 + capa.transformacion.dy;
            let ancho_u = (bw / h) * capa.transformacion.escala;
            let alto_u = (bh / h) * capa.transformacion.escala;
            // Contorno normalizado al bbox de la capa: -0.5..=0.5.
            let puntos: Vec<[f32; 2]> = capa
                .contorno
                .iter()
                .map(|p| {
                    [
                        (((p[0] * w - bx) / bw) - 0.5).clamp(-0.5, 0.5) as f32,
                        (((p[1] * h - by) / bh) - 0.5).clamp(-0.5, 0.5) as f32,
                    ]
                })
                .collect();
            let opacidad = capa.transformacion.opacidad as f32;
            let (x, op) = match entrada {
                Some(e) if i > 0 => {
                    let inicio = (i as u64 - 1) * e.paso_frames;
                    let fin = inicio + e.duracion_frames.max(1);
                    let k = |frame: u64, value: f32| Key {
                        frame,
                        value,
                        bezier: [0.25, 0.1, 0.25, 1.0],
                    };
                    // Claves estrictamente crecientes (contrato
                    // Scalar): sin duplicar el fotograma 0 cuando la
                    // capa entra desde el principio.
                    let mut claves_x = vec![k(0, cx as f32 + e.desplazamiento)];
                    let mut claves_op = vec![k(0, 0.0)];
                    if inicio > 0 {
                        claves_x.push(k(inicio, cx as f32 + e.desplazamiento));
                        claves_op.push(k(inicio, 0.0));
                    }
                    claves_x.push(k(fin, cx as f32));
                    claves_op.push(k(fin, opacidad));
                    (Scalar::Animated(claves_x), Scalar::Animated(claves_op))
                }
                _ => (Scalar::Constant(cx as f32), Scalar::Constant(opacidad)),
            };
            capas.push(Layer {
                id: capa.nombre.clone(),
                start: 0,
                end: duracion_frames.max(1),
                shape: Shape::Path {
                    contours: vec![puntos],
                },
                paint: Paint::Solid {
                    rgb: capa.color_rgb.map(|c| srgb_a_lineal(c as f32 / 255.0)),
                },
                x,
                y: Scalar::Constant(cy as f32),
                width: Scalar::Constant(ancho_u as f32),
                height: Scalar::Constant(alto_u as f32),
                rotation: Scalar::Constant(capa.transformacion.rotacion_grados as f32),
                opacity: op,
                blend: Blend::Normal,
            });
        }
        Scene {
            layers: capas,
            shutter: 0.0,
            temporal_samples: 0,
            ..Default::default()
        }
    }

    /// Render de un fotograma a RGB8 sRGB al tamaño del lienzo,
    /// reutilizando la rasterización motion-graphics.
    pub fn render_cuadro(&self, duracion_frames: u64, frame: u64) -> Result<Vec<u8>, String> {
        self.validar()?;
        let escena = self.a_escena(duracion_frames, None);
        let fondo = self
            .paleta
            .first()
            .map(|c| c.rgb.map(|v| srgb_a_lineal(v as f32 / 255.0)))
            .unwrap_or([0.0; 3]);
        escena.render_rgb(self.ancho, self.alto, frame, fondo)
    }

    /// Secuencia/video por fotograma en tiempo propio τ(t): cada
    /// fotograma de salida `t` muestrea la escena animada (entrada
    /// escalonada de capas) en `τ(t)`, redondeado al fotograma de
    /// escena. Congelado (τ constante) y aceleración son exactos en
    /// los nudos del mapa.
    pub fn render_secuencia(
        &self,
        frames_salida: u64,
        tau: &MapaTau,
        entrada: EntradaCapas,
    ) -> Result<Vec<Vec<u8>>, String> {
        self.validar()?;
        if frames_salida == 0 || frames_salida > 600 {
            return Err("frames_salida fuera de 1..=600".into());
        }
        let duracion_escena = tau.tau_maximo().ceil() as u64 + 1;
        let escena = self.a_escena(duracion_escena, Some(entrada));
        let fondo = self
            .paleta
            .first()
            .map(|c| c.rgb.map(|v| srgb_a_lineal(v as f32 / 255.0)))
            .unwrap_or([0.0; 3]);
        let mut salida = Vec::with_capacity(frames_salida as usize);
        for t in 0..frames_salida {
            let frame_escena = tau.evaluar(t as f64).round().max(0.0) as u64;
            salida.push(escena.render_rgb(
                self.ancho,
                self.alto,
                frame_escena.min(duracion_escena - 1),
                fondo,
            )?);
        }
        Ok(salida)
    }
}

fn parsea_capa(linea: &str) -> Result<CapaImagen, String> {
    let mut tokens = linea.split_whitespace();
    if tokens.next() != Some("capa") {
        return Err(format!("linea de capa invalida: {linea}"));
    }
    let nombre = tokens.next().ok_or("capa sin nombre")?.to_string();
    let mut campos: BTreeMap<&str, &str> = BTreeMap::new();
    for token in tokens {
        let (clave, valor) = token.split_once('=').ok_or("campo sin =")?;
        campos.insert(clave, valor);
    }
    let campo = |clave: &str| campos.get(clave).copied().ok_or(format!("falta {clave}"));
    let numero = |clave: &str| -> Result<f64, String> {
        campo(clave)?
            .parse()
            .map_err(|_| format!("{clave} invalido"))
    };
    let bbox_txt: Vec<usize> = campo("bbox")?
        .split(',')
        .map(|v| v.parse().map_err(|_| "bbox invalido".to_string()))
        .collect::<Result<_, _>>()?;
    if bbox_txt.len() != 4 {
        return Err("bbox debe tener 4 valores".into());
    }
    let centroide_txt: Vec<f64> = campo("centroide")?
        .split(',')
        .map(|v| v.parse().map_err(|_| "centroide invalido".to_string()))
        .collect::<Result<_, _>>()?;
    if centroide_txt.len() != 2 {
        return Err("centroide debe tener 2 valores".into());
    }
    let mut contorno = Vec::new();
    for punto in campo("contorno")?.split(';') {
        let punto = punto
            .strip_prefix('(')
            .and_then(|p| p.strip_suffix(')'))
            .ok_or("punto de contorno invalido")?;
        let (x, y) = punto.split_once(',').ok_or("punto de contorno invalido")?;
        contorno.push([
            x.parse().map_err(|_| "contorno x invalido")?,
            y.parse().map_err(|_| "contorno y invalido")?,
        ]);
    }
    Ok(CapaImagen {
        nombre,
        color_rgb: desde_hex(campo("color")?).ok_or("color invalido")?,
        peso: numero("peso")?,
        area_px: campo("area")?.parse().map_err(|_| "area invalida")?,
        bbox_px: [bbox_txt[0], bbox_txt[1], bbox_txt[2], bbox_txt[3]],
        centroide: [centroide_txt[0], centroide_txt[1]],
        contorno,
        lazos_interiores: campo("lazos")?.parse().map_err(|_| "lazos invalido")?,
        transformacion: Transformacion {
            dx: numero("dx")?,
            dy: numero("dy")?,
            escala: numero("escala")?,
            rotacion_grados: numero("rotacion")?,
            opacidad: numero("opacidad")?,
        },
    })
}

/// Entrada escalonada de capas para la secuencia: cada capa (salvo el
/// fondo) entra `paso_frames` después de la anterior, durante
/// `duracion_frames`, desde `desplazamiento` en unidades de alto.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntradaCapas {
    pub paso_frames: u64,
    pub duracion_frames: u64,
    pub desplazamiento: f32,
}

impl Default for EntradaCapas {
    fn default() -> Self {
        Self {
            paso_frames: 4,
            duracion_frames: 12,
            desplazamiento: -0.08,
        }
    }
}

/// τ(t): mapa de tiempo propio lineal a trozos sobre fotogramas.
/// Nudos (t, τ) con t estrictamente creciente; τ puede congelarse
/// (tramo plano) o acelerar; fuera del dominio se satura al extremo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapaTau {
    pub nudos: Vec<(f64, f64)>,
}

impl MapaTau {
    pub fn identidad(frames: u64) -> Self {
        Self {
            nudos: vec![(0.0, 0.0), (frames.max(1) as f64, frames.max(1) as f64)],
        }
    }

    pub fn nuevo(nudos: Vec<(f64, f64)>) -> Result<Self, String> {
        if nudos.len() < 2
            || nudos
                .iter()
                .any(|(t, tau)| !t.is_finite() || !tau.is_finite() || *tau < 0.0)
            || nudos.windows(2).any(|p| p[1].0 <= p[0].0)
        {
            return Err("nudos tau invalidos: t creciente, tau finito >= 0".into());
        }
        Ok(Self { nudos })
    }

    pub fn evaluar(&self, t: f64) -> f64 {
        let nudos = &self.nudos;
        if t <= nudos[0].0 {
            return nudos[0].1;
        }
        for par in nudos.windows(2) {
            let ((t0, tau0), (t1, tau1)) = (par[0], par[1]);
            if t <= t1 {
                return tau0 + (tau1 - tau0) * (t - t0) / (t1 - t0);
            }
        }
        nudos[nudos.len() - 1].1
    }

    pub fn tau_maximo(&self) -> f64 {
        self.nudos.iter().map(|n| n.1).fold(0.0, f64::max)
    }
}

/// Operación de edición sobre el documento (journal).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum OpDocumento {
    Mover {
        capa: String,
        dx: f64,
        dy: f64,
    },
    Escalar {
        capa: String,
        escala: f64,
    },
    Rotar {
        capa: String,
        grados: f64,
    },
    Opacidad {
        capa: String,
        opacidad: f64,
    },
    Recolorear {
        capa: String,
        color_rgb: [u8; 3],
    },
    Renombrar {
        capa: String,
        nuevo_nombre: String,
    },
    /// Mueve la capa al índice dado del orden de pintado.
    Reordenar {
        capa: String,
        indice: usize,
    },
}

/// Entrada del journal: operación con digest antes/después. El undo
/// restaura la instantánea previa exacta (documento acotado a 256
/// capas; la instantánea es la inversa exacta, sin deriva flotante).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntradaDiario {
    pub op: OpDocumento,
    pub digest_antes: String,
    pub digest_despues: String,
}

/// Journal del documento con undo/redo exactos por digest.
#[derive(Clone, Debug)]
pub struct DiarioDocumento {
    pub documento: DocumentoImagen,
    pub entradas: Vec<EntradaDiario>,
    deshechas: Vec<(EntradaDiario, DocumentoImagen)>,
    instantaneas: Vec<DocumentoImagen>,
}

impl DiarioDocumento {
    pub fn nuevo(documento: DocumentoImagen) -> Self {
        Self {
            documento,
            entradas: Vec::new(),
            deshechas: Vec::new(),
            instantaneas: Vec::new(),
        }
    }

    /// Aplica una operación validando el documento resultante; si
    /// falla, el documento y el journal quedan intactos.
    pub fn aplicar(&mut self, op: OpDocumento) -> Result<String, String> {
        let mut siguiente = self.documento.clone();
        let nombre_capa = match &op {
            OpDocumento::Mover { capa, .. }
            | OpDocumento::Escalar { capa, .. }
            | OpDocumento::Rotar { capa, .. }
            | OpDocumento::Opacidad { capa, .. }
            | OpDocumento::Recolorear { capa, .. }
            | OpDocumento::Renombrar { capa, .. }
            | OpDocumento::Reordenar { capa, .. } => capa.clone(),
        };
        let idx = siguiente
            .capas
            .iter()
            .position(|c| c.nombre == nombre_capa)
            .ok_or(format!("capa no encontrada: {nombre_capa}"))?;
        match &op {
            OpDocumento::Mover { dx, dy, .. } => {
                siguiente.capas[idx].transformacion.dx = cuantiza(*dx);
                siguiente.capas[idx].transformacion.dy = cuantiza(*dy);
            }
            OpDocumento::Escalar { escala, .. } => {
                siguiente.capas[idx].transformacion.escala = cuantiza(*escala);
            }
            OpDocumento::Rotar { grados, .. } => {
                siguiente.capas[idx].transformacion.rotacion_grados = cuantiza(*grados);
            }
            OpDocumento::Opacidad { opacidad, .. } => {
                siguiente.capas[idx].transformacion.opacidad = cuantiza(*opacidad);
            }
            OpDocumento::Recolorear { color_rgb, .. } => {
                siguiente.capas[idx].color_rgb = *color_rgb;
            }
            OpDocumento::Renombrar { nuevo_nombre, .. } => {
                siguiente.capas[idx].nombre = nuevo_nombre.clone();
            }
            OpDocumento::Reordenar { indice, .. } => {
                if *indice >= siguiente.capas.len() {
                    return Err("indice de reorden fuera de rango".into());
                }
                let capa = siguiente.capas.remove(idx);
                siguiente.capas.insert(*indice, capa);
            }
        }
        siguiente.validar()?;
        let entrada = EntradaDiario {
            op,
            digest_antes: self.documento.digest(),
            digest_despues: siguiente.digest(),
        };
        self.instantaneas.push(self.documento.clone());
        self.documento = siguiente;
        self.entradas.push(entrada);
        self.deshechas.clear();
        Ok(self.documento.digest())
    }

    /// Deshace la última operación restaurando el digest exacto.
    pub fn deshacer(&mut self) -> Option<String> {
        let entrada = self.entradas.pop()?;
        let previa = self.instantaneas.pop()?;
        debug_assert_eq!(previa.digest(), entrada.digest_antes);
        let actual = std::mem::replace(&mut self.documento, previa);
        self.deshechas.push((entrada, actual));
        Some(self.documento.digest())
    }

    /// Rehace la última operación deshecha, digest exacto.
    pub fn rehacer(&mut self) -> Option<String> {
        let (entrada, siguiente) = self.deshechas.pop()?;
        debug_assert_eq!(siguiente.digest(), entrada.digest_despues);
        self.instantaneas.push(self.documento.clone());
        self.documento = siguiente;
        self.entradas.push(entrada);
        Some(self.documento.digest())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Imagen sintética plana: fondo, rectángulo y círculo.
    fn sintetica() -> (usize, usize, Vec<u8>) {
        let (w, h) = (96usize, 72usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let color = if (x as i32 - 68).pow(2) + (y as i32 - 36).pow(2) <= 16 * 16 {
                    [220, 40, 40]
                } else if (10..42).contains(&x) && (14..54).contains(&y) {
                    [30, 160, 90]
                } else {
                    [24, 32, 72]
                };
                rgb[(y * w + x) * 3..][..3].copy_from_slice(&color);
            }
        }
        (w, h, rgb)
    }

    fn analiza(w: usize, h: usize, rgb: &[u8]) -> ResultadoImagen {
        imagen_a_documento(
            RgbFrame {
                width: w,
                height: h,
                rgb,
            },
            ConfigImagen::default(),
        )
        .payload
        .expect("propuesta")
    }

    #[test]
    fn imagen_plana_capas_paleta_y_fidelidad_alta() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        // Fondo + 3 regiones (fondo segmentado, rectángulo, círculo).
        assert!(
            r.documento.capas.len() >= 4,
            "{:?}",
            r.documento.capas.len()
        );
        assert_eq!(r.documento.capas[0].nombre, "fondo");
        assert_eq!(r.documento.paleta.len(), 3);
        let suma: f64 = r.documento.paleta.iter().map(|c| c.peso).sum();
        assert!((suma - 1.0).abs() < 0.01, "pesos suman {suma}");
        // Colores planos exactos: solo el borde del círculo pierde.
        assert!(r.fidelidad.psnr_db > 28.0, "PSNR {}", r.fidelidad.psnr_db);
        assert!(
            r.fidelidad.delta_e_medio < 1.5,
            "ΔE {}",
            r.fidelidad.delta_e_medio
        );
        assert_eq!(r.pixeles_absorbidos, 0);
        assert!(!r.inventario.abstiene.is_empty());
        // Contornos simplificados: el rectángulo es un cuadrilátero.
        let rect = r
            .documento
            .capas
            .iter()
            .find(|c| c.color_rgb == [30, 160, 90])
            .expect("capa rectangulo");
        assert_eq!(rect.contorno.len(), 4, "{:?}", rect.contorno);
        assert_eq!(rect.bbox_px, [10, 14, 32, 40]);
        // Determinista: misma imagen, mismo documento y digest.
        let r2 = analiza(w, h, &rgb);
        assert_eq!(r.documento, r2.documento);
        assert_eq!(r.documento.digest(), r2.documento.digest());
    }

    #[test]
    fn codigo_ida_y_vuelta_exacta_y_digest() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        let codigo = r.documento.a_codigo();
        assert!(codigo.starts_with("documento_imagen v1 lienzo=96x72\npaleta "));
        assert!(codigo.contains("capa fondo color="));
        let recuperado = DocumentoImagen::desde_codigo(&codigo).unwrap();
        assert_eq!(recuperado, r.documento);
        assert_eq!(recuperado.a_codigo(), codigo);
        assert_eq!(recuperado.digest(), r.documento.digest());
        // Serde también ida y vuelta.
        let json = serde_json::to_string(&r.documento).unwrap();
        let de_json: DocumentoImagen = serde_json::from_str(&json).unwrap();
        assert_eq!(de_json.digest(), r.documento.digest());
        // Código corrupto se rechaza, no se adivina.
        assert!(
            DocumentoImagen::desde_codigo("documento_imagen v9 lienzo=96x72\npaleta \n").is_err()
        );
        assert!(DocumentoImagen::desde_codigo("hola").is_err());
    }

    #[test]
    fn journal_undo_redo_exactos_y_rechazo_atomico() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        let mut diario = DiarioDocumento::nuevo(r.documento);
        let d0 = diario.documento.digest();
        let capa = diario.documento.capas[1].nombre.clone();
        let d1 = diario
            .aplicar(OpDocumento::Mover {
                capa: capa.clone(),
                dx: 0.1,
                dy: -0.05,
            })
            .unwrap();
        assert_ne!(d0, d1);
        assert_eq!(diario.entradas[0].digest_antes, d0);
        assert_eq!(diario.entradas[0].digest_despues, d1);
        let d2 = diario
            .aplicar(OpDocumento::Recolorear {
                capa: capa.clone(),
                color_rgb: [255, 200, 0],
            })
            .unwrap();
        // Operación inválida: ni documento ni journal se mueven.
        assert!(
            diario
                .aplicar(OpDocumento::Opacidad {
                    capa: capa.clone(),
                    opacidad: 2.0,
                })
                .is_err()
        );
        assert_eq!(diario.documento.digest(), d2);
        assert_eq!(diario.entradas.len(), 2);
        assert!(
            diario
                .aplicar(OpDocumento::Mover {
                    capa: "no_existe".into(),
                    dx: 0.0,
                    dy: 0.0,
                })
                .is_err()
        );
        // Undo/redo exactos por digest.
        assert_eq!(diario.deshacer().as_deref(), Some(d1.as_str()));
        assert_eq!(diario.deshacer().as_deref(), Some(d0.as_str()));
        assert_eq!(diario.deshacer(), None);
        assert_eq!(diario.rehacer().as_deref(), Some(d1.as_str()));
        assert_eq!(diario.rehacer().as_deref(), Some(d2.as_str()));
        // Editar tras deshacer limpia el redo.
        diario.deshacer();
        diario
            .aplicar(OpDocumento::Rotar { capa, grados: 15.0 })
            .unwrap();
        assert_eq!(diario.rehacer(), None);
    }

    #[test]
    fn edicion_mueve_la_capa_en_el_render() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        let antes = r.documento.render_cuadro(1, 0).unwrap();
        let circulo = r
            .documento
            .capas
            .iter()
            .find(|c| c.color_rgb == [220, 40, 40])
            .unwrap()
            .nombre
            .clone();
        let mut diario = DiarioDocumento::nuevo(r.documento);
        diario
            .aplicar(OpDocumento::Mover {
                capa: circulo,
                dx: -0.25,
                dy: 0.0,
            })
            .unwrap();
        let despues = diario.documento.render_cuadro(1, 0).unwrap();
        // El centro original del círculo ya no es rojo; el nuevo sí.
        let px = |img: &[u8], x: usize, y: usize| img[(y * w + x) * 3];
        assert!(px(&antes, 68, 36) > 200);
        assert!(px(&despues, 68, 36) < 100);
        assert!(px(&despues, 68 - 24, 36) > 200);
    }

    #[test]
    fn secuencia_en_tau_con_congelado_y_entrada() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        // τ: avanza 0→20 en t 0→20, congela 20→30, acelera a 60 en 40.
        let tau =
            MapaTau::nuevo(vec![(0.0, 0.0), (20.0, 20.0), (30.0, 20.0), (40.0, 60.0)]).unwrap();
        assert_eq!(tau.evaluar(0.0), 0.0);
        assert_eq!(tau.evaluar(25.0), 20.0);
        assert_eq!(tau.evaluar(35.0), 40.0);
        assert_eq!(tau.evaluar(100.0), 60.0);
        assert!(MapaTau::nuevo(vec![(0.0, 0.0), (0.0, 1.0)]).is_err());
        let secuencia = r
            .documento
            .render_secuencia(41, &tau, EntradaCapas::default())
            .unwrap();
        assert_eq!(secuencia.len(), 41);
        assert!(secuencia.iter().all(|f| f.len() == w * h * 3));
        // Congelado τ: fotogramas de salida 20 y 30 idénticos.
        assert_eq!(secuencia[20], secuencia[30]);
        // La entrada escalonada cambia el cuadro entre t=0 y el final,
        // y el final coincide con el render estático del documento.
        assert_ne!(secuencia[0], secuencia[40]);
        let estatico = r.documento.render_cuadro(1, 0).unwrap();
        let fidelidad_final = medir_fidelidad(&estatico, &secuencia[40]);
        assert!(
            fidelidad_final.psnr_db > 40.0,
            "{}",
            fidelidad_final.psnr_db
        );
    }

    #[test]
    fn gradiente_fidelidad_medida_e_inventario() {
        let (w, h) = (128usize, 96usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let base = (y * w + x) * 3;
                rgb[base] = (x * 255 / (w - 1)) as u8;
                rgb[base + 1] = (y * 255 / (h - 1)) as u8;
                rgb[base + 2] = 128;
            }
        }
        let r = analiza(w, h, &rgb);
        assert!(r.documento.capas.len() <= 161);
        assert!(r.documento.paleta.len() <= 12);
        // Gradiente a bandas: pérdida real pero acotada y declarada.
        assert!(r.fidelidad.psnr_db > 15.0, "PSNR {}", r.fidelidad.psnr_db);
        assert!(r.fidelidad.delta_e_medio > 0.5);
        assert!(r.inventario.transforma.iter().any(|s| s.contains("bandas")));
        assert!(
            r.inventario
                .abstiene
                .iter()
                .any(|s| s.contains("semántica"))
        );
    }

    #[test]
    fn uniforme_una_capa_e_invalida_abstiene() {
        let (w, h) = (32usize, 32usize);
        let rgb = [200u8, 30, 30].repeat(w * h);
        let r = analiza(w, h, &rgb);
        assert_eq!(r.documento.paleta.len(), 1);
        assert_eq!(r.fidelidad.psnr_db, 99.0);
        assert_eq!(r.fidelidad.delta_e_medio, 0.0);
        // Geometría inválida: abstención con motivo, sin payload.
        let mala = imagen_a_documento(
            RgbFrame {
                width: 4,
                height: 4,
                rgb: &[0u8; 48],
            },
            ConfigImagen::default(),
        );
        assert!(mala.payload.is_none());
        let corta = imagen_a_documento(
            RgbFrame {
                width: 32,
                height: 32,
                rgb: &[0u8; 10],
            },
            ConfigImagen::default(),
        );
        assert!(corta.payload.is_none());
    }

    #[test]
    fn detalle_fino_absorbido_y_contado() {
        let (w, h, mut rgb) = sintetica();
        // Un punto blanco de 2×2 (< área mínima 24): se absorbe.
        for y in 4..6 {
            for x in 4..6 {
                rgb[(y * w + x) * 3..][..3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let r = analiza(w, h, &rgb);
        assert_eq!(r.pixeles_absorbidos, 4);
        assert!(
            r.inventario
                .abstiene
                .iter()
                .any(|s| s.contains("4 píxeles absorbidos"))
        );
    }
    /// Medición reproducible para el parte (no aserta umbrales
    /// nuevos): `cargo test -p douno-edit-analysis medicion -- --ignored --nocapture`
    #[test]
    #[ignore = "medicion para el parte, se corre dirigida"]
    fn medicion_para_el_parte() {
        let (w, h, rgb) = sintetica();
        let r = analiza(w, h, &rgb);
        println!(
            "plana {}x{}: capas={} paleta={} PSNR={:.2}dB dE={:.3} dE95={:.3} MAE={:.3} absorbidos={}",
            w,
            h,
            r.documento.capas.len(),
            r.documento.paleta.len(),
            r.fidelidad.psnr_db,
            r.fidelidad.delta_e_medio,
            r.fidelidad.delta_e_p95,
            r.fidelidad.mae,
            r.pixeles_absorbidos
        );
        // Gradiente 2D.
        let (w, h) = (128usize, 96usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let b = (y * w + x) * 3;
                rgb[b] = (x * 255 / (w - 1)) as u8;
                rgb[b + 1] = (y * 255 / (h - 1)) as u8;
                rgb[b + 2] = 128;
            }
        }
        let r = analiza(w, h, &rgb);
        println!(
            "gradiente {}x{}: capas={} paleta={} PSNR={:.2}dB dE={:.3} dE95={:.3} MAE={:.3} absorbidos={}",
            w,
            h,
            r.documento.capas.len(),
            r.documento.paleta.len(),
            r.fidelidad.psnr_db,
            r.fidelidad.delta_e_medio,
            r.fidelidad.delta_e_p95,
            r.fidelidad.mae,
            r.pixeles_absorbidos
        );
        // Textura determinista tipo foto: senos entrelazados.
        let (w, h) = (160usize, 120usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let b = (y * w + x) * 3;
                let v = |a: f64| (127.5 + 127.5 * a.sin()) as u8;
                rgb[b] = v(x as f64 * 0.11 + y as f64 * 0.05);
                rgb[b + 1] = v(y as f64 * 0.09 - x as f64 * 0.03);
                rgb[b + 2] = v((x + y) as f64 * 0.06);
            }
        }
        let r = analiza(w, h, &rgb);
        println!(
            "textura {}x{}: capas={} paleta={} PSNR={:.2}dB dE={:.3} dE95={:.3} MAE={:.3} absorbidos={} codigo={}bytes digest={}",
            w,
            h,
            r.documento.capas.len(),
            r.documento.paleta.len(),
            r.fidelidad.psnr_db,
            r.fidelidad.delta_e_medio,
            r.fidelidad.delta_e_p95,
            r.fidelidad.mae,
            r.pixeles_absorbidos,
            r.documento.a_codigo().len(),
            r.documento.digest()
        );
    }
}
