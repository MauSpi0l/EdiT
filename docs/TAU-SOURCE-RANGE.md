# `source_range` bajo τ — diseño para cámara lenta que excede la fuente

Estado: **diseño documentado, no implementado** (quinta ola, 2026-12-28).
La abstención actual sigue vigente hasta que este diseño se implemente
con pruebas exactas; no se relaja ninguna validación a medias.

## El invariante de hoy

En `crates/core/src/project_v2.rs`, `Sequence::validate` exige para
cada item de media/diálogo:

```
source_range.end - source_range.start == duración timeline en muestras
source_range.end <= available_samples del activo verificado
```

Es decir, el documento v2 solo representa velocidad 1× por item: el
span de fuente consumido es idéntico al span de salida. Aplicar
corrientes con τ no identidad (`primitivas.rs`) escala la geometría
del timeline y estira el diálogo con WSOLA, pero conserva el inicio
de fuente y hace que `source_range` dure el span de **salida**. En
cámara lenta (r < 1) el span de salida es mayor que la fuente
consumida de verdad, así que si `inicio + span_salida` excede
`available_samples`, el documento no puede representar el clip y la
aplicación se abstiene nombrando el clip. Es correcto pero pesimista:
la fuente realmente consumida es `τ(span_salida)`, menor.

## Diseño propuesto (schema v3 del item)

Añadir a `Item` un campo opcional versionado, ausente = identidad
(proyectos v2 cargan igual, hash de documentos previos intacto):

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub tau: Option<TauSpec>, // crates/core/src/tau.rs, Samples48k
```

Semántica:

- `source_range` vuelve a significar **fuente consumida**:
  `[inicio, inicio + ceil(τ(span_salida)))`, con el único redondeo
  final en modo cobertura (ceiling), como manda el contrato de τ.
- `timeline` sigue siendo el span de salida en frames.
- Los nudos de τ se anclan al inicio del item en muestras 48 kHz
  (τ relativo, `τ(0) = 0`), dominio `[0, span_salida]`.
- Validación v3: si `tau` está presente, exigir
  `source_range.span == ceil(τ(span_salida))` exacto,
  `source_range.end <= available_samples`, tasas estrictamente
  positivas en el rango WSOLA seguro [0,5×, 2×] para diálogo
  (freeze/reverse quedan para la capa de efectos, no para el item),
  y el par A/V vinculado comparte `tau` idéntico (invariante de
  sincronía, como hoy comparte `source_range`).
- Render/preview muestrean la fuente en `inicio + floor(τ(t))`
  (floor para muestreo, contrato τ); paridad preview/export se
  mide como hoy. El diálogo se estira con WSOLA a la longitud
  exacta de salida; la geometría de cues vive en dominio de salida
  (ya es así desde la cuarta ola).
- Undo/redo y digest EXP-P2 no cambian: `tau` es parte del
  documento y del hash.
- Migración: v2 → v3 es aditiva; un lector v2 que reciba `tau`
  rechaza por `deny_unknown_fields` en vez de perder la velocidad
  en silencio. La proyección compatible (v2) de un documento con
  τ no identidad se abstiene nombrando los clips afectados.

## Criterio para retirar la abstención

1. Validación v3 con pruebas exactas de cobertura (ceil) en
   rampas lineales a trozos, incluidos bordes de frame.
2. Cámara lenta 0,5× cuyo span de salida excede la fuente
   verificada pero cuyo consumo τ no: aplica, journala, undo
   hash exacto, render muestrea la fuente correcta (píxel/muestra
   conocidos).
3. Aceleración 2× simétrica; τ fuera de [0,5×, 2×] en diálogo
   sigue absteniéndose con motivo.
4. Paridad preview/export medida con τ no identidad.

Hasta entonces, la abstención de la cuarta ola es el comportamiento
correcto: mejor nombrar el límite que truncar o inventar fuente.
