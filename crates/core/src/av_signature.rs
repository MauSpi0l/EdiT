//! AV Signature (ECAP `ref.*`/`sem.*`/`research.*`): la firma
//! audiovisual de una referencia externa, extraída como *relaciones*
//! (ritmo, cortes, paleta, loudness, estructura) con procedencia,
//! confianza, evidencias temporales y decisión adaptar/descartar por
//! rasgo — nunca el contenido: ni frames, ni audio, ni texto de la
//! referencia viajan en la firma. Lo medido lo mide EdiT sobre
//! material registrado; lo semántico (personas, eventos, relaciones
//! narrativas) y la investigación los aporta el agente/usuario y se
//! registran con su procedencia: EdiT no tiene red ni inventa
//! entidades. Todo persiste en `Project.params` journalados (undo
//! exacto) troceado a textos ≤ [`TROZO_CHARS`], más un resumen en la
//! memoria del proyecto, para que otro agente reanude sin reenviar
//! el vídeo: la consulta compacta cuesta cientos de tokens.

use serde::{Deserialize, Serialize};

/// Versión del esquema de firma/registros AV Signature.
pub const AV_SIG_V: u32 = 1;
/// Caracteres por trozo de texto en params (troceo propio para
/// consultas compactas; el límite del motor es mayor, ver
/// `mcp_contract::MAX_TEXT_CHARS`).
pub const TROZO_CHARS: usize = 3400;
/// Topes por firma/registro: acotan tokens y journal.
pub const MAX_EVIDENCIAS: usize = 128;
pub const MAX_RASGOS: usize = 64;
pub const MAX_CORTES: usize = 256;
pub const MAX_TEXTO_INVESTIGACION: usize = 2000;

/// Qué hacer con un rasgo/entidad de la referencia en el proyecto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Adaptar,
    Descartar,
    Observar,
}

impl Decision {
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Adaptar => "adaptar",
            Decision::Descartar => "descartar",
            Decision::Observar => "observar",
        }
    }
    pub fn desde(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "adaptar" | "adapt" | "adoptar" => Some(Decision::Adaptar),
            "descartar" | "discard" | "rechazar" => Some(Decision::Descartar),
            "observar" | "observe" | "observar_solo" => Some(Decision::Observar),
            _ => None,
        }
    }
}

/// De dónde sale un dato de la firma. `Medido` solo lo que EdiT
/// midió de señal real; `Agente`/`Usuario` lo suministrado (sem.*,
/// research.*): la procedencia nunca se disfraza.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Procedencia {
    Medido,
    Agente,
    Usuario,
}

impl Procedencia {
    pub fn as_str(self) -> &'static str {
        match self {
            Procedencia::Medido => "medido",
            Procedencia::Agente => "agente",
            Procedencia::Usuario => "usuario",
        }
    }
    pub fn desde(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "medido" | "measured" | "senal" | "señal" => Some(Procedencia::Medido),
            "agente" | "agent" | "ia" => Some(Procedencia::Agente),
            "usuario" | "user" | "humano" => Some(Procedencia::Usuario),
            _ => None,
        }
    }
}

/// Evidencia temporal: tramo [ini_f, fin_f) en frames del perfil
/// del proyecto que respalda un rasgo/entidad, con su fuente
/// (asset/clip/sección) — referencia al material, no copia de él.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Evidencia {
    pub ini_f: u64,
    pub fin_f: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fuente: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nota: String,
}

impl Evidencia {
    pub fn validar(&self) -> Result<(), String> {
        if self.fin_f <= self.ini_f {
            return Err(format!(
                "evidencia temporal vacia: [{},{})",
                self.ini_f, self.fin_f
            ));
        }
        if self.fuente.chars().count() > 256 || self.nota.chars().count() > 512 {
            return Err("evidencia: fuente/nota demasiado largas".into());
        }
        Ok(())
    }
}

