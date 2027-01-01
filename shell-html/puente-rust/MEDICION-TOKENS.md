# Medición integral de tokens — video sintético completo (barrera 5)

Contabilidad: `douno_core::token_ledger` (libro mayor por fase,
persistido en `<sesion>/puente-estado.json` como `ledger`, total por
proyecto/sesión). Cada intercambio IA/MCP y la media servida para
percibir cae en una fase. Fórmulas declaradas (estimación, no el
tokenizador de ningún proveedor):

- Texto JSON compacto: `tk = ceil(bytes/4)`
- Imagen servida: `tk = ceil(w/512)*ceil(h/512)*170 + 85` por frame
  (por resolución, no por peso del PNG)
- Audio servido: `tk = ceil(segundos*25)`
- Razonamiento: solo si el agente lo declara en el campo `usage`
  (plan/ECAP) o con `budget.usage`, con `fuente` obligatoria. Sin
  reporte = `sin_reportar` y el total se declara parcial. Del usage
  solo suma el razonamiento al total integral; input/output ya están
  en el tráfico medido y se guardan para contrastar.

Enforcement: sobre `tk_max` (`budget.set`) se bloquean aplicar
planes, mutaciones ECAP y percepción `lv>=2` (429). Lecturas
baratas y `budget.set` (subir el límite) nunca se bloquean.

## Escenario medido (test reproducible)

`medicion_integral_video_sintetico_tabla_por_fase` en
`shell-html/puente-rust/src/main.rs`
(`cargo test --offline medicion_integral -- --nocapture`):

Proyecto demo del puente (1920×1080@30, 2 pistas de vídeo/1 de
audio) + Y4M sintético real registrado e insertado (64×36@30, 2 s).
Recorrido completo de principio a fin por la superficie IA/MCP:

1. `GET /api/ai/catalog` (descubrimiento, una vez)
2. `GET /api/ai/state` (estado compacto)
3. Percepción texto `lv0..lv6` (7 llamadas)
4. Percepción media: 4 frames PNG reales 960×540 + 1 miniatura
   320×180 del Y4M sintético (`/api/frame`)
5. `intent.set` ECAP
6. Plan dry-run + plan aplicado multidepartamento (split, color,
   audio, capa motion texto, cue de subtítulo, nodo VFX, objeto 3D,
   preset de exportación), ambos con `usage` declarado por el agente
   de prueba (`razonamiento_tk: 4321` en cada uno — valor declarado
   de ejemplo, no medido por EdiT)
7. Delta `state?since=`, `exec.log`, MCP `tools/list` +
   `tools/call edit_state` (delta)
8. `GET /api/ai/budget` (reporte integral)

## Tabla bytes/tokens por fase (medida 2027-01-01)

| fase | calls | req_b | resp_b | bytes | tk_texto | tk_media | tk |
|---|---:|---:|---:|---:|---:|---:|---:|
| catalogo | 1 | 0 | 24312 | 24312 | 6078 | 0 | 6078 |
| estado | 1 | 0 | 425 | 425 | 107 | 0 | 107 |
| delta | 2 | 101 | 1931 | 2032 | 510 | 0 | 510 |
| percepcion_texto | 7 | 0 | 9780 | 9780 | 2448 | 0 | 2448 |
| percepcion_media | 5 | 0 | 47171 | 47171 | 0 | 3315 | 3315 |
| plan | 2 | 1507 | 3286 | 4793 | 1200 | 0 | 1200 |
| ecap | 2 | 84 | 1330 | 1414 | 354 | 0 | 354 |
| herramienta | 1 | 46 | 1652 | 1698 | 425 | 0 | 425 |
| razonamiento | 2 | 0 | 0 | 0 | 8642 | 0 | 8642 |
| reporte | 1 | 0 | 1702 | 1702 | 426 | 0 | 426 |
| **total** | 24 | 1738 | 91589 | 93327 | | | **23505** (medido 14863 + razonamiento 8642) |

Reporte compacto de una línea (lo que devuelve `budget.get` en
`compacto`):

```
tk:v1 tot=23505 med=14863 raz=8642 b=93327 calls=24 catalogo:24312b/6078tk estado:425b/107tk delta:2032b/510tk percepcion_texto:9780b/2448tk percepcion_media:47171b/3315tk plan:4793b/1200tk ecap:1414b/354tk herramienta:1698b/425tk razonamiento:0b/8642tk reporte:1702b/426tk
```

## Lectura honesta

- El catálogo es el coste fijo dominante del lado EdiT (6078 tk,
  una vez por sesión/agente; incluye contrato compartido con
  digest). Todo lo demás del recorrido completo —estado, delta,
  percepción texto completa lv0–6, planes, ECAP, MCP y reporte—
  suma 5470 tk medidos.
- La percepción media es el segundo coste: 5 frames = 3315 tk por
  fórmula de resolución, aunque los PNG pesen 47 KB. Bajar a
  miniaturas 320×180 cuesta 255 tk/frame frente a 765 tk a
  960×540: la resolución es la palanca, y ahora es visible.
- El razonamiento (8642 tk aquí) es el valor declarado de ejemplo
  del agente de prueba, no una medición de EdiT: en uso real lo
  declara el agente desde su proveedor o queda `sin_reportar`.
- La tabla es del escenario sintético declarado arriba, no de
  material real de Mau ni de un proveedor concreto: los tokens de
  texto/media son estimaciones por fórmula declarada.
