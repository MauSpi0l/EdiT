//! Cuentagotas de color de escena (bloque final 2026-12-28).
//!
//! Señalar un color en el cuadro compuesto y convertirlo, en un gesto,
//! en corrección/capa de color journalada con procedencia, o en color
//! de elemento. Medición determinista sin semántica: mediana por canal
//! en luz lineal sobre el parche elegido, lectura honesta de recorte
//! (clipping) y varianza, y abstención para corrección automática
//! cuando el parche no es fiable. La corrección es un ajuste inverso
//! acotado (ganancias por canal) hacia neutro o hacia un color
//! objetivo, con residual declarado si las cotas no dejan llegar.
//!
//! Superficie de editor: motivos en lenguaje de color («neutralizar
//! el parche…», «capa de color…»); la procedencia técnica (fuente,
//! cuadro, posición) viaja en el payload y en el inspector avanzado.

use super::{Result, commands, err, primitivas, timeline_color};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Radio de parche admitido en píxeles (0 = 1 px, 1 = 3×3, 4 = 9×9).
pub const RADIOS: [u32; 3] = [0, 1, 4];
/// Fracción de píxeles recortados (0 o 255 en algún canal) sobre la
/// que la corrección automática se abstiene: el color medido miente.
pub const MAX_RECORTE_PPM: u32 = 100_000;
/// Varianza (desviación típica en luz lineal, ppm) sobre la que el
/// parche se considera borde/textura y la corrección se abstiene.
pub const MAX_DESVIACION_PPM: u32 = 60_000;
/// Cotas físicas de ganancia por canal.
pub const GANANCIA_MIN_PPM: u32 = 250_000;
pub const GANANCIA_MAX_PPM: u32 = 4_000_000;

fn hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Muestra medida del parche: mediana en luz lineal + lectura honesta.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Muestra {
    /// Mediana por canal en luz lineal, ppm de 1,0.
    pub lineal_ppm: [u32; 3],
    /// Mediana por canal en sRGB 0..=255 (lo que se ve en pantalla).
    pub srgb: [u8; 3],
    /// Luminancia lineal (Rec.709) de la mediana, ppm.
    pub luminancia_ppm: u32,
    /// Fracción de píxeles del parche con algún canal recortado, ppm.
    pub recorte_ppm: u32,
    /// Desviación típica máxima por canal en luz lineal, ppm.
    pub desviacion_ppm: u32,
    pub pixeles: u32,
}

impl Muestra {
    /// ¿El parche es fiable para corrección automática?
    pub fn fiable(&self) -> std::result::Result<(), String> {
        if self.recorte_ppm > MAX_RECORTE_PPM {
            return Err(format!(
                "el parche está recortado en luces o sombras ({:.0} % de píxeles en el límite): elige un punto con detalle para neutralizar; el color tal cual sí puede usarse como color de elemento",
                self.recorte_ppm as f64 / 10_000.0
            ));
        }
        if self.desviacion_ppm > MAX_DESVIACION_PPM {
            return Err(format!(
                "el parche mezcla colores distintos (variación {:.3} en luz lineal): acerca el punto a una zona uniforme o reduce el tamaño de muestra",
                self.desviacion_ppm as f64 / 1_000_000.0
            ));
        }
        if self.lineal_ppm.iter().any(|v| *v < 2_000) {
            return Err(
                "el parche es casi negro: no hay color que neutralizar con fiabilidad; elige un punto con luz"
                    .into(),
            );
        }
        Ok(())
    }
    /// Color de elemento en milésimas lineales (sólido/keying/texto).
    pub fn rgb_milli(&self) -> [u16; 3] {
        self.lineal_ppm.map(|v| (v / 1000).min(1000) as u16)
    }
}

