# Galería Visual — Fase 4: Carpetas de Fovea, Transferencia *in-place* y Fusión (`v1.3.0` candidato)

> **Rama:** `feat/fovea-folders-merge` · **Sistema de diseño:** `v1.2.0` (`Galería` por defecto, `Papel`, `Charcoal` de 3 niveles tonales) + 4 lacas (`--lacquer-emerald`, `--lacquer-cobalt`, `--lacquer-ochre`, `--lacquer-carmine`) · **Tipografías (máx. 2):** `Newsreader` 600 Latin (`23.84 kB` local offline) + `Segoe UI Variable Text` con `tabular-nums` (`mono=0`) · **IPC tipado:** `ui/src/bindings.ts` regenerado con `cargo test -p tauri-app export_bindings_to_disk`.

---

## 1. Comparativa Antes (`v1.2.0`) vs. Después (Fase 4)

### Spotlight — Barra lateral plegable (`208px`, `Ctrl+Shift+E`) con los 4 bloques
- **Antes (`v1.2.0`, `Galería`, `1280×800`, `ES`):** [01_spotlight_gallery_grid_es.png](./galeria_fase3/01_spotlight_gallery_grid_es.png)
- **Después (Fase 4, `Galería`, `1280×800`, `ES`, barra lateral activa):** [01_spotlight_gallery_sidebar_es.png](./galeria_fase4/01_spotlight_gallery_sidebar_es.png)

![Spotlight antes v1.2.0](./galeria_fase3/01_spotlight_gallery_grid_es.png)
![Spotlight Galería barra lateral Fase 4](./galeria_fase4/01_spotlight_gallery_sidebar_es.png)

### Spotlight — Vista Lista Editorial (`Ctrl+L`) + barra lateral en `Charcoal` (`EN`)
- **Antes (`v1.2.0`, `Charcoal`, `1280×800`, `EN`):** [03_spotlight_charcoal_list_en.png](./galeria_fase3/03_spotlight_charcoal_list_en.png)
- **Después (Fase 4, `Charcoal`, `1280×800`, `EN`, lista + carpetas):** [03_spotlight_charcoal_list_sidebar_en.png](./galeria_fase4/03_spotlight_charcoal_list_sidebar_en.png)

![Spotlight Charcoal antes v1.2.0](./galeria_fase3/03_spotlight_charcoal_list_en.png)
![Spotlight Charcoal lista y barra lateral Fase 4](./galeria_fase4/03_spotlight_charcoal_list_sidebar_en.png)

### Tablero Espacial — Menú desplegable con *Traer carpeta de Fovea…* y *Fusionar con otro tablero…*
- **Antes (`v1.2.0`, `Charcoal`, `1280×800`, `EN`):** [07_canvas_charcoal_boardmenu_en.png](./galeria_fase3/07_canvas_charcoal_boardmenu_en.png)
- **Después (Fase 4, `Charcoal`, `1280×800`, `EN`, carpetas de Fovea y fusión):** [07_canvas_charcoal_boardmenu_folders_en.png](./galeria_fase4/07_canvas_charcoal_boardmenu_folders_en.png)

![Tablero menú antes v1.2.0](./galeria_fase3/07_canvas_charcoal_boardmenu_en.png)
![Tablero menú carpetas y fusión Fase 4](./galeria_fase4/07_canvas_charcoal_boardmenu_folders_en.png)

---

## 2. Nuevos flujos de Fase 4 en los 3 temas y tamaños compactos

### Carpeta activa + selección múltiple (`Ctrl+Clic` / `Shift+Clic`) en `Papel` (`1280×800`, `ES`)
Barra contextual (`3 seleccionados`), acciones de carpeta (`Transferir archivos`, `Tablero`, `Fusionar…`, `Exportar…`) y botón `+` para fijar búsquedas.

![Spotlight Papel carpeta activa y selección múltiple](./galeria_fase4/02_spotlight_paper_folder_multiselect_es.png)

### Diálogo limpio de fusión de carpetas (`Galería`, `1280×800`, `ES`)
Resumen de conteos, aviso explícito *Zero-Lock-In* y elección *Absorber y eliminar origen* vs. *Mantener carpeta origen*.

![Diálogo fusionar carpetas](./galeria_fase4/04_spotlight_gallery_merge_dialog_es.png)

### Diálogo limpio de fusión de tableros (`Galería`, `1280×800`, `ES`)
Desplazamiento automático `+120 px` a la derecha sin solapes, preservando notas y opción *Mantener tablero origen*.

![Diálogo fusionar tableros](./galeria_fase4/08_canvas_gallery_merge_boards_es.png)

### Ventana compacta mínima `680×460` (`Galería`, `ES`, barra lateral plegada)
![Spotlight compacto 680x460 Galería](./galeria_fase4/05_spotlight_compact_680x460_gallery_es.png)

### Ventana compacta `800×560` (`Charcoal`, `ES`)
Las 4 acciones (`Abrir`, `Copiar texto`, `Fijar al tablero`, `Mostrar en carpeta`) y los controles de carpeta permanecen visibles sin scroll.

![Spotlight compacto 800x560 Charcoal](./galeria_fase4/06_spotlight_compact_800x560_charcoal_es.png)

### Tablero Espacial compacto `800×560` (`Papel`, `ES`)
![Tablero Papel compacto 800x560](./galeria_fase4/09_canvas_paper_800x560_es.png)

---

## 3. Verificación automatizada de QA, tests y estrés WebGL2

- **Rust workspace (`cargo test --workspace`):** **`37/37`** aprobadas (`core-db` `14/14`, `core-indexer` `8/8`, `core-inference` `6/6`, `memex-cli` `1/1`, `tauri-app` `8/8`, incluyendo migración `v1.2.0`, transferencia *in-place* sin copias, exportación con renombrado ante colisión, fusión de carpetas y fusión de tableros sin solapes).
- **UI (`node --test`):** **`12/12`** aprobadas (`canvas.test.ts` + `highlight.test.ts` + `selection.test.ts`).
- **Svelte Check (`pnpm check`):** `0` errores, `0` advertencias.
- **Build Vite (`pnpm build`):** `656 ms`, `0` advertencias CSS (`newsreader-latin-600-CUm5IKeY.woff2` `23.84 kB`).
- **Auditoría DOM (`%LOCALAPPDATA%\memex-dev\fase4_visual_qa.json`, `9` capturas):**
  - `overflow=0` · `sub13=0` · `upper=0` · `mono=0` · `transAll=0` · `overlays=0` · `filtered=0`
  - `fontsLoaded=["Fovea Serif"]` · `consoleErrors=[]` · `externalUrls=[]`
- **Estrés WebGL2 (`?view=canvas&stress=1000`, `60` frames a `zoom=0.55`, GPU hardware ANGLE):** **`60.00 FPS` (`59.995 FPS`)**, `p50=16.6 ms`, `p95=16.9 ms`, `max=39 ms`, VRAM pico **`10,027,008 B` (`9.56 MiB / 128 MiB`)**, retícula **`4,096 B`**, sombra compartida **`16,384 B`**, `overlays=0`.
