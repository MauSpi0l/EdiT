//! Programa residente fusionado: el grafo de residencia se compila a
//! segmentos; cada cadena puntual consecutiva es UN programa de
//! instrucciones vec4 que se ejecuta en una sola pasada (CPU) o un
//! solo despacho (GPU residente), sin copia RAM↔VRAM por nodo.
//! Desenfoque (ping-pong H/V), escalado y mezcladores paralelo/capa
//! son segmentos propios con superficies residentes. El intérprete
//! CPU de este módulo es la referencia de paridad a buffer del
//! intérprete WGSL (modo 11 de `tile_blend.wgsl`): misma codificación,
//! mismas fórmulas, tolerancia declarada en las pruebas.

use crate::color_pro::{Cualificador, Curva, CurvasHsl, Primarias, Secundaria, Ventana};
use crate::compositor::{Blend, Pixel};
use crate::residencia::{MascaraNodo, Nodo};

/// Código de mezcla compartido CPU/WGSL (0..=11, todos los modos).
pub fn codigo_blend(modo: Blend) -> u32 {
    match modo {
        Blend::Normal => 0,
        Blend::Multiply => 1,
        Blend::Screen => 2,
        Blend::Overlay => 3,
        Blend::Add => 4,
        Blend::Difference => 5,
        Blend::Darken => 6,
        Blend::Lighten => 7,
        Blend::Hue => 8,
        Blend::Saturation => 9,
        Blend::Color => 10,
        Blend::Luminosity => 11,
    }
}

pub fn blend_desde_codigo(codigo: u32) -> Blend {
    match codigo {
        1 => Blend::Multiply,
        2 => Blend::Screen,
        3 => Blend::Overlay,
        4 => Blend::Add,
        5 => Blend::Difference,
        6 => Blend::Darken,
        7 => Blend::Lighten,
        8 => Blend::Hue,
        9 => Blend::Saturation,
        10 => Blend::Color,
        11 => Blend::Luminosity,
        _ => Blend::Normal,
    }
}

/// Segmento compilado del grafo residente.
#[derive(Clone, Debug, PartialEq)]
pub enum Segmento {
    /// Cadena puntual fusionada: programa vec4, una pasada/despacho.
    Puntual { programa: Vec<[f32; 4]>, nodos: usize },
    /// Desenfoque separable residente (H + V, ping-pong).
    Desenfoque { radio: usize },
    /// Escalado bilineal en lineal (cambia geometría).
    Escalar { ancho: usize, alto: usize },
    /// Ramas desde la misma entrada, media ponderada declarada.
    Paralelo { ramas: Vec<(Vec<Segmento>, f32)> },
    /// Base y capa desde la misma entrada, compuestas con máscara.
    Capa {
        base: Vec<Segmento>,
        capa: Vec<Segmento>,
        modo: Blend,
        opacidad: f32,
        /// Programa de máscara (instrucción 20) o vacío sin máscara.
        mascara: Vec<[f32; 4]>,
    },
}

impl Segmento {
    /// Despachos/pasadas que el segmento exige (denominador del plan).
    pub fn despachos(&self) -> usize {
        match self {
            Self::Puntual { .. } | Self::Escalar { .. } => 1,
            Self::Desenfoque { radio } => {
                if *radio == 0 {
                    0
                } else {
                    2
                }
            }
            Self::Paralelo { ramas } => {
                1 + ramas
                    .iter()
                    .flat_map(|(s, _)| s.iter())
                    .map(Segmento::despachos)
                    .sum::<usize>()
            }
            Self::Capa { base, capa, .. } => {
                1 + base.iter().chain(capa.iter()).map(Segmento::despachos).sum::<usize>()
            }
        }
    }
    /// Vec4 de programa que el segmento sube una sola vez.
    pub fn vec4_programa(&self) -> usize {
        match self {
            Self::Puntual { programa, .. } => programa.len(),
            Self::Desenfoque { .. } | Self::Escalar { .. } => 0,
            Self::Paralelo { ramas } => ramas
                .iter()
                .flat_map(|(s, _)| s.iter())
                .map(Segmento::vec4_programa)
                .sum(),
            Self::Capa {
                base,
                capa,
                mascara,
                ..
            } => {
                mascara.len()
                    + base
                        .iter()
                        .chain(capa.iter())
                        .map(Segmento::vec4_programa)
                        .sum::<usize>()
            }
        }
    }
}