fn srgb_a_lineal(v: u8) -> f64 {
    let x = v as f64 / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn mediana(mut valores: Vec<f64>) -> f64 {
    valores.sort_by(|a, b| a.total_cmp(b));
    let n = valores.len();
    if n % 2 == 1 {
        valores[n / 2]
    } else {
        (valores[n / 2 - 1] + valores[n / 2]) / 2.0
    }
}

/// Muestrea el cuadro compuesto (RGB8 sRGB, el mismo que ve la
/// persona en preview) en la posición ppm elegida. Mediana en luz
/// lineal: resiste ruido y bordes mejor que la media.
pub fn muestrear(
    rgb8: &[u8],
    ancho: usize,
    alto: usize,
    x_ppm: u32,
    y_ppm: u32,
    radio: u32,
) -> Result<Muestra> {
    if ancho == 0 || alto == 0 || rgb8.len() != ancho * alto * 3 {
        return Err(err("Cuentagotas: cuadro compuesto inválido"));
    }
    if x_ppm > 1_000_000 || y_ppm > 1_000_000 || !RADIOS.contains(&radio) {
        return Err(err(
            "Cuentagotas: posición fuera del cuadro o tamaño de muestra no admitido (1 px, 3×3, 9×9)",
        ));
    }
    let cx = (x_ppm as usize * (ancho - 1)) / 1_000_000;
    let cy = (y_ppm as usize * (alto - 1)) / 1_000_000;
    let r = radio as usize;
    let (x0, x1) = (cx.saturating_sub(r), (cx + r).min(ancho - 1));
    let (y0, y1) = (cy.saturating_sub(r), (cy + r).min(alto - 1));
    let mut lineal: [Vec<f64>; 3] = Default::default();
    let mut crudo: [Vec<f64>; 3] = Default::default();
    let mut recortados = 0usize;
    let mut total = 0usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = &rgb8[(y * ancho + x) * 3..][..3];
            if p.iter().any(|v| *v == 0 || *v == 255) {
                recortados += 1;
            }
            for c in 0..3 {
                lineal[c].push(srgb_a_lineal(p[c]));
                crudo[c].push(p[c] as f64);
            }
            total += 1;
        }
    }
    let mut lineal_ppm = [0u32; 3];
    let mut srgb = [0u8; 3];
    let mut desviacion = 0f64;
    for c in 0..3 {
        let med = mediana(lineal[c].clone());
        lineal_ppm[c] = (med * 1_000_000.0).round().clamp(0.0, 1_000_000.0) as u32;
        srgb[c] = mediana(crudo[c].clone()).round().clamp(0.0, 255.0) as u8;
        let media = lineal[c].iter().sum::<f64>() / total as f64;
        let var = lineal[c]
            .iter()
            .map(|v| (v - media) * (v - media))
            .sum::<f64>()
            / total as f64;
        desviacion = desviacion.max(var.sqrt());
    }
    let luminancia = 0.2126 * lineal_ppm[0] as f64
        + 0.7152 * lineal_ppm[1] as f64
        + 0.0722 * lineal_ppm[2] as f64;
    Ok(Muestra {
        lineal_ppm,
        srgb,
        luminancia_ppm: luminancia.round() as u32,
        recorte_ppm: (recortados * 1_000_000 / total) as u32,
        desviacion_ppm: (desviacion * 1_000_000.0).round() as u32,
        pixeles: total as u32,
    })
}

/// Destino elegido por la persona (una decisión).
pub const DESTINOS: [&str; 3] = ["neutralizar", "igualar", "color_elemento"];

/// Corrección journalada: muestra + procedencia + ganancias acotadas.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Correccion {
    pub muestra: Muestra,
    /// Procedencia: fuente (SHA-256), cuadro de secuencia y posición.
    pub fuente_sha256: String,
    pub cuadro: u64,
    pub posicion_ppm: [u32; 2],
    pub radio: u32,
    /// `neutralizar` | `igualar` | `color_elemento`.
    pub destino: String,
    /// Color objetivo en luz lineal ppm (solo `igualar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objetivo_ppm: Option<[u32; 3]>,
    /// Ganancias por canal ppm (vacías en `color_elemento`).
    pub ganancias_ppm: [u32; 3],
    /// Croma residual tras corregir, ppm de la luminancia (0 = neutro
    /// exacto o igualado exacto dentro de cotas).
    pub residual_ppm: u32,
    /// Intervalo de la capa de color [inicio, fin) en cuadros.
    pub inicio: u64,
    pub fin: u64,
}

