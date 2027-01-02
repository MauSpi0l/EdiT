//! Bézier cúbica, splines Catmull-Rom, easing y cinemática inversa
//! (dos huesos analítica y FABRIK) para Motion/3D deterministas.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Punto {
    pub x: f64,
    pub y: f64,
}

impl Punto {
    pub fn new(x: f64, y: f64) -> Self {
        Punto { x, y }
    }
    pub fn distancia(self, otro: Punto) -> f64 {
        ((self.x - otro.x).powi(2) + (self.y - otro.y).powi(2)).sqrt()
    }
    fn lerp(self, otro: Punto, t: f64) -> Punto {
        Punto::new(
            self.x + (otro.x - self.x) * t,
            self.y + (otro.y - self.y) * t,
        )
    }
}

pub fn bezier_cubica(p: [Punto; 4], t: f64) -> Punto {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    Punto::new(
        a * p[0].x + b * p[1].x + c * p[2].x + d * p[3].x,
        a * p[0].y + b * p[1].y + c * p[2].y + d * p[3].y,
    )
}

pub fn bezier_derivada(p: [Punto; 4], t: f64) -> Punto {
    let u = 1.0 - t;
    Punto::new(
        3.0 * u * u * (p[1].x - p[0].x)
            + 6.0 * u * t * (p[2].x - p[1].x)
            + 3.0 * t * t * (p[3].x - p[2].x),
        3.0 * u * u * (p[1].y - p[0].y)
            + 6.0 * u * t * (p[2].y - p[1].y)
            + 3.0 * t * t * (p[3].y - p[2].y),
    )
}

/// División de de Casteljau en t: dos curvas que reproducen la original.
pub fn bezier_partir(p: [Punto; 4], t: f64) -> ([Punto; 4], [Punto; 4]) {
    let a = p[0].lerp(p[1], t);
    let b = p[1].lerp(p[2], t);
    let c = p[2].lerp(p[3], t);
    let d = a.lerp(b, t);
    let e = b.lerp(c, t);
    let f = d.lerp(e, t);
    ([p[0], a, d, f], [f, e, c, p[3]])
}

pub fn bezier_longitud(p: [Punto; 4], segmentos: usize) -> f64 {
    let segmentos = segmentos.max(1);
    let mut anterior = bezier_cubica(p, 0.0);
    let mut total = 0.0;
    for i in 1..=segmentos {
        let actual = bezier_cubica(p, i as f64 / segmentos as f64);
        total += anterior.distancia(actual);
        anterior = actual;
    }
    total
}

/// Catmull-Rom uniforme; `t` en [1, n-2] recorre los nudos interiores.
pub fn catmull_rom(puntos: &[Punto], t: f64) -> Punto {
    assert!(puntos.len() >= 4);
    let i = (t.floor() as usize).clamp(1, puntos.len() - 3);
    let u = t - i as f64;
    let (p0, p1, p2, p3) = (puntos[i - 1], puntos[i], puntos[i + 1], puntos[i + 2]);
    let (u2, u3) = (u * u, u * u * u);
    let f = |a: f64, b: f64, c: f64, d: f64| {
        0.5 * (2.0 * b
            + (-a + c) * u
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * u2
            + (-a + 3.0 * b - 3.0 * c + d) * u3)
    };
    Punto::new(f(p0.x, p1.x, p2.x, p3.x), f(p0.y, p1.y, p2.y, p3.y))
}

/// Easing cubic-bezier estilo CSS: resuelve x(t)=x por Newton+bisección.
pub fn easing_bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let curva = |t: f64, a: f64, b: f64| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut bajo, mut alto, mut t) = (0.0f64, 1.0f64, x);
    for _ in 0..48 {
        let actual = curva(t, x1, x2);
        if (actual - x).abs() < 1e-10 {
            break;
        }
        if actual < x {
            bajo = t;
        } else {
            alto = t;
        }
        t = (bajo + alto) / 2.0;
    }
    curva(t, y1, y2)
}

/// IK analítica de dos huesos. Objetivo inalcanzable: extensión máxima
/// hacia él. `codo_arriba` elige la rama de la solución.
pub fn ik_dos_huesos(
    base: Punto,
    l1: f64,
    l2: f64,
    objetivo: Punto,
    codo_arriba: bool,
) -> (Punto, Punto) {
    let dx = objetivo.x - base.x;
    let dy = objetivo.y - base.y;
    let distancia = (dx * dx + dy * dy).sqrt();
    let alcance = (l1 + l2).min(distancia).max((l1 - l2).abs());
    let (ux, uy) = if distancia > 0.0 {
        (dx / distancia, dy / distancia)
    } else {
        (1.0, 0.0)
    };
    let mano = Punto::new(base.x + ux * alcance, base.y + uy * alcance);
    // Ley de cosenos para el ángulo del primer hueso.
    let cos_a = ((l1 * l1 + alcance * alcance - l2 * l2) / (2.0 * l1 * alcance.max(1e-12)))
        .clamp(-1.0, 1.0);
    let angulo_base = uy.atan2(ux);
    let angulo = angulo_base
        + if codo_arriba {
            cos_a.acos()
        } else {
            -cos_a.acos()
        };
    let codo = Punto::new(base.x + l1 * angulo.cos(), base.y + l1 * angulo.sin());
    (codo, mano)
}

/// FABRIK: cadena con base fija; devuelve iteraciones usadas.
pub fn fabrik(cadena: &mut [Punto], objetivo: Punto, tolerancia: f64, max_iter: usize) -> usize {
    if cadena.len() < 2 {
        return 0;
    }
    let base = cadena[0];
    let longitudes: Vec<f64> = cadena
        .windows(2)
        .map(|par| par[0].distancia(par[1]))
        .collect();
    let alcance: f64 = longitudes.iter().sum();
    if base.distancia(objetivo) >= alcance {
        // Inalcanzable: estirar hacia el objetivo en línea recta.
        let d = base.distancia(objetivo).max(1e-12);
        let (ux, uy) = ((objetivo.x - base.x) / d, (objetivo.y - base.y) / d);
        let mut acumulado = 0.0;
        for i in 1..cadena.len() {
            acumulado += longitudes[i - 1];
            cadena[i] = Punto::new(base.x + ux * acumulado, base.y + uy * acumulado);
        }
        return 1;
    }
    for iteracion in 1..=max_iter {
        // Hacia atrás: la punta al objetivo.
        let n = cadena.len();
        cadena[n - 1] = objetivo;
        for i in (0..n - 1).rev() {
            let d = cadena[i].distancia(cadena[i + 1]).max(1e-12);
            let r = longitudes[i] / d;
            cadena[i] = Punto::new(
                cadena[i + 1].x + (cadena[i].x - cadena[i + 1].x) * r,
                cadena[i + 1].y + (cadena[i].y - cadena[i + 1].y) * r,
            );
        }
        // Hacia adelante: la base a su sitio.
        cadena[0] = base;
        for i in 1..n {
            let d = cadena[i].distancia(cadena[i - 1]).max(1e-12);
            let r = longitudes[i - 1] / d;
            cadena[i] = Punto::new(
                cadena[i - 1].x + (cadena[i].x - cadena[i - 1].x) * r,
                cadena[i - 1].y + (cadena[i].y - cadena[i - 1].y) * r,
            );
        }
        if cadena[n - 1].distancia(objetivo) < tolerancia {
            return iteracion;
        }
    }
    max_iter
}