/// Un rasgo transferible de la referencia (ritmo de cortes, paleta,
/// loudness, estructura…) con su decisión de adaptación.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rasgo {
    pub clave: String,
    /// Valor legible compacto (cifras medidas o descripción corta).
    pub valor: String,
    pub proc: Procedencia,
    /// Confianza 0..=1 declarada por quien lo aporta/mide.
    pub conf: f64,
    pub decision: Decision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidencia: Vec<Evidencia>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RitmoFirma {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm_conf: Option<f64>,
    /// Beats en frames del perfil (tope MAX_CORTES).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beats_f: Vec<u64>,
    /// Secciones [tipo, ini_f, fin_f, conf] si el mapa las trae.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secciones: Vec<(String, u64, u64, f64)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CortesFirma {
    /// Frames de corte medidos (muestreo/clip-map/timeline).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cortes_f: Vec<u64>,
    pub planos_n: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plano_medio_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plano_mediano_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cortes_por_min: Option<f64>,
    /// Cómo se midieron: muestreo_pixeles|clip_map|timeline|sin_datos.
    pub metodo: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PaletaFirma {
    /// RGB medio 0..1 medido de píxeles reales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_rgb: Option<[f64; 3]>,
    /// Colores dominantes agregados [r,g,b,peso] 0..1 (sin frames).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colores: Vec<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luma_media: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturacion_media: Option<f64>,
    pub muestras: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoudnessFirma {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub integrado_lufs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rango_lu: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub momentary_max_lufs: Option<f64>,
    /// Segundos realmente medidos (extracto acotado, declarado).
    pub medido_s: f64,
}

/// La firma completa de una referencia registrada en el proyecto.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AvSignature {
    pub v: u32,
    /// Id estable elegido por el agente/usuario (slug).
    pub id: String,
    pub nombre: String,
    /// Asset registrado del que se midió (id del proyecto).
    pub asset: String,
    /// SHA-256 del material si el id lo es; sin rutas en la firma.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub dur_s: f64,
    /// fps del perfil del proyecto [num, den]: base de los frames.
    pub fps: [u32; 2],
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub formato: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ancho: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alto: Option<u32>,
    pub ritmo: RitmoFirma,
    pub cortes: CortesFirma,
    pub paleta: PaletaFirma,
    pub loudness: LoudnessFirma,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rasgos: Vec<Rasgo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidencias: Vec<Evidencia>,
    /// Abstenciones nombradas: lo que no se pudo medir y su insumo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub abs: Vec<String>,
    /// Método de medición declarado (muestreo, extracto, excepción).
    pub metodo: String,
}

fn conf_valida(c: f64) -> bool {
    c.is_finite() && (0.0..=1.0).contains(&c)
}

/// Id slug seguro para clave de param y consulta compacta.
pub fn id_valido(s: &str) -> bool {
    !s.is_empty()
        && s.chars().count() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

impl AvSignature {
    pub fn validar(&self) -> Result<(), String> {
        if self.v != AV_SIG_V {
            return Err(format!("firma v{} no soportada (v{AV_SIG_V})", self.v));
        }
        if !id_valido(&self.id) {
            return Err(format!("id de firma invalido: {:?} (slug 1..64)", self.id));
        }
        if self.nombre.trim().is_empty() || self.nombre.chars().count() > 128 {
            return Err("nombre de firma vacio o >128".into());
        }
        if self.asset.is_empty() || self.asset.chars().count() > 256 {
            return Err("firma sin asset registrado".into());
        }
        if !self.dur_s.is_finite() || self.dur_s < 0.0 {
            return Err("dur_s invalida".into());
        }
        if self.fps[0] == 0 || self.fps[1] == 0 {
            return Err("fps de firma invalido".into());
        }
        if self.cortes.cortes_f.len() > MAX_CORTES
            || self.ritmo.beats_f.len() > MAX_CORTES
            || self.rasgos.len() > MAX_RASGOS
            || self.evidencias.len() > MAX_EVIDENCIAS
        {
            return Err("firma excede topes (cortes/beats/rasgos/evidencias)".into());
        }
        if let Some(c) = self.ritmo.bpm_conf
            && !conf_valida(c)
        {
            return Err("bpm_conf fuera de 0..1".into());
        }
        for r in &self.rasgos {
            if r.clave.is_empty() || r.valor.chars().count() > 512 || !conf_valida(r.conf) {
                return Err(format!("rasgo {} invalido (clave/valor/conf)", r.clave));
            }
            if r.evidencia.len() > MAX_EVIDENCIAS {
                return Err(format!("rasgo {} con demasiada evidencia", r.clave));
            }
            for e in &r.evidencia {
                e.validar()?;
            }
        }
        for e in &self.evidencias {
            e.validar()?;
        }
        Ok(())
    }

    /// Resumen de una línea para memoria/consulta compacta: lo que
    /// otro agente necesita sin leer la firma entera (~40 tokens).
    pub fn resumen(&self) -> String {
        let f2 = |x: Option<f64>, u: &str| match x {
            Some(v) => format!("{v:.2}{u}"),
            None => "-".to_string(),
        };
        let paleta = self
            .paleta
            .colores
            .first()
            .map(|c| {
                format!(
                    "#{:02x}{:02x}{:02x}",
                    (c[0] * 255.0).round() as u8,
                    (c[1] * 255.0).round() as u8,
                    (c[2] * 255.0).round() as u8
                )
            })
            .unwrap_or_else(|| "-".into());
        let (mut ad, mut de) = (0usize, 0usize);
        for r in &self.rasgos {
            match r.decision {
                Decision::Adaptar => ad += 1,
                Decision::Descartar => de += 1,
                Decision::Observar => {}
            }
        }
        format!(
            "ref:{} {} dur={:.1}s bpm={} cortes={} plano_med={} lufs={} paleta={} rasgos_adaptar={ad} descartar={de} abs={}",
            self.id,
            self.nombre,
            self.dur_s,
            f2(self.ritmo.bpm, ""),
            self.cortes.cortes_f.len(),
            f2(self.cortes.plano_mediano_s, "s"),
            f2(self.loudness.integrado_lufs, ""),
            paleta,
            self.abs.len()
        )
    }
}

/// Trocea un texto (JSON de firma) en piezas ≤ TROZO_CHARS por
/// frontera de carácter, para persistirlo en params Text.
pub fn trocear(texto: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut actual = String::new();
    let mut n = 0usize;
    for c in texto.chars() {
        if n == TROZO_CHARS {
            out.push(std::mem::take(&mut actual));
            n = 0;
        }
        actual.push(c);
        n += 1;
    }
    if !actual.is_empty() || out.is_empty() {
        out.push(actual);
    }
    out
}

/// Tipo de registro semántico suministrado vía `sem.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TipoSem {
    Persona,
    Evento,
    Relacion,
    Objeto,
    Accion,
    Lugar,
    Escena,
}

impl TipoSem {
    pub fn as_str(self) -> &'static str {
        match self {
            TipoSem::Persona => "persona",
            TipoSem::Evento => "evento",
            TipoSem::Relacion => "relacion",
            TipoSem::Objeto => "objeto",
            TipoSem::Accion => "accion",
            TipoSem::Lugar => "lugar",
            TipoSem::Escena => "escena",
        }
    }
    pub fn desde(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "persona" | "person" | "personaje" => Some(TipoSem::Persona),
            "evento" | "event" => Some(TipoSem::Evento),
            "relacion" | "relación" | "relation" | "narrativa" => Some(TipoSem::Relacion),
            "objeto" | "object" => Some(TipoSem::Objeto),
            "accion" | "acción" | "action" => Some(TipoSem::Accion),
            "lugar" | "place" => Some(TipoSem::Lugar),
            "escena" | "scene" => Some(TipoSem::Escena),
            _ => None,
        }
    }
}