impl Correccion {
    pub fn validar(&self) -> Result<()> {
        if !hex64(&self.fuente_sha256)
            || self.posicion_ppm.iter().any(|v| *v > 1_000_000)
            || !RADIOS.contains(&self.radio)
            || !DESTINOS.contains(&self.destino.as_str())
            || self.inicio >= self.fin
            || self.muestra.pixeles == 0
            || self.muestra.lineal_ppm.iter().any(|v| *v > 1_000_000)
        {
            return Err(err("Cuentagotas: corrección fuera de cotas"));
        }
        if self.destino == "color_elemento" {
            if self.objetivo_ppm.is_some() {
                return Err(err("Cuentagotas: color de elemento sin objetivo"));
            }
            return Ok(());
        }
        // La corrección guardada debe ser exactamente la que la
        // medición produce: alterar ganancias sin remuestrear rechaza.
        let esperada = proponer(
            self.muestra.clone(),
            self.fuente_sha256.clone(),
            self.cuadro,
            self.posicion_ppm,
            self.radio,
            &self.destino,
            self.objetivo_ppm,
            self.inicio,
            self.fin,
        )?;
        if esperada.ganancias_ppm != self.ganancias_ppm
            || esperada.residual_ppm != self.residual_ppm
        {
            return Err(err(
                "Cuentagotas: las ganancias no son las de la muestra aprobada; vuelve a muestrear y aprueba la propuesta nueva",
            ));
        }
        Ok(())
    }
    /// Capa de color que esta corrección escribe en el documento.
    pub fn capa(&self, id: &str) -> timeline_color::Adjustment {
        let mut matrix = [[0i32; 3]; 3];
        for (i, fila) in matrix.iter_mut().enumerate() {
            fila[i] = self.ganancias_ppm[i] as i32;
        }
        timeline_color::Adjustment {
            id: id.into(),
            name: format!(
                "Cuentagotas {} cuadro {}",
                if self.destino == "igualar" {
                    "igualar"
                } else {
                    "neutro"
                },
                self.cuadro
            ),
            start: self.inicio,
            end: self.fin,
            enabled: true,
            grade: douno_linear_render::color_program::VisualGrade {
                matrix_ppm: matrix,
                ..Default::default()
            },
        }
    }
}

/// Propone la corrección acotada. Abstención con motivo si el parche
/// no es fiable (recorte/varianza/negro) para neutralizar/igualar;
/// el color de elemento siempre se puede tomar tal cual, declarado.
#[allow(clippy::too_many_arguments)]
pub fn proponer(
    muestra: Muestra,
    fuente_sha256: String,
    cuadro: u64,
    posicion_ppm: [u32; 2],
    radio: u32,
    destino: &str,
    objetivo_ppm: Option<[u32; 3]>,
    inicio: u64,
    fin: u64,
) -> Result<Correccion> {
    if !hex64(&fuente_sha256) || inicio >= fin || !DESTINOS.contains(&destino) {
        return Err(err("Cuentagotas: propuesta fuera de cotas"));
    }
    if destino == "color_elemento" {
        return Ok(Correccion {
            muestra,
            fuente_sha256,
            cuadro,
            posicion_ppm,
            radio,
            destino: destino.into(),
            objetivo_ppm: None,
            ganancias_ppm: [1_000_000; 3],
            residual_ppm: 0,
            inicio,
            fin,
        });
    }
    muestra.fiable().map_err(err)?;
    let c = muestra.lineal_ppm.map(|v| v as f64 / 1_000_000.0);
    // Objetivo: neutro a la luminancia medida, o el color pedido
    // reescalado a la luminancia medida (igualar tono, no exposición).
    let objetivo = match (destino, objetivo_ppm) {
        ("neutralizar", None) => {
            let l = muestra.luminancia_ppm as f64 / 1_000_000.0;
            [l, l, l]
        }
        ("igualar", Some(o)) => {
            if o.iter().any(|v| *v == 0 || *v > 1_000_000) {
                return Err(err("Cuentagotas: color objetivo fuera de cotas"));
            }
            let lo = 0.2126 * o[0] as f64 + 0.7152 * o[1] as f64 + 0.0722 * o[2] as f64;
            let escala = muestra.luminancia_ppm as f64 / lo;
            o.map(|v| v as f64 * escala / 1_000_000.0)
        }
        _ => return Err(err("Cuentagotas: destino y objetivo no casan")),
    };
    let mut ganancias_ppm = [0u32; 3];
    let mut corregido = [0f64; 3];
    for i in 0..3 {
        let g = (objetivo[i] / c[i]).clamp(
            GANANCIA_MIN_PPM as f64 / 1_000_000.0,
            GANANCIA_MAX_PPM as f64 / 1_000_000.0,
        );
        ganancias_ppm[i] = (g * 1_000_000.0).round() as u32;
        corregido[i] = c[i] * ganancias_ppm[i] as f64 / 1_000_000.0;
    }
    // Residual: distancia del corregido al objetivo, en ppm de la
    // luminancia. 0 dentro de cotas; declarado si una ganancia topó.
    let lum = (muestra.luminancia_ppm as f64 / 1_000_000.0).max(1e-9);
    let dist = (0..3)
        .map(|i| (corregido[i] - objetivo[i]).powi(2))
        .sum::<f64>()
        .sqrt();
    let bruto = dist / lum * 1_000_000.0;
    // Bajo 50 ppm es el suelo de cuantización de las ganancias en
    // ppm: exacto a efectos de color, no un residual real.
    let residual_ppm = if bruto < 50.0 {
        0
    } else {
        bruto.round() as u32
    };
    Ok(Correccion {
        muestra,
        fuente_sha256,
        cuadro,
        posicion_ppm,
        radio,
        destino: destino.into(),
        objetivo_ppm,
        ganancias_ppm,
        residual_ppm,
        inicio,
        fin,
    })
}