fn primarias_vec4(p: &Primarias, out: &mut Vec<[f32; 4]>) {
    for v in [p.lift, p.gamma, p.gain, p.offset] {
        out.push([v[0], v[1], v[2], 0.0]);
    }
}

fn cualificador_vec4(c: &Cualificador, out: &mut Vec<[f32; 4]>) {
    out.push([c.tono_centro, c.tono_ancho, c.sat_min, c.sat_max]);
    out.push([c.lum_min, c.lum_max, c.suavidad, 0.0]);
}

/// Ventana: (forma 0 círculo/1 rectángulo/2 gradiente, feather, vec4).
fn ventana_codificada(v: &Ventana) -> (f32, f32, [f32; 4]) {
    match *v {
        Ventana::Circulo {
            centro,
            radio,
            feather,
        } => (0.0, feather, [centro[0], centro[1], radio[0], radio[1]]),
        Ventana::Rectangulo {
            centro,
            mitad,
            feather,
        } => (1.0, feather, [centro[0], centro[1], mitad[0], mitad[1]]),
        Ventana::Gradiente {
            desde,
            hasta,
            horizontal,
        } => (
            2.0,
            0.0,
            [desde, hasta, if horizontal { 1.0 } else { 0.0 }, 0.0],
        ),
    }
}

fn secundaria_vec4(s: &Secundaria, out: &mut Vec<[f32; 4]>) {
    let flags = (s.cualificador.is_some() as u32)
        | ((s.ventana.is_some() as u32) << 1)
        | ((s.outside as u32) << 2);
    let (forma, feather, ventana) = s
        .ventana
        .as_ref()
        .map(ventana_codificada)
        .unwrap_or((0.0, 0.0, [0.0; 4]));
    out.push([6.0, flags as f32, forma, feather]);
    match &s.cualificador {
        Some(c) => cualificador_vec4(c, out),
        None => {
            out.push([0.0; 4]);
            out.push([0.0; 4]);
        }
    }
    out.push(ventana);
    primarias_vec4(&s.primarias, out);
}

fn curva_puntos(c: &Curva, out: &mut Vec<[f32; 4]>) {
    // Dos puntos por vec4; impar rellena con el último.
    for par in c.puntos.chunks(2) {
        let a = par[0];
        let b = par.get(1).copied().unwrap_or(a);
        out.push([a[0], a[1], b[0], b[1]]);
    }
}

fn nodo_puntual(nodo: &Nodo, out: &mut Vec<[f32; 4]>) -> bool {
    match nodo {
        Nodo::Exposicion { ev } => out.push([0.0, ev.exp2(), 0.0, 0.0]),
        Nodo::Aces { exposicion_ev } => out.push([1.0, exposicion_ev.exp2(), 0.0, 0.0]),
        Nodo::Look { look } => {
            let g = look.exposicion_ev.exp2();
            out.push([2.0, look.contraste, look.saturacion, 0.0]);
            out.push([
                g * look.tinte[0],
                g * look.tinte[1],
                g * look.tinte[2],
                0.0,
            ]);
        }
        Nodo::Mezcla { color, alfa, modo } => {
            out.push([3.0, codigo_blend(*modo) as f32, 0.0, 0.0]);
            out.push([color[0], color[1], color[2], *alfa]);
        }
        Nodo::Primarias { primarias } => {
            out.push([4.0, 0.0, 0.0, 0.0]);
            primarias_vec4(primarias, out);
        }
        Nodo::Curvas { curvas } => {
            out.push([
                5.0,
                curvas.tono_tono.puntos.len() as f32,
                curvas.tono_sat.puntos.len() as f32,
                curvas.tono_lum.puntos.len() as f32,
            ]);
            out.push([curvas.lum_sat.puntos.len() as f32, 0.0, 0.0, 0.0]);
            curva_puntos(&curvas.tono_tono, out);
            curva_puntos(&curvas.tono_sat, out);
            curva_puntos(&curvas.tono_lum, out);
            curva_puntos(&curvas.lum_sat, out);
        }
        Nodo::Secundaria { secundaria } => secundaria_vec4(secundaria, out),
        _ => return false,
    }
    true
}

