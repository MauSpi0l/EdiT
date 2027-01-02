//! Fase6 — preparación de certificación física y material real.
//!
//! Todo lo certificable SIN hardware vive aquí: el registro de
//! puertas con su insumo exacto, comando y criterio; la evaluación
//! fail-closed de evidencias (sin recibo sha256 no hay
//! `CERTIFICADO`, sin insumo el estado es `NOT_MEASURED` nombrado);
//! y las mediciones puras que solo necesitan datos aportados
//! (WER/CER de voz y de Whisper, MOS de oyentes humanos, firma,
//! instalación limpia, material real, adaptador RAW de cine).
//!
//! Lo que exige máquina física (Windows/GPU/HDR/4K60/Metal), oído
//! de Mau, material real, SDK propietario o claves de firma NO se
//! simula: cada puerta declara el insumo exacto que falta y cómo
//! se certifica al llegar. Ver `docs/FASE6-PREPARACION.md` y los
//! scripts `scripts/fase6-certificacion.sh` /
//! `scripts/Fase6-Certificacion.ps1`, que recogen la evidencia en
//! la máquina objetivo y la dejan con manifiesto sha256.

/// Estado de una puerta de fase6. `NotMeasured` es el estado por
/// defecto de toda puerta sin evidencia con recibo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EstadoFase6 {
    NotMeasured,
    Medido,
    Certificado,
    NoCumple,
}

impl EstadoFase6 {
    pub fn nombre(&self) -> &'static str {
        match self {
            EstadoFase6::NotMeasured => "NOT_MEASURED",
            EstadoFase6::Medido => "MEDIDO",
            EstadoFase6::Certificado => "CERTIFICADO",
            EstadoFase6::NoCumple => "NO_CUMPLE",
        }
    }
}

/// Una puerta de certificación: qué se demuestra, con qué insumo,
/// con qué comando y contra qué criterio. Sin insumo no hay
/// medición; sin recibo no hay certificado.
#[derive(Clone, Copy, Debug)]
pub struct PuertaFase6 {
    pub id: &'static str,
    pub area: &'static str,
    pub que: &'static str,
    /// Insumo exacto sin el cual la puerta es NOT_MEASURED.
    pub insumo_exacto: &'static str,
    /// Comando o procedimiento que produce la evidencia.
    pub comando: &'static str,
    /// Criterio que la evidencia debe cumplir para CERTIFICADO.
    pub criterio: &'static str,
}

