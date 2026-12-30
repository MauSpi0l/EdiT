//! Profundidad de campo física (lente delgada) sobre imagen lineal.
//!
//! Lo único parecido que existía era la transición «Bokeh» de
//! `linear-render`: un desenfoque decorativo por progreso, sin óptica
//! ni mapa de profundidad. Aquí el desenfoque sale de la óptica real:
//! para focal `f`, apertura `N`, distancia de foco `s` y distancia del
//! objeto `d`, el círculo de confusión sobre el sensor es
//!
//! ```text
//! c = f² · |d − s| / (N · d · (s − f))
//! ```
//!
//! (cono de luz de la apertura interceptado por el plano sensor; en
//! `d = s` es cero y en el infinito tiende a `f²/(N(s−f))`). De ahí
//! salen también la hiperfocal y los límites cercano/lejano de foco
//! aceptable para un círculo máximo dado, con oráculo analítico en los
//! tests: en esos límites el círculo vale exactamente el máximo.
//!
//! Rasterizado: *gather* de disco variable — cada píxel promedia el
//! disco de radio `c/2` (en píxeles) que le corresponde según su
//! profundidad, con cobertura suave de borde y renormalización en los
//! bordes de imagen, en luz lineal premultiplicada (los cuatro canales
//! con los mismos pesos, como el resto del compositor). Propiedades
//! medidas: imagen uniforme intacta con cualquier profundidad, foco
//! exacto = identidad bit a bit, borde escalón simétrico de anchura
//! `2r`.
//!
//! Límites declarados, no ocultos: el *gather* por profundidad de
//! destino no reproduce el sangrado de un primer plano desenfocado
//! sobre el fondo (eso exige *scatter*/capas por profundidad); el
//! radio se recorta a un máximo del llamador y el resultado cuenta
//! cuántos píxeles se recortaron; la profundidad no válida (huecos del
//! mapa: no finita o ≤ 0) se trata como en foco y también se cuenta,
//! en vez de inventar una distancia.

use std::fmt;

/// Radio máximo admitido: acota el coste O(r²) por píxel.
pub const RADIO_MAXIMO_PX: f64 = 64.;
/// Píxeles máximos por llamada (64 Mpx), con multiplicación comprobada.
pub const MAX_PIXELES: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum ErrorProfundidad {
    Optica(String),
    Dimensiones(String),
    EntradaNoFinita,
}

impl fmt::Display for ErrorProfundidad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Optica(que) => write!(f, "profundidad de campo: óptica no válida: {que}"),
            Self::Dimensiones(que) => {
                write!(f, "profundidad de campo: dimensiones no válidas: {que}")
            }
            Self::EntradaNoFinita => {
                write!(f, "profundidad de campo: píxel de entrada no finito")
            }
        }
    }
}
impl std::error::Error for ErrorProfundidad {}

type Resultado<T> = Result<T, ErrorProfundidad>;

/// Óptica de lente delgada en unidades de editor: focal y sensor en
/// milímetros, foco en metros, apertura como número f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Optica {
    pub focal_mm: f64,
    pub apertura: f64,
    pub foco_m: f64,
    pub sensor_alto_mm: f64,
}

impl Optica {
    pub fn validar(&self) -> Resultado<()> {
        let bien = self.focal_mm.is_finite()
            && (1. ..=2000.).contains(&self.focal_mm)
            && self.apertura.is_finite()
            && (0.5..=64.).contains(&self.apertura)
            && self.sensor_alto_mm.is_finite()
            && (1. ..=200.).contains(&self.sensor_alto_mm)
            && self.foco_m.is_finite()
            // El foco debe quedar más allá de la focal: si no, la
            // imagen virtual no se forma sobre el sensor.
            && self.foco_m * 1000. > self.focal_mm;
        if bien {
            Ok(())
        } else {
            Err(ErrorProfundidad::Optica(format!("{self:?}")))
        }
    }

