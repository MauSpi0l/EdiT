//! Foto → geometría y Gaussian Splatting, determinista y sin IA.
//!
//! Dos capacidades componibles, ambas con parámetros reversibles:
//!
//! 1. **Foto → malla extruida editable.** La silueta se estima contra el
//!    color de fondo mediano del borde (con relleno de huecos por flood
//!    fill desde el borde); la profundidad combina la transformada de
//!    distancia de la silueta (cúpula) con relajación guiada por gradientes
//!    de luminancia (shape-from-shading declarado: más luminoso = más
//!    cerca, con peso configurable). La malla es una rejilla extruida con
//!    cara frontal, trasera y paredes laterales: vértices, colores e
//!    índices editables con historial deshacer/rehacer exacto.
//! 2. **Gaussian Splatting.** Cada splat lleva posición, covarianza 3×3
//!    simétrica definida positiva (Σ = R·diag(s²)·Rᵀ desde escala y
//!    cuaternión), color y opacidad. La proyección usa el jacobiano de la
//!    cámara pinhole (Σ₂ = J·W·Σ·Wᵀ·Jᵀ + 0.3·I, como en 3DGS) y el render
//!    compone alfa de atrás hacia adelante ordenando por profundidad con
//!    desempate determinista por índice. Las ediciones (mover, escalar,
//!    color, opacidad, añadir, eliminar) devuelven su inversa exacta.
//!
//! Sin modelos ni red: mismas entradas → misma malla, mismos splats y
//! mismo render, bit a bit en la ruta escalar. Cuando la foto no permite
//! una silueta honesta se abstiene con código nombrado, nunca inventa
//! geometría.

use crate::geometria::Cuaternion;
use sha2::{Digest, Sha256};

/// Abstención nombrada: el módulo prefiere no producir geometría antes que
/// producir una falsa en silencio.
#[derive(Clone, Debug, PartialEq)]
pub struct AbstencionFoto3d {
    pub codigo: &'static str,
    pub motivo: String,
}

fn abst(codigo: &'static str, motivo: impl Into<String>) -> AbstencionFoto3d {
    AbstencionFoto3d {
        codigo,
        motivo: motivo.into(),
    }
}

/// Foto RGB8 en memoria (la decodificación vive en los códecs; aquí solo
/// entra el píxel ya decodificado).
#[derive(Clone, Debug, PartialEq)]
pub struct Foto {
    pub ancho: u32,
    pub alto: u32,
    pub pixeles: Vec<[u8; 3]>,
}

impl Foto {
    pub fn nueva(ancho: u32, alto: u32, pixeles: Vec<[u8; 3]>) -> Result<Self, AbstencionFoto3d> {
        if ancho < 2 || alto < 2 {
            return Err(abst(
                "FOTO_DEMASIADO_PEQUENA",
                format!("se necesita al menos 2×2, llegó {ancho}×{alto}"),
            ));
        }
        if pixeles.len() != (ancho as usize) * (alto as usize) {
            return Err(abst(
                "FOTO_PIXELES_NO_COINCIDEN",
                format!(
                    "{} píxeles para {ancho}×{alto} (se esperaban {})",
                    pixeles.len(),
                    ancho as usize * alto as usize
                ),
            ));
        }
        Ok(Self {
            ancho,
            alto,
            pixeles,
        })
    }

    pub fn desde_fn(ancho: u32, alto: u32, mut f: impl FnMut(u32, u32) -> [u8; 3]) -> Self {
        let mut pixeles = Vec::with_capacity((ancho * alto) as usize);
        for y in 0..alto {
            for x in 0..ancho {
                pixeles.push(f(x, y));
            }
        }
        Self {
            ancho,
            alto,
            pixeles,
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        self.pixeles[(y * self.ancho + x) as usize]
    }

    /// Luminancia Rec. 709 en 0..=1.
    pub fn luminancia(&self, x: u32, y: u32) -> f32 {
        let [r, g, b] = self.pixel(x, y);
        (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
    }
}

/// Parámetros de la conversión foto → geometría. Todos reversibles: la
/// conversión es función pura de (foto, parámetros).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParametrosFoto3d {
    /// Distancia de color al fondo (0..=1) por encima de la cual un píxel
    /// pertenece a la silueta.
    pub umbral_silueta: f32,
    /// Profundidad máxima de la cara frontal en unidades de escena (la
    /// foto ocupa 1.0 de alto; el ancho escala por aspecto).
    pub profundidad_max: f32,
    /// Grosor de extrusión hacia atrás (cara trasera en z = −grosor).
    pub grosor: f32,
    /// Paso de muestreo de la rejilla de la malla y de los splats, en px.
    pub paso: u32,
    /// Iteraciones de relajación de profundidad guiada por gradientes.
    pub iteraciones_suavizado: u32,
    /// Peso del término shape-from-shading (0 = solo cúpula por distancia).
    pub peso_gradiente: f32,
}

impl Default for ParametrosFoto3d {
    fn default() -> Self {
        Self {
            umbral_silueta: 0.12,
            profundidad_max: 0.35,
            grosor: 0.08,
            paso: 4,
            iteraciones_suavizado: 24,
            peso_gradiente: 0.35,
        }
    }
}

impl ParametrosFoto3d {
    fn validar(&self) -> Result<(), AbstencionFoto3d> {
        let ok = self.umbral_silueta.is_finite()
            && (0.0..=1.0).contains(&self.umbral_silueta)
            && self.profundidad_max.is_finite()
            && self.profundidad_max > 0.0
            && self.grosor.is_finite()
            && self.grosor >= 0.0
            && self.paso >= 1
            && self.peso_gradiente.is_finite()
            && self.peso_gradiente >= 0.0;
        if ok {
            Ok(())
        } else {
            Err(abst(
                "PARAMETROS_INVALIDOS",
                format!("parámetros foto3d fuera de rango: {self:?}"),
            ))
        }
    }
}

/// Silueta estimada: máscara, magnitud de gradiente Sobel por píxel y el
/// color de fondo contra el que se segmentó (declarado, no oculto).
#[derive(Clone, Debug)]
pub struct Silueta {
    pub ancho: u32,
    pub alto: u32,
    pub mascara: Vec<bool>,
    pub gradiente: Vec<f32>,
    pub color_fondo: [f32; 3],
}

impl Silueta {
    pub fn contiene(&self, x: u32, y: u32) -> bool {
        x < self.ancho && y < self.alto && self.mascara[(y * self.ancho + x) as usize]
    }

    /// Fracción de píxeles dentro de la silueta (0..=1).
    pub fn cobertura(&self) -> f32 {
        let dentro = self.mascara.iter().filter(|&&m| m).count();
        dentro as f32 / self.mascara.len().max(1) as f32
    }
}

fn mediana(mut valores: Vec<u8>) -> f32 {
    valores.sort_unstable();
    let n = valores.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        valores[n / 2] as f32
    } else {
        (valores[n / 2 - 1] as f32 + valores[n / 2] as f32) * 0.5
    }
}

