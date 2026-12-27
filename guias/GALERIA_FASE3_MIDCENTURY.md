# Galería Visual — Fase 3: Estética Mid-Century Editorial (`v1.2.0` candidato)

> **Rama:** `feat/ui-midcentury-editorial` · **Tipografía local offline:** `Newsreader` 600 Latin (`23,848 bytes`, `SIL OFL 1.1`, `0` peticiones externas) en marca, títulos, estados vacíos y valores del colofón (`.colophon-val` / `.overlay-cell-val`); `Segoe UI Variable Text` en rutas, extractos OCR y controles; `Cascadia Mono` reservada para atajos e insignias técnicas · **Fidelidad RGB:** `filter: none` verificado en el 100% de las imágenes.

---

## 1. Comparativa Antes (`v1.0.x`) vs. Después (Fase 3)

### Spotlight — Carbón / *Night Cockpit*
- **Antes:** [before_fase2_01_spotlight_charcoal.png](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
- **Después (Lista editorial `Ctrl+L` + `<mark>` ámbar + colofón de doble filete):** [02_spotlight_charcoal_list_en.png](./galeria_fase3/02_spotlight_charcoal_list_en.png)

![Spotlight antes](./galeria_fase3/before_fase2_01_spotlight_charcoal.png)
![Spotlight Night Cockpit lista editorial](./galeria_fase3/02_spotlight_charcoal_list_en.png)

### Tablero Espacial — *Passe-Partout*, retícula WebGL2 e inspector de doble filete
- **Antes:** [before_fase3_03_canvas_lod2_640_selected_overlay.png](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
- **Después (Retícula de puntos `4 KB` VRAM + indicador ámbar de nota + colofón):** [06_canvas_paper_passepartout_overlay.png](./galeria_fase3/06_canvas_paper_passepartout_overlay.png)

![Tablero antes](./galeria_fase3/before_fase3_03_canvas_lod2_640_selected_overlay.png)
![Tablero Paper passe-partout](./galeria_fase3/06_canvas_paper_passepartout_overlay.png)

### Onboarding / Setup — Composición *"Think small."* y `PP-OCRv6 Small`
- **Antes:** [before_fase4_01_onboarding_setup_paper.png](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
- **Después (Titular serif, doble filete, 3 pilares sin scroll a `960×680`):** [08_setup_thinksmall_paper.png](./galeria_fase3/08_setup_thinksmall_paper.png)

![Setup antes](./galeria_fase3/before_fase4_01_onboarding_setup_paper.png)
![Setup Mid-Century ES](./galeria_fase3/08_setup_thinksmall_paper.png)

---

## 2. Nuevas vistas y estados clave (Fase 3)

### Hoja de contacto *Passe-Partout* (`1280×800`, Papel, `ES`)
Láminas con margen de papel algodón `#FAF8F3`, insignias de laca (`OCR+Vis`, `OCR`, `Visual`), tipografía serif `Newsreader` y colofón de 3 columnas con filetes verticales de `1px`.

![Hoja de contacto Paper](./galeria_fase3/01b_spotlight_paper_contact_sheet_es.png)

### Resaltado `<mark>` ámbar en búsqueda OCR (`DirectML`)
Términos coincidentes resaltados con tinta cálida ámbar (`rgba(184,134,45,0.24)`) sin `{@html}`, insensible a tildes (`codigo` ↔ `código`) y con auto-scroll al primer acierto.

![Spotlight búsqueda DirectML](./galeria_fase3/01_spotlight_paper_grid_es.png)

### *Quick Look* interno (`Espacio` / clic en vista previa)
Visor interno enmarcado en *passe-partout* con navegación `←/→` entre resultados y colores RGB originales (`filter: none`).

![Quick Look interno](./galeria_fase3/03_spotlight_quicklook_paper.png)

### Ventana compacta mínima (`680×460`, Papel, `ES`)
Masthead en 2 filas sin recortes ni desborde horizontal (`overflow=0`) y resolución completa (`1280 × 720`) visible en el colofón.

![Spotlight compacto 680x460](./galeria_fase3/04_spotlight_compact_680x460_es.png)

### Estado vacío *"Think small."* (`1040×660`, Papel, `ES`)
Espacio negativo generoso, titular serif editorial y banda inferior de 3 columnas separadas por filetes de `1px`.

![Estado vacío Think small](./galeria_fase3/05_spotlight_empty_thinksmall_paper.png)

### Tablero compacto *Night Cockpit* (`800×560`, Carbón, `EN`, diagnóstico `Ctrl+Shift+D` activo)
Retícula de puntos adaptativa (`4 KB` VRAM), tarjetas *passe-partout* y telemetría técnica oculta tras `Ctrl+Shift+D`.

![Tablero Night Cockpit 800x560](./galeria_fase3/07_canvas_charcoal_800x560.png)

---

## 3. Verificación automatizada de QA visual y estrés WebGL2

- **Overflow horizontal:** `0 px` en las 9 capturas (`680×460`, `800×560`, `960×680`, `1040×660`, `1280×800`).
- **Imágenes con filtro CSS:** `0` (`filter: none` verificado en todas las etiquetas `<img>`).
- **Overlays DOM en Tablero:** máximo `1` (`data-active-overlay="1"`).
- **Peticiones de red externas:** `0` (`[]`).
- **Errores de consola/runtime:** `0` (`[]`).
- **Fuente local:** `newsreader-latin-600.woff2` (`23,848 bytes < 32 KB`, cargada como `"Fovea Serif"`).
- **Estrés WebGL2 (`1,000` tarjetas, sweep de 60 frames a `zoom=0.55`):** `59.98 FPS`, `p50=16.7 ms`, `p95=17.9 ms`, VRAM pico `23.44 MiB / 128 MiB`, retícula `4,096 B` (`4 KB`).
