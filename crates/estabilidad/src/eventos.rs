//! Event Sourcing: el proyecto es el pliegue de sus eventos; snapshots
//! periódicos con hash verificado acotan el replay y permiten viajar en
//! el tiempo. Snapshot corrupto = error nombrado, nunca aplicado.
use crate::modelo::{Clip, Editor, Marcador, Proyecto};
use crate::{Error, Resultado};

#[derive(Clone, Debug)]
pub enum Evento {
    Insertar(Clip),
    Borrar(u64),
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
    Marcador {
        tick: i64,
        nombre: String,
    },
}

fn aplicar(editor: &mut Editor, evento: &Evento) -> Resultado<()> {
    match evento {
        Evento::Insertar(clip) => editor.insertar(clip.clone()),
        Evento::Borrar(id) => editor.borrar(*id),
        Evento::Mover { id, a } => editor.mover(*id, *a),
        Evento::Recortar {
            id,
            inicio,
            duracion,
            fuente_inicio,
        } => editor.recortar(*id, *inicio, *duracion, *fuente_inicio),
        Evento::Marcador { tick, nombre } => {
            editor.proyecto.marcadores.push(Marcador {
                tick: *tick,
                nombre: nombre.clone(),
            });
            Ok(())
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    seq: u64,
    proyecto: Proyecto,
    hash: u64,
}

pub struct TiendaEventos {
    base: Proyecto,
    editor: Editor,
    eventos: Vec<Evento>,
    snapshots: Vec<Snapshot>,
    cada: u64,
}

impl TiendaEventos {
    pub fn nueva(base: Proyecto, snapshot_cada: u64) -> Self {
        let editor = Editor::nuevo(base.clone());
        let snapshot_inicial = Snapshot {
            seq: 0,
            proyecto: base.clone(),
            hash: base.hash_documento(),
        };
        TiendaEventos {
            base,
            editor,
            eventos: vec![],
            snapshots: vec![snapshot_inicial],
            cada: snapshot_cada.max(1),
        }
    }
    pub fn seq(&self) -> u64 {
        self.eventos.len() as u64
    }
    pub fn snapshots(&self) -> usize {
        self.snapshots.len()
    }
    pub fn proyecto(&self) -> &Proyecto {
        &self.editor.proyecto
    }
    pub fn anexar(&mut self, evento: Evento) -> Resultado<u64> {
        aplicar(&mut self.editor, &evento)?;
        self.eventos.push(evento);
        let seq = self.seq();
        if seq % self.cada == 0 {
            self.snapshots.push(Snapshot {
                seq,
                proyecto: self.editor.proyecto.clone(),
                hash: self.editor.proyecto.hash_documento(),
            });
        }
        Ok(seq)
    }
    fn ultimo_snapshot(&self) -> &Snapshot {
        self.snapshots.last().expect("snapshot inicial")
    }
    pub fn verificar_snapshot(&self) -> Resultado<()> {
        let snapshot = self.ultimo_snapshot();
        if snapshot.proyecto.hash_documento() != snapshot.hash {
            return Err(Error(format!(
                "snapshot en seq {} corrupto: hash no coincide",
                snapshot.seq
            )));
        }
        Ok(())
    }
    /// Reconstruye desde el último snapshot + eventos posteriores.
    pub fn reconstruir_desde_snapshot(&self) -> Resultado<Proyecto> {
        self.verificar_snapshot()?;
        let snapshot = self.ultimo_snapshot();
        let mut editor = Editor::nuevo(snapshot.proyecto.clone());
        for evento in &self.eventos[snapshot.seq as usize..] {
            aplicar(&mut editor, evento)?;
        }
        Ok(editor.proyecto)
    }
    pub fn reconstruir_desde_cero(&self) -> Resultado<Proyecto> {
        self.reconstruir_hasta(self.seq())
    }
    pub fn reconstruir_hasta(&self, seq: u64) -> Resultado<Proyecto> {
        if seq > self.seq() {
            return Err(Error(format!("seq {seq} futura")));
        }
        let mut editor = Editor::nuevo(self.base.clone());
        for evento in &self.eventos[..seq as usize] {
            aplicar(&mut editor, evento)?;
        }
        Ok(editor.proyecto)
    }
    /// Viaje en el tiempo usando el snapshot más cercano anterior a `seq`.
    pub fn estado_en(&self, seq: u64) -> Resultado<Proyecto> {
        if seq > self.seq() {
            return Err(Error(format!("seq {seq} futura")));
        }
        let snapshot = self
            .snapshots
            .iter()
            .rev()
            .find(|s| s.seq <= seq)
            .expect("snapshot inicial en 0");
        if snapshot.proyecto.hash_documento() != snapshot.hash {
            return Err(Error(format!(
                "snapshot en seq {} corrupto: hash no coincide",
                snapshot.seq
            )));
        }
        let mut editor = Editor::nuevo(snapshot.proyecto.clone());
        for evento in &self.eventos[snapshot.seq as usize..seq as usize] {
            aplicar(&mut editor, evento)?;
        }
        Ok(editor.proyecto)
    }
    /// Solo para pruebas de corrupción.
    pub fn corromper_snapshot_para_prueba(&mut self) {
        if let Some(snapshot) = self.snapshots.last_mut() {
            snapshot.proyecto.nombre.push_str("-corrupto");
        }
    }
}
