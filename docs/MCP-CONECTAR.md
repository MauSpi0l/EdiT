# Conectar EdiT por MCP (Muse, Codex, Claude Code)

EdiT no lleva IA dentro: el producto es determinista y funciona sin
conexión. MCP es solo la capa final para que, si quieres, Muse,
Codex o Claude Code te ayuden a editar hablando con EdiT por stdio.
La IA vive en ese cliente; EdiT ejecuta operaciones propias,
registra todo en el journal y deshace exacto.

## Arranque: tú eliges una vez, no apruebas cada operación

El servidor es el mismo binario de EdiT:

```text
douno-studio mcp-stdio                          # solo lectura, sin proyecto
douno-studio mcp-stdio MI_PROYECTO.journal      # lectura + preview del proyecto
douno-studio mcp-stdio MI_PROYECTO.journal --allow-edits
                                                # modo autónomo
```

- **Solo lectura** (por defecto): descubrir qué puede hacer EdiT,
  medir, proponer cortes y previsualizar ediciones. Nada se aplica.
- **Modo autónomo** (`--allow-edits`, lo activas tú una sola vez al
  arrancar): el cliente edita sin pedirte aprobación por operación.
  Cada edición entra como revisión nueva del journal, con undo
  exacto, y el inventario (qué entra / qué cambia / qué no entra)
  queda registrado; registrar no bloquea.
- **Línea roja, también en autónomo:** nunca se borran ni se
  sobrescriben tus archivos originales y nunca se publica sin ti.
  Esas acciones se rechazan siempre, con error nombrado
  (`mcp.linea_roja`).
- El proyecto vinculado y el permiso se fijan al arrancar; ningún
  mensaje del cliente puede cambiarlos ni pasar rutas de archivos.

## Espacios: Luma y DOUNO

La misma sesión trabaja en dos espacios conmutables sin perder
estado: **Luma** (rápido e intuitivo, asistentes) y **DOUNO**
(profesional: catálogo completo y paneles expertos, p. ej. la
medición de color antes/después `project_color_preview` solo está
en DOUNO).

## Pegar y listo

Sustituye `douno-studio` por la ruta de tu binario y
`MI_PROYECTO.journal` por tu proyecto. Quita `--allow-edits` si
quieres solo lectura.

### Claude Code

En `.mcp.json` del proyecto (o con `claude mcp add`):

```json
{
  "mcpServers": {
    "edit": {
      "command": "douno-studio",
      "args": ["mcp-stdio", "MI_PROYECTO.journal", "--allow-edits"]
    }
  }
}
```

### Codex

En `~/.codex/config.toml`:

```toml
[mcp_servers.edit]
command = "douno-studio"
args = ["mcp-stdio", "MI_PROYECTO.journal", "--allow-edits"]
```

### Muse

En la configuración MCP de Muse, mismo bloque `mcpServers`:

```json
{
  "mcpServers": {
    "edit": {
      "command": "douno-studio",
      "args": ["mcp-stdio", "MI_PROYECTO.journal", "--allow-edits"]
    }
  }
}
```

## Dirigir con un prompt: referencia → bloques → construcción

La forma fácil de usarlo no es programar: es dirigir. En la ventana
de conexión IA de EdiT escribes qué quieres en tus palabras —
«hazlo como esta referencia, con mi material»— y pasa esto:

1. **Estudiar la referencia.** La IA externa y EdiT estudian juntos
   el vídeo de referencia (estilo por referencia): ritmo de planos,
   paleta de color, volumen y formato quedan como perfil de estilo
   compartible. Nunca entra su contenido ni su música; tu material
   toma el estilo, no la copia.
2. **Apilar bloques con profesionalismo.** Sobre ese perfil se
   apilan bloques en orden profesional: estudiar referencia → elegir
   escenas y ritmo de cortes (beat, compás, frase o sección según
   acompañe la escena) → color profundo por escena → títulos y
   Motion Graphics → sonido → previsualizar con inventario → aplicar.
   Cada bloque lleva una intención en lenguaje llano; los parámetros
   técnicos los resuelve EdiT desde el perfil y tu material.
3. **EdiT construye.** En modo autónomo (activado por ti una vez),
   EdiT ejecuta la pila por MCP sin pedir aprobación por operación.
   Cada bloque queda registrado en el inventario (entra / cambia /
   no entra, con motivo) y aplicado como revisión del journal, con
   undo exacto si algo no te gusta.

La ventana es backend oculto: ves tu prompt, el estado en lenguaje
llano y el avance bloque a bloque. No ves digest, transporte, JSON
ni nombres de herramientas, y no necesitas programar nada. La línea
roja sigue vigente también dirigiendo por prompt: si el prompt pide
borrar originales o publicar, se rechaza con `mcp.linea_roja`; eso
lo haces tú en persona. En solo lectura el mismo flujo registra el
plan y previsualiza, pero el bloque de aplicar no entra.

## Qué puede hacer el cliente

| Herramienta | Qué hace | Permiso |
|---|---|---|
| `discover_compact` | Descubrir operaciones e inventario entra/no-entra | lectura |
| `negotiate_compact` | Comprobar operaciones disponibles del catálogo | lectura |
| `execute_compact` | Cálculos de lectura (color, ritmo, geometría, identidad) | lectura |
| `editorial_batch` | Proponer cortes/acentos desde el ritmo; propone, no aplica | lectura |
| `project_status` | Estado del proyecto: revisión, pistas, clips | lectura, con proyecto |
| `project_preview` | Previsualizar una edición y registrar su inventario | lectura, con proyecto |
| `project_color_preview` | Medir color antes/después en un fotograma real (DOUNO) | lectura, con proyecto |
| `project_commit` | Aplicar la edición al journal, con undo exacto | solo modo autónomo |

El catálogo de operaciones de lectura (interpolación, comparación de
escenas, puntuación editorial, geometría…) se descubre con
`discover_compact`; lo que muta el proyecto solo entra por
preview/commit sobre el journal, y lo que aún no tiene ejecutor se
abstiene con motivo, nunca se sustituye en silencio.

## Errores con nombre, sin sorpresas

Entradas inválidas se rechazan sin aplicar nada y con código
estable: `mcp.herramienta_desconocida`, `mcp.campo_desconocido`,
`mcp.campo_faltante`, `mcp.numero_no_finito` (NaN/infinito),
`mcp.solo_lectura`, `mcp.sin_journal`, `mcp.fuera_de_espacio`,
`mcp.linea_roja`. El modelo que valida esto vive en
`crates/studio-runtime/src/superficie_mcp.rs`, con pruebas.

## Límites honestos

- El transporte real sigue siendo `local_agent.rs`; este paquete
  añade el modelo de superficie (espacios, permisos, inventario,
  validación, snippets) probado por unit tests. Enchufar el modelo
  al transporte (que `tools/list` responda con el descubrimiento
  Luma/DOUNO y que cada llamada registre su inventario) es el paso
  de integración siguiente, fuera de este paquete.
- Sin proyecto vinculado no hay edición posible, ni en autónomo.
- Publicar y borrar originales no existen como herramientas: no es
  un permiso que falte, es la línea roja.
