# Fase3 frente C — Matriz de brechas (auditoría de código, base e50c4c0)

Auditoría sobre código real de fase1/2 (no sobre mensajes de commit),
rama `fase3/brechas-2027`. Frentes Kokoro/voz y export/cola/5.1/VFR
quedan fuera por reparto; aquí solo se auditan y no se tocan.

## Cierre implementado en este frente: harness de certificación física v2

Brechas encontradas en el harness v1 (`crates/linear-render/src/certificacion_gpu.rs`)
y cerradas con evidencia ejecutable:

| # | Brecha v1 (código) | Cierre v2 | Evidencia |
|---|---|---|---|
| C1 | `CERTIFICADO` solo exigía paridad+HDR; `cumple_4k60` era un dato suelto: se podía certificar con p99 > 16,67 ms | Puertas por criterio (`puertas[]` CUMPLE/NO_CUMPLE/NOT_MEASURED) y veredicto derivado: cualquier NO_CUMPLE condena | test `veredicto_no_certifica_con_p99_fuera_de_presupuesto` |
| C2 | 30 cuadros por defecto: el p99 era el máximo, sin estadística | `MIN_CUADROS_CERT=120`, defecto 180 medidos + 10 calentamiento; muestra corta o resolución <4K ⇒ `CERTIFICADO_PARCIAL` (medido, sin afirmar 4K60); p95 lento condena aun con muestra corta | test `muestra_corta_o_resolucion_menor_es_parcial_no_certificado` |
| C3 | Sin descartados/fps/jitter/min/media/max | `Estadisticas` pura: min/media/p50/p95/p99/max, jitter p99−p50, cuadros descartados y %, fps sostenido de la media | test `patron_reproducible_y_estadisticas` |
| C4 | VRAM asignada sin contrastar con presupuesto | Puerta VRAM: asignada ≤ 75 % de la total leída (`vram_presupuesto_mib`); presupuesto ilegible ⇒ NOT_MEASURED y veredicto parcial, nunca se asume que cabe | test `puertas_vram_hdr_y_paridad_condenan_o_bajan_a_parcial` |
| C5 | Parte no comparable entre máquinas ni sellable en caché de evidencias | `esquema:2`, `entorno{so,arquitectura,backend,driver,driver_info,monitor_hdr_fisico:NOT_MEASURED}` y `recibo_sha256` canónico (misma función que la caché de evidencias) | test `recibo_sha256_sella_el_informe` |
| C6 | Patrón fondo+capa 4K completos en RAM (~265 MB) | Banda determinista repetida (el grafo residente es independiente por banda): ~31 MB a 3840×256, mismo trabajo por píxel; `memoria_patron_bytes` en el parte | test de banda = tramo exacto del patrón |
| C7 | `scripts/certificacion-gpu.sh` nunca ejecutaba `edit-gpu-cert` y declaraba paridad ≤1e-5 contra el 1e-4 del harness | El script ejecuta el binario si existe (`EDIT_GPU_CERT_BIN`/`target/release`), clasifica su veredicto y declara los criterios reales (paridad ≤1e-4, HDR ≤1e-5, p99 con ≥120 cuadros y descartados ≤1 %, VRAM ≤75 %) | `bash -n` + fila `edit_gpu_cert` NOT_MEASURED con instrucción de compilación si falta el binario |
| C8 | Calentamiento de 1 cuadro implícito | `--calentamiento N` declarado y contado en el parte (`cuadros_calentamiento`) | CLI `edit-gpu-cert --help` |

Lo que sigue NOT_MEASURED por falta de insumo físico (no por código):
GPU física NVIDIA/AMD/Intel/Apple, Windows/DX12, macOS/Metal, monitor
HDR por EDID/presentador, zero-copy D3D11/DXGI demostrado. El mismo
binario con `--features gpu` en esa máquina produce el veredicto sin
cambiar código; en esta VM el parte es NOT_MEASURED con causa y puertas.

## Brechas restantes auditadas (sin tocar: otro frente o insumo físico)

### Windows / GPU / HDR / 4K60 físico
- Harness medible: cerrado arriba (v2). Falta la corrida en hardware:
  Windows con DX12, Mac con Metal, monitor HDR. Sin eso ningún
  porcentaje de certificación física es afirmable.
- Zero-copy: abstención nombrada en el parte; exige superficie
  compartida D3D11/DXGI creada y leída sin copia en Windows físico.
- VRAM total ilegible en integradas/unificadas ⇒ puerta VRAM parcial
  hasta leerla del adaptador en esa plataforma.

