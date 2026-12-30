# dolby_vision (dovi_tool) — metadatos Dolby Vision RPU

- Crate: `dolby_vision` **3.5.0** (pin exacto `=3.5.0` en
  `crates/media-io/Cargo.toml`, sin features por defecto).
- Autor: quietvoid. Repositorio:
  https://github.com/quietvoid/dovi_tool/tree/main/dolby_vision
- Licencia: **MIT**, verificada en el árbol del crate descargado de
  crates.io (`LICENSE`, Copyright (c) 2026 quietvoid), reproducida
  en `LICENSE` junto a este archivo. Checksum del `.crate`
  descargado (SHA-256):
  `a69c9dc08a829eb0292d12259a9ab679c4ccdccbf6f02798e3cf35fbed75192f`;
  revisión git declarada en `.cargo_vcs_info.json`:
  `62be4f4d8e8cd5dfd48f208e34862fc0cf0c1519`.
- Dependencias transitivas resueltas y licencias declaradas en
  crates.io: anyhow 1.0.105 (MIT OR Apache-2.0), bitvec 1.1.1 (MIT),
  bitvec_helpers 4.0.2 (MIT), crc 3.4.0 (MIT OR Apache-2.0),
  tinyvec 1.13.3 (Zlib OR Apache-2.0 OR MIT). Versiones exactas en
  `Cargo.lock`.
- Uso en EdiT: parseo/escritura de metadatos RPU (perfiles 4/5/7/8,
  CMv2.9/CMv4.0) dentro de `crates/media-io/src/dolby_vision.rs`.
- **Sin certificación Dolby**: manejar metadatos RPU no convierte
  la salida en un máster Dolby Vision certificado; eso exige
  licencia y validación de Dolby Laboratories. EdiT no lo afirma.

El parser `.blend` (`crates/studio-runtime/src/interop/blend.rs`)
es código propio de EdiT (MIT OR Apache-2.0 del proyecto): lee el
esquema SDNA del archivo, sin código ni datos de Blender.
