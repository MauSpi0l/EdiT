//! Superficie de entrega en lenguaje llano: destinos que la persona
//! reconoce («para teléfono vertical», «pantalla grande») mapeados a
//! los presets de entrega que ya existen, y el resumen de control de
//! calidad del archivo producido en frases de edición, con un botón
//! de arreglo sugerido por cada fallo.
//!
//! Backend oculto: aquí no se nombra motor, digest ni JSON. Los
//! números técnicos viajan en el `detalle` de cada línea, para el
//! inspector avanzado; la frase que se lee primero es llana.
//! Sin IA: traducción determinista de mediciones ya hechas.

use douno_corrientes::presets::{self, PresetEntrega};

/// Un destino tal como se ofrece en la ventana de entrega. El preset
/// real es el del catálogo existente; esto solo le pone nombre llano.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DestinoEntrega {
    /// Identificador llano y estable para la superficie.
    pub id: &'static str,
    pub titulo: &'static str,
    pub descripcion: &'static str,
    /// Preset existente del catálogo de corrientes al que mapea.
    pub preset_id: &'static str,
}

/// Destinos ofrecidos, en orden de uso. Cubre todo el catálogo de
/// presets existente: ningún preset queda huérfano sin puerta llana
/// (lo prueba `cada_preset_existente_tiene_destino_llano`).
pub fn destinos() -> &'static [DestinoEntrega] {
    &[
        DestinoEntrega {
            id: "pantalla-grande",
            titulo: "Pantalla grande (YouTube y TV)",
            descripcion: "Horizontal en alta definición, listo para publicar o ver en la tele.",
            preset_id: "horizontal-1080p30",
        },
        DestinoEntrega {
            id: "pantalla-grande-maxima",
            titulo: "Pantalla grande en máxima calidad",
            descripcion: "Horizontal 4K para pantallas grandes; archivo más pesado.",
            preset_id: "horizontal-4k30",
        },
        DestinoEntrega {
            id: "telefono-vertical",
            titulo: "Teléfono vertical (Reels, TikTok, Shorts)",
            descripcion: "Vertical a pantalla completa del teléfono, en alta definición.",
            preset_id: "vertical-1080x1920-30",
        },
        DestinoEntrega {
            id: "telefono-vertical-ligero",
            titulo: "Teléfono vertical, archivo ligero",
            descripcion: "Vertical más chico y liviano, para compartir sin pesar tanto.",
            preset_id: "vertical-720x1280-30",
        },
        DestinoEntrega {
            id: "cuadrado-redes",
            titulo: "Cuadrado para redes",
            descripcion: "Formato cuadrado que se ve bien en el muro de las redes.",
            preset_id: "cuadrado-1080-30",
        },
        DestinoEntrega {
            id: "cine",
            titulo: "Cine (cadencia de película)",
            descripcion: "Horizontal con la cadencia clásica del cine.",
            preset_id: "horizontal-1080p24",
        },
        DestinoEntrega {
            id: "television",
            titulo: "Televisión (cadencia de TV)",
            descripcion: "Horizontal con la cadencia de la televisión.",
            preset_id: "horizontal-1080p25",
        },
        DestinoEntrega {
            id: "pantalla-grande-fluida",
            titulo: "Pantalla grande, movimiento fluido",
            descripcion: "Horizontal con el doble de cuadros: el movimiento se ve más suave.",
            preset_id: "horizontal-1080p60",
        },
        DestinoEntrega {
            id: "pantalla-grande-maxima-fluida",
            titulo: "Pantalla grande en máxima calidad, movimiento fluido",
            descripcion: "Horizontal 4K con el doble de cuadros; el archivo más pesado.",
            preset_id: "horizontal-4k60",
        },
        DestinoEntrega {
            id: "telefono-vertical-fluido",
            titulo: "Teléfono vertical, movimiento fluido",
            descripcion: "Vertical a pantalla completa con el doble de cuadros.",
            preset_id: "vertical-1080x1920-60",
        },
        DestinoEntrega {
            id: "telefono-vertical-ligero-fluido",
            titulo: "Teléfono vertical ligero, movimiento fluido",
            descripcion: "Vertical liviano con el doble de cuadros.",
            preset_id: "vertical-720x1280-60",
        },
        DestinoEntrega {
            id: "cuadrado-redes-fluido",
            titulo: "Cuadrado para redes, movimiento fluido",
            descripcion: "Cuadrado con el doble de cuadros para un movimiento más suave.",
            preset_id: "cuadrado-1080-60",
        },
    ]
}