### Shell: paneles / foto
- Existen detach/multimonitor (`body.detach-*`, barra de desacoplado),
  layouts de usuario persistidos en localStorage
  (`edit-shell-layouts-usuario-v1`, con `uiScale`), presets LUMA/DOUNO
  y etiqueta de foto (`#fotoLabel`, `?foto=`). Brecha: la foto real de
  Windows y del material de Mau sigue pendiente (las capturas son
  headless/demo declaradas); layouts no viajan con el proyecto (solo
  localStorage del navegador), y el detach es ventana del mismo shell,
  no paneles nativos desacoplables del SO.

### Nativo: operaciones faltantes (contrato MCP v4, 90 ops)
Contado en `crates/core/src/mcp_contract.rs` (`OPS`): puente aplica 52,
lee 15, sin equivalente 23; nativo sin op RPC en 7.
- Puente sin equivalente (23): `ed.media` (operador, por diseño),
  `co.program/co.nodal/co.pipeline/co.film/co.version/co.preview`,
  `au.mix`, `mo.motion`, `fx.prim`, `co.timeline`, `mo.title`,
  `ed.org/ed.multicam/ed.subclip/ed.seq/ed.role/ed.rate/ed.assembly/
  ed.replace/ed.candidatos`, `vx.matte`, `d3.scene`. En la mayoría el
  puente llega por params genéricos declarados en la nota de la op;
  la brecha real es tipado/equivalencia exacta, no ausencia total.
- Nativo sin op suelta (7): `ed.import` y `ed.media` por diseño
  (registro de operador, ningún path por RPC), `ed.speed` (retime
  derivado constante, sin rampa tipada en Edit), `jr.snap` (checkpoint
  interno), `fx.add`/`vx.node` (pila/grafo vía params journalados),
  `research.get` y `budget.usage` (solo puente). Prioridad si se
  ataca: rampa τ tipada nativa (`ed.speed`) y ledger nativo
  (`budget.usage`/`budget.get` integral) para paridad de tokens.

### Motion / VFX / 3D superficie
- Motion: curva valor/velocidad editable con puntos numéricos,
  jerarquía/repetidores/precomp y curvas Bézier por clave existen en
  contrato y shell; brecha: editor de curvas ancho dedicado y
  payloads de algunas primitivas que abstienen nombrados.
- VFX: grafo nodal tipado journalado con puertos
  imagen/máscara/escalar/trayectoria/profundidad/normal; solo la
  entrada externa imagen se alimenta: profundidad/normal abstienen
  nombradas hasta que exista fuente real (depth/normales medidos).
- 3D: selección de vértices/caras validada + pila de modificadores no
  destructiva y export glTF por CLI; brecha: modelado interactivo de
  malla en la superficie (arrastrar vértices en el visor) y geometría
  sin payload en algunas rutas.

### Caché de evidencias
- Única (`douno_core::evidencia_cache`), protocolo ev/have/ev_sha en
  puente y nativo, stats `[entradas,hits,hits_cliente,misses,
  bytes_omitidos,corruptas]` en `budget.get`. Brecha: el parte de
  certificación física no entraba en ese circuito; cerrado en este
  frente con `recibo_sha256` (mismo sha256 que la caché). Queda:
  presupuesto/evicción visibles desde la shell (hoy solo stats MCP).

### Tokens de estado
- Ledger integral por fases en el puente (catálogo/estado/delta/
  percepción texto+media/plan/ecap/herramienta/razonamiento/reporte),
  fórmulas declaradas y total parcial sin reporte. Brecha: el nativo
  solo journala `tk_max` + contadores de sesión (sin ledger integral
  ni `budget.usage`), así que el coste comparable entre superficies
  solo existe en el puente.

## Orden sugerido tras este cierre
1. Corrida física del harness v2 en Windows/GPU y Mac/Metal (insumo).
2. Rampa τ tipada nativa + ledger integral nativo (paridad MCP/tokens).
3. Modelado de malla interactivo en visor y editor de curvas ancho.
4. Layouts de shell en el proyecto (no solo localStorage) + foto Windows.

## Auditoría apartado por apartado 1–15 (especificación del arquitecto)

Nota de método: el texto íntegro de la especificación no vive en el
repo; la numeración se reconstruye de los marcadores en código y
commits (`apartado 4` color, `5` audio, `6` Motion, `8` 3D, `10` UI,
`11` paridad, `13` eficiencia/tokens, `14` exportación/QC, `15`
certificación E2E; dominios 4–8; edición 2/3/9). El apartado 12 se
audita con sus dos lecturas posibles (capa ECAP/percepción/memoria y
voz/sonido generativo) para no reducir alcance. Estados:
**conectado** = en superficie real con evidencia; **parcial** =
existe con frontera declarada; **ausente** = no existe (con ruta).
Ningún apartado está ausente entero; ninguno está cerrado al 100 %
contra la especificación completa: 0/15 cerrados, 15/15 parciales
con núcleo conectado (denominador: especificación extensa, no la
versión reducida de 5 fases).