/// Registro completo de puertas de fase6 (denominador explícito:
/// el parte siempre dice cuántas de cuántas están certificadas).
pub fn puertas() -> &'static [PuertaFase6] {
    &[
        PuertaFase6 {
            id: "windows_foto_workspaces",
            area: "windows",
            que: "Foto real de shell y editor egui por workspace (Montaje/Edición/Color/Audio/Motion/VFX/3D/Exportación) en completo/compacto/mínimo",
            insumo_exacto: "PC Windows físico de Mau con el bundle instalado; capturas PNG por workspace y tamaño, etiquetadas con commit y resolución",
            comando: "scripts/Fase6-Certificacion.ps1 -Capturas <dir> (inventaría y hashea las capturas; la foto la toma la persona en la máquina)",
            criterio: "8 workspaces × 3 tamaños presentes con sha256 en el manifiesto y veredicto visual de Mau registrado",
        },
        PuertaFase6 {
            id: "windows_detach_multimonitor",
            area: "windows",
            que: "Detach de paneles y multimonitor reales en Windows",
            insumo_exacto: "PC Windows físico con ≥2 monitores; registro de detach/reattach y de estado tras reiniciar la app",
            comando: "scripts/Fase6-Certificacion.ps1 (enumera monitores) + checklist en docs/FASE6-PREPARACION.md",
            criterio: "Panel desacoplado en segundo monitor, estado restaurado al reabrir, sin pérdida de journal",
        },
        PuertaFase6 {
            id: "gpu_4k60",
            area: "gpu",
            que: "Harness GPU v2: 4K60 p95/p99 ≤16,67 ms, VRAM ≤75 %, paridad GPU↔CPU ≤1e-4",
            insumo_exacto: "GPU física (NVIDIA/AMD/Intel) con driver registrado; binario compilado con --features gpu en esa máquina",
            comando: "cargo build --release -p douno-linear-render --features gpu --bin edit-gpu-cert && edit-gpu-cert (≥120 cuadros medidos a 3840×2160)",
            criterio: "veredicto CERTIFICADO del harness (todas las puertas CUMPLE) con recibo_sha256 en la evidencia",
        },
        PuertaFase6 {
            id: "hdr_fisico",
            area: "gpu",
            que: "HDR PQ/HLG en monitor físico (paso por el grafo ≤1e-5 y presentación real)",
            insumo_exacto: "Monitor HDR físico con EDID legible + presentador HDR; idealmente colorímetro para la medición de salida",
            comando: "edit-gpu-cert (puerta HDR del grafo) + scripts/Fase6-Certificacion.ps1 / fase6-certificacion.sh (EDID) + checklist HDR",
            criterio: "Puerta HDR del harness CUMPLE y presentación PQ/HLG verificada en el monitor, no solo en el grafo",
        },
        PuertaFase6 {
            id: "zero_copy_d3d11_dxgi",
            area: "gpu",
            que: "Zero-copy D3D11/DXGI demostrado con contadores, o abstención nombrada",
            insumo_exacto: "Windows físico con GPU y ruta de ingesta nativa D3D11; contadores de copias CPU↔GPU del adaptador",
            comando: "Harness de ingesta nativa en Windows (ver docs/FASE6-PREPARACION.md); el parte declara copias contadas",
            criterio: "Cero copias CPU↔GPU no contadas en la ruta certificada; si no se demuestra, abstención nombrada y puerta NOT_MEASURED",
        },
        PuertaFase6 {
            id: "metal_macos",
            area: "macos",
            que: "macOS/Metal: mismo harness GPU, NEON, memoria disponible y validación física Metal",
            insumo_exacto: "Mac físico Apple Silicon con macOS y versión de Metal registrados",
            comando: "scripts/fase6-certificacion.sh en el Mac + edit-gpu-cert compilado con --features gpu",
            criterio: "Mismas puertas que gpu_4k60 en Metal, con memoria unificada presupuestada desde vm_stat/sysctl",
        },
        PuertaFase6 {
            id: "instalacion_limpia_windows",
            area: "instalacion",
            que: "Instalación limpia en Windows sin admin, sin descargas y sin tocar PATH global",
            insumo_exacto: "Bundle con BUILD-RECEIPT.json en un Windows sin instalación previa de EdiT (o perfil limpio)",
            comando: "scripts/Install-Studio.ps1 + checklist de instalación limpia (validar con validar_instalacion_limpia)",
            criterio: "Instala, verifica hashes contra el recibo, arranca, desinstala sin residuos fuera de su carpeta; reinstalar la misma versión se niega a sobrescribir",
        },
        PuertaFase6 {
            id: "instalacion_limpia_macos",
            area: "instalacion",
            que: "Instalación limpia en macOS (app firmada/notarizada o abstención declarada)",
            insumo_exacto: "Mac físico sin instalación previa; identidad Developer ID si se exige firma",
            comando: "scripts/sign-studio.sh --plan + checklist de instalación limpia en docs/FASE6-PREPARACION.md",
            criterio: "Arranca tras Gatekeeper con firma válida o declara sin_firmar; sin residuos fuera de su carpeta",
        },
        PuertaFase6 {
            id: "firma_windows",
            area: "firma",
            que: "Firma Authenticode con claves reales y verificación posterior",
            insumo_exacto: "Certificado en almacén de Windows (EDIT_SIGN_CERT_THUMBPRINT) o PFX (EDIT_SIGN_PFX_PATH + EDIT_SIGN_PFX_PASSWORD) + signtool.exe del Windows SDK; claves fuera del repo",
            comando: "scripts/Sign-Studio.ps1 -RequireSignature (fail-closed sin claves) y Get-AuthenticodeSignature = Valid",
            criterio: "estado firmado_y_verificado; con -RequireSignature y sin claves el pipeline falla cerrado, nunca finge firma",
        },
        PuertaFase6 {
            id: "firma_macos_notarizacion",
            area: "firma",
            que: "Firma Developer ID + hardened runtime + notarización + staple en macOS",
            insumo_exacto: "EDIT_APPLE_SIGN_IDENTITY + EDIT_NOTARY_PROFILE (o EDIT_APPLE_ID + EDIT_APPLE_TEAM_ID + EDIT_APPLE_APP_PASSWORD) en un Mac físico",
            comando: "scripts/sign-studio.sh --exigir <app> (fail-closed sin identidad)",
            criterio: "codesign --verify --strict OK, notarytool aceptado, staple aplicado y spctl assess acepta",
        },
        PuertaFase6 {
            id: "material_real_mau",
            area: "material",
            que: "Edición completa dentro de EdiT con material real de Mau y su veredicto de ritmo/escenas",
            insumo_exacto: "Material real de Mau (no se sube al repo) + su veredicto registrado; porcentaje dentro/fuera de EdiT declarado antes de entregar",
            comando: "Checklist de material real en docs/FASE6-PREPARACION.md (validar con validar_material_real); QC re-decodificado de la entrega",
            criterio: "import→organización→montaje al ritmo→color→audio/voz→Motion/VFX/3D→cola→QC dentro de EdiT, preview=export demostrado y veredicto de Mau registrado",
        },
        PuertaFase6 {
            id: "voz_oido_ab",
            area: "voz",
            que: "Oído de Mau sobre el catálogo Kokoro: R/rr mexicana, emociones centradas, graves/agudas",
            insumo_exacto: "Muestras A/B cortas por voz/modo escuchadas por Mau y su elección registrada (favoritas y correcciones)",
            comando: "Generar A/B desde Audio/Motion o MCP y registrar el veredicto; ninguna métrica sustituye su oído",
            criterio: "Veredicto de Mau por familia de voz registrado; las correcciones pedidas quedan como siguiente paquete, no como aprobado",
        },
        PuertaFase6 {
            id: "voz_wer",
            area: "voz",
            que: "Inteligibilidad de la voz generada: WER/CER contra referencias legales",
            insumo_exacto: "Pares (referencia, hipótesis de transcripción humana o ASR declarado) sobre frases de prueba en español; corpus autorizado si se entrena voz propia",
            comando: "medir_wer (este módulo) o corpus::medir_inteligibilidad en gen-audio con manifiesto legal",
            criterio: "WER/CER con denominador (pares y palabras de referencia) y sesgo del transcriptor declarado; no es MOS ni naturalidad",
        },
        PuertaFase6 {
            id: "voz_mos",
            area: "voz",
            que: "MOS de naturalidad con oyentes humanos",
            insumo_exacto: "Calificaciones 1–5 de ≥5 oyentes distintos por muestra, con escala y muestras identificadas por sha256",
            comando: "agregar_mos (este módulo): media, desviación e IC95; con <5 oyentes se niega a dar número",
            criterio: "MOS con n, media e IC95 por voz/modo; el oído de Mau (voz_oido_ab) es veredicto de producto, no MOS",
        },
        PuertaFase6 {
            id: "whisper_espanol",
            area: "voz",
            que: "Whisper español offline medido: WER/CER y factor de tiempo real",
            insumo_exacto: "Paquete de voz local instalado (whisper-cli + modelo multilingüe con sha256 verificado) y audio español con transcripción de referencia legal",
            comando: "medir_whisper (este módulo) sobre pares (referencia, hipótesis) + latencias por clip; el modelo se identifica por nombre y sha256",
            criterio: "WER/CER y RTF medidos con modelo identificado por hash; sin modelo verificado la puerta es NOT_MEASURED",
        },
        PuertaFase6 {
            id: "raw_cine_braw",
            area: "formatos",
            que: "Blackmagic RAW (.braw) decodificado vía SDK del fabricante",
            insumo_exacto: "SDK de Blackmagic RAW instalado por la persona bajo su licencia + material .braw real + helper edit-raw contra ese SDK declarado en EDIT_RAW_RUNTIME_BRAW",
            comando: "Adaptador raw-frontera (runtime): capabilities ABI + cuadro de prueba; validar con validar_adaptador_raw",
            criterio: "Cuadro decodificado por el helper con SDK identificado y paridad de color declarada; EdiT no copia ni redistribuye el SDK",
        },
        PuertaFase6 {
            id: "raw_cine_r3d",
            area: "formatos",
            que: "RED R3D decodificado vía SDK del fabricante",
            insumo_exacto: "SDK RED R3D instalado por la persona bajo su licencia + material .R3D real + helper declarado en EDIT_RAW_RUNTIME_R3D",
            comando: "Adaptador raw-frontera (runtime): capabilities ABI + cuadro de prueba; validar con validar_adaptador_raw",
            criterio: "Cuadro decodificado por el helper con SDK identificado; sin SDK/helper la puerta es NOT_MEASURED nombrada",
        },
        PuertaFase6 {
            id: "raw_cine_canon",
            area: "formatos",
            que: "Canon Cinema RAW Light (.crm) decodificado vía SDK del fabricante",
            insumo_exacto: "Canon Cinema RAW Development SDK instalado por la persona bajo su licencia + material .crm real + helper declarado en EDIT_RAW_RUNTIME_CRM",
            comando: "Adaptador raw-frontera (runtime): capabilities ABI + cuadro de prueba; validar con validar_adaptador_raw",
            criterio: "Cuadro decodificado por el helper con SDK identificado; sin SDK/helper la puerta es NOT_MEASURED nombrada",
        },
        PuertaFase6 {
            id: "dolby_vision_material",
            area: "formatos",
            que: "Dolby Vision con material real (RPU y presentación)",
            insumo_exacto: "Material Dolby Vision real con RPU + monitor/ruta de presentación declarada",
            comando: "Checklist de formatos en docs/FASE6-PREPARACION.md; metadatos RPU con crate dolby_vision (MIT), sin certificación Dolby fingida",
            criterio: "RPU leído y aplicado con informe de fidelidad; la certificación Dolby como tal no se declara sin Dolby",
        },
        PuertaFase6 {
            id: "intercambio_dialectos",
            area: "formatos",
            que: "AAF/FCPXML/OTIO con dialectos reales de otros editores",
            insumo_exacto: "Archivos AAF/FCPXML/OTIO exportados por Premiere/Final Cut/Resolve reales, con su versión declarada",
            comando: "Importar/exportar ida y vuelta con informe de fidelidad por elemento (sin pérdida silenciosa)",
            criterio: "Informe de fidelidad completo: cada elemento conservado, convertido o declarado perdido con nombre",
        },
        PuertaFase6 {
            id: "codecs_frontera_corpus",
            area: "formatos",
            que: "Codecs frontera con corpus y licencias por formato en llano",
            insumo_exacto: "Corpus de material por codec/cámara (Fujifilm, Sony, Panasonic, Canon…) con procedencia y licencia de cada formato",
            comando: "scripts/certificacion-formatos.sh + tabla de licencias en docs/FASE6-PREPARACION.md",
            criterio: "Reconocimiento y decodificación medidos por formato con denominador; licencia de cada uno explicada en llano",
        },
    ]
}

