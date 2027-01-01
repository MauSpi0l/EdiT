//! Contabilidad integral de tokens IA/MCP de EdiT (barrera 5).
//!
//! Antes el puente solo sumaba bytes agregados de sesión
//! (`ai_req_b`/`ai_resp_b`, ~tk=bytes/4): no se sabía cuánto costó
//! el catálogo, el estado, cada delta, la percepción (texto y
//! media), los planes ni las herramientas, y el razonamiento del
//! agente no existía en la cuenta. Este libro mayor clasifica cada
//! intercambio por fase, persiste por proyecto/sesión, aplica el
//! presupuesto y emite un reporte compacto.
//!
//! Fórmulas declaradas (estimación, no tokenizador de ningún
//! proveedor; el número exacto solo lo sabe el agente y entra por
//! `usage` reportado, nunca inventado):
//! - Texto JSON compacto: `tk = ceil(bytes/4)`.
//! - Imagen servida al agente: teselas de 512×512,
//!   `tk = ceil(w/512)*ceil(h/512)*170 + 85` por imagen.
//! - Audio servido al agente: `tk = ceil(segundos*25)`.
//!
//! Regla de total integral sin doble conteo: el tráfico medido por
//! EdiT (texto+media) ya incluye lo que el agente recibe/envía, así
//! que del `usage` reportado solo se suma el razonamiento (que EdiT
//! no ve). `input`/`output` reportados se guardan y se muestran
//! para contrastar, no se suman. Sin reporte, el razonamiento es
//! `sin_reportar` (None) y el total integral se declara parcial.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Versión del libro mayor persistido.
pub const LEDGER_V: u32 = 1;
/// Entradas retenidas; los totales por fase no se pierden al truncar.
pub const MAX_ENTRADAS: usize = 4096;
/// Tesela de imagen declarada, px por lado.
pub const IMG_TILE_PX: u64 = 512;
/// Tokens por tesela de imagen (fórmula declarada).
pub const IMG_TK_TILE: u64 = 170;
/// Tokens base por imagen (fórmula declarada).
pub const IMG_TK_BASE: u64 = 85;
/// Tokens por segundo de audio servido (fórmula declarada).
pub const AUDIO_TK_S: u64 = 25;

pub const FORMULA_TEXTO: &str = "tk_texto=ceil(bytes/4)";
pub const FORMULA_IMAGEN: &str = "tk_imagen=ceil(w/512)*ceil(h/512)*170+85 por imagen";
pub const FORMULA_AUDIO: &str = "tk_audio=ceil(segundos*25)";
pub const REGLA_TOTAL: &str = "total_integral=medido(texto+media)+razonamiento_reportado; \
    input/output reportados no se suman (ya estan en el trafico medido); \
    sin usage reportado el razonamiento es sin_reportar y el total es parcial";

/// Tokens estimados de texto JSON compacto.
pub fn tk_texto(bytes: u64) -> u64 {
    bytes.div_ceil(4)
}

/// Tokens estimados de una imagen `w`×`h` servida al agente.
pub fn tk_imagen(w: u32, h: u32) -> u64 {
    let tiles = u64::from(w).div_ceil(IMG_TILE_PX) * u64::from(h).div_ceil(IMG_TILE_PX);
    tiles * IMG_TK_TILE + IMG_TK_BASE
}

/// Tokens estimados de audio servido, en milisegundos.
pub fn tk_audio(seg_milli: u64) -> u64 {
    (seg_milli * AUDIO_TK_S).div_ceil(1000)
}

/// Fase del intercambio IA. Toda ruta IA/MCP cae en una.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fase {
    Catalogo,
    Estado,
    Delta,
    PercepcionTexto,
    PercepcionMedia,
    Plan,
    Ecap,
    Herramienta,
    Razonamiento,
    Reporte,
    Otro,
}

