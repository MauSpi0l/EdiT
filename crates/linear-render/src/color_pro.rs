//! Color profesional tipo página de color (investigación DaVinci
//! 2026-12-28): primarias lift/gamma/gain/offset, curvas (custom,
//! tono contra tono/saturación/luminancia, luminancia contra
//! saturación), cualificador HSL con suavidad, ventanas de poder
//! con feather que siguen la trayectoria predicha, nodo «outside»,
//! scopes como QC e igualación entre planos. Todo determinista,
//! en el grafo residente, dominio declarado por operación:
//! primarias en lineal, curvas/cualificador en perceptual.

use crate::compositor::Pixel;
use crate::prediccion::Prediccion;
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------- primarias
/// Ruedas primarias: lift (sombras), gamma (medios), gain (luces),
/// offset (todo). Valores por canal en lineal; neutro = 0/1/1/0.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Primarias {
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
    pub offset: [f32; 3],
}
impl Default for Primarias {
    fn default() -> Self {
        Self {
            lift: [0.0; 3],
            gamma: [1.0; 3],
            gain: [1.0; 3],
            offset: [0.0; 3],
        }
    }
}
impl Primarias {
    pub fn validar(&self) -> Result<(), String> {
        let ok = self.lift.iter().all(|v| (-1.0..=1.0).contains(v))
            && self.gamma.iter().all(|v| (0.1..=4.0).contains(v))
            && self.gain.iter().all(|v| (0.0..=8.0).contains(v))
            && self.offset.iter().all(|v| (-1.0..=1.0).contains(v));
        if ok {
            Ok(())
        } else {
            Err("primarias fuera de cotas".into())
        }
    }
    pub fn aplicar(&self, p: Pixel) -> Pixel {
        // Fórmula clásica lift/gamma/gain con pivote en medios:
        // out = gain * (in + lift*(1-in))^(1/gamma) + offset, con
        // signo preservado para valores fuera de [0,1] (HDR/log).
        let rgb = std::array::from_fn(|i| {
            let v = p.rgb[i];
            let levantado = v + self.lift[i] * (1.0 - v.clamp(0.0, 1.0));
            let signo = levantado.signum();
            let gamma = signo * levantado.abs().powf(1.0 / self.gamma[i]);
            gamma * self.gain[i] + self.offset[i]
        });
        Pixel { rgb, a: p.a }
    }
}

// ---------------------------------------------------------------- curvas
/// Curva por puntos de control (x,y en [0,1]), interpolación
/// monótona suave (Catmull-Rom acotada). Fuera de rango extrapola
/// con la pendiente del borde, declarado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curva {
    pub puntos: Vec<[f32; 2]>,
}
impl Curva {
    pub fn identidad() -> Self {
        Self {
            puntos: vec![[0.0, 0.0], [1.0, 1.0]],
        }
    }
    pub fn validar(&self) -> Result<(), String> {
        if self.puntos.len() < 2 || self.puntos.len() > 32 {
            return Err("curva fuera de presupuesto (2..=32 puntos)".into());
        }
        if self
            .puntos
            .iter()
            .any(|p| !p.iter().all(|v| v.is_finite()))
            || self.puntos.windows(2).any(|w| w[0][0] >= w[1][0])
        {
            return Err("curva con puntos no crecientes en x".into());
        }
        Ok(())
    }
    pub fn evaluar(&self, x: f32) -> f32 {
        let p = &self.puntos;
        if x <= p[0][0] {
            let pendiente = (p[1][1] - p[0][1]) / (p[1][0] - p[0][0]);
            return p[0][1] + (x - p[0][0]) * pendiente;
        }
        if x >= p[p.len() - 1][0] {
            let n = p.len();
            let pendiente = (p[n - 1][1] - p[n - 2][1]) / (p[n - 1][0] - p[n - 2][0]);
            return p[n - 1][1] + (x - p[n - 1][0]) * pendiente;
        }
        let i = p.partition_point(|q| q[0] <= x) - 1;
        let (x0, y0) = (p[i][0], p[i][1]);
        let (x1, y1) = (p[i + 1][0], p[i + 1][1]);
        let t = (x - x0) / (x1 - x0);
        // Hermite con pendientes de vecinos, acotada al tramo.
        let m0 = if i == 0 {
            (y1 - y0) / (x1 - x0)
        } else {
            (y1 - p[i - 1][1]) / (x1 - p[i - 1][0])
        };
        let m1 = if i + 2 >= p.len() {
            (y1 - y0) / (x1 - x0)
        } else {
            (p[i + 2][1] - y0) / (p[i + 2][0] - x0)
        };
        let (t2, t3) = (t * t, t * t * t);
        let h = (2.0 * t3 - 3.0 * t2 + 1.0) * y0
            + (t3 - 2.0 * t2 + t) * (x1 - x0) * m0
            + (-2.0 * t3 + 3.0 * t2) * y1
            + (t3 - t2) * (x1 - x0) * m1;
        h.clamp(y0.min(y1) - 0.25, y0.max(y1) + 0.25)
    }
}

