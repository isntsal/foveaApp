# Galería Visual — Fase 3: Rediseño `frontend-design` (`v1.2.0` candidato)

> **Rama:** `feat/ui-midcentury-editorial` · **Tema claro por defecto:** `Galería` (`Gallery`), con `Papel` y `Charcoal` mejorado de 3 niveles tonales · **Tipografías (máx. 2):** `Newsreader` 600 Latin (`23.84 kB`, `SIL OFL 1.1`, `0` peticiones externas) + `Segoe UI Variable Text` con `tabular-nums` (sin tercera fuente monoespaciada en UI) · **Fidelidad RGB:** `filter: none` verificado en el 100% de las imágenes · **Sin cambios en Rust ni IPC** (`crates/*` y `ui/src/bindings.ts` intactos).

---

## 1. Comparativa Antes (`v1.0.x`) vs. Después (`Galería` / `Charcoal` / `Papel`)

### Spotlight — *Night Cockpit* (`Charcoal` 3 niveles + Lista `84×62 px`)
- **Antes:** [before_fase2_01_spotlight_charcoal.png](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
- **Después (`1280×800`, `Charcoal`, `EN`, Lista con miniatura ampliada y resaltado verde translúcido):** [03_spotlight_charcoal_list_en.png](./galeria_fase3/03_spotlight_charcoal_list_en.png)

![Spotlight antes](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
![Spotlight Charcoal lista ampliada](./galeria_fase3/03_spotlight_charcoal_list_en.png)

### Tablero Espacial — Elevación con sombras, barra de zoom flotante y menú de tablero
- **Antes:** [before_fase3_03_canvas_lod2_640_selected_overlay.png](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
- **Después (`1280×800`, `Galería`, `ES`, sombras en tarjetas + zoom flotante inferior izquierdo + popover sin cajas anidadas):** [06_canvas_gallery_overlay_zoom_es.png](./galeria_fase3/06_canvas_gallery_overlay_zoom_es.png)

![Tablero antes](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
![Tablero Galería overlay y zoom flotante](./galeria_fase3/06_canvas_gallery_overlay_zoom_es.png)

### Descarga de Modelos (`SetupView`) — Lista sin bordes anidados ni `01`/`02`/`03`
- **Antes:** [before_fase4_01_onboarding_setup_paper.png](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
- **Después (`960×680`, `Galería`, `ES`, sin scroll vertical):** [09_setup_gallery_es.png](./galeria_fase3/09_setup_gallery_es.png)

![Setup antes](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
![Setup Galería sin scroll](./galeria_fase3/09_setup_gallery_es.png)

---

## 2. Cobertura completa: 3 vistas × 3 temas

### Spotlight — `Galería` (nuevo tema claro por defecto, `1280×800`, `ES`)
Blanco arquitectónico limpio, metadato tipográfico `OCR · Visual` sin badge bordeado, inspector derecho sin cajas bordeadas anidadas (`--surface-tint`), `Newsreader` en marca/título/valores del colofón y barra inferior despejada con `Atajos`, `EN`/`ES` y selector de tema.

![Spotlight Galería grid ES](./galeria_fase3/01_spotlight_gallery_grid_es.png)

### Spotlight — Búsqueda `DirectML` y popover `Atajos` (`1280×800`, `Galería`, `ES`)
Resaltado verde de marca translúcido en `<mark>`, popover agrupado de atajos por contexto con `<kbd>` de micro-radio `3px` y edición inline del atajo global `Alt+Space`.

![Spotlight búsqueda y popover Atajos](./galeria_fase3/02_spotlight_gallery_search_shortcuts_es.png)

### Spotlight — `Papel` (tercer tema seleccionable, `1280×800`, `ES`)
Se mantiene el tono papel editorial cálido con la misma jerarquía limpia de 3 superficies, micro-radios (`4px`/`6px`/`3px`) y pista `↵` dentro de `Abrir`.

![Spotlight Papel grid ES](./galeria_fase3/04_spotlight_paper_grid_es.png)

### Spotlight — Ventana compacta mínima (`680×460`, `Galería`, `ES`)
Vista previa conservada a `82px` sin aplastamiento flex, `overflow=0`, `sub13=0`, y acciones principales (`Abrir ↵`, `Copiar texto`, `Fijar al tablero`, `Mostrar en carpeta`) accesibles sin recortes.

![Spotlight compacto 680x460 Galería](./galeria_fase3/05_spotlight_compact_680x460_gallery_es.png)

### Tablero Espacial — `Charcoal`, menú desplegable y `Shortcuts` (`1280×800`, `EN`)
Barra superior despejada con selector desplegable en el título del tablero (`+ Board`, `Rename`, `Add all indexed`), un único CTA primario (`+ Add files`), zoom flotante inferior izquierdo y popover de atajos sin colisiones.

![Tablero Charcoal menú y atajos](./galeria_fase3/07_canvas_charcoal_boardmenu_en.png)

### Tablero Espacial — `Papel` compacto (`800×560`, `ES`)
Tarjetas con elevación táctil (`box-shadow` compartida en WebGL2, `16 KB` VRAM) y zoom flotante utilizable sin obstruir la navegación.

![Tablero Papel compacto 800x560](./galeria_fase3/08_canvas_paper_800x560_es.png)

### Descarga de Modelos — `Charcoal` (`960×680`, `ES`)
Separación tonal real de 3 niveles (`--bg-base`, `--bg-surface`, `--bg-elevated`), sin scroll vertical, sin numeración decorativa ni tercera fuente monoespaciada.

![Setup Charcoal ES](./galeria_fase3/10_setup_charcoal_es.png)

---

## 3. Verificación automatizada de QA y estrés WebGL2

- **Pruebas unitarias UI (`node --test`):** `7/7` aprobadas (`canvas.test.ts` + `highlight.test.ts`).
- **Svelte Check (`pnpm check`):** `0` errores, `0` advertencias.
- **Build Vite (`pnpm build`):** `518 ms` (`newsreader-latin-600-CUm5IKeY.woff2` `23.84 kB`).
- **Auditoría DOM en las 10 capturas (`680×460`, `800×560`, `960×680`, `1280×800`):**
  - `overflow=0` · `filtered=0` (`filter: none` en el 100% de `<img>`)
  - `sub13=0` (raíz `html { font-size: 16px }`, cero texto `< 13px`)
  - `upper=0` (100% *sentence case*, cero micro-etiquetas en `ALL CAPS`)
  - `mono=0` (máximo 2 familias tipográficas + `tabular-nums`)
  - `transAll=0` (transiciones explícitas `140–220ms`, respetando `prefers-reduced-motion`)
  - `overlays<=1` (`data-active-overlay="1"` solo cuando hay tarjeta activa)
  - `externalUrls=[]` · `consoleErrors=[]` · `fonts=["Fovea Serif"]`
- **Estrés WebGL2 (`1,000` tarjetas, sweep de 60 frames a `zoom=0.55`):** `60.03 FPS`, `p50=16.7 ms`, `p95=16.8 ms`, `max=16.9 ms`, VRAM pico `24,576,000 B` (`23.44 MiB / 128 MiB`), retícula `4,096 B`, textura de sombra compartida `16,384 B`.