/// Evidencia aportada para una puerta. Sin `recibo_sha256` válido
/// no puede haber CERTIFICADO, aunque se afirme el criterio.
#[derive(Clone, Debug)]
pub struct Evidencia {
    /// sha256 (64 hex) del parte/manifiesto que respalda la medición.
    pub recibo_sha256: String,
    /// ¿La medición cumple el criterio de la puerta?
    pub criterio_cumplido: bool,
    /// Detalle medido (cifras, máquina, driver…), nunca adjetivos.
    pub detalle: String,
}

pub fn recibo_valido(recibo: &str) -> bool {
    recibo.len() == 64 && recibo.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Juicio fail-closed de una puerta:
/// - sin evidencia → NOT_MEASURED con el insumo exacto;
/// - evidencia sin recibo válido → NOT_MEASURED (no se maquilla);
/// - recibo válido + criterio cumplido → CERTIFICADO;
/// - recibo válido + criterio no cumplido → NO_CUMPLE medido.
pub fn evaluar(puerta: &PuertaFase6, evidencia: Option<&Evidencia>) -> (EstadoFase6, String) {
    match evidencia {
        None => (
            EstadoFase6::NotMeasured,
            format!(
                "NOT_MEASURED: falta {}; se certifica con: {}",
                puerta.insumo_exacto, puerta.comando
            ),
        ),
        Some(e) if !recibo_valido(&e.recibo_sha256) => (
            EstadoFase6::NotMeasured,
            "NOT_MEASURED: evidencia sin recibo_sha256 válido (64 hex); \
             no se certifica sin recibo"
                .into(),
        ),
        Some(e) if e.criterio_cumplido => (
            EstadoFase6::Certificado,
            format!("CERTIFICADO con recibo {}: {}", e.recibo_sha256, e.detalle),
        ),
        Some(e) => (
            EstadoFase6::NoCumple,
            format!(
                "NO_CUMPLE medido con recibo {}: {}",
                e.recibo_sha256, e.detalle
            ),
        ),
    }
}

/// Informe de fase6 sin hardware: todas las puertas NOT_MEASURED
/// con su insumo, y el denominador explícito. Es lo que imprime
/// el binario `fase6-cert`; en la máquina objetivo los scripts
/// adjuntan evidencias y el juicio se rehace puerta a puerta.
pub fn informe_sin_hardware() -> serde_json::Value {
    let puertas_json: Vec<serde_json::Value> = puertas()
        .iter()
        .map(|p| {
            let (estado, motivo) = evaluar(p, None);
            serde_json::json!({
                "id": p.id, "area": p.area, "que": p.que,
                "estado": estado.nombre(), "motivo": motivo,
                "insumo_exacto": p.insumo_exacto,
                "comando": p.comando, "criterio": p.criterio,
            })
        })
        .collect();
    serde_json::json!({
        "fase": 6,
        "esquema": 1,
        "veredicto": "NOT_MEASURED",
        "resumen": {
            "puertas": puertas().len(),
            "certificadas": 0,
            "medidas": 0,
            "no_cumple": 0,
            "not_measured": puertas().len(),
            "denominador": format!("0/{} puertas certificadas sin hardware ni insumos", puertas().len()),
        },
        "puertas": puertas_json,
        "nota": "Preparación completa sin hardware: harness, scripts, checklists y mediciones puras listos. Nada se declara certificado sin parte medido con recibo sha256 en la máquina/insumo real.",
    })
}

// ---------------------------------------------------------- WER / CER

fn normalizar(s: &str) -> Vec<String> {
    // Minúsculas, puntuación fuera, acentos conservados (en español
    // cambian significado) y ñ intacta.
    s.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn distancia<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut fila: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut nueva = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let coste = if x == y { 0 } else { 1 };
            nueva.push((fila[j] + coste).min(fila[j + 1] + 1).min(nueva[j] + 1));
        }
        fila = nueva;
    }
    fila[b.len()]
}