/// Persona/evento/relación narrativa registrada por el agente o el
/// usuario sobre material del proyecto (nunca detectada a ciegas:
/// sin registro, percepción abstiene nombrado).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemRecord {
    pub v: u32,
    pub id: String,
    pub tipo: TipoSem,
    pub nombre: String,
    /// Destino: clip:N | asset:<id> | proyecto | ref:<id>.
    pub tgt: String,
    pub proc: Procedencia,
    pub conf: f64,
    pub decision: Decision,
    /// Relación narrativa: de --rel--> a (ids/nombres sem.*).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub de: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rel: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidencia: Vec<Evidencia>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nota: String,
}

impl SemRecord {
    pub fn validar(&self) -> Result<(), String> {
        if self.v != AV_SIG_V || !id_valido(&self.id) {
            return Err(format!("sem id/v invalidos: {}", self.id));
        }
        if self.nombre.trim().is_empty() || self.nombre.chars().count() > 256 {
            return Err("sem nombre vacio o >256".into());
        }
        if self.tgt.is_empty() || self.tgt.chars().count() > 256 || self.tgt.contains('|') {
            return Err("sem tgt invalido".into());
        }
        if !conf_valida(self.conf) {
            return Err("sem conf fuera de 0..1".into());
        }
        if self.tipo == TipoSem::Relacion
            && (self.de.as_deref().unwrap_or("").is_empty()
                || self.a.as_deref().unwrap_or("").is_empty()
                || self.rel.as_deref().unwrap_or("").is_empty())
        {
            return Err("relacion narrativa necesita de/rel/a".into());
        }
        if self.evidencia.len() > MAX_EVIDENCIAS || self.nota.chars().count() > 1024 {
            return Err("sem evidencia/nota exceden topes".into());
        }
        for e in &self.evidencia {
            e.validar()?;
        }
        Ok(())
    }
    pub fn resumen(&self) -> String {
        match self.tipo {
            TipoSem::Relacion => format!(
                "sem:{} relacion {} -{}-> {} conf={:.2} {} proc={}",
                self.id,
                self.de.as_deref().unwrap_or("?"),
                self.rel.as_deref().unwrap_or("?"),
                self.a.as_deref().unwrap_or("?"),
                self.conf,
                self.decision.as_str(),
                self.proc.as_str()
            ),
            t => format!(
                "sem:{} {} {} tgt={} conf={:.2} {} proc={} ev={}",
                self.id,
                t.as_str(),
                self.nombre,
                self.tgt,
                self.conf,
                self.decision.as_str(),
                self.proc.as_str(),
                self.evidencia.len()
            ),
        }
    }
}