/// Busca un destino por su identificador llano.
pub fn buscar_destino(id: &str) -> Option<&'static DestinoEntrega> {
    destinos().iter().find(|d| d.id == id)
}

/// Resuelve el destino al preset existente que manda en la entrega.
/// `None` si el destino no existe o su preset salió del catálogo:
/// nunca se sustituye por otro en silencio.
pub fn preset_de_destino(id: &str) -> Option<PresetEntrega> {
    let destino = buscar_destino(id)?;
    let preset = presets::buscar(destino.preset_id)?;
    preset.validar().ok()?;
    Some(preset)
}

/// Botón de arreglo sugerido para un fallo de QC: etiqueta llana para
/// la persona y acción estable para que la ventana la ejecute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotonArreglo {
    pub etiqueta: &'static str,
    pub accion: &'static str,
}

/// Una línea del resumen QC: frase llana primero, detalle técnico
/// aparte, y arreglo sugerido solo si no pasa.
#[derive(Debug, Clone, PartialEq)]
pub struct LineaQcLlana {
    pub tema: &'static str,
    pub frase: String,
    pub detalle: String,
    pub pasa: bool,
    pub arreglo: Option<BotonArreglo>,
}

/// Resumen QC completo en lenguaje llano.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumenQcLlano {
    pub listo: bool,
    pub titular: String,
    pub lineas: Vec<LineaQcLlana>,
}

/// Mediciones del archivo ya entregado, tal como las produce el QC
/// existente. `None` = no se midió: se dice, no se aprueba a ciegas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MedicionEntrega {
    pub duracion_s: f64,
    pub duracion_esperada_s: f64,
    pub cuadros: u64,
    pub cuadros_esperados: u64,
    /// Volumen percibido medido (LUFS integrado).
    pub volumen_lufs: Option<f64>,
    /// Pico más alto medido (dBTP).
    pub pico_dbtp: Option<f64>,
    /// ¿El archivo entregado se volvió a abrir y decodificar entero?
    pub redecodificado: Option<bool>,
}

fn finito(nombre: &str, valor: f64) -> Result<f64, String> {
    if valor.is_finite() {
        Ok(valor)
    } else {
        Err(format!(
            "no se puede revisar la entrega: la medición de {nombre} no es un número válido"
        ))
    }
}

fn validar_medicion(m: &MedicionEntrega) -> Result<(), String> {
    if finito("duración", m.duracion_s)? <= 0.0 {
        return Err("no se puede revisar la entrega: la duración medida no es positiva".into());
    }
    if finito("duración esperada", m.duracion_esperada_s)? <= 0.0 {
        return Err(
            "no se puede revisar la entrega: la duración de tu montaje no es positiva".into(),
        );
    }
    if m.cuadros_esperados == 0 {
        return Err("no se puede revisar la entrega: tu montaje no declara cuadros".into());
    }
    if let Some(v) = m.volumen_lufs {
        finito("volumen", v)?;
    }
    if let Some(v) = m.pico_dbtp {
        finito("pico de volumen", v)?;
    }
    Ok(())
}

fn duracion_llana(segundos: f64) -> String {
    let total = segundos.round().max(0.0) as u64;
    if total < 60 {
        format!("{total} s")
    } else {
        format!("{} min {:02} s", total / 60, total % 60)
    }
}

