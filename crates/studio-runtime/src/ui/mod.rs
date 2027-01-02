//! Superficie de interfaz compartida biblioteca/escritorio.
//! El resto de `ui/*` lo incluye el binario de escritorio por
//! `#[path]` en `main.rs`; aquí vive lo puro que la GUI consume
//! como `douno_studio::ui::motion`.

pub mod motion;