/// Curvas HSL: tono→tono (desplazamiento en vueltas), tono→sat,
/// tono→lum, lum→sat. Dominio perceptual declarado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvasHsl {
    pub tono_tono: Curva,
    pub tono_sat: Curva,
    pub tono_lum: Curva,
    pub lum_sat: Curva,
}
impl Default for CurvasHsl {
    fn default() -> Self {
        // Identidad: tono→tono y factores 1 en el resto.
        let uno = Curva {
            puntos: vec![[0.0, 1.0], [1.0, 1.0]],
        };
        Self {
            tono_tono: Curva::identidad(),
            tono_sat: uno.clone(),
            tono_lum: uno.clone(),
            lum_sat: uno,
        }
    }
}

pub fn rgb_a_hsl(rgb: [f32; 3]) -> [f32; 3] {
    let max = rgb.iter().cloned().fold(f32::MIN, f32::max);
    let min = rgb.iter().cloned().fold(f32::MAX, f32::min);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-9 {
        return [0.0, 0.0, l];
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == rgb[0] {
        ((rgb[1] - rgb[2]) / d).rem_euclid(6.0)
    } else if max == rgb[1] {
        (rgb[2] - rgb[0]) / d + 2.0
    } else {
        (rgb[0] - rgb[1]) / d + 4.0
    } / 6.0;
    [h.rem_euclid(1.0), s.clamp(0.0, 1.0), l]
}

pub fn hsl_a_rgb(hsl: [f32; 3]) -> [f32; 3] {
    let [h, s, l] = hsl;
    if s < 1e-9 {
        return [l; 3];
    }
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h * 6.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let base = match (h.rem_euclid(1.0) * 6.0) as usize {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    base.map(|v| v + m)
}

impl CurvasHsl {
    pub fn validar(&self) -> Result<(), String> {
        self.tono_tono.validar()?;
        self.tono_sat.validar()?;
        self.tono_lum.validar()?;
        self.lum_sat.validar()
    }
    pub fn aplicar(&self, p: Pixel) -> Pixel {
        // Perceptual: raíz cuadrada como aproximación declarada.
        let perceptual = p.rgb.map(|v| v.max(0.0).sqrt());
        let [h, s, l] = rgb_a_hsl(perceptual);
        let h2 = self.tono_tono.evaluar(h).rem_euclid(1.0);
        let s2 = (s * self.tono_sat.evaluar(h) * self.lum_sat.evaluar(l.clamp(0.0, 1.0)))
            .clamp(0.0, 1.0);
        let l2 = l * self.tono_lum.evaluar(h);
        let rgb = hsl_a_rgb([h2, s2, l2]).map(|v| v.max(0.0).powi(2));
        Pixel { rgb, a: p.a }
    }
}

// ----------------------------------------------------------- cualificador
/// Cualificador HSL: selecciona por tono/saturación/luminancia con
/// suavidad por eje. No cambia la imagen: produce la máscara que
/// limita la corrección secundaria (o su inversa, nodo outside).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cualificador {
    pub tono_centro: f32,
    pub tono_ancho: f32,
    pub sat_min: f32,
    pub sat_max: f32,
    pub lum_min: f32,
    pub lum_max: f32,
    pub suavidad: f32,
}
impl Default for Cualificador {
    fn default() -> Self {
        Self {
            tono_centro: 0.08,
            tono_ancho: 0.1,
            sat_min: 0.1,
            sat_max: 1.0,
            lum_min: 0.0,
            lum_max: 1.0,
            suavidad: 0.05,
        }
    }
}
impl Cualificador {
    pub fn validar(&self) -> Result<(), String> {
        let ok = (0.0..=1.0).contains(&self.tono_centro)
            && (0.001..=0.5).contains(&self.tono_ancho)
            && (0.0..=1.0).contains(&self.sat_min)
            && (0.0..=1.0).contains(&self.sat_max)
            && self.sat_min <= self.sat_max
            && (0.0..=1.0).contains(&self.lum_min)
            && (0.0..=1.0).contains(&self.lum_max)
            && self.lum_min <= self.lum_max
            && (0.0..=0.5).contains(&self.suavidad);
        if ok {
            Ok(())
        } else {
            Err("cualificador fuera de cotas".into())
        }
    }
    fn banda(v: f32, min: f32, max: f32, suavidad: f32) -> f32 {
        let dentro = ((v - min) / suavidad.max(1e-6)).clamp(0.0, 1.0);
        let fuera = ((max - v) / suavidad.max(1e-6)).clamp(0.0, 1.0);
        dentro.min(fuera)
    }
    /// Máscara 0..=1 del píxel (perceptual, como el cualificador).
    pub fn mascara(&self, p: Pixel) -> f32 {
        let perceptual = p.rgb.map(|v| v.max(0.0).sqrt());
        let [h, s, l] = rgb_a_hsl(perceptual);
        let dh = (h - self.tono_centro).abs();
        let dh = dh.min(1.0 - dh);
        let tono = (1.0 - (dh - self.tono_ancho / 2.0) / self.suavidad.max(1e-6))
            .clamp(0.0, 1.0);
        tono * Self::banda(s, self.sat_min, self.sat_max, self.suavidad)
            * Self::banda(l, self.lum_min, self.lum_max, self.suavidad)
    }
}

// ---------------------------------------------------------------- ventana
/// Ventana de poder: círculo, rectángulo o gradiente lineal, con
/// feather. Puede seguir la trayectoria predicha del sujeto.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "forma", rename_all = "snake_case")]
pub enum Ventana {
    Circulo {
        centro: [f32; 2],
        radio: [f32; 2],
        feather: f32,
    },
    Rectangulo {
        centro: [f32; 2],
        mitad: [f32; 2],
        feather: f32,
    },
    Gradiente {
        desde: f32,
        hasta: f32,
        horizontal: bool,
    },
}
impl Ventana {
    pub fn validar(&self) -> Result<(), String> {
        match self {
            Self::Circulo {
                centro,
                radio,
                feather,
            } => {
                if centro.iter().any(|v| !(-1.0..=2.0).contains(v))
                    || radio.iter().any(|v| !(0.001..=2.0).contains(v))
                    || !(0.0..=1.0).contains(feather)
                {
                    return Err("ventana circular fuera de cotas".into());
                }
            }
            Self::Rectangulo {
                centro,
                mitad,
                feather,
            } => {
                if centro.iter().any(|v| !(-1.0..=2.0).contains(v))
                    || mitad.iter().any(|v| !(0.001..=2.0).contains(v))
                    || !(0.0..=1.0).contains(feather)
                {
                    return Err("ventana rectangular fuera de cotas".into());
                }
            }
            Self::Gradiente { desde, hasta, .. } => {
                if !(-1.0..=2.0).contains(desde) || !(-1.0..=2.0).contains(hasta) || desde == hasta
                {
                    return Err("gradiente fuera de cotas".into());
                }
            }
        }
        Ok(())
    }
    /// Máscara en coordenadas normalizadas [0,1]². Con predicción,
    /// el centro sigue al sujeto (desplazamiento desde el centro
    /// declarado al marcar, escala de la ventana con el sujeto).
    pub fn mascara(&self, uv: [f32; 2], prediccion: Option<&Prediccion>) -> f32 {
        let (desplaza, escala) = match prediccion {
            Some(p) => (
                [p.centro[0] as f32 - 0.5, p.centro[1] as f32 - 0.5],
                p.escala as f32,
            ),
            None => ([0.0, 0.0], 1.0),
        };
        match *self {
            Self::Circulo {
                centro,
                radio,
                feather,
            } => {
                let c = [centro[0] + desplaza[0], centro[1] + desplaza[1]];
                let d = (((uv[0] - c[0]) / (radio[0] * escala)).powi(2)
                    + ((uv[1] - c[1]) / (radio[1] * escala)).powi(2))
                .sqrt();
                (1.0 - (d - 1.0) / feather.max(1e-6)).clamp(0.0, 1.0)
            }
            Self::Rectangulo {
                centro,
                mitad,
                feather,
            } => {
                let c = [centro[0] + desplaza[0], centro[1] + desplaza[1]];
                let dx = (uv[0] - c[0]).abs() / (mitad[0] * escala);
                let dy = (uv[1] - c[1]).abs() / (mitad[1] * escala);
                let d = dx.max(dy);
                (1.0 - (d - 1.0) / feather.max(1e-6)).clamp(0.0, 1.0)
            }
            Self::Gradiente {
                desde,
                hasta,
                horizontal,
            } => {
                let v = if horizontal { uv[0] } else { uv[1] };
                ((v - desde) / (hasta - desde)).clamp(0.0, 1.0)
            }
        }
    }
}

/// Corrección secundaria: cualificador Y ventana limitan dónde
/// actúa el look; `outside` invierte la selección (todo menos eso).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Secundaria {
    pub cualificador: Option<Cualificador>,
    pub ventana: Option<Ventana>,
    pub outside: bool,
    pub primarias: Primarias,
    pub sigue_sujeto: bool,
}
impl Secundaria {
    pub fn validar(&self) -> Result<(), String> {
        if let Some(c) = &self.cualificador {
            c.validar()?;
        }
        if let Some(v) = &self.ventana {
            v.validar()?;
        }
        self.primarias.validar()
    }
    pub fn aplicar(
        &self,
        p: Pixel,
        uv: [f32; 2],
        prediccion: Option<&Prediccion>,
    ) -> Pixel {
        let mut mascara = 1.0f32;
        if let Some(c) = &self.cualificador {
            mascara *= c.mascara(p);
        }
        if let Some(v) = &self.ventana {
            mascara *= v.mascara(uv, if self.sigue_sujeto { prediccion } else { None });
        }
        if self.outside {
            mascara = 1.0 - mascara;
        }
        if mascara <= 0.0 {
            return p;
        }
        let corregido = self.primarias.aplicar(p);
        p.mix(corregido, mascara)
    }
}