/// Programa de máscara de nodo capa (instrucción 20 + payload).
pub fn mascara_programa(m: &MascaraNodo) -> Vec<[f32; 4]> {
    let flags = (m.cualificador.is_some() as u32)
        | ((m.ventana.is_some() as u32) << 1)
        | ((m.outside as u32) << 2);
    let (forma, feather, ventana) = m
        .ventana
        .as_ref()
        .map(ventana_codificada)
        .unwrap_or((0.0, 0.0, [0.0; 4]));
    let mut out = vec![[20.0, flags as f32, forma, feather]];
    match &m.cualificador {
        Some(c) => cualificador_vec4(c, &mut out),
        None => {
            out.push([0.0; 4]);
            out.push([0.0; 4]);
        }
    }
    out.push(ventana);
    out
}

/// Compila una cadena de nodos a segmentos fusionados.
pub fn compilar_segmentos(nodos: &[Nodo]) -> Vec<Segmento> {
    let mut segmentos = Vec::new();
    let mut programa: Vec<[f32; 4]> = Vec::new();
    let mut fusionados = 0usize;
    let cerrar = |segmentos: &mut Vec<Segmento>, programa: &mut Vec<[f32; 4]>, n: &mut usize| {
        if *n > 0 {
            segmentos.push(Segmento::Puntual {
                programa: std::mem::take(programa),
                nodos: *n,
            });
            *n = 0;
        }
    };
    for nodo in nodos {
        if nodo_puntual(nodo, &mut programa) {
            fusionados += 1;
            continue;
        }
        cerrar(&mut segmentos, &mut programa, &mut fusionados);
        match nodo {
            Nodo::Desenfoque { radio } => {
                if *radio > 0 {
                    segmentos.push(Segmento::Desenfoque { radio: *radio });
                }
            }
            Nodo::Escalar { ancho, alto } => segmentos.push(Segmento::Escalar {
                ancho: *ancho,
                alto: *alto,
            }),
            Nodo::Paralelo { ramas } => segmentos.push(Segmento::Paralelo {
                ramas: ramas
                    .iter()
                    .map(|r| (compilar_segmentos(&r.nodos), r.peso))
                    .collect(),
            }),
            Nodo::Capa {
                base,
                capa,
                modo,
                opacidad,
                mascara,
            } => segmentos.push(Segmento::Capa {
                base: compilar_segmentos(base),
                capa: compilar_segmentos(capa),
                modo: *modo,
                opacidad: *opacidad,
                mascara: mascara.as_ref().map(mascara_programa).unwrap_or_default(),
            }),
            _ => unreachable!("puntual ya fusionado"),
        }
    }
    cerrar(&mut segmentos, &mut programa, &mut fusionados);
    segmentos
}

/// Halo total (radio acumulado) para ejecutar por bandas sin costura.
pub fn halo_segmentos(segmentos: &[Segmento]) -> usize {
    segmentos
        .iter()
        .map(|s| match s {
            Segmento::Puntual { .. } | Segmento::Escalar { .. } => 0,
            Segmento::Desenfoque { radio } => *radio,
            Segmento::Paralelo { ramas } => ramas
                .iter()
                .map(|(s, _)| halo_segmentos(s))
                .max()
                .unwrap_or(0),
            Segmento::Capa { base, capa, .. } => {
                halo_segmentos(base).max(halo_segmentos(capa))
            }
        })
        .sum()
}

pub fn contiene_escalar(segmentos: &[Segmento]) -> bool {
    segmentos.iter().any(|s| match s {
        Segmento::Escalar { .. } => true,
        Segmento::Paralelo { ramas } => ramas.iter().any(|(s, _)| contiene_escalar(s)),
        Segmento::Capa { base, capa, .. } => {
            contiene_escalar(base) || contiene_escalar(capa)
        }
        _ => false,
    })
}

// ------------------------------------------------- intérprete CPU (paridad)

enum Instr {
    Exposicion(f32),
    Aces(f32),
    Look {
        contraste: f32,
        saturacion: f32,
        ganancia: [f32; 3],
    },
    Mezcla {
        color: [f32; 3],
        alfa: f32,
        modo: Blend,
    },
    Primarias(Primarias),
    Curvas(CurvasHsl),
    Secundaria(Secundaria),
}

