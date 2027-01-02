//! Modelo de edición mínimo y exacto sobre el que se miden estabilidad y HCI.
//! Tiempo en ticks de 48 kHz (rejilla de audio), como el resto de EdiT.
use crate::{Error, Resultado};
use std::collections::{HashMap, HashSet};

pub const TICKS_POR_SEGUNDO: i64 = 48_000;

#[derive(Clone, PartialEq, Debug)]
pub struct Fuente {
    pub hash: String,
    pub codec: String,
    pub fps_num: u32,
    pub fps_den: u32,
    pub ancho: u32,
    pub alto: u32,
    pub audio: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Clip {
    pub id: u64,
    pub pista: u16,
    pub inicio: i64,
    pub duracion: i64,
    pub fuente_inicio: i64,
    pub fuente: Fuente,
    pub nombre: String,
}

impl Clip {
    pub fn fin(&self) -> i64 {
        self.inicio + self.duracion
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pista {
    pub id: u16,
    pub nombre: String,
    pub audio: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Marcador {
    pub tick: i64,
    pub nombre: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Transicion {
    pub pista: u16,
    pub tick: i64,
    pub duracion: i64,
    pub tipo: String,
}

#[derive(Clone, Debug)]
pub struct Proyecto {
    pub nombre: String,
    pub pistas: Vec<Pista>,
    /// Invariante: ordenados por (pista, inicio, id).
    pub clips: Vec<Clip>,
    pub marcadores: Vec<Marcador>,
    pub transiciones: Vec<Transicion>,
    /// Índice de ids para inserción O(1) en proyectos de decenas de miles de clips.
    ids: HashSet<u64>,
}

impl PartialEq for Proyecto {
    fn eq(&self, otro: &Self) -> bool {
        self.nombre == otro.nombre
            && self.pistas == otro.pistas
            && self.clips == otro.clips
            && self.marcadores == otro.marcadores
            && self.transiciones == otro.transiciones
    }
}

impl Proyecto {
    pub fn nuevo(nombre: &str) -> Self {
        Proyecto {
            nombre: nombre.into(),
            pistas: vec![],
            clips: vec![],
            marcadores: vec![],
            transiciones: vec![],
            ids: HashSet::new(),
        }
    }
    pub fn agregar_pista(&mut self, pista: Pista) {
        self.pistas.push(pista);
        self.pistas.sort_by_key(|p| p.id);
    }
    pub fn reordenar(&mut self) {
        self.clips.sort_by_key(|c| (c.pista, c.inicio, c.id));
    }
    pub fn insertar(&mut self, clip: Clip) -> Resultado<()> {
        if clip.duracion <= 0 || clip.inicio < 0 || clip.fuente_inicio < 0 {
            return Err(Error("clip fuera de rango".into()));
        }
        if !self.pistas.iter().any(|p| p.id == clip.pista) {
            return Err(Error(format!("pista {} inexistente", clip.pista)));
        }
        if self.ids.contains(&clip.id) {
            return Err(Error(format!("id {} duplicado", clip.id)));
        }
        self.ids.insert(clip.id);
        let pos = self
            .clips
            .partition_point(|c| (c.pista, c.inicio, c.id) < (clip.pista, clip.inicio, clip.id));
        self.clips.insert(pos, clip);
        Ok(())
    }
    pub fn clip(&self, id: u64) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }
    pub fn duracion_total(&self) -> i64 {
        self.clips.iter().map(|c| c.fin()).max().unwrap_or(0)
    }
    pub fn validar(&self) -> Resultado<()> {
        let mut vistos = std::collections::HashSet::new();
        let mut anterior: Option<(u16, i64, u64)> = None;
        for c in &self.clips {
            if c.duracion <= 0 || c.inicio < 0 {
                return Err(Error(format!("clip {} inválido", c.id)));
            }
            if !vistos.insert(c.id) {
                return Err(Error(format!("id {} duplicado", c.id)));
            }
            let clave = (c.pista, c.inicio, c.id);
            if let Some(a) = anterior {
                if clave < a {
                    return Err(Error("clips desordenados".into()));
                }
            }
            anterior = Some(clave);
        }
        Ok(())
    }
    /// Hash FNV-1a del documento completo: identidad edición/preview/export.
    pub fn hash_documento(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mezcla = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mezcla(self.nombre.as_bytes());
        for p in &self.pistas {
            mezcla(&p.id.to_le_bytes());
            mezcla(p.nombre.as_bytes());
            mezcla(&[p.audio as u8]);
        }
        for c in &self.clips {
            mezcla(&c.id.to_le_bytes());
            mezcla(&c.pista.to_le_bytes());
            mezcla(&c.inicio.to_le_bytes());
            mezcla(&c.duracion.to_le_bytes());
            mezcla(&c.fuente_inicio.to_le_bytes());
            mezcla(c.nombre.as_bytes());
            mezcla(c.fuente.hash.as_bytes());
            mezcla(c.fuente.codec.as_bytes());
            mezcla(&c.fuente.fps_num.to_le_bytes());
            mezcla(&c.fuente.fps_den.to_le_bytes());
            mezcla(&c.fuente.ancho.to_le_bytes());
            mezcla(&c.fuente.alto.to_le_bytes());
            mezcla(&[c.fuente.audio as u8]);
        }
        for m in &self.marcadores {
            mezcla(&m.tick.to_le_bytes());
            mezcla(m.nombre.as_bytes());
        }
        for t in &self.transiciones {
            mezcla(&t.pista.to_le_bytes());
            mezcla(&t.tick.to_le_bytes());
            mezcla(&t.duracion.to_le_bytes());
            mezcla(t.tipo.as_bytes());
        }
        h
    }
    pub fn reconstruir_ids(&mut self) {
        self.ids = self.clips.iter().map(|c| c.id).collect();
    }
    pub fn indice(&self) -> Indice {
        Indice::construir(self)
    }
}

/// Índice de virtualización: por pista, inicios ordenados para búsqueda binaria.
/// Consulta O(log n + k) con k = clips visibles; nunca materializa el proyecto.
pub struct Indice {
    /// Por pista: índices de clips y máximo prefijo de `fin` (para clips largos
    /// que solapan la ventana aunque el vecino inmediato ya haya terminado).
    por_pista: HashMap<u16, (Vec<usize>, Vec<i64>)>,
}

impl Indice {
    pub fn construir(p: &Proyecto) -> Self {
        let mut por_pista: HashMap<u16, (Vec<usize>, Vec<i64>)> = HashMap::new();
        for (i, c) in p.clips.iter().enumerate() {
            let entrada = por_pista.entry(c.pista).or_default();
            entrada.0.push(i);
            let maximo = entrada.1.last().copied().unwrap_or(i64::MIN).max(c.fin());
            entrada.1.push(maximo);
        }
        Indice { por_pista }
    }
    pub fn viewport(&self, p: &Proyecto, pista: u16, inicio: i64, fin: i64) -> Vec<u64> {
        let Some((indices, max_fin)) = self.por_pista.get(&pista) else {
            return vec![];
        };
        // Primer índice cuyo máximo prefijo supera `inicio`: todo lo anterior
        // terminó antes de la ventana. Búsqueda binaria sobre el prefijo monótono.
        let desde = max_fin.partition_point(|&m| m <= inicio);
        let mut salida = vec![];
        for &i in &indices[desde..] {
            let c = &p.clips[i];
            if c.inicio >= fin {
                break;
            }
            if c.fin() > inicio {
                salida.push(c.id);
            }
        }
        salida
    }
    pub fn viewport_clips<'a>(
        &self,
        p: &'a Proyecto,
        pista: u16,
        inicio: i64,
        fin: i64,
    ) -> Vec<&'a Clip> {
        let Some((indices, max_fin)) = self.por_pista.get(&pista) else {
            return vec![];
        };
        let desde = max_fin.partition_point(|&m| m <= inicio);
        let mut salida = vec![];
        for &i in &indices[desde..] {
            let c = &p.clips[i];
            if c.inicio >= fin {
                break;
            }
            if c.fin() > inicio {
                salida.push(c);
            }
        }
        salida
    }
}

/// Referencia ingenua O(n) para el diferencial.
pub fn viewport_ingenuo(p: &Proyecto, pista: u16, inicio: i64, fin: i64) -> Vec<u64> {
    p.clips
        .iter()
        .filter(|c| c.pista == pista && c.inicio < fin && c.fin() > inicio)
        .map(|c| c.id)
        .collect()
}

#[derive(Clone, Debug)]
enum Inversa {
    Borrar(u64),
    Insertar(Clip),
    Mover {
        id: u64,
        a: i64,
    },
    Recortar {
        id: u64,
        inicio: i64,
        duracion: i64,
        fuente_inicio: i64,
    },
}

/// Editor con deshacer/rehacer exactos por operaciones inversas (sin copias del proyecto).
pub struct Editor {
    pub proyecto: Proyecto,
    deshacer: Vec<Inversa>,
    rehacer: Vec<Inversa>,
}

impl Editor {
    pub fn nuevo(proyecto: Proyecto) -> Self {
        Editor {
            proyecto,
            deshacer: vec![],
            rehacer: vec![],
        }
    }
    fn aplicar_inversa(&mut self, inv: Inversa) -> Option<Inversa> {
        match inv {
            Inversa::Borrar(id) => {
                let pos = self.proyecto.clips.iter().position(|c| c.id == id)?;
                let clip = self.proyecto.clips.remove(pos);
                self.proyecto.ids.remove(&id);
                Some(Inversa::Insertar(clip))
            }
            Inversa::Insertar(clip) => {
                let id = clip.id;
                self.proyecto.insertar(clip).ok()?;
                Some(Inversa::Borrar(id))
            }
            Inversa::Mover { id, a } => {
                let anterior = self.reposicionar(id, |c| c.inicio = a)?;
                Some(Inversa::Mover {
                    id,
                    a: anterior.inicio,
                })
            }
            Inversa::Recortar {
                id,
                inicio,
                duracion,
                fuente_inicio,
            } => {
                let previo = self.reposicionar(id, |c| {
                    c.inicio = inicio;
                    c.duracion = duracion;
                    c.fuente_inicio = fuente_inicio;
                })?;
                Some(Inversa::Recortar {
                    id,
                    inicio: previo.inicio,
                    duracion: previo.duracion,
                    fuente_inicio: previo.fuente_inicio,
                })
            }
        }
    }
    /// Mueve/recorta reposicionando solo el clip afectado (remove+insert en
    /// su punto de orden), sin reordenar el proyecto entero.
    fn reposicionar<F: FnOnce(&mut Clip)>(&mut self, id: u64, mutar: F) -> Option<Clip> {
        let pos = self.proyecto.clips.iter().position(|c| c.id == id)?;
        let mut clip = self.proyecto.clips.remove(pos);
        let anterior = clip.clone();
        mutar(&mut clip);
        let destino = self
            .proyecto
            .clips
            .partition_point(|c| (c.pista, c.inicio, c.id) < (clip.pista, clip.inicio, clip.id));
        self.proyecto.clips.insert(destino, clip);
        Some(anterior)
    }
    fn registrar(&mut self, inversa: Inversa) {
        self.deshacer.push(inversa);
        self.rehacer.clear();
    }
    pub fn insertar(&mut self, clip: Clip) -> Resultado<()> {
        let id = clip.id;
        self.proyecto.insertar(clip)?;
        self.registrar(Inversa::Borrar(id));
        Ok(())
    }
    pub fn borrar(&mut self, id: u64) -> Resultado<()> {
        let pos = self
            .proyecto
            .clips
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| Error(format!("clip {id} inexistente")))?;
        let clip = self.proyecto.clips.remove(pos);
        self.proyecto.ids.remove(&id);
        self.registrar(Inversa::Insertar(clip));
        Ok(())
    }
    pub fn mover(&mut self, id: u64, a: i64) -> Resultado<()> {
        if a < 0 {
            return Err(Error("inicio negativo".into()));
        }
        let anterior = self
            .reposicionar(id, |c| c.inicio = a)
            .ok_or_else(|| Error(format!("clip {id} inexistente")))?;
        self.registrar(Inversa::Mover {
            id,
            a: anterior.inicio,
        });
        Ok(())
    }
    pub fn recortar(
        &mut self,
        id: u64,
        inicio: i64,
        duracion: i64,
        fuente_inicio: i64,
    ) -> Resultado<()> {
        if inicio < 0 || duracion <= 0 || fuente_inicio < 0 {
            return Err(Error("recorte fuera de rango".into()));
        }
        let previo = self
            .reposicionar(id, |c| {
                c.inicio = inicio;
                c.duracion = duracion;
                c.fuente_inicio = fuente_inicio;
            })
            .ok_or_else(|| Error(format!("clip {id} inexistente")))?;
        self.registrar(Inversa::Recortar {
            id,
            inicio: previo.inicio,
            duracion: previo.duracion,
            fuente_inicio: previo.fuente_inicio,
        });
        Ok(())
    }
    pub fn deshacer(&mut self) -> bool {
        match self.deshacer.pop() {
            Some(inv) => match self.aplicar_inversa(inv) {
                Some(contraria) => {
                    self.rehacer.push(contraria);
                    true
                }
                None => false,
            },
            None => false,
        }
    }
    pub fn rehacer(&mut self) -> bool {
        match self.rehacer.pop() {
            Some(inv) => match self.aplicar_inversa(inv) {
                Some(contraria) => {
                    self.deshacer.push(contraria);
                    true
                }
                None => false,
            },
            None => false,
        }
    }
}