/// WER/CER medidos sobre pares (referencia, hipótesis). Sin pares
/// o con referencia vacía no hay número: error nombrado, nunca 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WerCer {
    pub pares: usize,
    pub palabras_referencia: usize,
    pub wer: f64,
    pub cer: f64,
}

pub fn medir_wer(pares: &[(String, String)]) -> Result<WerCer, String> {
    if pares.is_empty() {
        return Err(
            "NOT_MEASURED: sin pares (referencia, hipótesis) no hay WER; \
             aporta transcripciones de referencia legales y las hipótesis"
                .into(),
        );
    }
    let (mut ed_p, mut ref_p, mut ed_c, mut ref_c) = (0usize, 0usize, 0usize, 0usize);
    for (referencia, hipotesis) in pares {
        let r = normalizar(referencia);
        let h = normalizar(hipotesis);
        if r.is_empty() {
            return Err("referencia vacía en un par: WER sin denominador".into());
        }
        ed_p += distancia(&r, &h);
        ref_p += r.len();
        let rc: Vec<char> = r.join(" ").chars().collect();
        let hc: Vec<char> = h.join(" ").chars().collect();
        ed_c += distancia(&rc, &hc);
        ref_c += rc.len();
    }
    Ok(WerCer {
        pares: pares.len(),
        palabras_referencia: ref_p,
        wer: ed_p as f64 / ref_p as f64,
        cer: ed_c as f64 / ref_c.max(1) as f64,
    })
}