    /// Círculo de confusión en milímetros sobre el sensor para un
    /// objeto a `distancia_m`. Distancia no válida ⇒ error, no cero
    /// silencioso (el rasterizador decide su política y la cuenta).
    pub fn circulo_confusion_mm(&self, distancia_m: f64) -> Resultado<f64> {
        self.validar()?;
        if !distancia_m.is_finite() || distancia_m <= 0. {
            return Err(ErrorProfundidad::Optica(format!(
                "distancia no válida {distancia_m}"
            )));
        }
        let f = self.focal_mm;
        let s = self.foco_m * 1000.;
        let d = distancia_m * 1000.;
        Ok(f * f * (d - s).abs() / (self.apertura * d * (s - f)))
    }

    /// El mismo círculo en píxeles para una imagen de `alto_px`.
    pub fn circulo_confusion_px(&self, distancia_m: f64, alto_px: usize) -> Resultado<f64> {
        if alto_px == 0 {
            return Err(ErrorProfundidad::Dimensiones("alto cero".into()));
        }
        Ok(self.circulo_confusion_mm(distancia_m)? / self.sensor_alto_mm * alto_px as f64)
    }

    /// Distancia hiperfocal en metros para un círculo aceptable
    /// `coc_max_mm`: enfocando ahí, todo desde la mitad de esa
    /// distancia hasta el infinito queda dentro del círculo máximo.
    pub fn hiperfocal_m(&self, coc_max_mm: f64) -> Resultado<f64> {
        self.validar()?;
        if !coc_max_mm.is_finite() || coc_max_mm <= 0. {
            return Err(ErrorProfundidad::Optica(format!(
                "círculo máximo no válido {coc_max_mm}"
            )));
        }
        Ok((self.focal_mm + self.focal_mm * self.focal_mm / (self.apertura * coc_max_mm)) / 1000.)
    }

    /// Límites (cercano, lejano) en metros dentro de los cuales el
    /// círculo no supera `coc_max_mm`. El lejano es infinito cuando el
    /// foco alcanza o supera la hiperfocal.
    pub fn limites_foco_m(&self, coc_max_mm: f64) -> Resultado<(f64, f64)> {
        self.validar()?;
        if !coc_max_mm.is_finite() || coc_max_mm <= 0. {
            return Err(ErrorProfundidad::Optica(format!(
                "círculo máximo no válido {coc_max_mm}"
            )));
        }
        let f = self.focal_mm;
        let s = self.foco_m * 1000.;
        // |d−s| = k·d con k = c·N·(s−f)/f².
        let k = coc_max_mm * self.apertura * (s - f) / (f * f);
        let cercano = s / (1. + k) / 1000.;
        let lejano = if k < 1. {
            s / (1. - k) / 1000.
        } else {
            f64::INFINITY
        };
        Ok((cercano, lejano))
    }
}

/// Resultado del rasterizado con su contabilidad de frontera.
#[derive(Clone, Debug)]
pub struct ResultadoDof {
    pub imagen: Vec<[f32; 4]>,
    /// Píxeles cuyo radio óptico superaba el máximo y se recortó.
    pub radio_recortado_en: usize,
    /// Píxeles con profundidad no válida tratados como en foco.
    pub profundidad_invalida: usize,
}

