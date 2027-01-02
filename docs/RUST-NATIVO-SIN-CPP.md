# Rust nativo sin C++ — inventario, sustitución y mapa (2026-12-28)

## Inventario exacto

**1.708 líneas C++ en 12 archivos**, todo herramientas de plataforma Windows,
ninguna en el motor de edición/render (Rust) ni en la ruta de producto Linux:

| Herramienta | Líneas | Rol | Plataforma |
|---|---:|---|---|
| `crates/media-io/providers/windows-mf/mf_dxgi_probe.cpp` | 65 | Probe Media Foundation/D3D11/DXGI | COM Windows |
| `tools/audio-evidence/main.cpp` | 66 | Captura WASAPI loopback, evidencia de timing | COM/WASAPI |
| `tools/chromium-pipe/main.cpp` | 45 | Lanzador Chromium CDP por pipes heredados | Win32 handles/jobs |
| `tools/native-hdr-presenter/` (4 archivos) | 735 | Presentación HDR DXGI/D3D11, traza física | DXGI |
| `tools/native-media-ingest/` (5 archivos) | 797 | Ingesta MF/D3D11, HLSL, fixtures WARP | MF/DXGI |

FFI adicional: `edit-native-detector` enlaza ONNX Runtime (opcional, fuera del
camino sin IA); dependencias con nativo de plataforma vía crates (`windows`
0.58 opcional en media-io `native-mf`, `windows-sys` 0.59 en studio-runtime
`desktop`, wgpu/cpal). FFmpeg es proceso externo, no C++ enlazado.

## Sustituido hoy por Rust nativo

`crates/media-io/src/rust_nativo.rs`: lógica pura de chromium-pipe
(quoting UTF-16 exacto, comando completo, abstención si handle > u32) y de
audio-evidence (token FNV-1a UTF-16, validación de formato, `format.json`
byte a byte, duración estricta 1–1800 s), con pruebas de paridad en Linux.
Es la parte comprobable sin Windows; el pegamento Win32/COM/WASAPI/DXGI sigue
en C++ hasta certificación física, porque borrarlo sin sustituto probado en
Windows rompería la única ruta que hoy presenta HDR e ingiere MF.

Matiz honesto: reescribir ese pegamento en Rust con la crate `windows` elimina
el lenguaje C++, no la dependencia de plataforma: seguiría siendo FFI a
Win32/COM/DXGI/Media Foundation/WASAPI. No es un códec propio.

## Mapa de migración priorizado

1. **Hecho**: lógica pura anterior con paridad medida.
2. Herramientas pequeñas completas `cfg(windows)` en Rust: chromium-pipe
   primero (45 líneas, Win32 acotado), C++ como referencia hasta certificar.
3. audio-evidence y mf_dxgi_probe con `windows`/`windows-sys`, comparando
   salidas/códigos contra C++ en máquina Windows real.
4. native-hdr-presenter y native-media-ingest al final: acoplamiento
   DXGI/D3D11/HLSL/superficies residentes; exige certificación física HDR.
5. ONNX detector: fuera del producto sin IA; si se retira el módulo opcional,
   sale también su FFI.

Criterio de cierre por herramienta: binario Rust en Windows real, salidas
idénticas o abstención declarada, y solo entonces se borra el C++.