// ---------------------------------------------------------------- MOS

/// MOS agregado de oyentes humanos. Exige ≥5 oyentes distintos:
/// con menos, el número sería anécdota disfrazada de medición.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mos {
    pub oyentes: usize,
    pub media: f64,
    pub desviacion: f64,
    /// Semiancho del intervalo de confianza 95 % (aprox. normal).
    pub ic95: f64,
}

pub const MIN_OYENTES_MOS: usize = 5;

pub fn agregar_mos(calificaciones: &[f64]) -> Result<Mos, String> {
    if calificaciones.len() < MIN_OYENTES_MOS {
        return Err(format!(
            "NOT_MEASURED: MOS exige ≥{MIN_OYENTES_MOS} oyentes distintos y hay {}; \
             el veredicto de una persona es voz_oido_ab, no MOS",
            calificaciones.len()
        ));
    }
    if calificaciones
        .iter()
        .any(|c| !c.is_finite() || !(1.0..=5.0).contains(c))
    {
        return Err("calificaciones MOS fuera de la escala 1–5".into());
    }
    let n = calificaciones.len() as f64;
    let media = calificaciones.iter().sum::<f64>() / n;
    let varianza = calificaciones
        .iter()
        .map(|c| (c - media).powi(2))
        .sum::<f64>()
        / (n - 1.0);
    let desviacion = varianza.sqrt();
    Ok(Mos {
        oyentes: calificaciones.len(),
        media,
        desviacion,
        ic95: 1.96 * desviacion / n.sqrt(),
    })
}