fn leer_primarias(p: &[[f32; 4]], i: usize) -> Primarias {
    let v = |k: usize| [p[i + k][0], p[i + k][1], p[i + k][2]];
    Primarias {
        lift: v(0),
        gamma: v(1),
        gain: v(2),
        offset: v(3),
    }
}

fn leer_cualificador(p: &[[f32; 4]], i: usize) -> Cualificador {
    Cualificador {
        tono_centro: p[i][0],
        tono_ancho: p[i][1],
        sat_min: p[i][2],
        sat_max: p[i][3],
        lum_min: p[i + 1][0],
        lum_max: p[i + 1][1],
        suavidad: p[i + 1][2],
    }
}

fn leer_ventana(forma: f32, feather: f32, v: [f32; 4]) -> Ventana {
    match forma as u32 {
        1 => Ventana::Rectangulo {
            centro: [v[0], v[1]],
            mitad: [v[2], v[3]],
            feather,
        },
        2 => Ventana::Gradiente {
            desde: v[0],
            hasta: v[1],
            horizontal: v[2] != 0.0,
        },
        _ => Ventana::Circulo {
            centro: [v[0], v[1]],
            radio: [v[2], v[3]],
            feather,
        },
    }
}

fn decodificar(programa: &[[f32; 4]]) -> Result<Vec<Instr>, String> {
    let mut instrs = Vec::new();
    let mut i = 0usize;
    let need = |i: usize, n: usize| -> Result<(), String> {
        if i + n > programa.len() {
            Err("programa residente truncado".into())
        } else {
            Ok(())
        }
    };
    while i < programa.len() {
        let cab = programa[i];
        match cab[0] as u32 {
            0 => {
                instrs.push(Instr::Exposicion(cab[1]));
                i += 1;
            }
            1 => {
                instrs.push(Instr::Aces(cab[1]));
                i += 1;
            }
            2 => {
                need(i, 2)?;
                let g = programa[i + 1];
                instrs.push(Instr::Look {
                    contraste: cab[1],
                    saturacion: cab[2],
                    ganancia: [g[0], g[1], g[2]],
                });
                i += 2;
            }
            3 => {
                need(i, 2)?;
                let c = programa[i + 1];
                instrs.push(Instr::Mezcla {
                    color: [c[0], c[1], c[2]],
                    alfa: c[3],
                    modo: blend_desde_codigo(cab[1] as u32),
                });
                i += 2;
            }
            4 => {
                need(i, 5)?;
                instrs.push(Instr::Primarias(leer_primarias(programa, i + 1)));
                i += 5;
            }
            5 => {
                need(i, 2)?;
                let conteos = [
                    cab[1] as usize,
                    cab[2] as usize,
                    cab[3] as usize,
                    programa[i + 1][0] as usize,
                ];
                let mut j = i + 2;
                let mut curvas = Vec::new();
                for n in conteos {
                    let vec4s = n.div_ceil(2);
                    need(j, vec4s)?;
                    let mut puntos = Vec::new();
                    for k in 0..vec4s {
                        puntos.push([programa[j + k][0], programa[j + k][1]]);
                        if puntos.len() < n {
                            puntos.push([programa[j + k][2], programa[j + k][3]]);
                        }
                    }
                    curvas.push(Curva { puntos });
                    j += vec4s;
                }
                let mut it = curvas.into_iter();
                instrs.push(Instr::Curvas(CurvasHsl {
                    tono_tono: it.next().unwrap(),
                    tono_sat: it.next().unwrap(),
                    tono_lum: it.next().unwrap(),
                    lum_sat: it.next().unwrap(),
                }));
                i = j;
            }
            6 => {
                need(i, 8)?;
                let flags = cab[1] as u32;
                instrs.push(Instr::Secundaria(Secundaria {
                    cualificador: (flags & 1 != 0)
                        .then(|| leer_cualificador(programa, i + 1)),
                    ventana: (flags & 2 != 0)
                        .then(|| leer_ventana(cab[2], cab[3], programa[i + 3])),
                    outside: flags & 4 != 0,
                    primarias: leer_primarias(programa, i + 4),
                    sigue_sujeto: false,
                }));
                i += 8;
            }
            otro => return Err(format!("instrucción residente desconocida: {otro}")),
        }
    }
    Ok(instrs)
}

