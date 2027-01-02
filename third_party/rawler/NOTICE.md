# rawler — aviso de frontera (paquete 3)

- Componente: **rawler 0.8.0**, biblioteca Rust de decodificación de
  contenedores RAW de cámara (proyecto dnglab,
  https://github.com/dnglab/dnglab), autores Daniel Vogelbacher y
  Pedro Côrte-Real según su `Cargo.toml`.
- Licencia exacta: **LGPL-2.1** (`license = "LGPL-2.1"` en su
  `Cargo.toml`; texto completo y literal en
  `LICENSE-LGPL-2.1.txt` junto a este aviso, copiado del crate
  publicado). No es «LGPL-2.1-or-later»: es 2.1.
- Pin y procedencia: `rawler = { version = "=0.8.0",
  default-features = false }` en `crates/raw-frontera/Cargo.toml`;
  el checksum exacto del crate queda en `Cargo.lock`
  (`51cb9d46a5b34946878eb236d1180adec0806eee260738ce299517b083a232e8`
  al medirlo el 2026-12-29). Sin features opcionales suyas
  (ni `clap`, ni `inspector`, ni `rawdb`: sin red).
- Aislamiento: rawler solo se importa en
  `crates/raw-frontera/src/puente_rawler.rs`. Ningún tipo suyo
  cruza la frontera; el reconocimiento, el demosaic
  (Bayer/X-Trans), los niveles, el balance, la orientación, el QC
  y el inventario son código propio de EdiT (MIT OR Apache-2.0).
  No se ha copiado código de rawler en EdiT.
- Cumplimiento LGPL-2.1 al distribuir un binario que lo enlace:
  1. Este aviso y el texto LGPL-2.1 viajan con la distribución.
  2. La fuente correspondiente de rawler 0.8.0 es la del crate
     publicado identificado por pin y checksum de `Cargo.lock`
     (crates.io / repositorio dnglab); EdiT no lo modifica. Si
     algún día se modifica, los cambios se publicarán bajo
     LGPL-2.1 y se declararán aquí.
  3. Vía de reenlace/modificación (binario Rust estático): quien
     reciba el binario puede recompilar EdiT sustituyendo rawler
     por una versión modificada con `[patch.crates-io]` apuntando
     a su copia, sin tocar el resto de EdiT; la frontera es un
     solo crate y un solo archivo puente. No se prohíbe la
     ingeniería inversa para depurar esa sustitución.
  4. El resto de EdiT conserva MIT OR Apache-2.0; la LGPL-2.1
     cubre rawler, no relicencia el código propio.
- Dependencias transitivas de rawler: licencias permisivas
  (MIT/Apache-2.0/BSD/Zlib/Unicode según el grafo resuelto); el
  inventario por plataforma se genera con `cargo metadata` antes
  de distribuir, como ya exige `THIRD_PARTY.md`. La única
  licencia copyleft del grafo foto es la LGPL-2.1 de rawler.
- LibRaw no se incorpora: es C++ con doble licencia LGPL-2.1 o
  CDDL-1.0 a elegir y packs de demosaic GPL separados; no aporta
  sobre rawler en CR2/CR3/NEF/ARW/RAF/RW2. Si un formato futuro lo
  exigiera, entrará por esta misma frontera, eligiendo licencia
  por escrito y con su aviso en `third_party/`.