// ------------------------------------------------------------- Whisper

/// Medición Whisper español: WER/CER + factor de tiempo real
/// (RTF = segundos de proceso / segundos de audio; <1 es más
/// rápido que tiempo real). El modelo debe venir identificado por
/// nombre y sha256 verificado; sin eso, NOT_MEASURED.
#[derive(Clone, Debug, PartialEq)]
pub struct MedicionWhisper {
    pub modelo: String,
    pub modelo_sha256: String,
    pub wer_cer: WerCer,
    pub audio_segundos: f64,
    pub proceso_segundos: f64,
    pub rtf: f64,
}

pub fn medir_whisper(
    modelo: &str,
    modelo_sha256: &str,
    pares: &[(String, String)],
    audio_segundos: f64,
    proceso_segundos: f64,
) -> Result<MedicionWhisper, String> {
    if modelo.trim().is_empty() || !recibo_valido(modelo_sha256) {
        return Err(
            "NOT_MEASURED: Whisper sin modelo identificado por nombre y sha256 \
             verificado; instala el paquete de voz local y registra el hash del modelo"
                .into(),
        );
    }
    if !audio_segundos.is_finite() || audio_segundos <= 0.0 {
        return Err("NOT_MEASURED: duración de audio no medida".into());
    }
    if !proceso_segundos.is_finite() || proceso_segundos < 0.0 {
        return Err("NOT_MEASURED: tiempo de proceso no medido".into());
    }
    Ok(MedicionWhisper {
        modelo: modelo.to_string(),
        modelo_sha256: modelo_sha256.to_string(),
        wer_cer: medir_wer(pares)?,
        audio_segundos,
        proceso_segundos,
        rtf: proceso_segundos / audio_segundos,
    })
}

// --------------------------------------------------------------- Firma

/// Juicio de firma fail-closed, espejo puro de Sign-Studio.ps1 /
/// sign-studio.sh: si se exige firma y falta clave o herramienta,
/// error; si no se exige, se declara `sin_firmar`, nunca firmado.
pub fn evaluar_firma(
    exigir: bool,
    hay_clave: bool,
    hay_herramienta: bool,
    verificado_tras_firmar: bool,
    faltantes: &[&str],
) -> Result<&'static str, String> {
    if hay_clave && hay_herramienta {
        if verificado_tras_firmar {
            Ok("firmado_y_verificado")
        } else {
            Err("firmado sin verificación posterior válida: no se declara firmado".into())
        }
    } else if exigir {
        Err(format!(
            "FALLO CERRADO: firma requerida y no disponible; falta: {}. No se finge una firma.",
            faltantes.join("; ")
        ))
    } else {
        Ok("sin_firmar")
    }
}

// ------------------------------------------------- Checklists validadas

/// Checklist de instalación limpia: cada paso debe constar hecho;
/// devuelve la lista exacta de pasos que faltan (vacía = completa).
pub fn validar_instalacion_limpia(pasos: &[(&str, bool)]) -> Vec<&'static str> {
    const REQUERIDOS: &[&str] = &[
        "sin_instalacion_previa",
        "sin_admin",
        "sin_descargas",
        "sin_tocar_path_global",
        "hashes_contra_recibo",
        "arranca",
        "reinstalar_no_sobrescribe",
        "desinstala_sin_residuos",
    ];
    REQUERIDOS
        .iter()
        .filter(|r| !pasos.iter().any(|(id, hecho)| id == *r && *hecho))
        .copied()
        .collect()
}

/// Checklist de material real: pasos del flujo completo dentro de
/// EdiT + porcentaje dentro/fuera que suma 100 + veredicto de Mau.
/// Devuelve los faltantes exactos; vacío = listo para certificar
/// la puerta con el recibo del parte.
pub fn validar_material_real(
    pasos: &[(&str, bool)],
    pct_dentro_edit: f64,
    pct_fuera_edit: f64,
    veredicto_mau_registrado: bool,
) -> Vec<String> {
    const REQUERIDOS: &[&str] = &[
        "import",
        "organizacion",
        "montaje_al_ritmo",
        "color",
        "audio_voz",
        "motion_vfx_3d",
        "cola_entrega",
        "qc_redecodificado",
        "preview_igual_export",
        "porcentaje_declarado_antes",
        "material_no_subido_al_repo",
    ];
    let mut faltan: Vec<String> = REQUERIDOS
        .iter()
        .filter(|r| !pasos.iter().any(|(id, hecho)| id == *r && *hecho))
        .map(|r| r.to_string())
        .collect();
    if !pct_dentro_edit.is_finite()
        || !pct_fuera_edit.is_finite()
        || (pct_dentro_edit + pct_fuera_edit - 100.0).abs() > 1e-9
    {
        faltan.push(format!(
            "porcentaje_dentro_fuera_no_suma_100 ({pct_dentro_edit}+{pct_fuera_edit})"
        ));
    }
    if !veredicto_mau_registrado {
        faltan.push("veredicto_mau_no_registrado".into());
    }
    faltan
}