/// Aplica profundidad de campo a una imagen lineal premultiplicada
/// `ancho×alto` con su mapa de profundidad en metros por píxel.
/// `radio_max_px` acota el disco (0..=[`RADIO_MAXIMO_PX`]).
pub fn profundidad_campo(
    imagen: &[[f32; 4]],
    profundidad_m: &[f32],
    ancho: usize,
    alto: usize,
    optica: &Optica,
    radio_max_px: f64,
) -> Resultado<ResultadoDof> {
    optica.validar()?;
    if !radio_max_px.is_finite() || !(0. ..=RADIO_MAXIMO_PX).contains(&radio_max_px) {
        return Err(ErrorProfundidad::Optica(format!(
            "radio máximo fuera de 0..={RADIO_MAXIMO_PX}: {radio_max_px}"
        )));
    }
    let pixeles = ancho
        .checked_mul(alto)
        .filter(|n| *n > 0 && *n <= MAX_PIXELES)
        .ok_or_else(|| ErrorProfundidad::Dimensiones(format!("{ancho}×{alto} fuera de rango")))?;
    if imagen.len() != pixeles || profundidad_m.len() != pixeles {
        return Err(ErrorProfundidad::Dimensiones(format!(
            "imagen {} y profundidad {} para {pixeles} píxeles",
            imagen.len(),
            profundidad_m.len()
        )));
    }
    if imagen.iter().flatten().any(|v| !v.is_finite()) {
        return Err(ErrorProfundidad::EntradaNoFinita);
    }

    let mut salida = vec![[0f32; 4]; pixeles];
    let mut radio_recortado_en = 0usize;
    let mut profundidad_invalida = 0usize;
    for y in 0..alto {
        for x in 0..ancho {
            let i = y * ancho + x;
            let distancia = profundidad_m[i] as f64;
            let radio = if distancia.is_finite() && distancia > 0. {
                let optico = optica.circulo_confusion_px(distancia, alto)? / 2.;
                if optico > radio_max_px {
                    radio_recortado_en += 1;
                    radio_max_px
                } else {
                    optico
                }
            } else {
                profundidad_invalida += 1;
                0.
            };
            if radio == 0. {
                salida[i] = imagen[i];
                continue;
            }
            // Gather de disco con cobertura suave de borde; renormalizar
            // por el peso dentro de imagen conserva el campo uniforme
            // también en los bordes.
            let alcance = (radio + 0.5).ceil() as i64;
            let mut suma = [0f64; 4];
            let mut peso_total = 0f64;
            for dy in -alcance..=alcance {
                let sy = y as i64 + dy;
                if sy < 0 || sy >= alto as i64 {
                    continue;
                }
                for dx in -alcance..=alcance {
                    let sx = x as i64 + dx;
                    if sx < 0 || sx >= ancho as i64 {
                        continue;
                    }
                    let dist = ((dx * dx + dy * dy) as f64).sqrt();
                    let peso = (radio + 0.5 - dist).clamp(0., 1.);
                    if peso == 0. {
                        continue;
                    }
                    let fuente = imagen[sy as usize * ancho + sx as usize];
                    for c in 0..4 {
                        suma[c] += peso * fuente[c] as f64;
                    }
                    peso_total += peso;
                }
            }
            // peso_total > 0 siempre: el propio píxel pesa 1 si radio>0.
            salida[i] = std::array::from_fn(|c| (suma[c] / peso_total) as f32);
        }
    }
    Ok(ResultadoDof {
        imagen: salida,
        radio_recortado_en,
        profundidad_invalida,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// 50 mm f/2, foco a 2 m, sensor full-frame (24 mm de alto).
    fn optica() -> Optica {
        Optica {
            focal_mm: 50.,
            apertura: 2.,
            foco_m: 2.,
            sensor_alto_mm: 24.,
        }
    }

    #[test]
    fn circulo_confusion_contra_formula_y_limites() {
        let o = optica();
        // En foco: cero exacto. Infinito (aprox. 10^7 m): f²/(N(s−f)).
        assert_eq!(o.circulo_confusion_mm(2.).unwrap(), 0.);
        let infinito = 50f64.powi(2) / (2. * (2000. - 50.));
        let lejos = o.circulo_confusion_mm(1e7).unwrap();
        assert!(
            (lejos - infinito).abs() / infinito < 1e-6,
            "{lejos} vs {infinito}"
        );
        // A 1 m (mitad del foco): 2500·1000/(2·1000·1950) = 0.6410… mm.
        let cerca = o.circulo_confusion_mm(1.).unwrap();
        assert!((cerca - 2500. * 1000. / (2. * 1000. * 1950.)).abs() < 1e-12);
        // Cerrar el diafragma a f/8 divide el círculo entre 4 exactos.
        let cerrada = Optica { apertura: 8., ..o };
        assert!((cerrada.circulo_confusion_mm(1.).unwrap() - cerca / 4.).abs() < 1e-15);
        // En píxeles: 0.641 mm sobre sensor de 24 mm a 1080 px = 28.8 px.
        let px = o.circulo_confusion_px(1., 1080).unwrap();
        assert!((px - cerca / 24. * 1080.).abs() < 1e-9);
        // Distancias y ópticas imposibles: error nombrado, sin pánico.
        assert!(o.circulo_confusion_mm(0.).is_err());
        assert!(o.circulo_confusion_mm(f64::NAN).is_err());
        assert!(Optica { foco_m: 0.04, ..o }.validar().is_err()); // foco < focal
        assert!(Optica { apertura: 0., ..o }.validar().is_err());
    }

    #[test]
    fn hiperfocal_y_limites_son_oraculo_del_circulo() {
        // Círculo aceptable clásico full-frame: 0.03 mm.
        let coc = 0.03;
        let hiperfocal = optica().hiperfocal_m(coc).unwrap();
        // H = f + f²/(N·c) = 50 + 2500/0.06 mm = 41.7166… m.
        assert!((hiperfocal - (50. + 2500. / 0.06) / 1000.).abs() < 1e-12);
        // Enfocando a la hiperfocal: cercano = H/2 (aprox. exacta de la
        // fórmula: s/(1+k) con k=1), lejano = infinito, y el círculo en
        // el cercano y en el infinito vale el máximo.
        let enfocada = Optica {
            foco_m: hiperfocal,
            ..optica()
        };
        let (cercano, lejano) = enfocada.limites_foco_m(coc).unwrap();
        assert_eq!(lejano, f64::INFINITY);
        assert!((cercano - hiperfocal / 2.).abs() / hiperfocal < 1e-9);
        assert!((enfocada.circulo_confusion_mm(cercano).unwrap() - coc).abs() < 1e-9);
        // En el límite d→∞ el círculo es el máximo; a 1e9 m el factor
        // |d−s|/d difiere de 1 en s/d ≈ 4e-8.
        assert!((enfocada.circulo_confusion_mm(1e9).unwrap() - coc).abs() / coc < 1e-6);
        // Foco corto (2 m): ambos límites finitos y el círculo en ellos
        // es el máximo; dentro del intervalo es menor.
        let (cercano, lejano) = optica().limites_foco_m(coc).unwrap();
        assert!(cercano < 2. && lejano > 2.);
        for d in [cercano, lejano] {
            assert!(
                (optica().circulo_confusion_mm(d).unwrap() - coc).abs() < 1e-9,
                "d={d}"
            );
        }
        assert!(optica().circulo_confusion_mm(2.).unwrap() < coc);
    }

    #[test]
    fn foco_exacto_identidad_y_uniforme_intacto() {
        let (ancho, alto) = (32usize, 24usize);
        let imagen: Vec<[f32; 4]> = (0..ancho * alto)
            .map(|i| [(i % 7) as f32 / 7., (i % 5) as f32 / 5., 0.25, 1.])
            .collect();
        // Todo en foco: identidad bit a bit.
        let en_foco = vec![2f32; ancho * alto];
        let r = profundidad_campo(&imagen, &en_foco, ancho, alto, &optica(), 16.).unwrap();
        assert_eq!(r.imagen, imagen);
        assert_eq!(r.radio_recortado_en, 0);
        assert_eq!(r.profundidad_invalida, 0);
        // Campo uniforme con profundidad extrema y variada: intacto
        // (pesos renormalizados, también en bordes).
        let uniforme = vec![[0.3, 0.6, 0.9, 1.]; ancho * alto];
        let profundidades: Vec<f32> = (0..ancho * alto)
            .map(|i| 0.3 + (i % 13) as f32 * 0.7)
            .collect();
        let r = profundidad_campo(&uniforme, &profundidades, ancho, alto, &optica(), 16.).unwrap();
        for p in &r.imagen {
            for c in 0..4 {
                assert!((p[c] - uniforme[0][c]).abs() < 1e-6, "{p:?}");
            }
        }
    }

    #[test]
    fn borde_escalon_anchura_y_simetria_del_disco() {
        // Escalón vertical blanco|negro, todo a 1 m con foco a 2 m.
        // Radio óptico a alto 100: coc_px = 0.6410/24·100 = 2.6709 px,
        // radio 1.3355 px. La transición debe ser monótona, simétrica
        // (0.5 en el borde) y nula a más de radio+1 del borde.
        let (ancho, alto) = (64usize, 100usize);
        let imagen: Vec<[f32; 4]> = (0..ancho * alto)
            .map(|i| {
                if i % ancho < ancho / 2 {
                    [1., 1., 1., 1.]
                } else {
                    [0., 0., 0., 1.]
                }
            })
            .collect();
        let profundidad = vec![1f32; ancho * alto];
        let r = profundidad_campo(&imagen, &profundidad, ancho, alto, &optica(), 16.).unwrap();
        let fila = alto / 2 * ancho;
        let radio = optica().circulo_confusion_px(1., alto).unwrap() / 2.;
        assert!((radio - 1.3355).abs() < 1e-3, "radio {radio}");
        // Monótona decreciente cruzando el borde.
        for x in ancho / 2 - 4..ancho / 2 + 4 {
            assert!(r.imagen[fila + x][0] >= r.imagen[fila + x + 1][0]);
        }
        // Simetría del disco: v(centro−1) + v(centro) = 1 (borde entre
        // los píxeles 31 y 32) dentro de redondeo f32.
        let suma = r.imagen[fila + ancho / 2 - 1][0] + r.imagen[fila + ancho / 2][0];
        assert!((suma - 1.).abs() < 1e-6, "suma {suma}");
        // Lejos del borde (> radio+1): valores originales exactos.
        assert_eq!(r.imagen[fila + ancho / 2 - 4][0], 1.);
        assert_eq!(r.imagen[fila + ancho / 2 + 3][0], 0.);
        // Y el píxel del borde está de verdad mezclado (no identidad).
        let borde = r.imagen[fila + ancho / 2 - 1][0];
        assert!(borde > 0.5 && borde < 1., "borde {borde}");
    }

    #[test]
    fn frontera_contada_y_errores_sin_panico() {
        let (ancho, alto) = (8usize, 8usize);
        let imagen = vec![[0.5, 0.5, 0.5, 1.]; ancho * alto];
        // Mitad con profundidad inválida (huecos), mitad muy cerca
        // (radio óptico enorme que se recorta al máximo pedido).
        let mut profundidad = vec![0.1f32; ancho * alto];
        for d in profundidad.iter_mut().take(ancho * alto / 2) {
            *d = f32::NAN;
        }
        let r = profundidad_campo(&imagen, &profundidad, ancho, alto, &optica(), 2.).unwrap();
        assert_eq!(r.profundidad_invalida, ancho * alto / 2);
        assert_eq!(r.radio_recortado_en, ancho * alto / 2);
        // Errores nombrados: dimensiones, no finitos, radio imposible.
        assert!(profundidad_campo(&imagen, &profundidad, ancho, alto + 1, &optica(), 2.).is_err());
        assert!(profundidad_campo(&imagen, &profundidad, 0, alto, &optica(), 2.).is_err());
        let mut mala = imagen.clone();
        mala[0][0] = f32::INFINITY;
        assert!(matches!(
            profundidad_campo(&mala, &profundidad, ancho, alto, &optica(), 2.),
            Err(ErrorProfundidad::EntradaNoFinita)
        ));
        assert!(profundidad_campo(&imagen, &profundidad, ancho, alto, &optica(), 1000.).is_err());
        assert!(
            profundidad_campo(&imagen, &profundidad, ancho, alto, &optica(), f64::NAN).is_err()
        );
    }
}