/// Estima la silueta: fondo = mediana por canal del borde de la foto;
/// máscara = distancia de color normalizada sobre el umbral; los huecos
/// interiores se rellenan (flood fill del fondo desde el borde). Se
/// abstiene si la silueta queda vacía o cubre casi todo el cuadro: en
/// ambos casos no hay sujeto separable y decirlo es la respuesta honesta.
pub fn estimar_silueta(
    foto: &Foto,
    params: &ParametrosFoto3d,
) -> Result<Silueta, AbstencionFoto3d> {
    params.validar()?;
    let (w, h) = (foto.ancho, foto.alto);
    let mut canales: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for x in 0..w {
        for y in [0, h - 1] {
            let p = foto.pixel(x, y);
            for c in 0..3 {
                canales[c].push(p[c]);
            }
        }
    }
    for y in 1..h - 1 {
        for x in [0, w - 1] {
            let p = foto.pixel(x, y);
            for c in 0..3 {
                canales[c].push(p[c]);
            }
        }
    }
    let color_fondo = [
        mediana(std::mem::take(&mut canales[0])),
        mediana(std::mem::take(&mut canales[1])),
        mediana(std::mem::take(&mut canales[2])),
    ];

    let n = (w * h) as usize;
    let mut mascara = vec![false; n];
    let norma = 255.0 * 3.0f32.sqrt();
    for y in 0..h {
        for x in 0..w {
            let p = foto.pixel(x, y);
            let d = (0..3)
                .map(|c| {
                    let dif = p[c] as f32 - color_fondo[c];
                    dif * dif
                })
                .sum::<f32>()
                .sqrt()
                / norma;
            mascara[(y * w + x) as usize] = d > params.umbral_silueta;
        }
    }

    // Relleno de huecos: fondo alcanzable desde el borde; lo no alcanzable
    // y no-máscara es hueco interior y pasa a la silueta.
    let mut fondo = vec![false; n];
    let mut pila: Vec<usize> = Vec::new();
    let semilla = |i: usize, fondo: &mut Vec<bool>, pila: &mut Vec<usize>| {
        if !mascara[i] && !fondo[i] {
            fondo[i] = true;
            pila.push(i);
        }
    };
    for x in 0..w {
        semilla(x as usize, &mut fondo, &mut pila);
        semilla(((h - 1) * w + x) as usize, &mut fondo, &mut pila);
    }
    for y in 0..h {
        semilla((y * w) as usize, &mut fondo, &mut pila);
        semilla((y * w + w - 1) as usize, &mut fondo, &mut pila);
    }
    while let Some(i) = pila.pop() {
        let (x, y) = ((i as u32) % w, (i as u32) / w);
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h {
                let j = (ny * w + nx) as usize;
                if !mascara[j] && !fondo[j] {
                    fondo[j] = true;
                    pila.push(j);
                }
            }
        }
    }
    for i in 0..n {
        if !fondo[i] {
            mascara[i] = true;
        }
    }

    // Gradiente Sobel de luminancia (magnitud normalizada 0..≈1.41).
    let lum: Vec<f32> = (0..h)
        .flat_map(|y| (0..w).map(move |x| foto.luminancia(x, y)))
        .collect();
    let en = |x: i64, y: i64| -> f32 {
        let cx = x.clamp(0, w as i64 - 1) as u32;
        let cy = y.clamp(0, h as i64 - 1) as u32;
        lum[(cy * w + cx) as usize]
    };
    let mut gradiente = vec![0.0f32; n];
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let gx = (en(x + 1, y - 1) + 2.0 * en(x + 1, y) + en(x + 1, y + 1))
                - (en(x - 1, y - 1) + 2.0 * en(x - 1, y) + en(x - 1, y + 1));
            let gy = (en(x - 1, y + 1) + 2.0 * en(x, y + 1) + en(x + 1, y + 1))
                - (en(x - 1, y - 1) + 2.0 * en(x, y - 1) + en(x + 1, y - 1));
            gradiente[(y as u32 * w + x as u32) as usize] = (gx * gx + gy * gy).sqrt() * 0.25;
        }
    }

    let silueta = Silueta {
        ancho: w,
        alto: h,
        mascara,
        gradiente,
        color_fondo,
    };
    let cobertura = silueta.cobertura();
    if cobertura <= 0.0 {
        return Err(abst(
            "SILUETA_VACIA",
            "ningún píxel se separa del color de fondo del borde con el umbral dado",
        ));
    }
    if cobertura > 0.98 {
        return Err(abst(
            "SILUETA_TOTAL",
            format!(
                "la silueta cubre el {:.1}% del cuadro: no hay fondo separable",
                cobertura * 100.0
            ),
        ));
    }
    Ok(silueta)
}

/// Mapa de profundidad 0..=1 dentro de la silueta (0 en el borde y fuera).
#[derive(Clone, Debug)]
pub struct MapaProfundidad {
    pub ancho: u32,
    pub alto: u32,
    pub valores: Vec<f32>,
    pub mascara: Vec<bool>,
}

impl MapaProfundidad {
    pub fn en(&self, x: u32, y: u32) -> f32 {
        if x >= self.ancho || y >= self.alto {
            0.0
        } else {
            self.valores[(y * self.ancho + x) as usize]
        }
    }

    pub fn maxima(&self) -> f32 {
        self.valores.iter().copied().fold(0.0, f32::max)
    }
}

/// Profundidad por gradientes: cúpula inicial desde la transformada de
/// distancia chamfer de la silueta (√d normalizada) y relajación Jacobi
/// guiada por luminancia — cada iteración acerca z a la media de vecinos
/// más `peso_gradiente · (lum − media_lum_vecinos)`, con el borde de la
/// silueta anclado a su valor de cúpula. Determinista: orden fijo, sin
/// aleatoriedad ni dependencia de hilos.
pub fn estimar_profundidad(
    foto: &Foto,
    silueta: &Silueta,
    params: &ParametrosFoto3d,
) -> MapaProfundidad {
    let (w, h) = (foto.ancho as usize, foto.alto as usize);
    let n = w * h;
    const INF: f32 = 1e9;
    let mut dist = vec![0.0f32; n];
    for (i, d) in dist.iter_mut().enumerate() {
        if silueta.mascara[i] {
            *d = INF;
        }
    }
    let diag = std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if dist[i] == 0.0 {
                continue;
            }
            let mut mejor = dist[i];
            if x > 0 {
                mejor = mejor.min(dist[i - 1] + 1.0);
            }
            if y > 0 {
                mejor = mejor.min(dist[i - w] + 1.0);
                if x > 0 {
                    mejor = mejor.min(dist[i - w - 1] + diag);
                }
                if x + 1 < w {
                    mejor = mejor.min(dist[i - w + 1] + diag);
                }
            }
            dist[i] = mejor;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if dist[i] == 0.0 {
                continue;
            }
            let mut mejor = dist[i];
            if x + 1 < w {
                mejor = mejor.min(dist[i + 1] + 1.0);
            }
            if y + 1 < h {
                mejor = mejor.min(dist[i + w] + 1.0);
                if x + 1 < w {
                    mejor = mejor.min(dist[i + w + 1] + diag);
                }
                if x > 0 {
                    mejor = mejor.min(dist[i + w - 1] + diag);
                }
            }
            dist[i] = mejor;
        }
    }
    let max_dist = dist.iter().copied().fold(0.0, f32::max).max(1e-6);
    let cupula: Vec<f32> = dist
        .iter()
        .map(|d| (d / max_dist).sqrt().clamp(0.0, 1.0))
        .collect();

    let lum: Vec<f32> = (0..foto.alto)
        .flat_map(|y| (0..foto.ancho).map(move |x| foto.luminancia(x, y)))
        .collect();
    // Borde de la silueta: píxel dentro con algún vecino fuera (o borde de
    // la foto). Anclado a la cúpula para que la extrusión cierre en z≈0.
    let es_borde = |x: usize, y: usize| -> bool {
        if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
            return true;
        }
        let i = y * w + x;
        !(silueta.mascara[i - 1]
            && silueta.mascara[i + 1]
            && silueta.mascara[i - w]
            && silueta.mascara[i + w])
    };

    let mut z = cupula.clone();
    for _ in 0..params.iteraciones_suavizado {
        let prev = z.clone();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if !silueta.mascara[i] || es_borde(x, y) {
                    continue;
                }
                let media_z = (prev[i - 1] + prev[i + 1] + prev[i - w] + prev[i + w]) * 0.25;
                let media_lum = (lum[i - 1] + lum[i + 1] + lum[i - w] + lum[i + w]) * 0.25;
                // Mezcla con la cúpula: la distancia a la silueta manda en
                // la forma global; el gradiente de luz modula el detalle.
                let objetivo = media_z + params.peso_gradiente * (lum[i] - media_lum);
                z[i] = (0.75 * objetivo + 0.25 * cupula[i]).clamp(0.0, 1.0);
            }
        }
    }
    for (i, valor) in z.iter_mut().enumerate() {
        if !silueta.mascara[i] {
            *valor = 0.0;
        }
    }
    MapaProfundidad {
        ancho: foto.ancho,
        alto: foto.alto,
        valores: z,
        mascara: silueta.mascara.clone(),
    }
}