impl Fase {
    pub const TODAS: [Fase; 11] = [
        Fase::Catalogo,
        Fase::Estado,
        Fase::Delta,
        Fase::PercepcionTexto,
        Fase::PercepcionMedia,
        Fase::Plan,
        Fase::Ecap,
        Fase::Herramienta,
        Fase::Razonamiento,
        Fase::Reporte,
        Fase::Otro,
    ];
    pub fn clave(self) -> &'static str {
        match self {
            Fase::Catalogo => "catalogo",
            Fase::Estado => "estado",
            Fase::Delta => "delta",
            Fase::PercepcionTexto => "percepcion_texto",
            Fase::PercepcionMedia => "percepcion_media",
            Fase::Plan => "plan",
            Fase::Ecap => "ecap",
            Fase::Herramienta => "herramienta",
            Fase::Razonamiento => "razonamiento",
            Fase::Reporte => "reporte",
            Fase::Otro => "otro",
        }
    }
}

/// Media servida al agente dentro de un intercambio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    /// "imagen" | "audio"
    pub tipo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seg_milli: Option<u64>,
    pub tk: u64,
}

impl MediaItem {
    pub fn imagen(w: u32, h: u32) -> Self {
        Self {
            tipo: "imagen".into(),
            w: Some(w),
            h: Some(h),
            seg_milli: None,
            tk: tk_imagen(w, h),
        }
    }
    pub fn audio(seg_milli: u64) -> Self {
        Self {
            tipo: "audio".into(),
            w: None,
            h: None,
            seg_milli: Some(seg_milli),
            tk: tk_audio(seg_milli),
        }
    }
}

/// Uso declarado por el agente (su proveedor se lo da; EdiT no lo
/// inventa ni lo estima). Al menos un campo y fuente obligatorios.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageReportado {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tk: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tk: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub razonamiento_tk: Option<u64>,
    /// Quién lo declara (modelo/proveedor/herramienta).
    pub fuente: String,
}

impl UsageReportado {
    pub fn validar(&self) -> Result<(), String> {
        if self.fuente.trim().is_empty() || self.fuente.chars().count() > 128 {
            return Err("usage.fuente requerida (<=128 chars): quien declara el uso".into());
        }
        if self.input_tk.is_none() && self.output_tk.is_none() && self.razonamiento_tk.is_none() {
            return Err("usage sin campos: declara input_tk/output_tk/razonamiento_tk".into());
        }
        Ok(())
    }
}

/// Una entrada del libro: un intercambio clasificado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entrada {
    pub seq: u64,
    pub fase: Fase,
    pub etiqueta: String,
    pub req_b: u64,
    pub resp_b: u64,
    pub tk_texto: u64,
    pub tk_media: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<UsageReportado>,
}

impl Entrada {
    pub fn tk(&self) -> u64 {
        self.tk_texto + self.tk_media
    }
}

/// Totales acumulados de una fase (sobreviven al truncado).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Totales {
    pub calls: u64,
    pub req_b: u64,
    pub resp_b: u64,
    pub tk_texto: u64,
    pub tk_media: u64,
}

impl Totales {
    pub fn bytes(&self) -> u64 {
        self.req_b + self.resp_b
    }
    pub fn tk(&self) -> u64 {
        self.tk_texto + self.tk_media
    }
    fn sumar(&mut self, e: &Entrada) {
        self.calls += 1;
        self.req_b += e.req_b;
        self.resp_b += e.resp_b;
        self.tk_texto += e.tk_texto;
        self.tk_media += e.tk_media;
    }
}

/// Libro mayor por proyecto/sesión. Serializable tal cual para
/// persistirlo junto al estado del puente / en el proyecto.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenLedger {
    pub v: u32,
    pub proyecto: String,
    pub sesion: String,
    /// Límite integral en tokens; None = sin límite declarado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tk_max: Option<u64>,
    pub seq: u64,
    /// Entradas descartadas por el tope (los totales quedan).
    #[serde(default)]
    pub truncadas: u64,
    pub fases: BTreeMap<String, Totales>,
    pub entradas: Vec<Entrada>,
    /// Acumulado de usage declarado por el agente.
    #[serde(default)]
    pub usage_input_tk: u64,
    #[serde(default)]
    pub usage_output_tk: u64,
    /// None hasta el primer reporte: sin_reportar, nunca 0 fingido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_razonamiento_tk: Option<u64>,
    #[serde(default)]
    pub usage_reportes: u64,
}