| # | Apartado | Estado | Evidencia en código (base e50c4c0 + este frente) | Brecha que impide cerrarlo |
|---|---|---|---|---|
| 1 | Núcleo: descriptor, dominio de color en el tipo, DAG/RenderPlan, reloj racional, journal transaccional | parcial | `core/descriptor.rs` (450 l), `domain.rs`, `tau.rs`, `clock.rs`; DAG+RenderPlan preview=export; journal con undo exacto y recuperación por prefijo válido | Descriptor no es aún la única puerta de todo import (contenedores sin probe abstienen en recibo); IRs por dominio conviven con el unificado |
| 2 | Montaje/timeline: lift/extract, ripple/roll/slip/slide, multicam, secuencias, candidatos | parcial | ops `ed.*` (31 en contrato), lift/extract multipista journalados con undo, multicam/subclip/seq/assembly tipados en nativo | Puente sin equivalente tipado en `ed.org/multicam/subclip/seq/role/rate/assembly/replace/candidatos` (params no reordenan el documento); AAF/FCPXML import acotados, dialectos reales NOT_MEASURED |
| 3 | Tiempo/velocidad: rampa τ, retime, sync A/V | parcial | `core/tau.rs` (598 l), rampa curva consumida en visor y export con el mismo muestreo (preview=export), abstenciones nombradas en conflictos | Nativo sin rampa tipada en Edit (`ed.speed` derivado constante); la rampa completa vive en el puente |
| 4 | Color: ACES/OCIO, Bradford, LUT tetraédrica, ΔE2000, HDR PQ/HLG, scopes, versiones de grade | parcial | `crates/color` 8.334 l, versiones de grade (`timeline_color.rs`), scopes f32, banco HDR CPU medido (error PQ 8,5e-11 nits en la corrida de este frente) | Temperatura Bradford y algunas etapas SDR/HDR abstienen o se hornean declaradas; monitor HDR físico NOT_MEASURED; puente sin programa/nodal/pipeline/film/versiones tipados |
| 5 | Audio: buses, inserts, automatización/PDC, loudness BS.1770, restauración, 5.1 | parcial | inserts EQ/comp/puerta como nodos de bus, `au.bus` con grafo/sends/automatización, loudness medido, 5.1 en mezcla nativa y entrega WAV por upmix declarado | 5.1 comprimido y mezcla 5.1 por buses en entrega desde params abstienen; sin monitor 5.1/scrub físico; extracto de loudness nativo ≤30 s en alguna ruta |
| 6 | Motion: capas, jerarquía, repetidores, precomp, curvas Bézier, títulos | parcial | jerarquía padre/hijo y repetidor en `motion-graphics`, precomp journalada con desplazamiento/escala de tiempo, curvas por clave, curva valor/velocidad en shell | Editor de curvas ancho dedicado pendiente; payloads de primitivas que abstienen; puente sin `mo.title`/`mo.motion` tipados |
| 7 | VFX: grafo nodal tipado, máscaras/roto, keying, tracking, profundidad/normal | parcial | grafo VFX journalado ejecutado por canal RGB lineal en preview/export, puertos imagen/máscara/escalar/trayectoria/profundidad/normal | Solo la entrada externa imagen se alimenta: profundidad/normal abstienen nombradas sin fuente real; sin matte tipado con evidencia en puente |
| 8 | 3D: escena, malla editable, modificadores, materiales/PBR, glTF | parcial | edición de malla (subdividir/extruir/proporcional/bisel/espejo) no destructiva, selección validada, export glTF por CLI con inventario | Modelado interactivo en visor (arrastrar vértices) ausente; geometría sin payload en algunas rutas; puente sin `d3.scene` tipado |
| 9 | Organización/biblioteca: rating, etiquetas, colecciones inteligentes, duplicados, relaciones | parcial | `core/organizacion.rs`, `org.tag/save/query` con regla reevaluada (nunca lista congelada), duplicados y asset→clips | Duración nativa `null` si no consta; organización tipada del documento solo nativa; sin foto con material real de Mau |
| 10 | UI integral LUMA/DOUNO: dock, detach, layouts, escala, atajos, búsqueda | parcial | shell 3.858 l: dock contextual, detach/multimonitor por ventana, layouts de usuario + `uiScale` persistidos, atajos reasignables, Ctrl+K | Layouts solo en localStorage (no viajan con el proyecto); detach no es panel nativo del SO; foto Windows/material real pendiente; fuentes no empaquetadas en alguna ruta |
| 11 | Paridad agente=humano / MCP: contrato único, matriz, permisos, undo | parcial | contrato v4 único puente/nativo, 90 ops (puente aplica 52, lee 15, sin equivalente 23; nativo sin op suelta 7), matriz con match exhaustivo, digest común | Las 23+7 asimetrías de arriba; `budget.usage`/ledger integral solo puente; rampa τ solo puente |
| 12 | Capa ECAP/percepción/memoria/intención + voz/sonido generativo | parcial | `core/ecap.rs` (800 l), `av_signature.rs`, percepción lv0–6 medida o abstención, 3 memorias, Q(x), intención con protegidas; `au.voice` catálogo abierto 20 + Kokoro si instalado con fallback declarado, `gen-audio` 4.474 l | Entidades/transcripción solo desde datos reales (sin material, abstiene); voz neuronal propia sin corpus autorizado ni medición; Whisper español sin medir (modelo no descargado aquí) |
| 13 | Eficiencia/rendimiento/tokens: planner, SIMD, cachés, delta, ledger | parcial | planner Roofline/Pareto, SIMD con detección, caché de evidencias única sha256, delta `?since=rev` verificado, ledger 11 fases; E2E 33.837→12.732 tk (−62 %) medido | NEON/Metal/DX12 físicos NOT_MEASURED; zero-copy GPU sin demostrar; macroops con nombre ausentes; ledger integral solo puente; dirty-rect/prefetch sin p95 físico |
| 14 | Exportación/QC: formatos, cola, VFR, multicanal, QC de señal | parcial | 12 presets + «Entregar todo», cola con manifiesto sha256 y cancelación entre trabajos, VFR en distribución, QC re-decodificado en distribución/WebM | QC HDR/HEVC re-decodificado no garantizado (abstención si el decoder no casa); 5.1 comprimido abstiene; subtítulos no quemados/sin estilo por cue en MP4 de escritorio; VFR sin B-frames ni bitrate fijo |
| 15 | Certificación E2E y física | parcial | `scripts/certificacion_e2e.py` corrida sintética completa (43,5 s, defecto inducido detectado y corregido, QC limpio, sha256); harness GPU v2 de este frente con puertas/recibo | Todo lo físico NOT_MEASURED: Windows/GPU/HDR/4K60, macOS/Metal, zero-copy DXGI, firma con claves, RAW de cine con SDK+material, corpus de voz, veredicto de Mau en su material |

