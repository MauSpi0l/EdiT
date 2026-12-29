# GPU dedicada pulida — paquete B (2026-12-29)

Base `96404c7`, suite 1314/0/80. Sin compras, sin IA en el producto,
target compartido único, sin subir a GitHub.

## Qué rechazaba y ya no (cerrable sin hardware)

| Antes | Ahora |
|---|---|
| El binario de escritorio se compilaba sin `gpu` (professional-ci, BUILD/START-STUDIO): la GPU no existía en el programa | `desktop,native-audio,gpu` en CI e instalador; recibo declara compilado, físico NOT_MEASURED |
| Proveedor por defecto CPU; la persona tenía que elegir motor | Auto por defecto: planificador Roofline medido decide, backend oculto |
| Sonda Auto descartaba el adaptador si una mezcla pequeña salía lenta | La sonda mide CPU contra GPU+transferencia y alimenta el Roofline (EWMA); el adaptador se conserva y decide por grafo |
| Grafo de residencia solo ejecutaba en CPU; WGSL era contrato aparte sin despachar (y sin blur vertical) | Grafo completo residente: programa fusionado (exposición, look, primarias, curvas HSL, secundaria, mezcla, ACES) en 1 despacho, desenfoque H/V, escala, paralelo y capa con máscara; superficies residentes, 1 envío por banda, tiling por bandas con halo |
| Mezclas GPU 5/12; el resto abandonaba el tile a CPU | 12/12 modos con semántica CPU exacta (incl. Hue/Saturation/Color/Luminosity) |
| Composición en gamma abandonaba el tile | Gamma sRGB declarada residente (codifica, mezcla, decodifica) |
| LUT rechazada si superaba la capacidad del tile | Buffer LUT dedicado hasta 65³ |
| Estilo con proveedor ≠ CPU rechazado en connector | Auto/cpu/gpu aceptados |
| GPU explícita exigía render tiled; transiciones y filtros de clip la rechazaban | GPU explícita entra por tiles; transiciones/filtros componen (CPU prepara, GPU mezcla) |
| Nodal incremental rechazaba Auto | Auto aceptado; estricto GPU sigue a 1 worker |
| Sin adaptador: fallback silencioso por eprintln | Abstención nombrada en informe («sin adaptador gráfico real…; ruta universal») y CPU fusionada ejecuta el grafo entero |

## Fusión, tiling y paridad

- Cadena puntual consecutiva = un programa vec4, una pasada CPU o un
  despacho GPU; el intérprete CPU (`programa_residente`) es la
  referencia de paridad a buffer del intérprete WGSL (modo 11).
- Un envío por grafo (arena de parámetros con offset dinámico); por
  bandas con halo cuando el grafo no cabe en la capacidad residente,
  con uv global y costura exacta. Escalado exige superficie completa:
  si no cabe, abstención nombrada y CPU, nunca recorte.
- Paridad medida: CPU fusionada contra nodo a nodo ≤1e-6 en la prueba
  del grafo completo; `gpu-check` compara 12 modos y grafo residente
  contra CPU (tolerancia 2e-4) y reporta abstención, sonda y decisión
  Roofline 4K con cuello e intensidad aritmética.
- WGSL validado con naga 0.19.2 (la versión de wgpu en el lock).
  La prueba software ignorada (`software_dispatch_parity`, CI
  lavapipe) cubre ahora 12 modos, gamma, LUT 65³, grafo completo en
  un envío y por bandas.

## Mediciones antes/después (esta máquina, release, 1080p, 8 nodos)

- Antes: CPU nodo a nodo 184,6 ms, 8 pasadas, grafo GPU sin ejecutar.
- Después (misma máquina, varianza alta por CPU compartida; pares en
  la misma corrida): nodo a nodo 147,7/103,9/118,1 ms contra CPU
  fusionada en bloque 104,7/102,0/93,0 ms, 1 despacho, error máximo
  5,4e-7. Bench: `grafo_residente_bench`.

## Solo certificación física

- Adaptador real (integrada/dedicada) en el Windows de Mau: paridad a
  buffer, tiempos CPU/GPU del Roofline con su hardware, decisión
  Auto en preview y entrega, y cero copias por operación en grafo
  residente. Aquí no hay adaptador (`no compute adapter`): la
  abstención nombrada es lo medido, no la GPU.
- Zero-copy DXGI/D3D11 y monitor HDR residente: frontera declarada,
  sin cambios en este paquete.