#[inline(always)]
fn aplicar_look(p: Pixel, contraste: f32, saturacion: f32, ganancia: [f32; 3]) -> Pixel {
    // Misma fórmula que residencia::Look con ganancia ya plegada.
    let mut rgb = std::array::from_fn(|i| p.rgb[i] * ganancia[i]);
    let luma = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let luma_p = luma.max(0.0).sqrt();
    for v in &mut rgb {
        if *v <= 0.0 {
            continue;
        }
        let perceptual = v.sqrt();
        let ajustado = (perceptual - 0.18) * contraste + 0.18;
        let saturado = luma_p + (ajustado - luma_p) * saturacion;
        *v = saturado.max(0.0).powi(2);
    }
    Pixel { rgb, a: p.a }
}

/// Ejecuta el programa fusionado en UNA pasada sobre el buffer
/// (referencia de paridad y ruta CPU rápida del grafo completo).
pub fn ejecutar_programa_cpu(
    programa: &[[f32; 4]],
    pixeles: &mut [Pixel],
    ancho: usize,
    alto: usize,
) -> Result<(), String> {
    let instrs = decodificar(programa)?;
    let (ancho, alto) = (ancho.max(1), alto.max(1));
    // Fusión por bloques de filas residentes en caché: el programa
    // entero corre sobre el bloque antes de pasar al siguiente, sin
    // despacho ni división por píxel.
    let uv_x: Vec<f32> = (0..ancho).map(|x| x as f32 / ancho as f32).collect();
    let filas_bloque = (8192 / ancho).clamp(1, 64);
    // Despacho por instrucción sobre el bloque residente en caché
    // (monomorfizado), no por píxel.
    fn bloque<F: Fn(Pixel, [f32; 2]) -> Pixel>(
        bloque: &mut [Pixel],
        ancho: usize,
        alto: usize,
        y0: usize,
        uv_x: &[f32],
        f: F,
    ) {
        for (dy, fila) in bloque.chunks_mut(ancho).enumerate() {
            let uv_y = (y0 + dy) as f32 / alto as f32;
            for (x, p) in fila.iter_mut().enumerate() {
                *p = f(*p, [uv_x[x], uv_y]);
            }
        }
    }
    for (bloque_idx, bloque_px) in pixeles.chunks_mut(ancho * filas_bloque).enumerate() {
        let y0 = bloque_idx * filas_bloque;
        for instr in &instrs {
            match instr {
                Instr::Exposicion(g) => {
                    let g = *g;
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| Pixel {
                        rgb: p.rgb.map(|v| v * g),
                        a: p.a,
                    });
                }
                Instr::Aces(g) => {
                    let g = *g;
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| Pixel {
                        rgb: p.rgb.map(|v| crate::residencia::aces(v * g)),
                        a: p.a,
                    });
                }
                Instr::Look {
                    contraste,
                    saturacion,
                    ganancia,
                } => {
                    let (contraste, saturacion, ganancia) =
                        (*contraste, *saturacion, *ganancia);
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| {
                        aplicar_look(p, contraste, saturacion, ganancia)
                    });
                }
                Instr::Mezcla { color, alfa, modo } => {
                    let capa = Pixel::from_straight(*color, *alfa);
                    let modo = *modo;
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| {
                        capa.over(p, modo)
                    });
                }
                Instr::Primarias(primarias) => {
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| {
                        primarias.aplicar(p)
                    });
                }
                Instr::Curvas(curvas) => {
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, _| curvas.aplicar(p));
                }
                Instr::Secundaria(secundaria) => {
                    bloque(bloque_px, ancho, alto, y0, &uv_x, |p, uv| {
                        secundaria.aplicar(p, uv, None)
                    });
                }
            }
        }
    }
    Ok(())
}