impl TokenLedger {
    pub fn nuevo(proyecto: &str, sesion: &str) -> Self {
        Self {
            v: LEDGER_V,
            proyecto: proyecto.to_string(),
            sesion: sesion.to_string(),
            tk_max: None,
            seq: 0,
            truncadas: 0,
            fases: BTreeMap::new(),
            entradas: Vec::new(),
            usage_input_tk: 0,
            usage_output_tk: 0,
            usage_razonamiento_tk: None,
            usage_reportes: 0,
        }
    }

    /// Registra un intercambio de texto (tk por fórmula de bytes).
    pub fn registrar_texto(
        &mut self,
        fase: Fase,
        etiqueta: &str,
        req_b: u64,
        resp_b: u64,
    ) -> &Entrada {
        self.registrar(Entrada {
            seq: 0,
            fase,
            etiqueta: etiqueta.to_string(),
            req_b,
            resp_b,
            tk_texto: tk_texto(req_b) + tk_texto(resp_b),
            tk_media: 0,
            media: vec![],
            usage: None,
        })
    }

    /// Registra media servida: los bytes se cuentan como bytes,
    /// pero los tokens salen de la fórmula por resolución/duración,
    /// no de bytes/4 (un PNG comprimido no tokeniza por su peso).
    pub fn registrar_media(
        &mut self,
        etiqueta: &str,
        req_b: u64,
        resp_b: u64,
        media: Vec<MediaItem>,
    ) -> &Entrada {
        let tk_media = media.iter().map(|m| m.tk).sum();
        self.registrar(Entrada {
            seq: 0,
            fase: Fase::PercepcionMedia,
            etiqueta: etiqueta.to_string(),
            req_b,
            resp_b,
            tk_texto: tk_texto(req_b),
            tk_media,
            media,
            usage: None,
        })
    }

    /// Registra el usage que el agente declara. Solo el
    /// razonamiento entra al total integral (ver REGLA_TOTAL).
    pub fn registrar_usage(
        &mut self,
        etiqueta: &str,
        usage: UsageReportado,
    ) -> Result<&Entrada, String> {
        usage.validar()?;
        self.usage_input_tk += usage.input_tk.unwrap_or(0);
        self.usage_output_tk += usage.output_tk.unwrap_or(0);
        if let Some(r) = usage.razonamiento_tk {
            *self.usage_razonamiento_tk.get_or_insert(0) += r;
        }
        self.usage_reportes += 1;
        let tk = usage.razonamiento_tk.unwrap_or(0);
        Ok(self.registrar(Entrada {
            seq: 0,
            fase: Fase::Razonamiento,
            etiqueta: etiqueta.to_string(),
            req_b: 0,
            resp_b: 0,
            // El razonamiento reportado se cuenta como tk de su fase
            // para que la tabla por fase sume el total integral.
            tk_texto: tk,
            tk_media: 0,
            media: vec![],
            usage: Some(usage),
        }))
    }

    fn registrar(&mut self, mut e: Entrada) -> &Entrada {
        self.seq += 1;
        e.seq = self.seq;
        self.fases
            .entry(e.fase.clave().to_string())
            .or_default()
            .sumar(&e);
        self.entradas.push(e);
        if self.entradas.len() > MAX_ENTRADAS {
            let fuera = self.entradas.len() - MAX_ENTRADAS;
            self.entradas.drain(..fuera);
            self.truncadas += fuera as u64;
        }
        self.entradas.last().expect("recien registrada")
    }

    pub fn totales(&self, fase: Fase) -> Totales {
        self.fases.get(fase.clave()).copied().unwrap_or_default()
    }

