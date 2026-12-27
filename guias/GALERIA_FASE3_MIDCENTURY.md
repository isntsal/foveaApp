# Galería Visual — Fase 3: Rediseño `frontend-design` e Icono Lente/Ojo (`v1.2.0` candidato)

> **Rama:** `feat/ui-midcentury-editorial` · **Nuevo icono:** **Lente / Ojo Arquitectónico** (`viewBox="0 0 24 24"`, trazo `2.2`, iris `r=3.6`) unificado en `BrandMark.svelte`, `favicon.svg`, `icon.ico` (7 capas `16–256 px`), PNGs nativos e iconos dedicados de bandeja de Windows · **Tema claro por defecto:** `Galería` (`Gallery`), con `Papel` y `Charcoal` mejorado de 3 niveles tonales · **Tipografías (máx. 2):** `Newsreader` 600 Latin (`23.84 kB`, local offline) + `Segoe UI Variable Text` con `tabular-nums` (`mono=0`) · **Sin cambios en IPC** (`ui/src/bindings.ts` intacto).

---

## 0. Muestra del Icono Nativo, Bandeja de Windows y Marca Vectorial

Incluye el mosaico Charcoal en `256, 128, 64, 32 y 16 px` (`crates/tauri-app/icons/icon.ico` de 7 capas `16/24/32/48/64/128/256`, `32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png`), las variantes transparentes `64×64` de bandeja (`tray-icon-dark.png` y `tray-icon-light.png` según `SystemUsesLightTheme`) y la marca vectorial `BrandMark.svelte` sobre los 3 temas.

![Muestra icono y bandeja](./galeria_fase3/12_icon_and_tray_specimen.png)

---

## 1. Comparativa Antes (`v1.0.x`) vs. Después (`Galería` / `Charcoal` / `Papel`)

### Spotlight — *Night Cockpit* (`Charcoal` 3 niveles + Lista `84×62 px`)
- **Antes:** [before_fase2_01_spotlight_charcoal.png](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
- **Después (`1280×800`, `Charcoal`, `EN`, Lista ampliada + nuevo icono Lente/Ojo):** [03_spotlight_charcoal_list_en.png](./galeria_fase3/03_spotlight_charcoal_list_en.png)

![Spotlight antes](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
![Spotlight Charcoal lista ampliada](./galeria_fase3/03_spotlight_charcoal_list_en.png)

### Tablero Espacial — Elevación con sombras, barra de zoom flotante y menú de tablero
- **Antes:** [before_fase3_03_canvas_lod2_640_selected_overlay.png](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
- **Después (`1280×800`, `Galería`, `ES`, nuevo icono Lente/Ojo + sombras + zoom flotante):** [06_canvas_gallery_overlay_zoom_es.png](./galeria_fase3/06_canvas_gallery_overlay_zoom_es.png)

![Tablero antes](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
![Tablero Galería overlay y zoom flotante](./galeria_fase3/06_canvas_gallery_overlay_zoom_es.png)

### Descarga de Modelos (`SetupView`) — Lista sin bordes anidados ni `01`/`02`/`03`
- **Antes:** [before_fase4_01_onboarding_setup_paper.png](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
- **Después (`960×680`, `Galería`, `ES`, nuevo icono Lente/Ojo, sin scroll vertical):** [09_setup_gallery_es.png](./galeria_fase3/09_setup_gallery_es.png)

![Setup antes](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
![Setup Galería sin scroll](./galeria_fase3/09_setup_gallery_es.png)

---

## 2. Cobertura completa: 3 vistas × 3 temas + estado vacío

### Spotlight — `Galería` (nuevo tema claro por defecto, `1280×800`, `ES`)
![Spotlight Galería grid ES](./galeria_fase3/01_spotlight_gallery_grid_es.png)

### Spotlight — Búsqueda `DirectML` y popover `Atajos` (`1280×800`, `Galería`, `ES`)
![Spotlight búsqueda y popover Atajos](./galeria_fase3/02_spotlight_gallery_search_shortcuts_es.png)

### Spotlight — `Papel` (`1280×800`, `ES`)
![Spotlight Papel grid ES](./galeria_fase3/04_spotlight_paper_grid_es.png)

### Spotlight — Ventana compacta mínima (`680×460`, `Galería`, `ES`)
![Spotlight compacto 680x460 Galería](./galeria_fase3/05_spotlight_compact_680x460_gallery_es.png)

### Spotlight — Estado vacío con Lente/Ojo `36×36` (`1040×660`, `Galería`, `ES`)
`.empty-mark` con `color: var(--ink)` explícito para no heredar el gris atenuado de `.empty-state`.

![Spotlight estado vacío Lente/Ojo](./galeria_fase3/11_spotlight_empty_lens_gallery_es.png)

### Tablero Espacial — `Charcoal`, menú desplegable y `Shortcuts` (`1280×800`, `EN`)
![Tablero Charcoal menú y atajos](./galeria_fase3/07_canvas_charcoal_boardmenu_en.png)

### Tablero Espacial — `Papel` compacto (`800×560`, `ES`)
![Tablero Papel compacto 800x560](./galeria_fase3/08_canvas_paper_800x560_es.png)

### Descarga de Modelos — `Charcoal` (`960×680`, `ES`)
![Setup Charcoal ES](./galeria_fase3/10_setup_charcoal_es.png)

---

## 3. Verificación automatizada de QA, Rust e iconos

- **Iconos nativos y bandeja (`cargo test -p tauri-app`):** `6/6` aprobadas (`tests::brand_and_tray_icons_are_valid` verifica dimensiones `64×64`, esquina transparente, iris opaco, cabecera ICO de 7 capas y PNGs `32/128/256/512`).
- **Pruebas unitarias UI (`node --test`):** `7/7` aprobadas (`canvas.test.ts` + `highlight.test.ts`).
- **Svelte Check (`pnpm check`):** `0` errores, `0` advertencias.
- **Build Vite (`pnpm build`):** `888 ms` (`ui/dist/favicon.svg` emitido, `newsreader-latin-600-CUm5IKeY.woff2` `23.84 kB`).
- **Formato Rust (`cargo fmt --check`):** limpio (`0` diferencias).
- **Auditoría DOM en las 11 capturas (`680×460` a `1280×800`):**
  - `overflow=0` · `filtered=0` · `sub13=0` · `upper=0` · `mono=0` · `transAll=0` · `overlays<=1`
  - `externalUrls=[]` · `consoleErrors=[]` · `fonts=["Fovea Serif"]`
- **Estrés WebGL2 (`1,000` tarjetas, sweep de 60 frames a `zoom=0.55`):** `59.23 FPS`, `p50=16.7 ms`, `p95=17.0 ms`, `max=35 ms`, VRAM pico `24,576,000 B` (`23.44 MiB / 128 MiB`), retícula `4,096 B`, sombra compartida `16,384 B`.