pub fn motivos_de(payload: &Value) -> Vec<String> {
    let Ok(c) = serde_json::from_value::<Correccion>(payload.clone()) else {
        return vec![];
    };
    let m = &c.muestra;
    let mut motivos = vec![format!(
        "cuentagotas en el cuadro {}: parche sRGB {:?} ({} píxeles, luminancia {:.3}), recorte {:.0} %, variación {:.3}",
        c.cuadro,
        m.srgb,
        m.pixeles,
        m.luminancia_ppm as f64 / 1_000_000.0,
        m.recorte_ppm as f64 / 10_000.0,
        m.desviacion_ppm as f64 / 1_000_000.0
    )];
    match c.destino.as_str() {
        "color_elemento" => motivos.push(format!(
            "color de elemento tomado tal cual: {:?}/1000 en luz lineal{}",
            m.rgb_milli(),
            if m.fiable().is_err() {
                " (parche no fiable para corrección automática; como color declarado sí vale)"
            } else {
                ""
            }
        )),
        destino => {
            motivos.push(format!(
                "{} con capa de color en cuadros {}..{}: ganancias R {:.3} G {:.3} B {:.3}",
                if destino == "igualar" {
                    "igualar al color objetivo"
                } else {
                    "neutralizar el parche"
                },
                c.inicio,
                c.fin,
                c.ganancias_ppm[0] as f64 / 1_000_000.0,
                c.ganancias_ppm[1] as f64 / 1_000_000.0,
                c.ganancias_ppm[2] as f64 / 1_000_000.0
            ));
            motivos.push(if c.residual_ppm == 0 {
                "resultado exacto dentro de cotas: el parche queda neutro/objetivo sin cambiar su luminancia".into()
            } else {
                format!(
                    "una ganancia topó en su cota: queda un residual de tono de {:.1} % declarado, no se finge neutro",
                    c.residual_ppm as f64 / 10_000.0
                )
            });
            motivos.push(
                "la capa se puede reordenar, duplicar o apagar como las demás capas de color; deshacer restaura el documento exacto"
                    .into(),
            );
        }
    }
    motivos
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let c: Correccion = serde_json::from_value(payload.clone())?;
    c.validar()
}