    pub fn calls(&self) -> u64 {
        self.fases.values().map(|t| t.calls).sum()
    }
    pub fn req_b(&self) -> u64 {
        self.fases.values().map(|t| t.req_b).sum()
    }
    pub fn resp_b(&self) -> u64 {
        self.fases.values().map(|t| t.resp_b).sum()
    }
    /// Tokens medidos por EdiT sin razonamiento (texto+media).
    pub fn tk_medido(&self) -> u64 {
        self.fases
            .iter()
            .filter(|(k, _)| k.as_str() != Fase::Razonamiento.clave())
            .map(|(_, t)| t.tk())
            .sum()
    }
    /// Total integral: medido + razonamiento reportado (0 si no hay
    /// reporte, y entonces `total_parcial()` es true).
    pub fn tk_total(&self) -> u64 {
        self.tk_medido() + self.usage_razonamiento_tk.unwrap_or(0)
    }
    pub fn total_parcial(&self) -> bool {
        self.usage_razonamiento_tk.is_none()
    }
    pub fn resto_tk(&self) -> Option<u64> {
        self.tk_max.map(|m| m.saturating_sub(self.tk_total()))
    }
    pub fn sobre_limite(&self) -> bool {
        self.tk_max.is_some_and(|m| self.tk_total() > m)
    }

    /// Enforcement previo: ¿cabe un gasto estimado sin superar el
    /// límite? Sin límite declarado siempre cabe. El registro
    /// posterior siempre anota la verdad, aunque supere.
    pub fn verificar(&self, costo_tk: u64) -> Result<(), String> {
        match self.tk_max {
            Some(max) if self.tk_total() + costo_tk > max => Err(format!(
                "budget superado: total {} + costo {} > tk_max {max}; \
                 baja percepcion, usa delta o sube budget.set",
                self.tk_total(),
                costo_tk
            )),
            _ => Ok(()),
        }
    }

    /// Reporte compacto de una línea para el agente (cientos de
    /// bytes, no prosa): totales + por fase + presupuesto.
    pub fn reporte_compacto(&self) -> String {
        let raz = match self.usage_razonamiento_tk {
            Some(r) => r.to_string(),
            None => "sin_reportar".to_string(),
        };
        let mut s = format!(
            "tk:v{} tot={} med={} raz={} b={} calls={}",
            LEDGER_V,
            self.tk_total(),
            self.tk_medido(),
            raz,
            self.req_b() + self.resp_b(),
            self.calls()
        );
        if let Some(max) = self.tk_max {
            s += &format!(
                " max={max} resto={} sobre={}",
                self.resto_tk().unwrap_or(0),
                u8::from(self.sobre_limite())
            );
        }
        for fase in Fase::TODAS {
            let t = self.totales(fase);
            if t.calls > 0 {
                s += &format!(" {}:{}b/{}tk", fase.clave(), t.bytes(), t.tk());
            }
        }
        s
    }

    /// Tabla markdown bytes/tokens por fase (medición publicable).
    pub fn tabla_markdown(&self) -> String {
        let mut s = String::from(
            "| fase | calls | req_b | resp_b | bytes | tk_texto | tk_media | tk |\n\
             |---|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        for fase in Fase::TODAS {
            let t = self.totales(fase);
            if t.calls == 0 {
                continue;
            }
            s += &format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
                fase.clave(),
                t.calls,
                t.req_b,
                t.resp_b,
                t.bytes(),
                t.tk_texto,
                t.tk_media,
                t.tk()
            );
        }
        let raz = match self.usage_razonamiento_tk {
            Some(r) => r.to_string(),
            None => "sin_reportar".to_string(),
        };
        s += &format!(
            "| **total** | {} | {} | {} | {} | | | **{}** (medido {} + razonamiento {}) |\n",
            self.calls(),
            self.req_b(),
            self.resp_b(),
            self.req_b() + self.resp_b(),
            self.tk_total(),
            self.tk_medido(),
            raz
        );
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_declaradas() {
        assert_eq!(tk_texto(0), 0);
        assert_eq!(tk_texto(1), 1);
        assert_eq!(tk_texto(401), 101);
        // 960x540: 2x2 teselas -> 4*170+85.
        assert_eq!(tk_imagen(960, 540), 765);
        assert_eq!(tk_imagen(512, 512), 255);
        assert_eq!(tk_imagen(1920, 1080), 4 * 3 * 170 + 85);
        assert_eq!(tk_imagen(320, 180), 255);
        assert_eq!(tk_audio(30_000), 750);
        assert_eq!(tk_audio(1), 1);
    }