/// Traduce el QC del archivo producido a frases llanas contra el
/// preset del destino elegido: duración, cuadros, volumen, picos y
/// re-decodificación, cada fallo con su botón de arreglo.
///
/// Mediciones no finitas (NaN/±inf) o imposibles se rechazan con
/// motivo llano: nunca pasan como «listo» ni contaminan el resumen.
pub fn resumen_qc_llano(
    preset: &PresetEntrega,
    medicion: &MedicionEntrega,
) -> Result<ResumenQcLlano, String> {
    preset.validar().map_err(|_| {
        "no se puede revisar la entrega: el destino elegido no es válido".to_string()
    })?;
    validar_medicion(medicion)?;
    let m = medicion;
    let mut lineas = Vec::with_capacity(5);

    // Duración: tolerancia de un cuadro del preset, como el QC existente.
    let tol_dur = presets::tolerancia_duracion_s(preset);
    let dif_dur = m.duracion_s - m.duracion_esperada_s;
    let pasa = dif_dur.abs() <= tol_dur;
    lineas.push(LineaQcLlana {
        tema: "duracion",
        frase: if pasa {
            format!(
                "Dura {}, igual que tu montaje.",
                duracion_llana(m.duracion_s)
            )
        } else if dif_dur > 0.0 {
            format!(
                "Dura {}, pero tu montaje dura {}: sobran {}.",
                duracion_llana(m.duracion_s),
                duracion_llana(m.duracion_esperada_s),
                duracion_llana(dif_dur)
            )
        } else {
            format!(
                "Dura {}, pero tu montaje dura {}: faltan {}.",
                duracion_llana(m.duracion_s),
                duracion_llana(m.duracion_esperada_s),
                duracion_llana(-dif_dur)
            )
        },
        detalle: format!(
            "{:.3} s medidos, {:.3} s esperados, tolerancia ±{:.3} s",
            m.duracion_s, m.duracion_esperada_s, tol_dur
        ),
        pasa,
        arreglo: (!pasa).then_some(BotonArreglo {
            etiqueta: "Revisar el principio y el final del montaje",
            accion: "revisar_duracion",
        }),
    });

    // Cuadros exactos: ni uno de más ni uno de menos.
    let pasa = m.cuadros == m.cuadros_esperados;
    lineas.push(LineaQcLlana {
        tema: "cuadros",
        frase: if pasa {
            format!(
                "Tiene los {} cuadros completos, sin cortes raros.",
                m.cuadros
            )
        } else if m.cuadros < m.cuadros_esperados {
            format!(
                "Le faltan cuadros: tiene {} de los {} de tu montaje.",
                m.cuadros, m.cuadros_esperados
            )
        } else {
            format!(
                "Tiene cuadros de más: {} en vez de los {} de tu montaje.",
                m.cuadros, m.cuadros_esperados
            )
        },
        detalle: format!(
            "{} cuadros medidos, {} esperados",
            m.cuadros, m.cuadros_esperados
        ),
        pasa,
        arreglo: (!pasa).then_some(BotonArreglo {
            etiqueta: "Volver a entregar el archivo",
            accion: "volver_a_entregar",
        }),
    });

    // Volumen percibido contra el objetivo del destino.
    let (frase, detalle, pasa, arreglo) = match m.volumen_lufs {
        Some(v) => {
            let dif = v - preset.objetivo_lufs;
            let pasa = dif.abs() <= preset.tolerancia_lufs;
            let frase = if pasa {
                "El volumen suena al nivel pedido para este destino.".to_string()
            } else if dif > 0.0 {
                "Suena más fuerte de lo pedido para este destino; la plataforma lo va a bajar."
                    .to_string()
            } else {
                "Suena más bajo de lo pedido para este destino; se va a oír flojo junto a otros vídeos."
                    .to_string()
            };
            (
                frase,
                format!(
                    "{v:.1} LUFS medidos, objetivo {:.1} ±{:.1}",
                    preset.objetivo_lufs, preset.tolerancia_lufs
                ),
                pasa,
                (!pasa).then_some(BotonArreglo {
                    etiqueta: "Ajustar el volumen a este destino",
                    accion: "ajustar_volumen",
                }),
            )
        }
        None => (
            "Todavía no medimos el volumen de este archivo.".to_string(),
            "sin medición de volumen".to_string(),
            false,
            Some(BotonArreglo {
                etiqueta: "Medir el volumen",
                accion: "medir_volumen",
            }),
        ),
    };
    lineas.push(LineaQcLlana {
        tema: "volumen",
        frase,
        detalle,
        pasa,
        arreglo,
    });

    // Picos: que nada sature ni distorsione.
    let (frase, detalle, pasa, arreglo) = match m.pico_dbtp {
        Some(v) => {
            let pasa = v <= preset.techo_dbtp;
            (
                if pasa {
                    "Ningún pico satura: el sonido no distorsiona.".to_string()
                } else {
                    "Hay picos de sonido que pueden saturar y distorsionar.".to_string()
                },
                format!("pico {v:.1} dBTP, techo {:.1} dBTP", preset.techo_dbtp),
                pasa,
                (!pasa).then_some(BotonArreglo {
                    etiqueta: "Bajar los picos de sonido",
                    accion: "bajar_picos",
                }),
            )
        }
        None => (
            "Todavía no revisamos los picos de sonido de este archivo.".to_string(),
            "sin medición de picos".to_string(),
            false,
            Some(BotonArreglo {
                etiqueta: "Revisar los picos de sonido",
                accion: "medir_picos",
            }),
        ),
    };
    lineas.push(LineaQcLlana {
        tema: "picos",
        frase,
        detalle,
        pasa,
        arreglo,
    });

    // Re-decodificación: el archivo entregado se vuelve a abrir entero.
    let (frase, detalle, pasa, arreglo) = match m.redecodificado {
        Some(true) => (
            "Volvimos a abrir el archivo entregado y se lee completo, de principio a fin."
                .to_string(),
            "re-decodificación completa".to_string(),
            true,
            None,
        ),
        Some(false) => (
            "El archivo entregado no se pudo volver a abrir completo: no lo compartas así."
                .to_string(),
            "la re-decodificación no llegó al final".to_string(),
            false,
            Some(BotonArreglo {
                etiqueta: "Volver a entregar el archivo",
                accion: "volver_a_entregar",
            }),
        ),
        None => (
            "Todavía no comprobamos que el archivo entregado se vuelva a abrir bien.".to_string(),
            "re-decodificación sin hacer".to_string(),
            false,
            Some(BotonArreglo {
                etiqueta: "Comprobar que el archivo se abre bien",
                accion: "comprobar_archivo",
            }),
        ),
    };
    lineas.push(LineaQcLlana {
        tema: "archivo",
        frase,
        detalle,
        pasa,
        arreglo,
    });

    let fallos = lineas.iter().filter(|l| !l.pasa).count();
    Ok(ResumenQcLlano {
        listo: fallos == 0,
        titular: if fallos == 0 {
            "Listo para compartir: el archivo pasó todas las revisiones.".to_string()
        } else if fallos == 1 {
            "Casi listo: hay 1 cosa por arreglar antes de compartir.".to_string()
        } else {
            format!("Todavía no: hay {fallos} cosas por arreglar antes de compartir.")
        },
        lineas,
    })
}