/// Operación del editor: entra por preview/digest/commit como el
/// resto del panel; al confirmar escribe su capa de color en la
/// misma transacción (ver `primitivas::set`).
pub fn op_cuentagotas(id: &str, c: &Correccion) -> Result<commands::Edit> {
    c.validar()?;
    let payload = serde_json::to_value(c)?;
    let motivos = motivos_de(&payload);
    if motivos.is_empty() {
        return Err(err("Cuentagotas: sin motivos visibles no entra"));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            "cuentagotas".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuadro(color: [u8; 3], w: usize, h: usize) -> Vec<u8> {
        color.iter().copied().cycle().take(w * h * 3).collect()
    }

    #[test]
    fn mediana_lineal_y_neutralizar_exacto() {
        // Parche cálido uniforme: neutralizar deja el parche neutro a
        // la misma luminancia, ganancias dentro de cotas.
        let f = cuadro([180, 140, 100], 32, 18);
        let m = muestrear(&f, 32, 18, 500_000, 500_000, 4).unwrap();
        assert_eq!(m.srgb, [180, 140, 100]);
        assert_eq!(m.recorte_ppm, 0);
        assert_eq!(m.desviacion_ppm, 0);
        let c = proponer(
            m.clone(),
            "a".repeat(64),
            12,
            [500_000, 500_000],
            4,
            "neutralizar",
            None,
            0,
            90,
        )
        .unwrap();
        assert_eq!(c.residual_ppm, 0, "neutro exacto: {c:?}");
        let corregido: Vec<f64> = (0..3)
            .map(|i| m.lineal_ppm[i] as f64 * c.ganancias_ppm[i] as f64 / 1e12)
            .collect();
        assert!((corregido[0] - corregido[1]).abs() < 2e-6);
        assert!((corregido[1] - corregido[2]).abs() < 2e-6);
        c.validar().unwrap();
        // Ganancias alteradas sin remuestrear: rechazo.
        let mut alterada = c.clone();
        alterada.ganancias_ppm[0] += 10_000;
        assert!(alterada.validar().is_err());
    }

    #[test]
    fn abstenciones_recorte_varianza_negro_y_color_declarado() {
        // Recortado: blanco quemado no neutraliza, sí da color.
        let f = cuadro([255, 250, 240], 16, 16);
        let m = muestrear(&f, 16, 16, 500_000, 500_000, 1).unwrap();
        let e = proponer(
            m.clone(),
            "b".repeat(64),
            0,
            [0, 0],
            1,
            "neutralizar",
            None,
            0,
            10,
        )
        .unwrap_err();
        assert!(e.to_string().contains("recortado"), "{e}");
        let ok = proponer(
            m,
            "b".repeat(64),
            0,
            [0, 0],
            1,
            "color_elemento",
            None,
            0,
            10,
        )
        .unwrap();
        assert_eq!(ok.muestra.rgb_milli()[0], 1000);
        // Varianza: mitad negro mitad gris en el parche 9×9.
        let mut f = cuadro([40, 40, 40], 32, 32);
        for y in 0..32 {
            for x in 16..32 {
                let p = (y * 32 + x) * 3;
                f[p..p + 3].copy_from_slice(&[200, 200, 200]);
            }
        }
        let m = muestrear(&f, 32, 32, 500_000, 500_000, 4).unwrap();
        let e = proponer(
            m,
            "c".repeat(64),
            0,
            [500_000, 500_000],
            4,
            "neutralizar",
            None,
            0,
            10,
        )
        .unwrap_err();
        assert!(e.to_string().contains("mezcla colores"), "{e}");
        // Casi negro.
        let f = cuadro([4, 3, 2], 8, 8);
        let m = muestrear(&f, 8, 8, 0, 0, 0).unwrap();
        assert!(proponer(m, "d".repeat(64), 0, [0, 0], 0, "neutralizar", None, 0, 10).is_err());
        // Radio no admitido y posición fuera.
        assert!(muestrear(&f, 8, 8, 0, 0, 2).is_err());
        assert!(muestrear(&f, 8, 8, 1_000_001, 0, 0).is_err());
    }

    #[test]
    fn igualar_y_residual_declarado_al_topar() {
        let f = cuadro([120, 120, 120], 16, 16);
        let m = muestrear(&f, 16, 16, 500_000, 500_000, 1).unwrap();
        let c = proponer(
            m,
            "e".repeat(64),
            3,
            [500_000, 500_000],
            1,
            "igualar",
            Some([400_000, 200_000, 100_000]),
            0,
            30,
        )
        .unwrap();
        assert_eq!(c.residual_ppm, 0);
        assert!(c.ganancias_ppm[0] > c.ganancias_ppm[2]);
        // Parche muy azul: neutralizar exige ganancia roja > 4×, topa
        // y el residual se declara en motivos, no se finge neutro.
        let f = cuadro([30, 60, 200], 16, 16);
        let m = muestrear(&f, 16, 16, 500_000, 500_000, 1).unwrap();
        let c = proponer(m, "f".repeat(64), 0, [0, 0], 1, "neutralizar", None, 0, 10).unwrap();
        assert!(c.residual_ppm > 0, "{c:?}");
        assert!(
            motivos_de(&serde_json::to_value(&c).unwrap())
                .iter()
                .any(|m| m.contains("residual"))
        );
    }
}