## Plan de fases restantes (sin reducir la especificación)

La estimación de 5 fases no cierra la especificación extensa: con
fase1 (arquitectura), fase2 (integración/delta/caché/voz/export) y
fase3 (este frente: brechas + harness v2) ya consumidas, quedan dos
fases de código y una de certificación con insumos externos. Si se
cuenta solo código, 5 fases bastan; para declarar la especificación
cumplida hacen falta 6, porque la última depende de hardware,
material, corpus y claves que no están en esta máquina.

- **Fase 4 — Paridad y superficie (código, sin insumos externos).**
  Rampa τ tipada nativa (`ed.speed`), ledger integral + `budget.usage`
  nativos, equivalentes tipados del puente de mayor uso
  (`co.version/co.preview`, `mo.title`, `d3.scene`, `vx.matte`),
  layouts de shell dentro del proyecto, modelado de malla interactivo
  en visor, editor de curvas Motion ancho, macroops con nombre,
  stats/evicción de caché de evidencias en shell, fuentes empaquetadas.
  Cierre: matriz de paridad sin asimetrías no declaradas por diseño y
  foto headless por workspace sin errores de consola.
- **Fase 5 — Profundidad de dominios (código + corpus sintético).**
  Profundidad/normal VFX alimentados desde fuente real medida,
  mezcla 5.1 por buses en entrega y 5.1 comprimido, QC HDR/HEVC
  re-decodificado garantizado con decoder 10-bit certificado,
  subtítulos quemados con estilo por cue, Bradford/temperatura sin
  abstención, AAF/FCPXML import con fidelidad, dirty-rect/prefetch con
  banco p95. Cierre: E2E sintético extendido por dominio con QC y
  recibos, suite completa verde.
- **Fase 6 — Certificación física y material real (insumos externos).**
  Corrida del harness v2 en Windows/GPU (DX12, HDR, 4K60, zero-copy) y
  Mac/Metal/NEON, foto Windows, edición con material real de Mau y su
  veredicto de ritmo, corpus autorizado EdiT Voice + medición,
  Whisper español medido, RAW de cine con SDK del fabricante, claves
  de firma e instalador firmado, licencias/corpus de codecs frontera.
  Cierre: partes `CERTIFICADO` (no parcial) con recibo sha256 por
  plataforma y veredicto humano registrado; lo que no llegue se
  declara NOT_MEASURED con su insumo exacto, no se maquilla.
