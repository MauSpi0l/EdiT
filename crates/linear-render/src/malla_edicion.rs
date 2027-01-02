//! Edición de malla 3D (apartado 8): subdividir, extruir una cara y
//! mover con caída proporcional sobre `Geometria::Malla`, la misma
//! que viaja en el journal (`escenas3d`) y pinta preview/export.
//! Antes solo había primitivas paramétricas e importación OBJ: no
//! existía ninguna operación de edición de vértices/caras.
//!
//! Todas las operaciones son puras (malla → malla nueva), conservan
//! UV interpolándolos y recalculan normales por área de cara. Los
//! presupuestos de la escena (≤1M vértices) se respetan rechazando
//! nombrado antes de asignar.
#![forbid(unsafe_code)]
use crate::scene3d::Geometria;
use std::collections::BTreeMap;

type V3 = [f64; 3];
const MAX_VERTICES: usize = 1_000_000;

fn resta(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn cruz(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norma(a: V3) -> f64 { (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt() }

fn partes(g: &Geometria) -> Result<(&[V3], &[[f64; 2]], &[[u32; 3]]), String> {
    match g {
        Geometria::Malla { posiciones, uv, indices, .. } => {
            if posiciones.is_empty() || indices.is_empty() {
                return Err("edición de malla: malla vacía".into());
            }
            if indices.iter().flatten().any(|&i| i as usize >= posiciones.len()) {
                return Err("edición de malla: índice fuera de rango".into());
            }
            Ok((posiciones, uv, indices))
        }
        otro => Err(format!(
            "edición de malla: «{}» es primitiva paramétrica; conviértela a malla antes de editar vértices",
            otro.nombre()
        )),
    }
}

/// Normales suaves por vértice ponderadas por área de cara.
fn normales(posiciones: &[V3], indices: &[[u32; 3]]) -> Vec<V3> {
    let mut n = vec![[0.0; 3]; posiciones.len()];
    for t in indices {
        let (a, b, c) = (posiciones[t[0] as usize], posiciones[t[1] as usize], posiciones[t[2] as usize]);
        let cara = cruz(resta(b, a), resta(c, a));
        for &i in t {
            for k in 0..3 { n[i as usize][k] += cara[k]; }
        }
    }
    for v in &mut n {
        let l = norma(*v);
        if l > 1e-12 { *v = v.map(|x| x / l); } else { *v = [0., 1., 0.]; }
    }
    n
}

fn malla(posiciones: Vec<V3>, uv: Vec<[f64; 2]>, indices: Vec<[u32; 3]>) -> Geometria {
    let normales = normales(&posiciones, &indices);
    Geometria::Malla { posiciones, normales, uv, indices }
}

/// Volumen firmado (divergencia); positivo con caras hacia fuera.
pub fn volumen(g: &Geometria) -> Result<f64, String> {
    let (pos, _, idx) = partes(g)?;
    let mut v = 0.0;
    for t in idx {
        let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        v += (a[0] * (b[1] * c[2] - b[2] * c[1])
            - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0;
    }
    Ok(v)
}

/// Subdivisión por puntos medios (1→4 triángulos por cara y nivel),
/// compartiendo vértices de arista: la superficie no se mueve, solo
/// gana resolución para editar/esculpir encima.
pub fn subdividir(g: &Geometria, niveles: u32) -> Result<Geometria, String> {
    if !(1..=4).contains(&niveles) {
        return Err("subdividir: niveles fuera de 1..=4".into());
    }
    let mut actual = g.clone();
    for _ in 0..niveles {
        let (pos, uv, idx) = partes(&actual)?;
        // Presupuesto antes de asignar: vértices + aristas únicas.
        if pos.len() + idx.len() * 3 > MAX_VERTICES {
            return Err("subdividir: supera el presupuesto de vértices de la escena".into());
        }
        let mut posiciones: Vec<V3> = pos.to_vec();
        let mut uvs: Vec<[f64; 2]> = if uv.len() == pos.len() { uv.to_vec() } else { vec![[0., 0.]; pos.len()] };
        let mut medios: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        let mut medio = |a: u32, b: u32, posiciones: &mut Vec<V3>, uvs: &mut Vec<[f64; 2]>| -> u32 {
            let clave = (a.min(b), a.max(b));
            if let Some(&i) = medios.get(&clave) { return i; }
            let (pa, pb) = (posiciones[a as usize], posiciones[b as usize]);
            posiciones.push([(pa[0] + pb[0]) / 2., (pa[1] + pb[1]) / 2., (pa[2] + pb[2]) / 2.]);
            let (ua, ub) = (uvs[a as usize], uvs[b as usize]);
            uvs.push([(ua[0] + ub[0]) / 2., (ua[1] + ub[1]) / 2.]);
            let i = (posiciones.len() - 1) as u32;
            medios.insert(clave, i);
            i
        };
        let mut indices = Vec::with_capacity(idx.len() * 4);
        for t in idx {
            let ab = medio(t[0], t[1], &mut posiciones, &mut uvs);
            let bc = medio(t[1], t[2], &mut posiciones, &mut uvs);
            let ca = medio(t[2], t[0], &mut posiciones, &mut uvs);
            indices.extend([[t[0], ab, ca], [ab, t[1], bc], [ca, bc, t[2]], [ab, bc, ca]]);
        }
        actual = malla(posiciones, uvs, indices);
    }
    Ok(actual)
}

/// Extruye la cara `cara` a lo largo de su normal `distancia`
/// (negativa = hacia dentro): tapa desplazada + paredes laterales,
/// la cara original desaparece. Volumen crece en área·distancia.
pub fn extruir_cara(g: &Geometria, cara: usize, distancia: f64) -> Result<Geometria, String> {
    if !distancia.is_finite() || distancia == 0.0 || distancia.abs() > 100.0 {
        return Err("extruir: distancia fuera de rango declarado".into());
    }
    let (pos, uv, idx) = partes(g)?;
    let t = *idx.get(cara).ok_or("extruir: cara fuera de rango")?;
    if pos.len() + 3 > MAX_VERTICES {
        return Err("extruir: supera el presupuesto de vértices de la escena".into());
    }
    let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
    let n = cruz(resta(b, a), resta(c, a));
    let l = norma(n);
    if l <= 1e-12 {
        return Err("extruir: cara degenerada sin normal".into());
    }
    let d = n.map(|v| v / l * distancia);
    let mut posiciones: Vec<V3> = pos.to_vec();
    let mut uvs: Vec<[f64; 2]> = if uv.len() == pos.len() { uv.to_vec() } else { vec![[0., 0.]; pos.len()] };
    let base = posiciones.len() as u32;
    for &i in &t {
        let p = pos[i as usize];
        posiciones.push([p[0] + d[0], p[1] + d[1], p[2] + d[2]]);
        uvs.push(uvs[i as usize]);
    }
    let tapa = [base, base + 1, base + 2];
    let mut indices: Vec<[u32; 3]> = idx.iter().enumerate()
        .filter(|(i, _)| *i != cara).map(|(_, t)| *t).collect();
    indices.push(tapa);
    for k in 0..3 {
        let (i, j) = (t[k], t[(k + 1) % 3]);
        let (i2, j2) = (base + k as u32, base + ((k + 1) % 3) as u32);
        indices.extend([[i, j, j2], [i, j2, i2]]);
    }
    Ok(malla(posiciones, uvs, indices))
}

/// Mueve el vértice `vertice` en `delta` y arrastra a los vecinos
/// dentro de `radio` con caída suave (1−(d/radio)²)²: edición
/// proporcional, el resto de la malla queda bit a bit intacto.
pub fn mover_proporcional(
    g: &Geometria, vertice: usize, delta: V3, radio: f64,
) -> Result<Geometria, String> {
    if !radio.is_finite() || radio <= 0.0 || delta.iter().any(|v| !v.is_finite()) {
        return Err("proporcional: radio/delta fuera de rango declarado".into());
    }
    let (pos, uv, idx) = partes(g)?;
    let centro = *pos.get(vertice).ok_or("proporcional: vértice fuera de rango")?;
    let posiciones: Vec<V3> = pos.iter().map(|p| {
        let d = norma(resta(*p, centro));
        if d >= radio {
            *p
        } else {
            let u = d / radio;
            let peso = (1.0 - u * u).powi(2);
            [p[0] + delta[0] * peso, p[1] + delta[1] * peso, p[2] + delta[2] * peso]
        }
    }).collect();
    let uvs = if uv.len() == pos.len() { uv.to_vec() } else { vec![[0., 0.]; pos.len()] };
    Ok(malla(posiciones, uvs, idx.to_vec()))
}

/// Selección de malla (vértices/caras) validada contra la malla:
/// la unidad que el viewport pinta y los modificadores consumen.
/// Índices únicos y en rango o error nombrado.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeleccionMalla {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertices: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub caras: Vec<usize>,
}
impl SeleccionMalla {
    pub fn validar(&self, g: &Geometria) -> Result<(), String> {
        let (pos, _, idx) = partes(g)?;
        let mut vistos = std::collections::BTreeSet::new();
        for &v in &self.vertices {
            if v >= pos.len() { return Err(format!("selección: vértice {v} fuera de rango")); }
            if !vistos.insert(v) { return Err(format!("selección: vértice {v} duplicado")); }
        }
        let mut vistas = std::collections::BTreeSet::new();
        for &c in &self.caras {
            if c >= idx.len() { return Err(format!("selección: cara {c} fuera de rango")); }
            if !vistas.insert(c) { return Err(format!("selección: cara {c} duplicada")); }
        }
        Ok(())
    }
    /// Vértices dentro de una caja en espacio de objeto (selección
    /// por caja del viewport, determinista en orden de índice).
    pub fn por_caja(g: &Geometria, min: V3, max: V3) -> Result<Self, String> {
        let (pos, _, _) = partes(g)?;
        if min.iter().zip(&max).any(|(a, b)| !a.is_finite() || !b.is_finite() || a > b) {
            return Err("selección por caja: caja inválida".into());
        }
        Ok(Self {
            vertices: pos.iter().enumerate()
                .filter(|(_, p)| (0..3).all(|k| p[k] >= min[k] && p[k] <= max[k]))
                .map(|(i, _)| i).collect(),
            caras: Vec::new(),
        })
    }
    /// Caras cuya normal apunta hacia `direccion` (coseno > umbral):
    /// selección por orientación, p. ej. todas las caras superiores.
    pub fn caras_por_normal(g: &Geometria, direccion: V3, umbral: f64) -> Result<Self, String> {
        let (pos, _, idx) = partes(g)?;
        let l = norma(direccion);
        if l <= 1e-12 || !(0.0..=1.0).contains(&umbral) {
            return Err("selección por normal: dirección/umbral inválidos".into());
        }
        let d = direccion.map(|v| v / l);
        let caras = idx.iter().enumerate().filter(|(_, t)| {
            let n = cruz(resta(pos[t[1] as usize], pos[t[0] as usize]),
                         resta(pos[t[2] as usize], pos[t[0] as usize]));
            let ln = norma(n);
            ln > 1e-12 && (n[0]*d[0] + n[1]*d[1] + n[2]*d[2]) / ln > umbral
        }).map(|(i, _)| i).collect();
        Ok(Self { vertices: Vec::new(), caras })
    }
}

/// Bisel (chamfer) de los vértices seleccionados: cada vértice se
/// trunca cortando sus aristas a `distancia` (fracción 0..0.5 de la
/// arista más corta incidente, declarada) y la abertura se tapa con
/// una cara poligonal triangulada en abanico. Volumen baja de forma
/// medible; vértices no seleccionados quedan bit a bit.
pub fn biselar_vertices(g: &Geometria, seleccion: &[usize], fraccion: f64) -> Result<Geometria, String> {
    if !(0.0..0.5).contains(&fraccion) || fraccion == 0.0 {
        return Err("bisel: fracción fuera de (0, 0.5)".into());
    }
    SeleccionMalla { vertices: seleccion.to_vec(), caras: vec![] }.validar(g)?;
    if seleccion.is_empty() { return Err("bisel: selección vacía".into()); }
    let (pos, uv, idx) = partes(g)?;
    let sel: std::collections::BTreeSet<usize> = seleccion.iter().copied().collect();
    // Punto de corte por arista dirigida desde un vértice biselado.
    let mut posiciones: Vec<V3> = pos.to_vec();
    let mut uvs: Vec<[f64; 2]> = if uv.len() == pos.len() { uv.to_vec() } else { vec![[0., 0.]; pos.len()] };
    let mut corte: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    let mut punto = |desde: usize, hacia: usize, posiciones: &mut Vec<V3>, uvs: &mut Vec<[f64;2]>| -> u32 {
        if let Some(&i) = corte.get(&(desde, hacia)) { return i; }
        let (a, b) = (pos[desde], pos[hacia]);
        posiciones.push([a[0] + (b[0]-a[0])*fraccion, a[1] + (b[1]-a[1])*fraccion, a[2] + (b[2]-a[2])*fraccion]);
        let (ua, ub) = (uvs[desde], uvs[hacia]);
        uvs.push([ua[0] + (ub[0]-ua[0])*fraccion, ua[1] + (ub[1]-ua[1])*fraccion]);
        let i = (posiciones.len() - 1) as u32;
        corte.insert((desde, hacia), i);
        i
    };
    let mut indices: Vec<[u32; 3]> = Vec::new();
    // Caras: cada esquina biselada se sustituye por su corte hacia la
    // esquina siguiente; si dos esquinas biseladas, la cara gana un
    // vértice (cuadrilátero triangulado en abanico).
    for t in idx {
        let mut poly: Vec<u32> = Vec::new();
        for k in 0..3 {
            let v = t[k] as usize;
            if sel.contains(&v) {
                let sig = t[(k + 1) % 3] as usize;
                let ant = t[(k + 2) % 3] as usize;
                poly.push(punto(v, ant, &mut posiciones, &mut uvs));
                poly.push(punto(v, sig, &mut posiciones, &mut uvs));
            } else {
                poly.push(t[k]);
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            indices.push([poly[0], poly[k], poly[k + 1]]);
        }
    }
    // Tapa por vértice biselado: abanico de sus puntos de corte en
    // orden angular alrededor de la normal media del vértice.
    for &v in &sel {
        let mut puntos: Vec<u32> = corte.iter()
            .filter(|((desde, _), _)| *desde == v).map(|(_, &i)| i).collect();
        if puntos.len() < 3 { return Err(format!("bisel: vértice {v} con menos de 3 aristas")); }
        let centro = puntos.iter().fold([0.0; 3], |mut a, &i| {
            for k in 0..3 { a[k] += posiciones[i as usize][k] / puntos.len() as f64; } a
        });
        let eje = resta(centro, pos[v]);
        let le = norma(eje);
        if le <= 1e-12 { return Err(format!("bisel: vértice {v} degenerado")); }
        let eje = eje.map(|x| x / le);
        let refv = if eje[0].abs() < 0.9 { [1., 0., 0.] } else { [0., 1., 0.] };
        let u = cruz(eje, refv); let lu = norma(u); let u = u.map(|x| x / lu);
        let w = cruz(eje, u);
        puntos.sort_by(|&a, &b| {
            let ang = |i: u32| { let d = resta(posiciones[i as usize], centro);
                (d[0]*w[0]+d[1]*w[1]+d[2]*w[2]).atan2(d[0]*u[0]+d[1]*u[1]+d[2]*u[2]) };
            ang(a).partial_cmp(&ang(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
        // Orientación: la tapa mira hacia fuera (del centro al vértice
        // original es hacia dentro de la tapa: normal = -eje... el
        // abanico se invierte si su normal apunta contra el exterior).
        let n = cruz(resta(posiciones[puntos[1] as usize], posiciones[puntos[0] as usize]),
                     resta(posiciones[puntos[2] as usize], posiciones[puntos[0] as usize]));
        let exterior = resta(pos[v], centro);
        if n[0]*exterior[0] + n[1]*exterior[1] + n[2]*exterior[2] < 0.0 {
            puntos.reverse();
        }
        for k in 1..puntos.len() - 1 {
            indices.push([puntos[0], puntos[k], puntos[k + 1]]);
        }
    }
    if posiciones.len() > MAX_VERTICES {
        return Err("bisel: supera el presupuesto de vértices".into());
    }
    Ok(malla(posiciones, uvs, indices))
}

/// Espejo sobre un eje (0=x,1=y,2=z) por el origen: duplica la
/// malla reflejada invirtiendo el orden de cada cara (normales
/// hacia fuera). `fusionar` declarado: sin fusión de vértices en
/// el plano (costura visible si la malla no toca el plano).
pub fn espejo(g: &Geometria, eje: usize) -> Result<Geometria, String> {
    if eje > 2 { return Err("espejo: eje fuera de 0..=2".into()); }
    let (pos, uv, idx) = partes(g)?;
    if pos.len() * 2 > MAX_VERTICES { return Err("espejo: supera el presupuesto de vértices".into()); }
    let mut posiciones: Vec<V3> = pos.to_vec();
    posiciones.extend(pos.iter().map(|p| { let mut q = *p; q[eje] = -q[eje]; q }));
    let base_uv: Vec<[f64; 2]> = if uv.len() == pos.len() { uv.to_vec() } else { vec![[0., 0.]; pos.len()] };
    let mut uvs = base_uv.clone(); uvs.extend(base_uv);
    let base = pos.len() as u32;
    let mut indices: Vec<[u32; 3]> = idx.to_vec();
    indices.extend(idx.iter().map(|t| [base + t[0], base + t[2], base + t[1]]));
    Ok(malla(posiciones, uvs, indices))
}

/// Modificador de malla journalable: pila ordenada que se aplica
/// sobre la geometría base sin destruirla (no destructivo, como
/// Blender): quitar un modificador reproduce la malla anterior.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum Modificador {
    Subdividir { niveles: u32 },
    ExtruirCara { cara: usize, distancia: f64 },
    Proporcional { vertice: usize, delta: V3, radio: f64 },
    Bisel { vertices: Vec<usize>, fraccion: f64 },
    Espejo { eje: usize },
}
impl Modificador {
    pub fn aplicar(&self, g: &Geometria) -> Result<Geometria, String> {
        match self {
            Self::Subdividir { niveles } => subdividir(g, *niveles),
            Self::ExtruirCara { cara, distancia } => extruir_cara(g, *cara, *distancia),
            Self::Proporcional { vertice, delta, radio } => mover_proporcional(g, *vertice, *delta, *radio),
            Self::Bisel { vertices, fraccion } => biselar_vertices(g, vertices, *fraccion),
            Self::Espejo { eje } => espejo(g, *eje),
        }
    }
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Subdividir { .. } => "subdividir",
            Self::ExtruirCara { .. } => "extruir_cara",
            Self::Proporcional { .. } => "proporcional",
            Self::Bisel { .. } => "bisel",
            Self::Espejo { .. } => "espejo",
        }
    }
}
/// Aplica la pila en orden; un fallo nombra el modificador y su
/// posición, sin aplicar parciales en silencio.
pub fn aplicar_modificadores(g: &Geometria, pila: &[Modificador]) -> Result<Geometria, String> {
    if pila.len() > 32 { return Err("modificadores: pila mayor que 32".into()); }
    let mut actual = g.clone();
    for (i, m) in pila.iter().enumerate() {
        actual = m.aplicar(&actual)
            .map_err(|e| format!("modificador {i} ({}): {e}", m.nombre()))?;
    }
    Ok(actual)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    fn cubo() -> Geometria {
        // Cubo unidad centrado, 8 vértices, 12 triángulos hacia fuera.
        let p = [[-0.5,-0.5,-0.5],[0.5,-0.5,-0.5],[0.5,0.5,-0.5],[-0.5,0.5,-0.5],
                 [-0.5,-0.5,0.5],[0.5,-0.5,0.5],[0.5,0.5,0.5],[-0.5,0.5,0.5]];
        let idx = [[0,2,1],[0,3,2],[4,5,6],[4,6,7],[0,1,5],[0,5,4],
                   [2,3,7],[2,7,6],[1,2,6],[1,6,5],[0,4,7],[0,7,3]];
        malla(p.to_vec(), vec![[0.,0.]; 8], idx.to_vec())
    }
    #[test]
    fn subdividir_conserva_volumen_y_cuadruplica() {
        let c = cubo();
        assert!((volumen(&c).unwrap() - 1.0).abs() < 1e-9);
        let s = subdividir(&c, 1).unwrap();
        assert_eq!(s.triangulos(), 48);
        assert!((volumen(&s).unwrap() - 1.0).abs() < 1e-9, "la superficie no se mueve");
        let s2 = subdividir(&c, 2).unwrap();
        assert_eq!(s2.triangulos(), 192);
        assert!(subdividir(&c, 5).is_err());
        assert!(subdividir(&Geometria::Esfera { radio: 1., segmentos: 8, anillos: 4 }, 1)
            .unwrap_err().contains("primitiva"));
    }
    #[test]
    fn extruir_crece_volumen_area_por_distancia() {
        let c = cubo();
        // Cara superior (índice 6, área 0.5) extruida 0.4: +0.2.
        let e = extruir_cara(&c, 6, 0.4).unwrap();
        assert!((volumen(&e).unwrap() - 1.2).abs() < 1e-9, "{}", volumen(&e).unwrap());
        assert_eq!(e.triangulos(), 12 - 1 + 1 + 6);
        assert!(extruir_cara(&c, 99, 0.4).is_err());
        assert!(extruir_cara(&c, 6, 0.0).is_err());
    }
    #[test]
    fn seleccion_bisel_espejo_y_modificadores() {
        let c = cubo();
        let sel = SeleccionMalla::por_caja(&c, [0.4, 0.4, 0.4], [0.6, 0.6, 0.6]).unwrap();
        assert_eq!(sel.vertices, vec![6]);
        let arriba = SeleccionMalla::caras_por_normal(&c, [0., 1., 0.], 0.9).unwrap();
        assert_eq!(arriba.caras.len(), 2);
        assert!(SeleccionMalla { vertices: vec![99], caras: vec![] }.validar(&c).is_err());
        // Bisel de una esquina: volumen baja, malla cerrada (cada
        // arista compartida por 2 caras) y más triángulos.
        let b = biselar_vertices(&c, &[6], 0.25).unwrap();
        let vol = volumen(&b).unwrap();
        assert!(vol < 1.0 && vol > 0.9, "volumen biselado {vol}");
        assert!(b.triangulos() > c.triangulos());
        let (_, _, idx) = partes(&b).unwrap();
        let mut aristas: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for t in idx { for k in 0..3 {
            let (a, d) = (t[k], t[(k + 1) % 3]);
            *aristas.entry((a.min(d), a.max(d))).or_default() += 1;
        } }
        assert!(aristas.values().all(|&n| n == 2), "malla no cerrada tras bisel");
        assert!(biselar_vertices(&c, &[6], 0.5).is_err());
        // Espejo duplica volumen; pila de modificadores no destructiva.
        let e = espejo(&c, 0).unwrap();
        assert!((volumen(&e).unwrap() - 2.0).abs() < 1e-9);
        let pila = vec![
            Modificador::Bisel { vertices: vec![6], fraccion: 0.25 },
            Modificador::Subdividir { niveles: 1 },
        ];
        let m = aplicar_modificadores(&c, &pila).unwrap();
        assert_eq!(m.triangulos(), b.triangulos() * 4);
        assert!((volumen(&c).unwrap() - 1.0).abs() < 1e-9, "base intacta");
        let json = serde_json::to_string(&pila).unwrap();
        let vuelta: Vec<Modificador> = serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta, pila);
        assert!(aplicar_modificadores(&c, &[Modificador::Espejo { eje: 9 }])
            .unwrap_err().contains("modificador 0"));
    }
    #[test]
    fn proporcional_cae_con_distancia_y_no_toca_lejos() {
        let s = subdividir(&cubo(), 2).unwrap();
        let (pos, _, _) = partes(&s).unwrap();
        let antes: Vec<V3> = pos.to_vec();
        // Vértice 6 = esquina (0.5,0.5,0.5); radio 0.6.
        let m = mover_proporcional(&s, 6, [0., 1., 0.], 0.6).unwrap();
        let (pos, _, _) = partes(&m).unwrap();
        assert!((pos[6][1] - 1.5).abs() < 1e-9, "el centro se mueve entero");
        let mut movidos = 0;
        for (a, b) in antes.iter().zip(pos) {
            if a != b { movidos += 1; }
            if norma(resta(*a, antes[6])) >= 0.6 {
                assert_eq!(a, b, "fuera del radio: bit a bit intacto");
            }
        }
        assert!(movidos > 1 && movidos < antes.len(), "movidos {movidos}");
        assert!(mover_proporcional(&s, 9999, [0., 1., 0.], 0.6).is_err());
    }
}