/// Malla triangular extruida y editable. Vértices frontales (z =
/// profundidad) y traseros (z = −grosor) comparten color de la foto.
#[derive(Clone, Debug, PartialEq)]
pub struct MallaExtruida {
    pub vertices: Vec<[f32; 3]>,
    pub colores: Vec<[f32; 3]>,
    pub indices: Vec<[u32; 3]>,
}

impl MallaExtruida {
    /// Digest SHA-256 de vértices/colores/índices (identidad exacta para
    /// journal/undo: dos mallas iguales dan el mismo digest).
    pub fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"douno-foto3d-malla-v1");
        for v in &self.vertices {
            for c in v {
                h.update(c.to_bits().to_le_bytes());
            }
        }
        for c in &self.colores {
            for x in c {
                h.update(x.to_bits().to_le_bytes());
            }
        }
        for t in &self.indices {
            for i in t {
                h.update(i.to_le_bytes());
            }
        }
        h.finalize().into()
    }

    pub fn digest_hex(&self) -> String {
        self.digest().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Caja envolvente (min, max).
    pub fn caja(&self) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for v in &self.vertices {
            for c in 0..3 {
                min[c] = min[c].min(v[c]);
                max[c] = max[c].max(v[c]);
            }
        }
        (min, max)
    }

    /// Normales por vértice (media ponderada por área de las caras).
    pub fn normales(&self) -> Vec<[f32; 3]> {
        let mut normales = vec![[0.0f32; 3]; self.vertices.len()];
        for t in &self.indices {
            let (a, b, c) = (
                self.vertices[t[0] as usize],
                self.vertices[t[1] as usize],
                self.vertices[t[2] as usize],
            );
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for &i in t {
                for k in 0..3 {
                    normales[i as usize][k] += n[k];
                }
            }
        }
        for n in &mut normales {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if l > 1e-12 {
                for componente in n.iter_mut() {
                    *componente /= l;
                }
            }
        }
        normales
    }

    /// Aplica una operación editable y devuelve su inversa exacta.
    pub fn aplicar(&mut self, op: &OperacionMalla) -> Result<OperacionMalla, AbstencionFoto3d> {
        match op {
            OperacionMalla::MoverVertice { indice, delta } => {
                if *indice >= self.vertices.len() {
                    return Err(abst("VERTICE_FUERA_DE_RANGO", format!("vértice {indice}")));
                }
                if !delta.iter().all(|d| d.is_finite()) {
                    return Err(abst("DELTA_INVALIDO", format!("delta {delta:?}")));
                }
                // Inversa por restauración: sumar/restar f32 no es exacto.
                let previos = self.vertices.clone();
                for (componente, d) in self.vertices[*indice].iter_mut().zip(delta.iter()) {
                    *componente += d;
                }
                Ok(OperacionMalla::RestaurarVertices(previos))
            }
            OperacionMalla::EscalarProfundidad { factor } => {
                if !factor.is_finite() || *factor <= 0.0 {
                    return Err(abst("FACTOR_INVALIDO", format!("factor {factor}")));
                }
                let previos = self.vertices.clone();
                for v in &mut self.vertices {
                    if v[2] > 0.0 {
                        v[2] *= factor;
                    }
                }
                Ok(OperacionMalla::RestaurarVertices(previos))
            }
            OperacionMalla::Suavizar { factor } => {
                if !factor.is_finite() || !(0.0..=1.0).contains(factor) {
                    return Err(abst("FACTOR_INVALIDO", format!("factor {factor}")));
                }
                let previos = self.vertices.clone();
                let mut suma = vec![[0.0f32; 3]; self.vertices.len()];
                let mut cuenta = vec![0u32; self.vertices.len()];
                for t in &self.indices {
                    for a in 0..3 {
                        for b in 0..3 {
                            if a != b {
                                let (i, j) = (t[a] as usize, t[b] as usize);
                                for k in 0..3 {
                                    suma[i][k] += previos[j][k];
                                }
                                cuenta[i] += 1;
                            }
                        }
                    }
                }
                for i in 0..self.vertices.len() {
                    if cuenta[i] > 0 {
                        for k in 0..3 {
                            let media = suma[i][k] / cuenta[i] as f32;
                            self.vertices[i][k] += factor * (media - previos[i][k]);
                        }
                    }
                }
                Ok(OperacionMalla::RestaurarVertices(previos))
            }
            OperacionMalla::RestaurarVertices(vertices) => {
                if vertices.len() != self.vertices.len() {
                    return Err(abst(
                        "RESTAURAR_NO_COINCIDE",
                        format!(
                            "{} vértices contra {} de la malla",
                            vertices.len(),
                            self.vertices.len()
                        ),
                    ));
                }
                let previos = std::mem::replace(&mut self.vertices, vertices.clone());
                Ok(OperacionMalla::RestaurarVertices(previos))
            }
        }
    }
}

/// Operación editable sobre la malla; cada una produce su inversa.
#[derive(Clone, Debug, PartialEq)]
pub enum OperacionMalla {
    MoverVertice { indice: usize, delta: [f32; 3] },
    EscalarProfundidad { factor: f32 },
    Suavizar { factor: f32 },
    RestaurarVertices(Vec<[f32; 3]>),
}

/// Malla con historial deshacer/rehacer exacto (journal de operaciones).
#[derive(Clone, Debug)]
pub struct HistorialMalla {
    pub malla: MallaExtruida,
    deshacer: Vec<OperacionMalla>,
    rehacer: Vec<OperacionMalla>,
}

impl HistorialMalla {
    pub fn nuevo(malla: MallaExtruida) -> Self {
        Self {
            malla,
            deshacer: Vec::new(),
            rehacer: Vec::new(),
        }
    }

    pub fn aplicar(&mut self, op: OperacionMalla) -> Result<(), AbstencionFoto3d> {
        let inversa = self.malla.aplicar(&op)?;
        self.deshacer.push(inversa);
        self.rehacer.clear();
        Ok(())
    }