    #[test]
    fn libro_por_fase_total_y_reporte() {
        let mut l = TokenLedger::nuevo("demo", "s1");
        l.registrar_texto(Fase::Catalogo, "GET /api/ai/catalog", 0, 8000);
        l.registrar_texto(Fase::Estado, "GET /api/ai/state", 0, 400);
        l.registrar_texto(Fase::Delta, "GET /api/ai/state?since=1", 0, 120);
        l.registrar_texto(Fase::PercepcionTexto, "lv3", 0, 800);
        l.registrar_media(
            "GET /api/viewer 960x540",
            0,
            50_000,
            vec![MediaItem::imagen(960, 540)],
        );
        l.registrar_texto(Fase::Plan, "POST /api/ai/plan", 600, 400);
        // Media: bytes grandes, tk por resolución (765), no bytes/4.
        assert_eq!(l.totales(Fase::PercepcionMedia).tk(), 765);
        assert_eq!(l.totales(Fase::PercepcionMedia).resp_b, 50_000);
        let medido = l.tk_medido();
        assert_eq!(medido, 2000 + 100 + 30 + 200 + 765 + 250);
        // Sin reporte: razonamiento sin_reportar, total parcial.
        assert!(l.total_parcial());
        assert!(l.reporte_compacto().contains("raz=sin_reportar"));
        // Reporte del agente: solo razonamiento suma al integral.
        l.registrar_usage(
            "budget.usage",
            UsageReportado {
                input_tk: Some(9999),
                output_tk: Some(500),
                razonamiento_tk: Some(1234),
                fuente: "agente-de-prueba".into(),
            },
        )
        .unwrap();
        assert_eq!(l.tk_total(), medido + 1234);
        assert_eq!(l.usage_input_tk, 9999);
        assert!(!l.total_parcial());
        let tabla = l.tabla_markdown();
        assert!(tabla.contains("| catalogo | 1 | 0 | 8000 |"));
        assert!(tabla.contains("razonamiento 1234"));
        assert!(l.reporte_compacto().len() < 400);
    }

    #[test]
    fn usage_sin_fuente_o_vacio_rechaza() {
        let mut l = TokenLedger::nuevo("p", "s");
        assert!(
            l.registrar_usage(
                "x",
                UsageReportado {
                    input_tk: Some(1),
                    output_tk: None,
                    razonamiento_tk: None,
                    fuente: " ".into(),
                }
            )
            .is_err()
        );
        assert!(
            l.registrar_usage(
                "x",
                UsageReportado {
                    input_tk: None,
                    output_tk: None,
                    razonamiento_tk: None,
                    fuente: "a".into(),
                }
            )
            .is_err()
        );
        assert_eq!(l.calls(), 0, "rechazado no se registra");
    }

    #[test]
    fn budget_enforcement_y_persistencia() {
        let mut l = TokenLedger::nuevo("p", "s");
        l.tk_max = Some(1000);
        l.registrar_texto(Fase::Catalogo, "cat", 0, 3200); // 800 tk
        assert!(l.verificar(200).is_ok());
        assert!(l.verificar(201).is_err());
        assert_eq!(l.resto_tk(), Some(200));
        assert!(!l.sobre_limite());
        // Registrar la verdad aunque supere: queda sobre_limite.
        l.registrar_texto(Fase::Plan, "plan", 0, 1600); // +400
        assert!(l.sobre_limite());
        assert_eq!(l.resto_tk(), Some(0));
        // Roundtrip serde = persistencia por proyecto/sesión.
        let json = serde_json::to_string(&l).unwrap();
        let l2: TokenLedger = serde_json::from_str(&json).unwrap();
        assert_eq!(l, l2);
        assert_eq!(l2.tk_total(), 1200);
    }

    #[test]
    fn truncado_conserva_totales() {
        let mut l = TokenLedger::nuevo("p", "s");
        for _ in 0..(MAX_ENTRADAS + 10) {
            l.registrar_texto(Fase::Delta, "d", 0, 40);
        }
        assert_eq!(l.entradas.len(), MAX_ENTRADAS);
        assert_eq!(l.truncadas, 10);
        assert_eq!(l.totales(Fase::Delta).calls, (MAX_ENTRADAS + 10) as u64);
        assert_eq!(l.tk_total(), (MAX_ENTRADAS + 10) as u64 * 10);
    }
}