/// Resumen llano desde el QC que ya produce la entrega propia
/// (`QcEntrega`): duración/cuadros/volumen/pico salen de su medición;
/// lo esperado y la re-decodificación los declara quien entrega.
pub fn resumen_desde_qc_entrega(
    preset: &PresetEntrega,
    qc: &douno_export::QcEntrega,
    duracion_esperada_s: f64,
    cuadros_esperados: u64,
    redecodificado: Option<bool>,
) -> Result<ResumenQcLlano, String> {
    resumen_qc_llano(
        preset,
        &MedicionEntrega {
            duracion_s: qc.duracion_s,
            duracion_esperada_s,
            cuadros: qc.cuadros,
            cuadros_esperados,
            volumen_lufs: qc.medicion.integrada_lufs,
            pico_dbtp: qc.medicion.true_peak_dbtp,
            redecodificado,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset() -> PresetEntrega {
        preset_de_destino("telefono-vertical").unwrap()
    }

    fn medicion_ok() -> MedicionEntrega {
        MedicionEntrega {
            duracion_s: 60.0,
            duracion_esperada_s: 60.0,
            cuadros: 1800,
            cuadros_esperados: 1800,
            volumen_lufs: Some(-14.2),
            pico_dbtp: Some(-1.4),
            redecodificado: Some(true),
        }
    }

    #[test]
    fn cada_preset_existente_tiene_destino_llano() {
        let catalogo = presets::catalogo();
        assert_eq!(destinos().len(), catalogo.len());
        for p in &catalogo {
            let destino = destinos()
                .iter()
                .find(|d| d.preset_id == p.id)
                .unwrap_or_else(|| panic!("preset {} sin destino llano", p.id));
            let resuelto = preset_de_destino(destino.id).unwrap();
            assert_eq!(resuelto.id, p.id);
            // Lenguaje llano: sin jerga de backend en lo que se lee.
            for texto in [destino.titulo, destino.descripcion] {
                for jerga in ["LUFS", "digest", "JSON", "preset", "dBTP", "kbps"] {
                    assert!(!texto.contains(jerga), "{}: {texto}", destino.id);
                }
            }
        }
        // Ids llanos únicos y destino desconocido no sustituye en silencio.
        let mut ids: Vec<_> = destinos().iter().map(|d| d.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), destinos().len());
        assert!(buscar_destino("no-existe").is_none());
        assert!(preset_de_destino("no-existe").is_none());
    }

    #[test]
    fn qc_todo_bien_en_llano() {
        let resumen = resumen_qc_llano(&preset(), &medicion_ok()).unwrap();
        assert!(resumen.listo, "{resumen:?}");
        assert!(resumen.titular.contains("Listo para compartir"));
        assert_eq!(resumen.lineas.len(), 5);
        for linea in &resumen.lineas {
            assert!(linea.pasa, "{linea:?}");
            assert!(linea.arreglo.is_none(), "{linea:?}");
            for jerga in ["LUFS", "dBTP", "digest", "JSON"] {
                assert!(!linea.frase.contains(jerga), "{}", linea.frase);
            }
        }
        assert!(resumen.lineas[0].frase.contains("1 min 00 s"));
    }

    #[test]
    fn cada_fallo_trae_su_boton_de_arreglo() {
        let casos: [(fn(&mut MedicionEntrega), &str, &str); 5] = [
            (|m| m.duracion_s = 62.0, "duracion", "revisar_duracion"),
            (|m| m.cuadros = 1790, "cuadros", "volver_a_entregar"),
            (
                |m| m.volumen_lufs = Some(-20.0),
                "volumen",
                "ajustar_volumen",
            ),
            (|m| m.pico_dbtp = Some(-0.2), "picos", "bajar_picos"),
            (
                |m| m.redecodificado = Some(false),
                "archivo",
                "volver_a_entregar",
            ),
        ];
        for (mutar, tema, accion) in casos {
            let mut m = medicion_ok();
            mutar(&mut m);
            let resumen = resumen_qc_llano(&preset(), &m).unwrap();
            assert!(!resumen.listo, "{tema}");
            assert!(resumen.titular.contains("1 cosa"), "{}", resumen.titular);
            let linea = resumen.lineas.iter().find(|l| l.tema == tema).unwrap();
            assert!(!linea.pasa, "{linea:?}");
            let arreglo = linea.arreglo.expect("fallo sin botón de arreglo");
            assert_eq!(arreglo.accion, accion, "{tema}");
            assert!(!arreglo.etiqueta.is_empty());
            // El resto sigue pasando: un fallo no tiñe todo.
            assert_eq!(resumen.lineas.iter().filter(|l| !l.pasa).count(), 1);
        }
    }

    #[test]
    fn sin_medir_no_aprueba_a_ciegas() {
        let mut m = medicion_ok();
        m.volumen_lufs = None;
        m.pico_dbtp = None;
        m.redecodificado = None;
        let resumen = resumen_qc_llano(&preset(), &m).unwrap();
        assert!(!resumen.listo);
        assert!(resumen.titular.contains("3 cosas"), "{}", resumen.titular);
        for linea in resumen.lineas.iter().filter(|l| !l.pasa) {
            assert!(linea.arreglo.is_some(), "{linea:?}");
            assert!(linea.frase.contains("Todavía no"), "{}", linea.frase);
        }
    }

    #[test]
    fn nan_e_infinitos_se_rechazan_sin_panico() {
        for malo in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            for mutar in [
                (|m: &mut MedicionEntrega, v| m.duracion_s = v) as fn(&mut MedicionEntrega, f64),
                |m, v| m.duracion_esperada_s = v,
                |m, v| m.volumen_lufs = Some(v),
                |m, v| m.pico_dbtp = Some(v),
            ] {
                let mut m = medicion_ok();
                mutar(&mut m, malo);
                let err = resumen_qc_llano(&preset(), &m).unwrap_err();
                assert!(err.contains("no es un número válido"), "{err}");
            }
        }
        // Imposibles sin NaN tampoco pasan.
        let mut m = medicion_ok();
        m.duracion_s = 0.0;
        assert!(resumen_qc_llano(&preset(), &m).is_err());
        let mut m = medicion_ok();
        m.cuadros_esperados = 0;
        assert!(resumen_qc_llano(&preset(), &m).is_err());
        // Preset con objetivo NaN: rechazo llano, no resumen contaminado.
        let mut p = preset();
        p.objetivo_lufs = f64::NAN;
        assert!(resumen_qc_llano(&p, &medicion_ok()).is_err());
    }

    #[test]
    fn volumen_alto_y_bajo_se_dicen_distinto() {
        let mut m = medicion_ok();
        m.volumen_lufs = Some(-9.0);
        let alto = resumen_qc_llano(&preset(), &m).unwrap();
        assert!(alto.lineas[2].frase.contains("más fuerte"));
        m.volumen_lufs = Some(-20.0);
        let bajo = resumen_qc_llano(&preset(), &m).unwrap();
        assert!(bajo.lineas[2].frase.contains("más bajo"));
    }

    /// Empaquetado: las licencias de terceros viajan DENTRO del
    /// artefacto, no solo el índice `THIRD_PARTY.md`. Si un script o
    /// el CI deja de incluir `third_party/**`, este test falla.
    /// Y el instalador no pide hashes tecleados: verifica por dentro
    /// contra el recibo del paquete.
    #[test]
    fn licencias_viajan_en_el_artefacto_sin_hashes_tecleados() {
        let raiz = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("raíz del repo");
        let leer = |rel: &str| {
            std::fs::read_to_string(raiz.join(rel))
                .unwrap_or_else(|e| panic!("no se pudo leer {rel}: {e}"))
        };
        let instalador = leer("scripts/Install-Studio.ps1");
        let publicacion = leer("scripts/publish-github.ps1");
        let ci = leer(".github/workflows/professional-ci.yml");

        for (nombre, texto) in [
            ("Install-Studio.ps1", &instalador),
            ("publish-github.ps1", &publicacion),
            ("professional-ci.yml", &ci),
        ] {
            assert!(
                texto.contains("third_party"),
                "{nombre} no incluye third_party/**: las licencias no viajarían en el artefacto"
            );
            assert!(
                texto.contains("THIRD_PARTY.md"),
                "{nombre} dejó de incluir THIRD_PARTY.md"
            );
        }
        // El artefacto CI declara el árbol completo, no un archivo suelto.
        assert!(
            ci.contains("third_party/**"),
            "el artefacto CI debe incluir third_party/** entero"
        );

        // Sin hashes tecleados por la persona: ningún parámetro
        // obligatorio de hash/commit en el instalador.
        for linea in instalador.lines() {
            if linea.contains("Mandatory") {
                for prohibido in ["Sha256", "ExpectedCommit"] {
                    assert!(
                        !linea.contains(prohibido),
                        "el instalador pide {prohibido} tecleado: {linea}"
                    );
                }
            }
        }
        // La verificación interna sigue existiendo (contra el recibo).
        assert!(
            instalador.contains("BUILD-RECEIPT.json") && instalador.contains("Get-FileHash"),
            "el instalador debe verificar por dentro contra BUILD-RECEIPT.json"
        );

        // Y hay licencias reales que empaquetar en el repo.
        let mut licencias = 0usize;
        let mut pila = vec![raiz.join("third_party")];
        while let Some(dir) = pila.pop() {
            for entrada in std::fs::read_dir(&dir).expect("third_party legible") {
                let entrada = entrada.unwrap();
                let ruta = entrada.path();
                if ruta.is_dir() {
                    pila.push(ruta);
                } else if ruta
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("LICENSE"))
                {
                    licencias += 1;
                }
            }
        }
        assert!(
            licencias > 0,
            "third_party/ sin archivos LICENSE que viajar"
        );
    }
}