    pub fn deshacer(&mut self) -> bool {
        match self.deshacer.pop() {
            Some(inversa) => match self.malla.aplicar(&inversa) {
                Ok(reinversa) => {
                    self.rehacer.push(reinversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }

    pub fn rehacer(&mut self) -> bool {
        match self.rehacer.pop() {
            Some(op) => match self.malla.aplicar(&op) {
                Ok(inversa) => {
                    self.deshacer.push(inversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }
}

/// Extruye la profundidad a malla: rejilla con paso `params.paso`, cara
/// frontal con z = profundidad·`profundidad_max`, trasera en −grosor y
/// paredes en el borde de las celdas presentes. Coordenadas centradas:
/// alto 1.0, ancho = aspecto.
pub fn extruir(
    foto: &Foto,
    profundidad: &MapaProfundidad,
    params: &ParametrosFoto3d,
) -> Result<MallaExtruida, AbstencionFoto3d> {
    params.validar()?;
    if profundidad.ancho != foto.ancho || profundidad.alto != foto.alto {
        return Err(abst(
            "PROFUNDIDAD_NO_COINCIDE",
            "el mapa de profundidad no es de esta foto",
        ));
    }
    let paso = params.paso.max(1);
    let mut xs: Vec<u32> = (0..foto.ancho).step_by(paso as usize).collect();
    if *xs.last().unwrap() != foto.ancho - 1 {
        xs.push(foto.ancho - 1);
    }
    let mut ys: Vec<u32> = (0..foto.alto).step_by(paso as usize).collect();
    if *ys.last().unwrap() != foto.alto - 1 {
        ys.push(foto.alto - 1);
    }
    let (cols, filas) = (xs.len(), ys.len());
    let aspecto = foto.ancho as f32 / foto.alto as f32;
    let coord = |px: u32, py: u32, z: f32| -> [f32; 3] {
        [
            (px as f32 / (foto.ancho - 1) as f32 - 0.5) * aspecto,
            0.5 - py as f32 / (foto.alto - 1) as f32,
            z,
        ]
    };
    // Vértice si el píxel está en la silueta o toca a uno que sí (dilatación
    // de un paso) para que el borde cierre con profundidad ≈ 0.
    let presente = |cx: usize, cy: usize| -> bool {
        let (px, py) = (xs[cx], ys[cy]);
        let r = paso as i64;
        for dy in [-r, 0, r] {
            for dx in [-r, 0, r] {
                let (nx, ny) = (px as i64 + dx, py as i64 + dy);
                if nx >= 0
                    && ny >= 0
                    && (nx as u32) < foto.ancho
                    && (ny as u32) < foto.alto
                    && profundidad.mascara[(ny as u32 * foto.ancho + nx as u32) as usize]
                {
                    return true;
                }
            }
        }
        false
    };

    let mut frontal: Vec<Option<u32>> = vec![None; cols * filas];
    let mut trasero: Vec<Option<u32>> = vec![None; cols * filas];
    let mut vertices = Vec::new();
    let mut colores = Vec::new();
    for cy in 0..filas {
        for cx in 0..cols {
            if !presente(cx, cy) {
                continue;
            }
            let (px, py) = (xs[cx], ys[cy]);
            let p = foto.pixel(px, py);
            let color = [
                p[0] as f32 / 255.0,
                p[1] as f32 / 255.0,
                p[2] as f32 / 255.0,
            ];
            let z = profundidad.en(px, py) * params.profundidad_max;
            frontal[cy * cols + cx] = Some(vertices.len() as u32);
            vertices.push(coord(px, py, z));
            colores.push(color);
            trasero[cy * cols + cx] = Some(vertices.len() as u32);
            vertices.push(coord(px, py, -params.grosor));
            colores.push(color);
        }
    }
    if vertices.is_empty() {
        return Err(abst(
            "MALLA_VACIA",
            "la rejilla no toca la silueta con el paso dado",
        ));
    }

    // Celdas con sus cuatro esquinas presentes.
    let mut celda = vec![false; cols.saturating_sub(1) * filas.saturating_sub(1)];
    let celdas_x = cols - 1;
    for cy in 0..filas - 1 {
        for cx in 0..cols - 1 {
            celda[cy * celdas_x + cx] = frontal[cy * cols + cx].is_some()
                && frontal[cy * cols + cx + 1].is_some()
                && frontal[(cy + 1) * cols + cx].is_some()
                && frontal[(cy + 1) * cols + cx + 1].is_some();
        }
    }
    let mut indices: Vec<[u32; 3]> = Vec::new();
    for cy in 0..filas - 1 {
        for cx in 0..cols - 1 {
            if !celda[cy * celdas_x + cx] {
                continue;
            }
            let f = |dx: usize, dy: usize| frontal[(cy + dy) * cols + cx + dx].unwrap();
            let t = |dx: usize, dy: usize| trasero[(cy + dy) * cols + cx + dx].unwrap();
            // Frontal mirando a +z (y crece hacia abajo en la foto).
            indices.push([f(0, 0), f(0, 1), f(1, 1)]);
            indices.push([f(0, 0), f(1, 1), f(1, 0)]);
            // Trasera mirando a −z.
            indices.push([t(0, 0), t(1, 1), t(0, 1)]);
            indices.push([t(0, 0), t(1, 0), t(1, 1)]);
            // Paredes donde la celda vecina no existe.
            let vecina = |nx: i64, ny: i64| -> bool {
                nx >= 0
                    && ny >= 0
                    && (nx as usize) < celdas_x
                    && (ny as usize) < filas - 1
                    && celda[ny as usize * celdas_x + nx as usize]
            };
            let pared = |a: (usize, usize), b: (usize, usize), indices: &mut Vec<[u32; 3]>| {
                let (fa, fb) = (f(a.0, a.1), f(b.0, b.1));
                let (ta, tb) = (t(a.0, a.1), t(b.0, b.1));
                indices.push([fa, ta, tb]);
                indices.push([fa, tb, fb]);
            };
            if !vecina(cx as i64, cy as i64 - 1) {
                pared((1, 0), (0, 0), &mut indices);
            }
            if !vecina(cx as i64, cy as i64 + 1) {
                pared((0, 1), (1, 1), &mut indices);
            }
            if !vecina(cx as i64 - 1, cy as i64) {
                pared((0, 0), (0, 1), &mut indices);
            }
            if !vecina(cx as i64 + 1, cy as i64) {
                pared((1, 1), (1, 0), &mut indices);
            }
        }
    }
    if indices.is_empty() {
        return Err(abst(
            "MALLA_SIN_CELDAS",
            "ninguna celda completa de la rejilla cae en la silueta; reduce el paso",
        ));
    }
    Ok(MallaExtruida {
        vertices,
        colores,
        indices,
    })
}

/// Atajo foto → malla con silueta y profundidad estimadas.
pub fn foto_a_malla(
    foto: &Foto,
    params: &ParametrosFoto3d,
) -> Result<MallaExtruida, AbstencionFoto3d> {
    let silueta = estimar_silueta(foto, params)?;
    let profundidad = estimar_profundidad(foto, &silueta, params);
    extruir(foto, &profundidad, params)
}

// ---------------------------------------------------------------------------
// Gaussian Splatting
// ---------------------------------------------------------------------------

/// Splat gaussiano 3D: posición, covarianza simétrica empaquetada
/// [Σxx, Σxy, Σxz, Σyy, Σyz, Σzz], color lineal 0..=1 y opacidad 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splat {
    pub posicion: [f32; 3],
    pub covarianza: [f32; 6],
    pub color: [f32; 3],
    pub opacidad: f32,
}

impl Splat {
    /// Desde escala por eje y rotación: Σ = R·diag(s²)·Rᵀ, definida
    /// positiva por construcción si las escalas son > 0.
    pub fn nueva(
        posicion: [f32; 3],
        escala: [f32; 3],
        rotacion: Cuaternion,
        color: [f32; 3],
        opacidad: f32,
    ) -> Result<Self, AbstencionFoto3d> {
        if !posicion.iter().all(|v| v.is_finite())
            || !escala.iter().all(|s| s.is_finite() && *s > 0.0)
            || !color.iter().all(|c| c.is_finite())
            || !opacidad.is_finite()
        {
            return Err(abst(
                "SPLAT_INVALIDO",
                format!("posición {posicion:?} escala {escala:?} opacidad {opacidad}"),
            ));
        }
        let q = rotacion
            .normalizado()
            .ok_or_else(|| abst("ROTACION_INVALIDA", "cuaternión de rotación nulo"))?;
        let r = q.matriz3();
        // Σ = R·diag(s²)·Rᵀ
        let mut sigma = [[0.0f64; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                sigma[i][j] = (0..3)
                    .map(|k| r[i][k] * (escala[k] as f64).powi(2) * r[j][k])
                    .sum();
            }
        }
        Ok(Self {
            posicion,
            covarianza: [
                sigma[0][0] as f32,
                sigma[0][1] as f32,
                sigma[0][2] as f32,
                sigma[1][1] as f32,
                sigma[1][2] as f32,
                sigma[2][2] as f32,
            ],
            color: [
                color[0].clamp(0.0, 1.0),
                color[1].clamp(0.0, 1.0),
                color[2].clamp(0.0, 1.0),
            ],
            opacidad: opacidad.clamp(0.0, 1.0),
        })
    }

    /// Desde covarianza cruda, verificando que sea definida positiva
    /// (Cholesky): una covarianza no-PSD no es una gaussiana y se rechaza
    /// nombrada en vez de renderizar basura.
    pub fn desde_covarianza(
        posicion: [f32; 3],
        covarianza: [f32; 6],
        color: [f32; 3],
        opacidad: f32,
    ) -> Result<Self, AbstencionFoto3d> {
        let [xx, xy, xz, yy, yz, zz] = covarianza;
        let l00 = xx.sqrt();
        let ok =
            covarianza.iter().all(|v| v.is_finite()) && xx > 0.0 && (yy - (xy / l00).powi(2)) > 0.0;
        if !ok {
            return Err(abst(
                "COVARIANZA_NO_PSD",
                format!("covarianza no definida positiva: {covarianza:?}"),
            ));
        }
        let l10 = xy / l00;
        let l11 = (yy - l10 * l10).sqrt();
        let l20 = xz / l00;
        let l21 = (yz - l20 * l10) / l11;
        if zz - l20 * l20 - l21 * l21 <= 0.0 {
            return Err(abst(
                "COVARIANZA_NO_PSD",
                format!("covarianza no definida positiva: {covarianza:?}"),
            ));
        }
        let mut splat = Self::nueva(
            posicion,
            [1.0, 1.0, 1.0],
            Cuaternion::IDENTIDAD,
            color,
            opacidad,
        )?;
        splat.covarianza = covarianza;
        Ok(splat)
    }

    /// Determinante de Σ (> 0 si es PSD estricta).
    pub fn determinante(&self) -> f32 {
        let [xx, xy, xz, yy, yz, zz] = self.covarianza;
        xx * (yy * zz - yz * yz) - xy * (xy * zz - yz * xz) + xz * (xy * yz - yy * xz)
    }
}

/// Cámara pinhole: ojo, punto mirado, arriba aproximado y focal en píxeles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camara {
    pub ojo: [f32; 3],
    pub mira: [f32; 3],
    pub arriba: [f32; 3],
    pub focal_px: f32,
    pub ancho: u32,
    pub alto: u32,
}

impl Camara {
    /// Cámara frontal estándar mirando al origen desde +z.
    pub fn frontal(ancho: u32, alto: u32, distancia: f32) -> Self {
        Self {
            ojo: [0.0, 0.0, distancia],
            mira: [0.0, 0.0, 0.0],
            arriba: [0.0, 1.0, 0.0],
            focal_px: alto as f32 * 1.2,
            ancho,
            alto,
        }
    }

    /// Base ortonormal (derecha, arriba, adelante) mundo→cámara.
    pub fn base(&self) -> Result<[[f32; 3]; 3], AbstencionFoto3d> {
        let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let cruz = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let norm = |a: [f32; 3]| -> Option<[f32; 3]> {
            let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
            (l > 1e-9 && l.is_finite()).then(|| [a[0] / l, a[1] / l, a[2] / l])
        };
        let adelante = norm(sub(self.mira, self.ojo))
            .ok_or_else(|| abst("CAMARA_INVALIDA", "ojo y mira coinciden"))?;
        let derecha = norm(cruz(adelante, self.arriba))
            .ok_or_else(|| abst("CAMARA_INVALIDA", "arriba paralelo a la dirección de vista"))?;
        let arriba = cruz(derecha, adelante);
        Ok([derecha, arriba, adelante])
    }

    /// Coordenadas de cámara de un punto: x derecha, y arriba, z adelante.
    pub fn a_camara(&self, punto: [f32; 3]) -> Result<[f32; 3], AbstencionFoto3d> {
        let base = self.base()?;
        let d = [
            punto[0] - self.ojo[0],
            punto[1] - self.ojo[1],
            punto[2] - self.ojo[2],
        ];
        Ok([
            base[0][0] * d[0] + base[0][1] * d[1] + base[0][2] * d[2],
            base[1][0] * d[0] + base[1][1] * d[1] + base[1][2] * d[2],
            base[2][0] * d[0] + base[2][1] * d[1] + base[2][2] * d[2],
        ])
    }
}

/// Splat ya proyectado: centro en píxeles, covarianza 2D [Σxx, Σxy, Σyy] y
/// profundidad de cámara (mayor = más lejos).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplatProyectado {
    pub indice: usize,
    pub uv: [f32; 2],
    pub profundidad: f32,
    pub covarianza2: [f32; 3],
    pub color: [f32; 3],
    pub opacidad: f32,
}

/// Proyecta los splats y los ordena de atrás hacia adelante (profundidad
/// descendente, desempate por índice: orden total determinista). Descarta
/// los que quedan detrás del plano cercano o muy fuera del cuadro.
pub fn proyectar_splats(
    splats: &[Splat],
    camara: &Camara,
) -> Result<Vec<SplatProyectado>, AbstencionFoto3d> {
    let base = camara.base()?;
    if !camara.focal_px.is_finite() || camara.focal_px <= 0.0 {
        return Err(abst("CAMARA_INVALIDA", "focal no positiva"));
    }
    let (cx, cy) = (camara.ancho as f32 * 0.5, camara.alto as f32 * 0.5);
    let margen = (camara.ancho.max(camara.alto)) as f32;
    let mut salida = Vec::with_capacity(splats.len());
    for (indice, s) in splats.iter().enumerate() {
        let d = [
            s.posicion[0] - camara.ojo[0],
            s.posicion[1] - camara.ojo[1],
            s.posicion[2] - camara.ojo[2],
        ];
        let pc = [
            base[0][0] * d[0] + base[0][1] * d[1] + base[0][2] * d[2],
            base[1][0] * d[0] + base[1][1] * d[1] + base[1][2] * d[2],
            base[2][0] * d[0] + base[2][1] * d[1] + base[2][2] * d[2],
        ];
        if pc[2] <= 0.05 {
            continue;
        }
        let f = camara.focal_px;
        let uv = [cx + f * pc[0] / pc[2], cy - f * pc[1] / pc[2]];
        if uv[0] < -margen
            || uv[0] > camara.ancho as f32 + margen
            || uv[1] < -margen
            || uv[1] > camara.alto as f32 + margen
        {
            continue;
        }
        // Σ_cam = W·Σ·Wᵀ con W = base (filas derecha/arriba/adelante).
        let [xx, xy, xz, yy, yz, zz] = s.covarianza;
        let sigma = [[xx, xy, xz], [xy, yy, yz], [xz, yz, zz]];
        let mut sc = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                sc[i][j] = (0..3)
                    .map(|a| {
                        (0..3)
                            .map(|b| base[i][a] * sigma[a][b] * base[j][b])
                            .sum::<f32>()
                    })
                    .sum();
            }
        }
        // Jacobiano de la proyección pinhole.
        let (z, iz) = (pc[2], 1.0 / pc[2]);
        let j = [
            [f * iz, 0.0, -f * pc[0] * iz * iz],
            [0.0, -f * iz, f * pc[1] * iz * iz],
        ];
        let _ = z;
        let mut s2 = [[0.0f32; 2]; 2];
        for i in 0..2 {
            for k in 0..2 {
                s2[i][k] = (0..3)
                    .map(|a| (0..3).map(|b| j[i][a] * sc[a][b] * j[k][b]).sum::<f32>())
                    .sum();
            }
        }
        salida.push(SplatProyectado {
            indice,
            uv,
            profundidad: pc[2],
            covarianza2: [s2[0][0] + 0.3, s2[0][1], s2[1][1] + 0.3],
            color: s.color,
            opacidad: s.opacidad,
        });
    }
    salida.sort_by(|a, b| {
        b.profundidad
            .partial_cmp(&a.profundidad)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.indice.cmp(&b.indice))
    });
    Ok(salida)
}

/// Imagen renderizada en color lineal f32.
#[derive(Clone, Debug, PartialEq)]
pub struct ImagenRender {
    pub ancho: u32,
    pub alto: u32,
    pub pixeles: Vec<[f32; 3]>,
    /// Cobertura alfa acumulada por píxel (0 = sin splats, 1 = opaco):
    /// la misma composición alfa que produce `pixeles`, medida, para
    /// componer sobre vídeo sin inferir alfa del negro.
    pub alfa: Vec<f32>,
}

impl ImagenRender {
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 3] {
        self.pixeles[(y * self.ancho + x) as usize]
    }

    pub fn a_rgba8(&self) -> Vec<[u8; 4]> {
        self.pixeles
            .iter()
            .zip(&self.alfa)
            .map(|(p, a)| {
                [
                    (p[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (p[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (p[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            })
            .collect()
    }
}

/// Renderiza los splats ordenados por profundidad componiendo alfa
/// (atrás→adelante: `out = α·c + (1−α)·out`), con radio de corte 3σ y
/// α = opacidad·exp(−½·dᵀΣ₂⁻¹d) acotado a 0.99.
pub fn renderizar_splats(
    splats: &[Splat],
    camara: &Camara,
    fondo: [f32; 3],
) -> Result<ImagenRender, AbstencionFoto3d> {
    let proyectados = proyectar_splats(splats, camara)?;
    let mut pixeles = vec![fondo; (camara.ancho * camara.alto) as usize];
    let mut cobertura = vec![0.0f32; (camara.ancho * camara.alto) as usize];
    for sp in &proyectados {
        let [a, b, c] = sp.covarianza2;
        let det = a * c - b * b;
        if det <= 1e-12 {
            continue;
        }
        // Mayor autovalor de la 2×2 para el radio 3σ.
        let traza = a + c;
        let disc = ((a - c) * (a - c) * 0.25 + b * b).sqrt();
        let lambda_max = (traza * 0.5 + disc).max(0.0);
        let radio = (3.0 * lambda_max.sqrt()).ceil() as i64;
        let (cx, cy) = (sp.uv[0].round() as i64, sp.uv[1].round() as i64);
        let x0 = (cx - radio).max(0);
        let x1 = (cx + radio).min(camara.ancho as i64 - 1);
        let y0 = (cy - radio).max(0);
        let y1 = (cy + radio).min(camara.alto as i64 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 + 0.5 - sp.uv[0];
                let dy = y as f32 + 0.5 - sp.uv[1];
                let forma = (c * dx * dx - 2.0 * b * dx * dy + a * dy * dy) / det;
                if forma > 9.0 {
                    continue;
                }
                let alfa = (sp.opacidad * (-0.5 * forma).exp()).min(0.99);
                if alfa < 1.0 / 255.0 {
                    continue;
                }
                let indice = (y as u32 * camara.ancho + x as u32) as usize;
                let p = &mut pixeles[indice];
                for (componente, color) in p.iter_mut().zip(sp.color.iter()) {
                    *componente = alfa * color + (1.0 - alfa) * *componente;
                }
                cobertura[indice] = alfa + (1.0 - alfa) * cobertura[indice];
            }
        }
    }
    Ok(ImagenRender {
        ancho: camara.ancho,
        alto: camara.alto,
        pixeles,
        alfa: cobertura,
    })
}

/// Splats desde la foto y su profundidad: un splat por muestra de la
/// silueta, escala acorde al paso para que se solapen sin huecos.
pub fn splats_desde_foto(
    foto: &Foto,
    profundidad: &MapaProfundidad,
    params: &ParametrosFoto3d,
) -> Result<Vec<Splat>, AbstencionFoto3d> {
    params.validar()?;
    let paso = params.paso.max(1);
    let aspecto = foto.ancho as f32 / foto.alto as f32;
    let escala_xy = (paso as f32 / foto.alto as f32) * 0.75;
    let mut splats = Vec::new();
    let mut y = 0;
    while y < foto.alto {
        let mut x = 0;
        while x < foto.ancho {
            if profundidad.mascara[(y * foto.ancho + x) as usize] {
                let p = foto.pixel(x, y);
                splats.push(Splat::nueva(
                    [
                        (x as f32 / (foto.ancho - 1) as f32 - 0.5) * aspecto,
                        0.5 - y as f32 / (foto.alto - 1) as f32,
                        profundidad.en(x, y) * params.profundidad_max,
                    ],
                    [escala_xy, escala_xy, escala_xy * 0.5],
                    Cuaternion::IDENTIDAD,
                    [
                        p[0] as f32 / 255.0,
                        p[1] as f32 / 255.0,
                        p[2] as f32 / 255.0,
                    ],
                    0.95,
                )?);
            }
            x += paso;
        }
        y += paso;
    }
    if splats.is_empty() {
        return Err(abst(
            "SPLATS_VACIOS",
            "ninguna muestra de la rejilla cae en la silueta",
        ));
    }
    Ok(splats)
}

/// Operación editable sobre la escena de splats; cada una produce su
/// inversa exacta (parámetros reversibles).
#[derive(Clone, Debug, PartialEq)]
pub enum OperacionSplat {
    Mover { indice: usize, delta: [f32; 3] },
    Escalar { indice: usize, factor: f32 },
    CambiarColor { indice: usize, color: [f32; 3] },
    CambiarOpacidad { indice: usize, opacidad: f32 },
    Restaurar { indice: usize, splat: Splat },
    Anadir(Splat),
    Insertar { indice: usize, splat: Splat },
    Eliminar { indice: usize },
}

/// Escena de splats con historial deshacer/rehacer y digest exacto.
#[derive(Clone, Debug, Default)]
pub struct EscenaSplats {
    pub splats: Vec<Splat>,
    deshacer: Vec<OperacionSplat>,
    rehacer: Vec<OperacionSplat>,
}

impl EscenaSplats {
    pub fn nueva(splats: Vec<Splat>) -> Self {
        Self {
            splats,
            deshacer: Vec::new(),
            rehacer: Vec::new(),
        }
    }

    pub fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"douno-foto3d-splats-v1");
        for s in &self.splats {
            for v in s
                .posicion
                .iter()
                .chain(s.covarianza.iter())
                .chain(s.color.iter())
                .chain([&s.opacidad])
            {
                h.update(v.to_bits().to_le_bytes());
            }
        }
        h.finalize().into()
    }

    pub fn digest_hex(&self) -> String {
        self.digest().iter().map(|b| format!("{b:02x}")).collect()
    }

    fn aplicar_cruda(&mut self, op: &OperacionSplat) -> Result<OperacionSplat, AbstencionFoto3d> {
        let total = self.splats.len();
        let fuera =
            |indice: usize| abst("SPLAT_FUERA_DE_RANGO", format!("splat {indice} de {total}"));
        match op {
            OperacionSplat::Mover { indice, delta } => {
                if !delta.iter().all(|d| d.is_finite()) {
                    return Err(abst("DELTA_INVALIDO", format!("delta {delta:?}")));
                }
                let s = self.splats.get_mut(*indice).ok_or_else(|| fuera(*indice))?;
                let anterior = *s;
                for (componente, d) in s.posicion.iter_mut().zip(delta.iter()) {
                    *componente += d;
                }
                Ok(OperacionSplat::Restaurar {
                    indice: *indice,
                    splat: anterior,
                })
            }
            OperacionSplat::Escalar { indice, factor } => {
                if !factor.is_finite() || *factor <= 0.0 {
                    return Err(abst("FACTOR_INVALIDO", format!("factor {factor}")));
                }
                let s = self.splats.get_mut(*indice).ok_or_else(|| fuera(*indice))?;
                let anterior = *s;
                for c in &mut s.covarianza {
                    *c *= factor * factor;
                }
                Ok(OperacionSplat::Restaurar {
                    indice: *indice,
                    splat: anterior,
                })
            }
            OperacionSplat::CambiarColor { indice, color } => {
                let s = self.splats.get_mut(*indice).ok_or_else(|| fuera(*indice))?;
                let anterior = s.color;
                s.color = [
                    color[0].clamp(0.0, 1.0),
                    color[1].clamp(0.0, 1.0),
                    color[2].clamp(0.0, 1.0),
                ];
                Ok(OperacionSplat::CambiarColor {
                    indice: *indice,
                    color: anterior,
                })
            }
            OperacionSplat::CambiarOpacidad { indice, opacidad } => {
                let s = self.splats.get_mut(*indice).ok_or_else(|| fuera(*indice))?;
                let anterior = s.opacidad;
                s.opacidad = opacidad.clamp(0.0, 1.0);
                Ok(OperacionSplat::CambiarOpacidad {
                    indice: *indice,
                    opacidad: anterior,
                })
            }
            OperacionSplat::Restaurar { indice, splat } => {
                let s = self.splats.get_mut(*indice).ok_or_else(|| fuera(*indice))?;
                let anterior = std::mem::replace(s, *splat);
                Ok(OperacionSplat::Restaurar {
                    indice: *indice,
                    splat: anterior,
                })
            }
            OperacionSplat::Anadir(splat) => {
                self.splats.push(*splat);
                Ok(OperacionSplat::Eliminar {
                    indice: self.splats.len() - 1,
                })
            }
            OperacionSplat::Insertar { indice, splat } => {
                if *indice > self.splats.len() {
                    return Err(fuera(*indice));
                }
                self.splats.insert(*indice, *splat);
                Ok(OperacionSplat::Eliminar { indice: *indice })
            }
            OperacionSplat::Eliminar { indice } => {
                if *indice >= self.splats.len() {
                    return Err(fuera(*indice));
                }
                let splat = self.splats.remove(*indice);
                Ok(OperacionSplat::Insertar {
                    indice: *indice,
                    splat,
                })
            }
        }
    }

    pub fn aplicar(&mut self, op: OperacionSplat) -> Result<(), AbstencionFoto3d> {
        let inversa = self.aplicar_cruda(&op)?;
        self.deshacer.push(inversa);
        self.rehacer.clear();
        Ok(())
    }

    pub fn deshacer(&mut self) -> bool {
        match self.deshacer.pop() {
            Some(inversa) => match self.aplicar_cruda(&inversa) {
                Ok(reinversa) => {
                    self.rehacer.push(reinversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }

    pub fn rehacer(&mut self) -> bool {
        match self.rehacer.pop() {
            Some(op) => match self.aplicar_cruda(&op) {
                Ok(inversa) => {
                    self.deshacer.push(inversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }

    pub fn renderizar(
        &self,
        camara: &Camara,
        fondo: [f32; 3],
    ) -> Result<ImagenRender, AbstencionFoto3d> {
        renderizar_splats(&self.splats, camara, fondo)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Disco rojo sobre fondo azul oscuro: sujeto separable conocido.
    fn foto_disco() -> Foto {
        Foto::desde_fn(64, 64, |x, y| {
            let (dx, dy) = (x as f32 - 32.0, y as f32 - 32.0);
            if dx * dx + dy * dy < 18.0 * 18.0 {
                [220, 40, 40]
            } else {
                [10, 10, 60]
            }
        })
    }

    #[test]
    fn silueta_disco_cobertura_y_centro() {
        let foto = foto_disco();
        let silueta = estimar_silueta(&foto, &ParametrosFoto3d::default()).unwrap();
        assert!(silueta.contiene(32, 32));
        assert!(!silueta.contiene(2, 2));
        // π·18²/64² ≈ 0.248
        assert!(
            (silueta.cobertura() - 0.248).abs() < 0.02,
            "{}",
            silueta.cobertura()
        );
        assert!(
            silueta.gradiente[(32 * 64 + 50) as usize] > 0.1,
            "gradiente en el borde"
        );
    }

    #[test]
    fn silueta_vacia_se_abstiene_nombrada() {
        let foto = Foto::desde_fn(16, 16, |_, _| [30, 30, 30]);
        let err = estimar_silueta(&foto, &ParametrosFoto3d::default()).unwrap_err();
        assert_eq!(err.codigo, "SILUETA_VACIA");
    }

    #[test]
    fn profundidad_centro_mayor_que_borde() {
        let foto = foto_disco();
        let params = ParametrosFoto3d::default();
        let silueta = estimar_silueta(&foto, &params).unwrap();
        let prof = estimar_profundidad(&foto, &silueta, &params);
        assert!(prof.en(32, 32) > 0.8, "centro {}", prof.en(32, 32));
        assert!(prof.en(32, 15) < prof.en(32, 32));
        assert_eq!(prof.en(2, 2), 0.0);
        assert!(prof.maxima() <= 1.0);
    }

    #[test]
    fn malla_extruida_indices_validos_y_caja() {
        let foto = foto_disco();
        let malla = foto_a_malla(&foto, &ParametrosFoto3d::default()).unwrap();
        assert!(malla.vertices.len() > 100);
        assert!(!malla.indices.is_empty());
        for t in &malla.indices {
            for &i in t {
                assert!((i as usize) < malla.vertices.len());
            }
        }
        let (min, max) = malla.caja();
        assert!(max[2] > 0.2, "frente elevado: {max:?}");
        assert!((min[2] + 0.08).abs() < 1e-6, "trasera en −grosor: {min:?}");
        let normales = malla.normales();
        assert_eq!(normales.len(), malla.vertices.len());
        assert!(
            normales.iter().any(|n| n[2] > 0.5),
            "hay normales frontales"
        );
    }

    #[test]
    fn malla_historial_deshacer_rehacer_exacto() {
        let foto = foto_disco();
        let mut hist =
            HistorialMalla::nuevo(foto_a_malla(&foto, &ParametrosFoto3d::default()).unwrap());
        let original = hist.malla.digest_hex();
        hist.aplicar(OperacionMalla::MoverVertice {
            indice: 0,
            delta: [0.1, -0.05, 0.02],
        })
        .unwrap();
        hist.aplicar(OperacionMalla::Suavizar { factor: 0.5 })
            .unwrap();
        assert_ne!(hist.malla.digest_hex(), original);
        assert!(hist.deshacer());
        assert!(hist.deshacer());
        assert_eq!(hist.malla.digest_hex(), original, "undo exacto por digest");
        assert!(hist.rehacer());
        assert_ne!(hist.malla.digest_hex(), original);
        assert!(hist.deshacer());
        assert_eq!(hist.malla.digest_hex(), original);
    }

    #[test]
    fn splat_covarianza_psd_y_rechazo_no_psd() {
        let rot = Cuaternion::eje_angulo([0.0, 0.0, 1.0], 0.7).unwrap();
        let s = Splat::nueva([0.0, 0.0, 0.0], [0.2, 0.05, 0.1], rot, [1.0, 0.0, 0.0], 0.9).unwrap();
        assert!(s.determinante() > 0.0);
        // Traza = suma de varianzas, invariante ante rotación.
        let traza = s.covarianza[0] + s.covarianza[3] + s.covarianza[5];
        assert!(
            (traza - (0.04 + 0.0025 + 0.01)).abs() < 1e-6,
            "traza {traza}"
        );
        let err = Splat::desde_covarianza(
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 0.0, 1.0, 0.0, 1.0],
            [0.0; 3],
            1.0,
        )
        .unwrap_err();
        assert_eq!(err.codigo, "COVARIANZA_NO_PSD");
    }

    #[test]
    fn proyeccion_centro_y_orden_por_profundidad() {
        let cerca = Splat::nueva(
            [0.0, 0.0, 0.5],
            [0.1; 3],
            Cuaternion::IDENTIDAD,
            [1.0, 0.0, 0.0],
            1.0,
        )
        .unwrap();
        let lejos = Splat::nueva(
            [0.0, 0.0, -0.5],
            [0.1; 3],
            Cuaternion::IDENTIDAD,
            [0.0, 0.0, 1.0],
            1.0,
        )
        .unwrap();
        let detras = Splat::nueva(
            [0.0, 0.0, 5.0],
            [0.1; 3],
            Cuaternion::IDENTIDAD,
            [0.0; 3],
            1.0,
        )
        .unwrap();
        let camara = Camara::frontal(64, 64, 2.0);
        let proy = proyectar_splats(&[cerca, lejos, detras], &camara).unwrap();
        assert_eq!(proy.len(), 2, "el de detrás de cámara se descarta");
        assert_eq!(proy[0].indice, 1, "primero el lejano (atrás→adelante)");
        assert_eq!(proy[1].indice, 0);
        assert!((proy[1].uv[0] - 32.0).abs() < 0.01 && (proy[1].uv[1] - 32.0).abs() < 0.01);
        assert!(proy[0].profundidad > proy[1].profundidad);
    }

    #[test]
    fn render_splat_cercano_opaco_oculta_al_lejano() {
        let cerca = Splat::nueva(
            [0.0, 0.0, 0.5],
            [0.15; 3],
            Cuaternion::IDENTIDAD,
            [1.0, 0.0, 0.0],
            1.0,
        )
        .unwrap();
        let lejos = Splat::nueva(
            [0.0, 0.0, -0.5],
            [0.3; 3],
            Cuaternion::IDENTIDAD,
            [0.0, 0.0, 1.0],
            1.0,
        )
        .unwrap();
        let camara = Camara::frontal(64, 64, 2.0);
        let img = renderizar_splats(&[lejos, cerca], &camara, [0.0, 0.0, 0.0]).unwrap();
        let centro = img.pixel(32, 32);
        assert!(
            centro[0] > 0.9 && centro[2] < 0.1,
            "centro rojo: {centro:?}"
        );
        // Esquina: fondo intacto.
        assert_eq!(img.pixel(0, 0), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn escena_splats_operaciones_reversibles() {
        let foto = foto_disco();
        let params = ParametrosFoto3d::default();
        let silueta = estimar_silueta(&foto, &params).unwrap();
        let prof = estimar_profundidad(&foto, &silueta, &params);
        let splats = splats_desde_foto(&foto, &prof, &params).unwrap();
        assert!(splats.len() > 20, "{} splats", splats.len());
        let mut escena = EscenaSplats::nueva(splats);
        let original = escena.digest_hex();
        escena
            .aplicar(OperacionSplat::Mover {
                indice: 0,
                delta: [0.05, 0.0, 0.1],
            })
            .unwrap();
        escena
            .aplicar(OperacionSplat::Escalar {
                indice: 1,
                factor: 2.0,
            })
            .unwrap();
        escena
            .aplicar(OperacionSplat::Eliminar { indice: 2 })
            .unwrap();
        let extra = Splat::nueva(
            [0.0; 3],
            [0.05; 3],
            Cuaternion::IDENTIDAD,
            [0.0, 1.0, 0.0],
            0.5,
        )
        .unwrap();
        escena.aplicar(OperacionSplat::Anadir(extra)).unwrap();
        assert_ne!(escena.digest_hex(), original);
        for _ in 0..4 {
            assert!(escena.deshacer());
        }
        assert_eq!(escena.digest_hex(), original, "undo total exacto");
        assert!(!escena.deshacer());
        for _ in 0..4 {
            assert!(escena.rehacer());
        }
        assert_ne!(escena.digest_hex(), original);
    }

    #[test]
    fn splats_desde_foto_renderizan_el_disco() {
        let foto = foto_disco();
        let params = ParametrosFoto3d::default();
        let silueta = estimar_silueta(&foto, &params).unwrap();
        let prof = estimar_profundidad(&foto, &silueta, &params);
        let escena = EscenaSplats::nueva(splats_desde_foto(&foto, &prof, &params).unwrap());
        let camara = Camara::frontal(64, 64, 2.2);
        let img = escena.renderizar(&camara, [0.04, 0.04, 0.24]).unwrap();
        let centro = img.pixel(32, 32);
        assert!(centro[0] > 0.5, "centro rojizo del disco: {centro:?}");
        assert_eq!(img.pixel(1, 1), [0.04, 0.04, 0.24]);
        let rgba = img.a_rgba8();
        assert_eq!(rgba.len(), 64 * 64);
        // Alfa de cobertura medida: centro casi opaco, esquina sin
        // splats transparente (antes se fingía 255 en todo).
        assert!(rgba[32 * 64 + 32][3] > 200, "cobertura centro: {}", rgba[32 * 64 + 32][3]);
        assert_eq!(rgba[64 + 1][3], 0);
    }

    #[test]
    fn determinismo_misma_foto_mismo_digest() {
        let foto = foto_disco();
        let params = ParametrosFoto3d::default();
        let a = foto_a_malla(&foto, &params).unwrap();
        let b = foto_a_malla(&foto, &params).unwrap();
        assert_eq!(a.digest_hex(), b.digest_hex());
    }
}
