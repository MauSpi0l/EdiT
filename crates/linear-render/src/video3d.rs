//! Video 3D a profundidad (paquete 4): anuncio/producto 3D
//! programable sobre el motor 3D propio (`scene3d`), sin motor
//! externo y sin IA. Cámara orbital con claves τ, producto
//! procedural (caja/bolsa/botella/esfera/toro) con materiales
//! PBR (metalness/roughness/emisivo, textura de etiqueta
//! procedural), tarjetas UI 3D flotantes con textura de interfaz
//! generada, suelo/pedestal receptores de sombra, tres luces
//! (clave con sombra, relleno, contorno animado) y animación τ
//! horneada a claves revisables cuadro a cuadro: la escena
//! generada es una `Escena` ordinaria del journal (`video_3d`),
//! igual en revisión y en entrega, con undo exacto.
//!
//! HDR: `factor_hdr` multiplica fondo y emisivos en luz lineal
//! sin recorte (el rasterizador propio ya compone >1); 1 = SDR.
use crate::scene3d::{
    Camara, ClaveCamara, ClaveEscalar, ClaveObjeto, Escena, Geometria, Interpolacion, Luz, LuzTipo,
    Material, Objeto, TexturaImagen, Transform,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormaVideo3d {
    Caja,
    Bolsa,
    Botella,
    Esfera,
    Toro,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Video3d {
    pub forma: FormaVideo3d,
    pub etiqueta: String,
    /// Colores en luz lineal 0..=1.
    pub color: [f32; 3],
    pub color_etiqueta: [f32; 3],
    pub fondo: [f32; 3],
    pub acento: [f32; 3],
    /// Tarjetas UI 3D (máx. 4), p. ej. «12 min · ruta directa».
    pub tarjetas: Vec<String>,
    pub duracion: u64,
    pub fps: u32,
    /// Giros completos del producto (se asienta de frente).
    pub giros: f64,
    /// Recorrido orbital total de cámara, en grados.
    pub orbita_deg: f64,
    pub radio_camara: f64,
    pub altura_camara: f64,
    pub metalness: f32,
    pub roughness: f32,
    /// >1 = fondo/emisivos HDR en luz lineal sin recorte.
    pub factor_hdr: f32,
    pub semilla: u32,
}

impl Default for Video3d {
    fn default() -> Self {
        Self {
            forma: FormaVideo3d::Bolsa,
            etiqueta: "EdiT".into(),
            color: [0.04, 0.16, 0.62],
            color_etiqueta: [0.95, 0.72, 0.10],
            fondo: [0.012, 0.02, 0.05],
            acento: [0.05, 0.75, 0.95],
            tarjetas: vec![
                "12 min directo".into(),
                "Trafico fluido".into(),
                "Llegada 19:40".into(),
            ],
            duracion: 300,
            fps: 30,
            giros: 1.,
            orbita_deg: 70.,
            radio_camara: 5.2,
            altura_camara: 1.1,
            metalness: 0.15,
            roughness: 0.38,
            factor_hdr: 1.,
            semilla: 7,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeVideo3d {
    pub objetos: usize,
    pub triangulos: usize,
    pub claves_camara: usize,
    pub claves_totales: usize,
    pub tarjetas: usize,
    pub orbita_deg: f64,
    pub duracion_s: f64,
    pub factor_hdr: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeQc3d {
    pub cobertura: f64,
    pub luminancia_max: f32,
    pub luminancia_media: f64,
}

fn suavizar(u: f64) -> f64 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}
fn salida_cubica(u: f64) -> f64 {
    1. - (1. - u.clamp(0., 1.)).powi(3)
}

fn lineal_a_srgb8(c: f32) -> u8 {
    let c = c.clamp(0., 1.) as f64;
    let s = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    };
    (s * 255.).round() as u8
}

/// Textura procedural de etiqueta/UI: fondo, banda, círculo de
/// marca y líneas de texto (longitud según el texto declarado).
/// Determinista por semilla; sin assets de terceros.
fn textura_ui(
    nombre: &str,
    fondo: [f32; 3],
    acento: [f32; 3],
    texto: &str,
    semilla: u32,
) -> TexturaImagen {
    let (w, h) = (256usize, 160usize);
    let mut rgba = vec![0u8; w * h * 4];
    let mut rng = semilla.wrapping_mul(0x9E3779B9).wrapping_add(0x1234567);
    let mut azar = move || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    let lineas = 2 + (texto.chars().count() % 3);
    for y in 0..h {
        for x in 0..w {
            let mut c = fondo;
            // Banda superior de acento y círculo de marca.
            if y < 26 {
                c = acento;
            }
            let (dx, dy) = (x as i32 - 42, y as i32 - 62);
            if dx * dx + dy * dy < 26 * 26 {
                c = acento;
            }
            // Líneas de texto como barras (ancho por línea pseudoaleatorio fijo).
            for l in 0..lineas {
                let ly = 92 + l * 20;
                if y >= ly && y < ly + 9 && x >= 28 {
                    let ancho = 90 + ((semilla as usize * 37 + l * 53) % 110);
                    if x < 28 + ancho {
                        c = [0.08, 0.09, 0.14];
                    }
                }
            }
            // Grano sutil determinista (evita bandas planas).
            let g = (azar() % 9) as f32 / 255.;
            let i = (y * w + x) * 4;
            for k in 0..3 {
                rgba[i + k] = lineal_a_srgb8(c[k] + g);
            }
            rgba[i + 3] = 255;
        }
    }
    TexturaImagen::desde_rgba(nombre, w as u32, h as u32, &rgba)
        .expect("textura procedural dentro de cotas")
}

/// Malla de bolsa: caja con taper superior, normales y UV propias.
fn malla_bolsa() -> Geometria {
    let (w, h, d, t) = (0.62f64, 0.95f64, 0.30f64, 0.72f64);
    let b = [[-w, -h, -d], [w, -h, -d], [w, -h, d], [-w, -h, d]];
    let tp = [
        [-w * t, h, -d * t],
        [w * t, h, -d * t],
        [w * t, h, d * t],
        [-w * t, h, d * t],
    ];
    let mut pos = Vec::new();
    let mut nor = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    let mut cara = |pts: [[f64; 3]; 4], n: [f64; 3]| {
        let base = pos.len() as u32;
        pos.extend_from_slice(&pts);
        nor.extend_from_slice(&[n; 4]);
        uv.extend_from_slice(&[[0., 0.], [1., 0.], [1., 1.], [0., 1.]]);
        idx.push([base, base + 1, base + 2]);
        idx.push([base, base + 2, base + 3]);
    };
    // Frente (+z, etiqueta), detrás, lados, tapa y base.
    cara([b[3], b[2], tp[2], tp[3]], [0., 0.18, 1.]);
    cara([b[1], b[0], tp[0], tp[1]], [0., 0.18, -1.]);
    cara([b[2], b[1], tp[1], tp[2]], [1., 0.18, 0.]);
    cara([b[0], b[3], tp[3], tp[0]], [-1., 0.18, 0.]);
    cara([tp[3], tp[2], tp[1], tp[0]], [0., 1., 0.]);
    cara([b[0], b[1], b[2], b[3]], [0., -1., 0.]);
    Geometria::Malla {
        posiciones: pos,
        normales: nor,
        uv,
        indices: idx,
    }
}

fn objeto(
    id: &str,
    nombre: &str,
    padre: Option<&str>,
    geometria: Option<Geometria>,
    material: Material,
    pos: [f64; 3],
) -> Objeto {
    Objeto {
        id: id.into(),
        nombre: nombre.into(),
        padre: padre.map(|p| p.into()),
        geometria,
        material,
        transform: Transform {
            pos,
            ..Default::default()
        },
        claves: vec![],
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    }
}

impl Video3d {
    pub fn validar(&self) -> Result<(), String> {
        let color_ok = |c: [f32; 3]| c.iter().all(|v| (0. ..=1.).contains(v));
        if self.etiqueta.trim().is_empty()
            || self.etiqueta.chars().count() > 24
            || self.tarjetas.len() > 4
            || self
                .tarjetas
                .iter()
                .any(|t| t.trim().is_empty() || t.chars().count() > 32)
            || !(30..=3600).contains(&self.duracion)
            || !(12..=60).contains(&self.fps)
            || !(0. ..=4.).contains(&self.giros)
            || !(0. ..=360.).contains(&self.orbita_deg)
            || !(2.5..=12.).contains(&self.radio_camara)
            || !(-2. ..=4.).contains(&self.altura_camara)
            || !(0. ..=1.).contains(&self.metalness)
            || !(0.03..=1.).contains(&self.roughness)
            || !(0.25..=16.).contains(&self.factor_hdr)
            || ![self.color, self.color_etiqueta, self.fondo, self.acento]
                .iter()
                .all(|c| color_ok(*c))
        {
            return Err(
                "Video 3D fuera de cotas (forma/textos/duración/cámara/material/HDR)".into(),
            );
        }
        Ok(())
    }

    /// Genera la escena 3D completa con animación τ horneada.
    pub fn generar(&self) -> Result<(Escena, InformeVideo3d), String> {
        self.validar()?;
        let dur = self.duracion;
        let paso = 6u64;
        let cuadros: Vec<u64> = (0..dur)
            .step_by(paso as usize)
            .chain(std::iter::once(dur - 1))
            .collect();
        let u_de = |f: u64| f as f64 / (dur - 1).max(1) as f64;

        // Cámara orbital: entra dolly, orbita y se asienta.
        let claves_camara: Vec<ClaveCamara> = cuadros
            .iter()
            .map(|&f| {
                let u = u_de(f);
                let ang = (-self.orbita_deg / 2. + self.orbita_deg * suavizar(u)).to_radians();
                let radio = self.radio_camara * (1.18 - 0.18 * salida_cubica(u));
                let altura = self.altura_camara + 0.35 * (u * std::f64::consts::PI).sin();
                ClaveCamara {
                    frame: f,
                    pos: [radio * ang.sin(), altura, radio * ang.cos()],
                    target: [0., 0.05, 0.],
                    fov_deg: 42.,
                    bezier: [0.42, 0., 0.58, 1.],
                    modo: Interpolacion::Bezier,
                }
            })
            .collect();
        let cam0 = claves_camara[0];

        let mat_producto = Material {
            base: self.color,
            metalness: self.metalness,
            roughness: self.roughness,
            textura: Some(textura_ui(
                "etiqueta",
                self.color_etiqueta,
                self.acento,
                &self.etiqueta,
                self.semilla,
            )),
            ..Default::default()
        };
        let mut objetos: Vec<Objeto> = Vec::new();
        // Grupo producto: gira/flota/pop en τ; hijos según forma.
        let mut grupo = objeto(
            "producto",
            &self.etiqueta,
            None,
            None,
            Material::default(),
            [0., 0., 0.],
        );
        grupo.claves = cuadros
            .iter()
            .map(|&f| {
                let u = u_de(f);
                let pop = 0.82 + 0.18 * salida_cubica((u / 0.12).min(1.));
                ClaveObjeto {
                    frame: f,
                    pos: [0., 0.07 * (u * std::f64::consts::TAU * 2.).sin(), 0.],
                    rot_deg: [0., self.giros * 360. * suavizar(u), 0.],
                    scale: [pop; 3],
                    bezier: [0.42, 0., 0.58, 1.],
                    modo: Interpolacion::Bezier,
                }
            })
            .collect();
        objetos.push(grupo);
        match self.forma {
            FormaVideo3d::Caja => objetos.push(objeto(
                "cuerpo",
                "Caja",
                Some("producto"),
                Some(Geometria::Cubo {
                    tamano: [1.15, 1.7, 0.62],
                    subdiv: 2,
                }),
                mat_producto,
                [0., 0., 0.],
            )),
            FormaVideo3d::Bolsa => objetos.push(objeto(
                "cuerpo",
                "Bolsa",
                Some("producto"),
                Some(malla_bolsa()),
                mat_producto,
                [0., 0., 0.],
            )),
            FormaVideo3d::Botella => {
                objetos.push(objeto(
                    "cuerpo",
                    "Botella",
                    Some("producto"),
                    Some(Geometria::Cilindro {
                        radio: 0.46,
                        alto: 1.55,
                        segmentos: 40,
                        tapas: true,
                    }),
                    mat_producto.clone(),
                    [0., -0.18, 0.],
                ));
                objetos.push(objeto(
                    "hombro",
                    "Hombro",
                    Some("producto"),
                    Some(Geometria::Cono {
                        radio: 0.46,
                        alto: 0.42,
                        segmentos: 40,
                        tapa: true,
                    }),
                    mat_producto.clone(),
                    [0., 0.80, 0.],
                ));
                let mat_tapon = Material {
                    base: self.acento,
                    metalness: 0.85,
                    roughness: 0.28,
                    emisivo: self.acento.map(|v| v * 0.12 * self.factor_hdr),
                    ..Default::default()
                };
                objetos.push(objeto(
                    "tapon",
                    "Tapón",
                    Some("producto"),
                    Some(Geometria::Cilindro {
                        radio: 0.17,
                        alto: 0.30,
                        segmentos: 32,
                        tapas: true,
                    }),
                    mat_tapon,
                    [0., 1.12, 0.],
                ));
            }
            FormaVideo3d::Esfera => objetos.push(objeto(
                "cuerpo",
                "Esfera",
                Some("producto"),
                Some(Geometria::Esfera {
                    radio: 0.88,
                    segmentos: 48,
                    anillos: 32,
                }),
                mat_producto,
                [0., 0., 0.],
            )),
            FormaVideo3d::Toro => objetos.push(objeto(
                "cuerpo",
                "Toro",
                Some("producto"),
                Some(Geometria::Toro {
                    mayor: 0.72,
                    menor: 0.30,
                    segmentos: 48,
                    anillos: 28,
                }),
                mat_producto,
                [0., 0., 0.],
            )),
        }
        // Pedestal y suelo receptores de sombra.
        let mat_pedestal = Material {
            base: [0.10, 0.11, 0.16],
            metalness: 0.35,
            roughness: 0.42,
            ..Default::default()
        };
        objetos.push(objeto(
            "pedestal",
            "Pedestal",
            None,
            Some(Geometria::Cilindro {
                radio: 1.15,
                alto: 0.22,
                segmentos: 48,
                tapas: true,
            }),
            mat_pedestal,
            [0., -1.12, 0.],
        ));
        let mut suelo = objeto(
            "suelo",
            "Suelo",
            None,
            Some(Geometria::Plano {
                tamano: [16., 16.],
                subdiv: 1,
            }),
            Material {
                base: self.fondo.map(|v| (v * 2.2).min(1.)),
                roughness: 0.9,
                ..Default::default()
            },
            [0., -1.24, 0.],
        );
        suelo.proyecta_sombra = false;
        objetos.push(suelo);
        // Anillo emisivo de acento (HDR si factor > 1).
        let mut anillo = objeto(
            "anillo",
            "Anillo de acento",
            None,
            Some(Geometria::Toro {
                mayor: 1.45,
                menor: 0.035,
                segmentos: 64,
                anillos: 12,
            }),
            Material {
                base: self.acento,
                emisivo: self.acento.map(|v| v * 0.85 * self.factor_hdr),
                roughness: 0.3,
                ..Default::default()
            },
            [0., -1.0, 0.],
        );
        anillo.transform.rot_deg = [90., 0., 0.];
        objetos.push(anillo);
        // Tarjetas UI 3D: entran escalonadas, flotan y miran a cámara aprox.
        for (i, texto) in self.tarjetas.iter().enumerate() {
            let lado = if i % 2 == 0 { -1. } else { 1. };
            let destino = [
                lado * (1.55 + 0.18 * (i / 2) as f64),
                0.72 - 0.78 * (i / 2) as f64 + if i % 2 == 0 { 0.18 } else { -0.12 },
                -0.35 - 0.25 * i as f64,
            ];
            let entra = 0.16 + 0.09 * i as f64;
            let mut tarjeta = objeto(
                &format!("tarjeta-{i}"),
                texto,
                None,
                Some(Geometria::Cubo {
                    tamano: [1.28, 0.80, 0.045],
                    subdiv: 1,
                }),
                Material {
                    base: [0.92, 0.93, 0.96],
                    roughness: 0.32,
                    metalness: 0.05,
                    textura: Some(textura_ui(
                        &format!("tarjeta-{i}"),
                        [0.92, 0.93, 0.96],
                        self.acento,
                        texto,
                        self.semilla.wrapping_add(i as u32 * 101),
                    )),
                    ..Default::default()
                },
                destino,
            );
            tarjeta.claves = cuadros
                .iter()
                .map(|&f| {
                    let u = u_de(f);
                    let e = salida_cubica(((u - entra) / 0.14).clamp(0., 1.));
                    let flota = 0.045 * ((u * std::f64::consts::TAU * 1.5) + i as f64).sin();
                    ClaveObjeto {
                        frame: f,
                        pos: [
                            destino[0] + lado * 1.6 * (1. - e),
                            destino[1] - 0.5 * (1. - e) + flota * e,
                            destino[2],
                        ],
                        rot_deg: [0., -lado * (26. * (1. - e) + 12.), 3. * (1. - e)],
                        scale: [0.7 + 0.3 * e; 3],
                        bezier: [0.42, 0., 0.58, 1.],
                        modo: Interpolacion::Bezier,
                    }
                })
                .collect();
            objetos.push(tarjeta);
        }

        let luces = vec![
            Luz {
                id: "clave".into(),
                tipo: LuzTipo::Direccional {
                    dir: [-0.55, -1., -0.35],
                    color: [1., 0.97, 0.92],
                    intensidad: 2.6,
                    sombra: true,
                },
                claves_intensidad: vec![],
                claves: vec![],
            },
            Luz {
                id: "relleno".into(),
                tipo: LuzTipo::Puntual {
                    pos: [-3.4, 1.6, 3.2],
                    color: [0.65, 0.78, 1.],
                    intensidad: 14.,
                    alcance: 0.,
                },
                claves_intensidad: vec![],
                claves: vec![],
            },
            Luz {
                id: "contorno".into(),
                tipo: LuzTipo::Puntual {
                    pos: [2.8, 2.2, -3.0],
                    color: self.acento,
                    intensidad: 20.,
                    alcance: 0.,
                },
                claves_intensidad: cuadros
                    .iter()
                    .map(|&f| ClaveEscalar {
                        frame: f,
                        valor: 0.75 + 0.45 * (u_de(f) * std::f64::consts::TAU).sin(),
                        bezier: [0.42, 0., 0.58, 1.],
                        modo: Interpolacion::Bezier,
                    })
                    .collect(),
                claves: vec![],
            },
            Luz {
                id: "ambiente".into(),
                tipo: LuzTipo::Ambiente {
                    color: [0.55, 0.62, 0.8],
                    intensidad: 0.32,
                },
                claves_intensidad: vec![],
                claves: vec![],
            },
        ];

        let escena = Escena {
            start: 0,
            end: dur,
            camara: Camara {
                pos: cam0.pos,
                target: cam0.target,
                fov_deg: 42.,
                claves: claves_camara,
                ..Default::default()
            },
            luces,
            objetos,
            fondo: Some([
                self.fondo[0] * self.factor_hdr,
                self.fondo[1] * self.factor_hdr,
                self.fondo[2] * self.factor_hdr,
                1.,
            ]),
            muestras: 2,
            res_sombra: 1024,
            opacidad: 1.,
            opacidad_serie: Vec::new(),
        };
        escena.validar().map_err(|e| e.to_string())?;
        let claves_totales = escena.camara.claves.len()
            + escena.objetos.iter().map(|o| o.claves.len()).sum::<usize>()
            + escena
                .luces
                .iter()
                .map(|l| l.claves_intensidad.len())
                .sum::<usize>();
        Ok((
            escena.clone(),
            InformeVideo3d {
                objetos: escena.objetos.len(),
                triangulos: escena.triangulos(),
                claves_camara: escena.camara.claves.len(),
                claves_totales,
                tarjetas: self.tarjetas.len(),
                orbita_deg: self.orbita_deg,
                duracion_s: dur as f64 / self.fps as f64,
                factor_hdr: self.factor_hdr,
            },
        ))
    }
}

/// QC medido sobre un fotograma renderizado por el motor propio.
pub fn qc(escena: &Escena, frame: u64, w: usize, h: usize) -> Result<InformeQc3d, String> {
    let (pixeles, _, _) = escena
        .render(frame, w, h, &|| false)
        .map_err(|e| e.to_string())?;
    let fondo = escena.fondo.unwrap_or([0., 0., 0., 0.]);
    let mut cubiertos = 0usize;
    let mut max = 0f32;
    let mut suma = 0f64;
    for p in &pixeles {
        let lum = 0.2126 * p.rgb[0] + 0.7152 * p.rgb[1] + 0.0722 * p.rgb[2];
        max = max.max(lum);
        suma += lum as f64;
        let dif =
            (p.rgb[0] - fondo[0]).abs() + (p.rgb[1] - fondo[1]).abs() + (p.rgb[2] - fondo[2]).abs();
        if dif > 0.02 {
            cubiertos += 1;
        }
    }
    Ok(InformeQc3d {
        cobertura: cubiertos as f64 / pixeles.len().max(1) as f64,
        luminancia_max: max,
        luminancia_media: suma / pixeles.len().max(1) as f64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genera_escena_valida_determinista_y_orbital() {
        let v = Video3d::default();
        let (a, informe) = v.generar().unwrap();
        let (b, _) = v.generar().unwrap();
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        assert!(
            informe.objetos >= 8 && informe.triangulos > 1000,
            "{informe:?}"
        );
        assert_eq!(informe.tarjetas, 3);
        // La cámara orbita: primera y última clave a lados opuestos.
        let claves = &a.camara.claves;
        assert!(claves.first().unwrap().pos[0] < -2.);
        assert!(claves.last().unwrap().pos[0] > 2.);
        // τ: el producto completa el giro y se asienta de frente.
        let grupo = a.objetos.iter().find(|o| o.id == "producto").unwrap();
        assert!((grupo.claves.last().unwrap().rot_deg[1] - 360.).abs() < 0.01);
    }

    #[test]
    fn todas_las_formas_renderizan_y_cambian() {
        for forma in [
            FormaVideo3d::Caja,
            FormaVideo3d::Bolsa,
            FormaVideo3d::Botella,
            FormaVideo3d::Esfera,
            FormaVideo3d::Toro,
        ] {
            let v = Video3d {
                forma,
                duracion: 90,
                ..Default::default()
            };
            let (escena, _) = v.generar().unwrap();
            let q0 = qc(&escena, 10, 72, 128).unwrap();
            let q1 = qc(&escena, 80, 72, 128).unwrap();
            assert!(q0.cobertura > 0.05, "{forma:?} {q0:?}");
            assert!(
                (q0.luminancia_media - q1.luminancia_media).abs() > 1e-4
                    || (q0.cobertura - q1.cobertura).abs() > 1e-3,
                "{forma:?} debe moverse: {q0:?} {q1:?}"
            );
        }
    }

    #[test]
    fn hdr_sin_recorte_y_abstenciones() {
        let v = Video3d {
            factor_hdr: 4.,
            fondo: [0.4, 0.3, 0.2],
            duracion: 60,
            ..Default::default()
        };
        let (escena, informe) = v.generar().unwrap();
        assert_eq!(informe.factor_hdr, 4.);
        assert!(escena.fondo.unwrap()[0] > 1.);
        let q = qc(&escena, 30, 48, 48).unwrap();
        assert!(q.luminancia_max > 1., "{q:?}");
        assert!(
            Video3d {
                duracion: 10,
                ..Default::default()
            }
            .generar()
            .is_err()
        );
        assert!(
            Video3d {
                tarjetas: vec!["x".into(); 5],
                ..Default::default()
            }
            .generar()
            .is_err()
        );
        assert!(
            Video3d {
                metalness: 2.,
                ..Default::default()
            }
            .generar()
            .is_err()
        );
    }
}