/// Adaptador RAW de cine: sin helper declarado, sin SDK
/// identificado o con ABI incompatible, NOT_MEASURED con la ruta
/// exacta. EdiT no copia ni redistribuye ningún SDK propietario.
pub fn validar_adaptador_raw(
    formato: &str,
    variable_entorno: &str,
    helper_declarado: bool,
    sdk_identificado: Option<&str>,
    abi_helper: Option<u32>,
    abi_esperada: u32,
) -> Result<String, String> {
    if !helper_declarado {
        return Err(format!(
            "NOT_MEASURED: RAW de cine {formato} sin helper; instala el SDK del \
             fabricante bajo su licencia, construye el helper edit-raw contra ese \
             SDK y declara su ruta en {variable_entorno}"
        ));
    }
    match sdk_identificado {
        None | Some("") => Err(format!(
            "NOT_MEASURED: helper de {formato} declarado pero el SDK no se \
             identifica en capabilities; no se finge decodificación"
        )),
        Some(sdk) if abi_helper != Some(abi_esperada) => Err(format!(
            "NOT_MEASURED: helper de {formato} con ABI {:?} ≠ {abi_esperada} (SDK: {sdk})",
            abi_helper
        )),
        Some(sdk) => Ok(format!(
            "adaptador {formato} listo: SDK {sdk}, ABI {abi_esperada}; \
             certificar con cuadro de material real y recibo"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registro_completo_y_todo_not_measured_sin_hardware() {
        let ids: Vec<&str> = puertas().iter().map(|p| p.id).collect();
        for esperado in [
            "windows_foto_workspaces",
            "gpu_4k60",
            "hdr_fisico",
            "zero_copy_d3d11_dxgi",
            "metal_macos",
            "instalacion_limpia_windows",
            "firma_windows",
            "firma_macos_notarizacion",
            "material_real_mau",
            "voz_oido_ab",
            "voz_wer",
            "voz_mos",
            "whisper_espanol",
            "raw_cine_braw",
            "raw_cine_r3d",
            "raw_cine_canon",
        ] {
            assert!(ids.contains(&esperado), "falta puerta {esperado}");
        }
        // Ids únicos y cada puerta con insumo/comando/criterio.
        let mut ordenados = ids.clone();
        ordenados.sort_unstable();
        ordenados.dedup();
        assert_eq!(ordenados.len(), ids.len());
        for p in puertas() {
            assert!(!p.insumo_exacto.is_empty() && !p.comando.is_empty() && !p.criterio.is_empty());
            let (estado, motivo) = evaluar(p, None);
            assert_eq!(estado, EstadoFase6::NotMeasured);
            assert!(motivo.contains("NOT_MEASURED") && motivo.contains(p.insumo_exacto));
        }
        let informe = informe_sin_hardware();
        assert_eq!(informe["veredicto"], "NOT_MEASURED");
        assert_eq!(informe["resumen"]["certificadas"], 0);
        assert_eq!(
            informe["resumen"]["not_measured"].as_u64(),
            Some(puertas().len() as u64)
        );
    }

    #[test]
    fn certificado_exige_recibo_y_no_cumple_se_declara() {
        let puerta = &puertas()[2]; // gpu_4k60
        let sin_recibo = Evidencia {
            recibo_sha256: "corto".into(),
            criterio_cumplido: true,
            detalle: "p99=9ms".into(),
        };
        assert_eq!(
            evaluar(puerta, Some(&sin_recibo)).0,
            EstadoFase6::NotMeasured
        );
        let ok = Evidencia {
            recibo_sha256: "a".repeat(64),
            criterio_cumplido: true,
            detalle: "p99=9.1ms VRAM=41%".into(),
        };
        assert_eq!(evaluar(puerta, Some(&ok)).0, EstadoFase6::Certificado);
        let mal = Evidencia {
            criterio_cumplido: false,
            ..ok
        };
        assert_eq!(evaluar(puerta, Some(&mal)).0, EstadoFase6::NoCumple);
    }

    #[test]
    fn wer_cer_con_denominador_y_sin_pares_no_hay_numero() {
        assert!(medir_wer(&[]).unwrap_err().contains("NOT_MEASURED"));
        let pares = vec![
            ("hola mundo claro".into(), "hola mundo claro".into()),
            ("la rr mexicana suena".into(), "la r mexicana suena".into()),
        ];
        let m = medir_wer(&pares).unwrap();
        assert_eq!(m.pares, 2);
        assert_eq!(m.palabras_referencia, 7);
        assert!((m.wer - 1.0 / 7.0).abs() < 1e-12);
        assert!(m.cer > 0.0 && m.cer < m.wer);
        assert!(medir_wer(&[("".into(), "hola".into())]).is_err());
    }

    #[test]
    fn mos_exige_cinco_oyentes_y_escala() {
        assert!(
            agregar_mos(&[5.0, 4.0])
                .unwrap_err()
                .contains("NOT_MEASURED")
        );
        assert!(agregar_mos(&[5.0, 4.0, 4.0, 3.0, 6.0]).is_err());
        let mos = agregar_mos(&[5.0, 4.0, 4.0, 3.0, 4.0]).unwrap();
        assert_eq!(mos.oyentes, 5);
        assert!((mos.media - 4.0).abs() < 1e-12);
        assert!(mos.ic95 > 0.0);
    }

    #[test]
    fn whisper_exige_modelo_con_hash_y_mide_rtf() {
        let pares = vec![("buenas tardes".into(), "buenas tardes".into())];
        assert!(
            medir_whisper("ggml", "sin-hash", &pares, 10.0, 2.0)
                .unwrap_err()
                .contains("NOT_MEASURED")
        );
        let m = medir_whisper("ggml-large", &"b".repeat(64), &pares, 10.0, 2.5).unwrap();
        assert_eq!(m.wer_cer.wer, 0.0);
        assert!((m.rtf - 0.25).abs() < 1e-12);
    }

    #[test]
    fn firma_fail_closed() {
        assert!(
            evaluar_firma(true, false, true, false, &["clave"])
                .unwrap_err()
                .contains("FALLO CERRADO")
        );
        assert_eq!(
            evaluar_firma(false, false, false, false, &["clave"]).unwrap(),
            "sin_firmar"
        );
        assert_eq!(
            evaluar_firma(true, true, true, true, &[]).unwrap(),
            "firmado_y_verificado"
        );
        assert!(evaluar_firma(true, true, true, false, &[]).is_err());
    }

    #[test]
    fn checklists_nombran_lo_que_falta() {
        assert_eq!(validar_instalacion_limpia(&[]).len(), 8);
        let completa: Vec<(&str, bool)> = [
            "sin_instalacion_previa",
            "sin_admin",
            "sin_descargas",
            "sin_tocar_path_global",
            "hashes_contra_recibo",
            "arranca",
            "reinstalar_no_sobrescribe",
            "desinstala_sin_residuos",
        ]
        .iter()
        .map(|id| (*id, true))
        .collect();
        assert!(validar_instalacion_limpia(&completa).is_empty());

        let faltan = validar_material_real(&[], 90.0, 5.0, false);
        assert!(faltan.iter().any(|f| f.contains("no_suma_100")));
        assert!(faltan.iter().any(|f| f == "veredicto_mau_no_registrado"));
        assert!(faltan.iter().any(|f| f == "montaje_al_ritmo"));
    }

    #[test]
    fn adaptador_raw_sin_sdk_es_not_measured_con_ruta() {
        let err = validar_adaptador_raw("braw", "EDIT_RAW_RUNTIME_BRAW", false, None, None, 1)
            .unwrap_err();
        assert!(err.contains("NOT_MEASURED") && err.contains("EDIT_RAW_RUNTIME_BRAW"));
        assert!(
            validar_adaptador_raw("r3d", "EDIT_RAW_RUNTIME_R3D", true, None, Some(1), 1).is_err()
        );
        assert!(
            validar_adaptador_raw(
                "r3d",
                "EDIT_RAW_RUNTIME_R3D",
                true,
                Some("RED SDK x"),
                Some(2),
                1
            )
            .is_err()
        );
        assert!(
            validar_adaptador_raw(
                "crm",
                "EDIT_RAW_RUNTIME_CRM",
                true,
                Some("Canon SDK x"),
                Some(1),
                1
            )
            .is_ok()
        );
    }
}