// ----------------------------------------------------------------- scopes
/// Scopes como QC medible: waveform/parade/vectorscope/histograma
/// resumidos en números con unidades y etapa declaradas.
#[derive(Clone, Debug, Serialize)]
pub struct ScopesQc {
    pub etapa: String,
    pub luma_min: f32,
    pub luma_max: f32,
    pub luma_media: f32,
    /// Fracción de píxeles recortados en luces/sombras (perceptual).
    pub recorte_luces: f32,
    pub recorte_sombras: f32,
    /// Medias por canal (parade): desbalance = tinte medido.
    pub parade_media: [f32; 3],
    /// Distancia media a la línea de tono de piel del vectorscope
    /// (solo píxeles con saturación suficiente); None sin evidencia.
    pub piel_distancia: Option<f32>,
    pub histograma: [u32; 16],
    /// Dentro de rango legal de entrega (perceptual 0..=1).
    pub legal: bool,
}

pub fn scopes_qc(pixeles: &[Pixel], etapa: &str) -> ScopesQc {
    let n = pixeles.len().max(1) as f32;
    let mut luma_min = f32::MAX;
    let mut luma_max = f32::MIN;
    let mut suma_luma = 0.0f32;
    let mut suma_canal = [0.0f32; 3];
    let mut luces = 0usize;
    let mut sombras = 0usize;
    let mut histograma = [0u32; 16];
    let mut piel_suma = 0.0f32;
    let mut piel_n = 0usize;
    for p in pixeles {
        let perceptual = p.rgb.map(|v| v.max(0.0).sqrt());
        let luma = 0.2126 * perceptual[0] + 0.7152 * perceptual[1] + 0.0722 * perceptual[2];
        luma_min = luma_min.min(luma);
        luma_max = luma_max.max(luma);
        suma_luma += luma;
        for i in 0..3 {
            suma_canal[i] += perceptual[i];
        }
        if perceptual.iter().any(|v| *v >= 0.999) {
            luces += 1;
        }
        if perceptual.iter().all(|v| *v <= 0.001) {
            sombras += 1;
        }
        let bin = (luma.clamp(0.0, 0.999) * 16.0) as usize;
        histograma[bin] += 1;
        let [h, s, _] = rgb_a_hsl(perceptual);
        if s > 0.15 {
            // Línea de piel: tono ≈ 0.08 vueltas en el vectorscope.
            let dh = (h - 0.08).abs().min(1.0 - (h - 0.08).abs());
            if dh < 0.06 {
                piel_suma += dh;
                piel_n += 1;
            }
        }
    }
    ScopesQc {
        etapa: etapa.to_string(),
        luma_min,
        luma_max,
        luma_media: suma_luma / n,
        recorte_luces: luces as f32 / n,
        recorte_sombras: sombras as f32 / n,
        parade_media: suma_canal.map(|v| v / n),
        piel_distancia: (piel_n > 0).then(|| piel_suma / piel_n as f32),
        histograma,
        legal: luma_min >= -0.001 && luma_max <= 1.001,
    }
}

