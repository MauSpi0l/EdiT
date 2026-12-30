//! Deterministic, offline editing analysis for EdiT (Corriente Geodésica).
//!
//! Every assisted result in this crate is a [`proposal::Proposal`]: a payload
//! plus measured reasons and an honest heuristic confidence, or an explicit
//! abstention when the signal does not support a decision. Nothing here uses
//! AI models, the network, or randomness; same input, same output.

pub mod proposal;

pub mod huella;
pub mod imagen_codigo;
pub mod multicam;
pub mod proxy_lod;
pub mod scenes;