/// Máscara de nodo capa desde su programa (paridad con MascaraNodo).
pub fn mascara_cpu(programa: &[[f32; 4]], p: Pixel, uv: [f32; 2]) -> f32 {
    if programa.len() < 4 {
        return 1.0;
    }
    let cab = programa[0];
    let flags = cab[1] as u32;
    let mut m = 1.0f32;
    if flags & 1 != 0 {
        m *= leer_cualificador(programa, 1).mascara(p);
    }
    if flags & 2 != 0 {
        m *= leer_ventana(cab[2], cab[3], programa[3]).mascara(uv, None);
    }
    if flags & 4 != 0 {
        1.0 - m
    } else {
        m
    }
}

/// Ejecuta segmentos completos en CPU (misma semántica que el grafo
/// nodo a nodo; puntuales fusionados en una pasada por segmento).
pub fn ejecutar_segmentos_cpu(
    segmentos: &[Segmento],
    pixeles: &mut Vec<Pixel>,
    ancho: &mut usize,
    alto: &mut usize,
) -> Result<(), String> {
    for segmento in segmentos {
        match segmento {
            Segmento::Puntual { programa, .. } => {
                ejecutar_programa_cpu(programa, pixeles, *ancho, *alto)?;
            }
            Segmento::Desenfoque { radio } => {
                *pixeles = crate::residencia::desenfocar(pixeles, *ancho, *alto, *radio);
            }
            Segmento::Escalar {
                ancho: na,
                alto: nal,
            } => {
                *pixeles = crate::residencia::escalar(pixeles, *ancho, *alto, *na, *nal);
                *ancho = *na;
                *alto = *nal;
            }
            Segmento::Paralelo { ramas } => {
                let entrada = pixeles.clone();
                let suma: f32 = ramas.iter().map(|(_, peso)| peso).sum();
                let mut salida = vec![Pixel::default(); entrada.len()];
                for (segmentos_rama, peso) in ramas {
                    if *peso == 0.0 {
                        continue;
                    }
                    let mut rama_px = entrada.clone();
                    let (mut w, mut h) = (*ancho, *alto);
                    ejecutar_segmentos_cpu(segmentos_rama, &mut rama_px, &mut w, &mut h)?;
                    let peso = peso / suma;
                    for (o, p) in salida.iter_mut().zip(&rama_px) {
                        for i in 0..3 {
                            o.rgb[i] += p.rgb[i] * peso;
                        }
                        o.a += p.a * peso;
                    }
                }
                *pixeles = salida;
            }
            Segmento::Capa {
                base,
                capa,
                modo,
                opacidad,
                mascara,
            } => {
                let entrada = pixeles.clone();
                let (w, h) = (*ancho, *alto);
                let mut base_px = entrada.clone();
                let (mut bw, mut bh) = (w, h);
                ejecutar_segmentos_cpu(base, &mut base_px, &mut bw, &mut bh)?;
                let mut capa_px = entrada.clone();
                let (mut cw, mut ch) = (w, h);
                ejecutar_segmentos_cpu(capa, &mut capa_px, &mut cw, &mut ch)?;
                for (i, p) in pixeles.iter_mut().enumerate() {
                    let uv = [
                        (i % w.max(1)) as f32 / w.max(1) as f32,
                        (i / w.max(1)) as f32 / h.max(1) as f32,
                    ];
                    let m = mascara_cpu(mascara, entrada[i], uv);
                    *p = capa_px[i].opacity(opacidad * m).over(base_px[i], *modo);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residencia::{Grafo, Look, Matriz, RamaParalela, Rango, Senal, Transferencia};

    fn senal() -> Senal {
        Senal {
            bits: 10,
            matriz: Matriz::Bt709,
            rango: Rango::Limitado,
            transferencia: Transferencia::Bt709,
        }
    }

    fn grafo_completo() -> Grafo {
        Grafo {
            entrada: senal(),
            salida: senal(),
            nodos: vec![
                Nodo::Exposicion { ev: 0.4 },
                Nodo::Look {
                    look: Look {
                        exposicion_ev: 0.1,
                        contraste: 1.08,
                        saturacion: 1.12,
                        tinte: [1.02, 1.0, 0.97],
                    },
                },
                Nodo::Primarias {
                    primarias: Primarias {
                        lift: [0.01, 0.0, -0.01],
                        gamma: [1.05, 1.0, 0.95],
                        gain: [1.1, 1.0, 0.9],
                        offset: [0.0, 0.01, 0.0],
                    },
                },
                Nodo::Curvas {
                    curvas: CurvasHsl {
                        tono_tono: Curva {
                            puntos: vec![[0.0, 0.02], [0.5, 0.48], [1.0, 1.0]],
                        },
                        ..CurvasHsl::default()
                    },
                },
                Nodo::Secundaria {
                    secundaria: Secundaria {
                        cualificador: Some(Cualificador::default()),
                        ventana: Some(Ventana::Circulo {
                            centro: [0.5, 0.5],
                            radio: [0.4, 0.4],
                            feather: 0.2,
                        }),
                        outside: false,
                        primarias: Primarias {
                            gain: [1.2, 1.0, 0.8],
                            ..Primarias::default()
                        },
                        sigue_sujeto: false,
                    },
                },
                Nodo::Mezcla {
                    color: [0.2, 0.1, 0.05],
                    alfa: 0.3,
                    modo: Blend::Hue,
                },
                Nodo::Aces { exposicion_ev: 0.2 },
                Nodo::Desenfoque { radio: 2 },
                Nodo::Paralelo {
                    ramas: vec![
                        RamaParalela {
                            nodos: vec![Nodo::Exposicion { ev: 0.5 }],
                            peso: 1.0,
                        },
                        RamaParalela {
                            nodos: vec![Nodo::Exposicion { ev: -0.5 }],
                            peso: 2.0,
                        },
                    ],
                },
                Nodo::Capa {
                    base: vec![],
                    capa: vec![Nodo::Look {
                        look: Look {
                            saturacion: 1.3,
                            ..Look::default()
                        },
                    }],
                    modo: Blend::Luminosity,
                    opacidad: 0.6,
                    mascara: Some(MascaraNodo {
                        cualificador: None,
                        ventana: Some(Ventana::Gradiente {
                            desde: 0.0,
                            hasta: 1.0,
                            horizontal: true,
                        }),
                        outside: false,
                    }),
                },
                Nodo::Escalar {
                    ancho: 8,
                    alto: 6,
                },
            ],
        }
    }

    #[test]
    fn fusion_y_paridad_cpu_a_buffer() {
        let g = grafo_completo();
        let segmentos = compilar_segmentos(&g.nodos);
        // 7 puntuales fusionados en 1 segmento; total despachos contados.
        assert!(matches!(
            &segmentos[0],
            Segmento::Puntual { nodos: 7, .. }
        ));
        let despachos: usize = segmentos.iter().map(Segmento::despachos).sum();
        assert_eq!(despachos, 1 + 2 + (1 + 1 + 1) + (1 + 0 + 1) + 1);
        let (w, h) = (16usize, 12usize);
        let base: Vec<Pixel> = (0..w * h)
            .map(|i| {
                Pixel::from_straight(
                    [
                        (i % 17) as f32 / 16.0,
                        (i % 11) as f32 / 10.0,
                        (i % 7) as f32 / 6.0,
                    ],
                    1.0,
                )
            })
            .collect();
        let mut referencia = base.clone();
        let (mut rw, mut rh) = (w, h);
        g.ejecutar_cpu(&mut referencia, &mut rw, &mut rh).unwrap();
        let mut fusionado = base;
        let (mut fw, mut fh) = (w, h);
        ejecutar_segmentos_cpu(&segmentos, &mut fusionado, &mut fw, &mut fh).unwrap();
        assert_eq!((rw, rh), (fw, fh));
        let max = referencia
            .iter()
            .zip(&fusionado)
            .map(|(a, b)| {
                (a.a - b.a)
                    .abs()
                    .max((0..3).map(|i| (a.rgb[i] - b.rgb[i]).abs()).fold(0f32, f32::max))
            })
            .fold(0f32, f32::max);
        assert!(max <= 1e-6, "paridad fusionada {max:e}");
    }

    #[test]
    fn todos_los_blends_tienen_codigo() {
        for modo in [
            Blend::Normal,
            Blend::Multiply,
            Blend::Screen,
            Blend::Overlay,
            Blend::Add,
            Blend::Difference,
            Blend::Darken,
            Blend::Lighten,
            Blend::Hue,
            Blend::Saturation,
            Blend::Color,
            Blend::Luminosity,
        ] {
            assert_eq!(blend_desde_codigo(codigo_blend(modo)), modo);
        }
    }
}