/// Investigación externa registrada por el agente (`research.*`):
/// EdiT no tiene red; guarda el hallazgo con su fuente declarada
/// para consultarlo después sin re-investigar. Texto acotado: es un
/// resumen del agente, no copia de contenido protegido.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResearchRecord {
    pub v: u32,
    pub id: String,
    pub titulo: String,
    pub texto: String,
    /// Fuente declarada por el agente (URL/cita/referencia).
    pub fuente: String,
    pub proc: Procedencia,
    pub conf: f64,
    pub decision: Decision,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tgt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidencia: Vec<Evidencia>,
    /// Fecha declarada por el agente (EdiT no la verifica en red).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fecha: String,
}

impl ResearchRecord {
    pub fn validar(&self) -> Result<(), String> {
        if self.v != AV_SIG_V || !id_valido(&self.id) {
            return Err(format!("research id/v invalidos: {}", self.id));
        }
        if self.titulo.trim().is_empty() || self.titulo.chars().count() > 256 {
            return Err("research titulo vacio o >256".into());
        }
        if self.texto.trim().is_empty() || self.texto.chars().count() > MAX_TEXTO_INVESTIGACION {
            return Err(format!(
                "research texto vacio o >{MAX_TEXTO_INVESTIGACION} (resumen del agente, no copia)"
            ));
        }
        if self.fuente.trim().is_empty() || self.fuente.chars().count() > 512 {
            return Err("research necesita fuente declarada (<=512)".into());
        }
        if self.proc == Procedencia::Medido {
            return Err("research no es medido: lo aporta el agente/usuario (EdiT sin red)".into());
        }
        if !conf_valida(self.conf) {
            return Err("research conf fuera de 0..1".into());
        }
        if self.evidencia.len() > MAX_EVIDENCIAS {
            return Err("research evidencia excede tope".into());
        }
        for e in &self.evidencia {
            e.validar()?;
        }
        Ok(())
    }
    pub fn resumen(&self) -> String {
        format!(
            "research:{} {} conf={:.2} {} proc={} fuente={}",
            self.id,
            self.titulo,
            self.conf,
            self.decision.as_str(),
            self.proc.as_str(),
            self.fuente
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn firma() -> AvSignature {
        AvSignature {
            v: AV_SIG_V,
            id: "ref-fiesta".into(),
            nombre: "fiesta calida".into(),
            asset: "a".repeat(64),
            sha256: Some("a".repeat(64)),
            dur_s: 60.0,
            fps: [30, 1],
            formato: "mp4".into(),
            ancho: Some(1080),
            alto: Some(1920),
            ritmo: RitmoFirma {
                bpm: Some(120.0),
                bpm_conf: Some(0.8),
                beats_f: vec![0, 15, 30],
                secciones: vec![],
            },
            cortes: CortesFirma {
                cortes_f: vec![45, 90],
                planos_n: 3,
                plano_medio_s: Some(20.0),
                plano_mediano_s: Some(1.5),
                cortes_por_min: Some(2.0),
                metodo: "muestreo_pixeles".into(),
            },
            paleta: PaletaFirma {
                media_rgb: Some([0.5, 0.3, 0.2]),
                colores: vec![[0.8, 0.4, 0.2, 0.6]],
                luma_media: Some(0.4),
                saturacion_media: Some(0.5),
                muestras: 96,
            },
            loudness: LoudnessFirma {
                integrado_lufs: Some(-14.0),
                rango_lu: Some(6.0),
                momentary_max_lufs: Some(-9.0),
                medido_s: 30.0,
            },
            rasgos: vec![Rasgo {
                clave: "ritmo_cortes".into(),
                valor: "2/min".into(),
                proc: Procedencia::Medido,
                conf: 0.7,
                decision: Decision::Adaptar,
                evidencia: vec![Evidencia {
                    ini_f: 0,
                    fin_f: 45,
                    fuente: "asset".into(),
                    nota: String::new(),
                }],
            }],
            evidencias: vec![],
            abs: vec!["sin secciones".into()],
            metodo: "muestreo 96 frames".into(),
        }
    }

    #[test]
    fn firma_valida_resumen_y_troceo() {
        let f = firma();
        f.validar().unwrap();
        let r = f.resumen();
        assert!(
            r.contains("ref:ref-fiesta") && r.contains("bpm=120.00"),
            "{r}"
        );
        assert!(
            r.contains("rasgos_adaptar=1") && r.contains("#cc6633"),
            "{r}"
        );
        // Troceo por caracteres (multibyte seguro) y unión exacta.
        let texto = "á".repeat(TROZO_CHARS * 2 + 5);
        let trozos = trocear(&texto);
        assert_eq!(trozos.len(), 3);
        assert!(trozos.iter().all(|t| t.chars().count() <= TROZO_CHARS));
        assert_eq!(trozos.concat(), texto);
        // Invalidaciones nombradas.
        let mut mala = firma();
        mala.rasgos[0].conf = 1.5;
        assert!(mala.validar().is_err());
        let mut mala = firma();
        mala.id = "con espacios".into();
        assert!(mala.validar().is_err());
        assert!(
            Evidencia {
                ini_f: 10,
                fin_f: 10,
                fuente: String::new(),
                nota: String::new()
            }
            .validar()
            .is_err()
        );
    }

    #[test]
    fn sem_relacion_y_research_procedencia() {
        let rel = SemRecord {
            v: AV_SIG_V,
            id: "rel-1".into(),
            tipo: TipoSem::Relacion,
            nombre: "brindis".into(),
            tgt: "ref:ref-fiesta".into(),
            proc: Procedencia::Agente,
            conf: 0.6,
            decision: Decision::Adaptar,
            de: Some("karen".into()),
            a: Some("familia".into()),
            rel: Some("celebra_con".into()),
            evidencia: vec![],
            nota: String::new(),
        };
        rel.validar().unwrap();
        assert!(rel.resumen().contains("karen -celebra_con-> familia"));
        let mut sin_a = rel.clone();
        sin_a.a = None;
        assert!(sin_a.validar().is_err(), "relacion sin destino no entra");
        let inv = ResearchRecord {
            v: AV_SIG_V,
            id: "inv-1".into(),
            titulo: "tendencia".into(),
            texto: "resumen del agente".into(),
            fuente: "https://ejemplo.invalid/articulo".into(),
            proc: Procedencia::Agente,
            conf: 0.5,
            decision: Decision::Observar,
            tgt: String::new(),
            evidencia: vec![],
            fecha: "2027-01-01".into(),
        };
        inv.validar().unwrap();
        let mut fingida = inv.clone();
        fingida.proc = Procedencia::Medido;
        assert!(
            fingida.validar().is_err(),
            "research no se disfraza de medido"
        );
        let mut larga = inv.clone();
        larga.texto = "x".repeat(MAX_TEXTO_INVESTIGACION + 1);
        assert!(larga.validar().is_err(), "sin copias largas");
        assert_eq!(Decision::desde("adapt"), Some(Decision::Adaptar));
        assert_eq!(TipoSem::desde("personaje"), Some(TipoSem::Persona));
    }
}
