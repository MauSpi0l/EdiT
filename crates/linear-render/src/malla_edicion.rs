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