// ----------------------------------------------------------- igualación
/// Igualación entre planos (shot match determinista): primarias
/// que llevan media/desviación por canal del plano al de
/// referencia. Sin evidencia (plano plano) se abstiene.
pub fn igualar_plano(
    plano: &[Pixel],
    referencia: &[Pixel],
) -> Result<Primarias, String> {
    fn stats(pixeles: &[Pixel]) -> ([f32; 3], [f32; 3]) {
        let n = pixeles.len().max(1) as f32;
        let media = std::array::from_fn(|i| pixeles.iter().map(|p| p.rgb[i]).sum::<f32>() / n);
        let desv = std::array::from_fn(|i| {
            (pixeles
                .iter()
                .map(|p| (p.rgb[i] - media[i]).powi(2))
                .sum::<f32>()
                / n)
                .sqrt()
        });
        (media, desv)
    }
    if plano.is_empty() || referencia.is_empty() {
        return Err("igualación sin material: se abstiene".into());
    }
    let (media, desv) = stats(plano);
    let (media_ref, desv_ref) = stats(referencia);
    if desv.iter().all(|d| *d < 1e-4) {
        return Err("plano sin variación medible: igualación se abstiene".into());
    }
    // Canal constante: ganancia 1 y solo offset de media, declarado.
    let gain = std::array::from_fn(|i| {
        if desv[i] < 1e-4 {
            1.0
        } else {
            (desv_ref[i] / desv[i]).clamp(0.25, 4.0)
        }
    });
    let offset = std::array::from_fn(|i| media_ref[i] - media[i] * gain[i]);
    Ok(Primarias {
        lift: [0.0; 3],
        gamma: [1.0; 3],
        gain,
        offset,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(rgb: [f32; 3]) -> Pixel {
        Pixel::from_straight(rgb, 1.0)
    }

    #[test]
    fn primarias_neutras_identidad_y_lift_sube_sombras() {
        let p = px([0.04, 0.25, 0.64]);
        assert_eq!(Primarias::default().aplicar(p).rgb, p.rgb);
        let lift = Primarias {
            lift: [0.1; 3],
            ..Primarias::default()
        };
        assert!(lift.aplicar(p).rgb[0] > p.rgb[0]);
        // Las luces casi no se mueven con lift.
        let blanco = lift.aplicar(px([1.0, 1.0, 1.0]));
        assert!((blanco.rgb[0] - 1.0).abs() < 0.02);
    }

    #[test]
    fn curva_s_pasa_por_sus_puntos() {
        let s = Curva {
            puntos: vec![[0.0, 0.0], [0.25, 0.15], [0.75, 0.85], [1.0, 1.0]],
        };
        s.validar().unwrap();
        assert!((s.evaluar(0.25) - 0.15).abs() < 1e-6);
        assert!((s.evaluar(0.75) - 0.85).abs() < 1e-6);
        assert!(s.evaluar(0.5) > 0.45 && s.evaluar(0.5) < 0.55);
    }

    #[test]
    fn cualificador_selecciona_piel_no_cielo() {
        let c = Cualificador::default();
        let piel = px([0.45, 0.25, 0.16]);
        let cielo = px([0.1, 0.25, 0.6]);
        assert!(c.mascara(piel) > 0.5, "{}", c.mascara(piel));
        assert!(c.mascara(cielo) < 0.1, "{}", c.mascara(cielo));
    }

    #[test]
    fn ventana_sigue_prediccion_y_outside_invierte() {
        let ventana = Ventana::Circulo {
            centro: [0.5, 0.5],
            radio: [0.2, 0.2],
            feather: 0.05,
        };
        assert_eq!(ventana.mascara([0.5, 0.5], None), 1.0);
        assert_eq!(ventana.mascara([0.95, 0.95], None), 0.0);
        let pred = Prediccion {
            cuadro: 10,
            centro: [0.8, 0.5],
            escala: 1.0,
            confianza: 0.9,
            extrapolada: true,
        };
        assert_eq!(ventana.mascara([0.8, 0.5], Some(&pred)), 1.0);
        let secundaria = Secundaria {
            cualificador: None,
            ventana: Some(ventana),
            outside: true,
            primarias: Primarias {
                gain: [2.0; 3],
                ..Primarias::default()
            },
            sigue_sujeto: false,
        };
        let dentro = secundaria.aplicar(px([0.25; 3]), [0.5, 0.5], None);
        let fuera = secundaria.aplicar(px([0.25; 3]), [0.95, 0.95], None);
        assert!((dentro.rgb[0] - 0.25).abs() < 1e-6);
        assert!((fuera.rgb[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn scopes_qc_mide_recorte_y_parade() {
        let pixeles = vec![px([1.0, 1.0, 1.0]), px([0.0, 0.0, 0.0]), px([0.25, 0.25, 0.25])];
        let qc = scopes_qc(&pixeles, "salida 709");
        assert!(qc.recorte_luces > 0.3);
        assert!(qc.recorte_sombras > 0.3);
        assert_eq!(qc.histograma.iter().sum::<u32>(), 3);
        assert!(qc.legal);
    }

    #[test]
    fn igualacion_acerca_medias_entre_planos() {
        let plano: Vec<Pixel> = (0..100)
            .map(|i| px([0.1 + i as f32 * 0.001, 0.2, 0.3]))
            .collect();
        let referencia: Vec<Pixel> = (0..100)
            .map(|i| px([0.3 + i as f32 * 0.002, 0.2, 0.3]))
            .collect();
        let primarias = igualar_plano(&plano, &referencia).unwrap();
        let media = |v: &[Pixel]| v.iter().map(|p| p.rgb[0]).sum::<f32>() / v.len() as f32;
        let corregido: Vec<Pixel> = plano.iter().map(|p| primarias.aplicar(*p)).collect();
        assert!((media(&corregido) - media(&referencia)).abs() < 0.01);
        assert!(igualar_plano(&[px([0.5; 3])], &referencia).is_err());
    }

    #[test]
    fn curvas_hsl_identidad_y_tono_sat() {
        let p = px([0.5, 0.2, 0.1]);
        let id = CurvasHsl::default().aplicar(p);
        for i in 0..3 {
            assert!((id.rgb[i] - p.rgb[i]).abs() < 1e-5);
        }
        let mut curvas = CurvasHsl::default();
        curvas.tono_sat = Curva {
            puntos: vec![[0.0, 0.0], [1.0, 0.0]],
        };
        let gris = curvas.aplicar(p);
        assert!((gris.rgb[0] - gris.rgb[1]).abs() < 1e-5);
    }
}
