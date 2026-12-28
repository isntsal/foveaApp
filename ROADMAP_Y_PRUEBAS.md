# Fovea — Hoja de Ruta y Bitácora de Pruebas

> **Rama estable:** `main` (etiqueta actual `v1.3.0`, base `v1.0.0`) · **Alcance actual:** Windows 10 y Windows 11 (`x64`)

## 1. Estado actual (`v1.2.0`)

- **Binario release local actualizado:** `%LOCALAPPDATA%\memex-dev\target\release\tauri-app.exe` (`21,397,504` B, recompilado con la interfaz `frontend-design`, `icon.ico` Lente/Ojo de 7 capas y bandeja adaptativa de Windows) + `memex-worker.exe` (usa datos locales de desarrollo en `%LOCALAPPDATA%\memex-dev\app_data`). *(La copia instalada en `%LOCALAPPDATA%\Fovea` sigue en `v1.0.0` hasta generar/reinstalar un nuevo paquete release).*
- **CDN de modelos (R2):** `https://models.usefovea.app` **activo** (`BASELINE_P2_FP16` con `PP-OCRv5 Mobile`, `312.21 MiB`, `6` archivos verificados por `SHA-256` con soporte `HTTP 206` reanudable, **sin tocar** hasta aprobación explícita). En entorno local de desarrollo (`%LOCALAPPDATA%\memex-dev\models\`) se promueve **`PP-OCRv6 Small` (`29.67 MiB`)** con respaldo de `v5` en `models_v5_backup\`.
- **Web pública:** `https://usefovea.app` en modo pausa **Private Beta** (sin enlaces de descarga). La landing completa permanece intacta en `landing/`.
- **Respaldo histórico Fases 0–4:** `%LOCALAPPDATA%\memex-dev\archive_fases_0_4.zip` (incluye `explicacion_fases/`, `docs/screenshots/` y `scripts/bench/`).
- **Referencia técnica:** [ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md](./ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md).
- **Guías operativas:**
  - [guias/CASO_DE_USO_Y_PRUEBAS.md](./guias/CASO_DE_USO_Y_PRUEBAS.md) — protocolo de pruebas manuales (*dogfooding*) paso a paso.
  - [guias/GUIA_CONTINUIDAD_Y_GIT.md](./guias/GUIA_CONTINUIDAD_Y_GIT.md) — flujo Git, subida privada a GitHub y prompt para nuevos chats.
  - [guias/BENEFICIOS_GITHUB_STUDENT_PACK.md](./guias/BENEFICIOS_GITHUB_STUDENT_PACK.md) — beneficios aplicables del GitHub Student Pack y auditoría de seguridad.

---

## 2. Comandos rápidos para la web (`usefovea.app`)

**Restaurar la landing pública completa (cuando estés listo):**
```powershell
npx --yes wrangler pages deploy .\landing --project-name=fovea-landing --branch=main
```

**Volver a modo pausa (`Private Beta`):**
```powershell
npx --yes wrangler pages deploy "$env:LOCALAPPDATA\memex-dev\landing_hold" --project-name=fovea-landing --branch=main
```

**Compilar instaladores release en local (overlay fuera del repo):**
```powershell
pnpm tauri build --config crates/tauri-app/tauri.conf.json --config "$env:LOCALAPPDATA\memex-dev\tauri.release.conf.json" --bundles nsis --bundles msi
```

---

## 3. Flujo de trabajo con Git

- **`main`:** versión estable verificada (etiquetada `v1.0.0`). No se experimenta directamente aquí.
- **Ramas locales por cambio:** cada mejora, corrección o experimento se desarrolla en una rama independiente:
  - `exp/<tema>` — pruebas experimentales descartables.
  - `feat/<tema>` — nuevas capacidades.
  - `fix/<tema>` — correcciones de bugs o fricciones encontradas en uso real.
- Solo cuando las pruebas en local convencen se hace *merge* a `main` y se etiqueta la nueva versión (`v1.0.1`, `v1.1.0`, etc.). Nada afecta a `usefovea.app` hasta desplegar explícitamente.

---

## 4. Hoja de ruta

1. **Dogfooding y refinamiento UX (Windows 10/11):** uso real diario durante 5–7 días con carpetas propias (capturas, PDFs, apuntes, portapapeles `Ctrl+V`, tablero espacial) y ajuste fino de fricciones.
2. **Validación en Windows 10:** comprobar instalación limpia, `DirectML.dll`, `Alt+Space` y WebView2 en un equipo o VM Windows 10.
3. **Promoción orgánica y firma de código:** video corto real (30–45 s), beta privada (10–25 personas), evaluación de firma de código Windows (*Azure Trusted Signing* para SmartScreen) y reapertura de `usefovea.app`.
4. **Expansión futura a macOS y Linux:** una vez estabilizada la experiencia en Windows, implementar las piezas aisladas tras `#[cfg(windows)]` (`(dev, ino)` en Unix, `CoreML`/CPU-CUDA y `libpdfium.dylib`/`.so`).

---

## 5. Bitácora de pruebas (*Dogfooding*)

| Fecha | Área | Hallazgo / Fricción | Prioridad | Estado |
| :--- | :--- | :--- | :---: | :--- |
| 2026-12-26 | Ventanas / Board | Spatial Board quedaba bloqueado e imposible de cerrar sin Task Manager (deadlock WebView2 en hilo principal). | Alta | Resuelto (`v1.0.1`): comandos async, creación off-thread, cierre limpio a tray (`< 80 MB`) y `Ctrl+Q`. |
| 2026-12-26 | Ingesta / Portapapeles | `Add folder` parecía vacío en Windows (`FOS_PICKFOLDERS`); pegar múltiples archivos (`Ctrl+V`) solo tomaba el último y fallaba en `.bin`. | Alta | Resuelto (`v1.0.1`): `Añadir archivos` + `Vigilar carpeta`, `CF_HDROP` Win32 multifichero, Drag & Drop y decodificación por firma en `memex-worker`. |
| 2026-12-26 | Worker / Búsqueda | Consola CMD emergente al escribir 1 letra; vectores sin compactar no se rehidrataban al reiniciar; falsos positivos por stopwords/ruido; búsqueda congelada 60 s cuando un PDF pesado indexaba de fondo. | Alta | Resuelto (`v1.0.1`): `CREATE_NO_WINDOW`, rehidratación en `MemexDb::open()`, prompt SigLIP 2 + filtro de contraste invariante + stopwords FTS5 + `query_worker` dedicado + streaming PDF página por página + watchdog con bandera `busy`. |
| 2026-12-26 | UX / Idioma | Interfaz solo en inglés sin cambio voluntario y dificultad para entender el flujo inicial. | Media | Resuelto (`v1.0.1`): selector `EN \| ES` sincronizado entre ventanas, diálogos Windows localizados y reescritura de [guias/CASO_DE_USO_Y_PRUEBAS.md](./guias/CASO_DE_USO_Y_PRUEBAS.md). |
| 2026-12-27 | Auditoría Fase 1 (Integridad, RAM, IPC, Windows, UI) | 21/22 hallazgos de [guias/AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md](./guias/AUDITORIA_BUGS_DESBORDES_Y_CODIGO_MUERTO.md): fantasmas offline (`BUG-01`), páginas huérfanas en PDFs reducidos (`BUG-02`), vectores zombis tras `remove_root` (`BUG-03`), framing/desync worker (`BUG-05`), `msedge`/fallback (`BUG-06`), comas en `reveal_unit` (`BUG-07`), LRU/`thumb` huérfanos (`BUG-08`), desbordes de texto/PDF/imágenes (`OVERFLOW-01/02/07`), prioridad invertida VRAM (`OVERFLOW-03`), barras responsivas y `ActiveCardOverlay` (`OVERFLOW-04`), glifos `BitmapFont` (`OVERFLOW-05`), rutas no-ASCII en `usearch` (`OVERFLOW-06`) y código desconectado (`DEAD-01..07`). | Alta | Resuelto (`v1.0.2`). *`BUG-04` (OCR en PDFs escaneados) reservado para Fase 2.* |
| 2026-12-27 | Motor OCR local (Fase 2) | `BUG-04` (PDFs escaneados sin OCR), recortes/pantallas anchas con pérdida en detector `960px`, orden de lectura en columnas y evaluación real `CER`/`WER` con `PP-OCRv6`. | Alta | Resuelto (`v1.1.0`). *`models/` local actualizado a `PP-OCRv6 Small`; R2 intacto en `v5`.* |
| 2026-12-27 | UI/UX, `frontend-design` e Icono Lente/Ojo (Fase 3) | Rediseño completo sobre estética editorial: nuevo tema claro por defecto `Galería`, `Papel` y `Charcoal` de 3 niveles tonales, máximo 2 familias tipográficas (`Newsreader` offline + `Segoe UI Variable Text` con `tabular-nums`), `0` texto `< 13px`, `0` `ALL CAPS`, `0` cajas bordeadas anidadas, barra inferior limpia con popover `Atajos`, barra de zoom flotante y sombras en Tablero Espacial, miniaturas ampliadas (`84×62 px`) en Lista (`Ctrl+L`), *Quick Look* (`Espacio`), `Alt+Space` en monitor del cursor y nuevo icono **Lente / Ojo Arquitectónico** (`BrandMark.svelte`, `favicon.svg`, `icon.ico` de 7 capas y bandeja adaptativa oscuro/claro en Windows). | Alta | Resuelto (`v1.2.0`). *`landing/` y R2 sin tocar.* |
| 2026-12-27 | Carpetas propias, transferencia *in-place* y fusión (Fase 4) | Migración retrocompatible `collections` / `collection_assets` (`WITHOUT ROWID`) / `saved_searches`, filtro `collection_id` (escaneo zero-copy `<= 4,096` + rango `rowid` en FTS5), comandos IPC tipados, exportación física opcional con consentimiento explícito, fusión ACID de carpetas y tableros (`+120 px`), barra lateral plegable `208px` (`Ctrl+Shift+E`) y selección múltiple (`Ctrl+Clic`/`Shift+Clic`). | Alta | Resuelto (`v1.3.0`). *`landing/` y R2 sin tocar.* |
| 2026-12-27 | Validación estadística y fallback CPU (`validation-and-cpu-fallback`) | Benchmark `golden_semantic_v2` (`88` activos / `140` consultas), `golden_corpus_v2` ampliado a `56` activos (`12` PDFs escaneados ES), flag `FOVEA_FORCE_CPU=1` + E2E Unicode + auditoría PE/MSI y [docs/PENDIENTES_PRE_RELEASE.md](./docs/PENDIENTES_PRE_RELEASE.md). | Alta | Resuelto (fusionado en `main` `bd28ef8`). |
| 2026-12-27 | Destilación `SigLIP 2 ES` + poda `64.5k` (Fase 5A / Track 5C) | Entrenamiento LoRA en Colab `L4` (`93,111` pares, visión congelada = `0` re-indexación), validación local de `P5A_INT8_SELECTIVE` (`ALL R@1 62.9% → 74.3%`, `ES R@1 47.1% → 67.1%`, `EN R@1 78.6% → 81.4%`, `21.0 ms` p50) y `Gate 2 100k` (`11.14 ms` media, `3.85 ms` por carpeta, `692.9 MB` pico). | Alta | Validado en `exp/colab-foundry-siglip-es` *(esperando aprobación para merge `v1.4.0`; R2 y `models/` sin tocar)*. |

---

## 6. Métricas de Fase 1 (`fix/core-audit-v1.0.2`) vs. `v1.0.1`

| Métrica | `v1.0.1` (baseline) | Fase 1 (`fix/core-audit-v1.0.2`) | Presupuesto |
| :--- | :--- | :--- | :--- |
| RAM en bandeja (`tauri-app.exe --tray`, 5 s) | `7.35–7.57 MB` privada / `31.9 MB` working set | **`7.42 MB` privada / `33.39 MB` working set** | `< 80 MB` |
| Búsqueda híbrida `100k` (`99,500` mmap + `500` delta) | mean `12.02 ms` · p50 `11.48 ms` · p95 `16.22 ms` | **mean `12.24 ms` · p50 `11.90 ms` · p95 `15.04 ms`** | `< 35 ms` |
| Rebuild `main.usearch` (`100k`, `0` GPU) | `39,172.8 ms` | **`24,449.7 ms`** | — |
| Pico RAM `memex-worker.exe` | `680.40 MB` | **`680.05 MB`** | `< 1.2 GB` |
| CLI idle RAM (5 s post-shutdown) | `4.39 MB` privada / `13.19 MB` working set | **`5.30 MB` privada / `28.52 MB` working set** | `< 25 MB` privada |
| `memex-worker` residual tras cerrar app | Ninguno | **`0` procesos** | `0` |
| Reporte Gate 2 local | `%LOCALAPPDATA%\memex-dev\gate2_report.json` | `%LOCALAPPDATA%\memex-dev\gate2_v102_report.json` | — |

---

## 7. Fase 2 (`feat/ocr-v6-pipeline`, candidato `v1.1.0`) — Motor OCR local, `BUG-04` y duelo `PP-OCRv5` vs. `PP-OCRv6`

### Cambios principales
- **`crates/core-inference/src/ocr.rs`:** pipeline `HighResTiled` (`960px` ventana, `192px` solapamiento, `max_side=4000`, `DbGeometry::DenseLines`, `split_column_gutters`, `split_line_gaps`, `ReadingOrder::TextColumns`, `width_bucketing`, `region_batch_size=16`), relleno estático por mediana de borde `[1,3,960,960]` con filtrado de centros fuera de `(eff_w, eff_h)` y autodetección `V6Small > V6Medium > V6Tiny > V5Mobile` (retrocompatible con `v5`).
- **`crates/core-indexer/src/pdf.rs` + `crates/memex-worker/src/main.rs` (`BUG-04`):** páginas PDF con `< 40` caracteres digitales se renderizan una sola vez a `1440px` (`needs_ocr = true`), reutilizando el bitmap para OCR diferido, miniaturas y SigLIP 2; nuevo flag `--ocr-variant`.
- **`crates/memex-cli/src/main.rs`:** métricas exactas `CER`/`WER` (Levenshtein), descarga local verificada por SHA-256 de `PP-OCRv6` Apache-2.0 (`download-ocr-v6`, `167.82 MiB` en `%LOCALAPPDATA%\memex-dev\models_v6\`, sin tocar `models\` ni R2), comando `ocr-duel` (imágenes + PDFs por estrato), `ocr-probe` ampliado y verificación OCR de `scanned_diagram_lowtext.pdf` en `gate2-bench`.

### Batería A — `golden_corpus` (58 assets, `140` tokens; baseline `v1.0.1` Gate 1 = `64.71%`)

| Variante (`cpu_avx2_4t`) | Hit rate | `ultrawide_diagram` | `dark_code` | `p50` | `p95` | Pico priv. | Post-drop |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `v5_mobile_legacy_cpu` | `96/140` (`68.57%`) | `50.0%` (`10/20`) | `54.05%` (`40/74`) | `723.4 ms` | `1073.8 ms` | `51.1 MB` | `27.0 MB` |
| `v5_mobile_tiled_cpu` | `100/140` (`71.43%`) | **`100.0%`** (`20/20`) | `45.95%` (`34/74`) | `1113.0 ms` | `4911.4 ms` | `56.1 MB` | `25.0 MB` |
| `v6_tiny_tiled_cpu` | **`110/140` (`78.57%`)** | **`100.0%`** (`20/20`) | **`59.46%`** (`44/74`) | **`379.4 ms`** | **`461.4 ms`** | **`50.5 MB`** | `28.5 MB` |
| `v6_small_tiled_cpu` | `109/140` (`77.86%`) | **`100.0%`** (`20/20`) | `58.11%` (`43/74`) | `966.0 ms` | `1097.3 ms` | `73.9 MB` | `25.7 MB` |
| `v6_medium_tiled_cpu` | `108/140` (`77.14%`) | **`100.0%`** (`20/20`) | `56.76%` (`42/74`) | `4395.6 ms` | `64186.9 ms` | `180.6 MB` | `27.0 MB` |

Probe `v6-small` (`limit 15`, `golden_corpus`): CPU AVX2 `31/46` (`67.39%`), `p50=3914.7 ms`, `peak=58.7 MB` vs. DirectML `31/46` (`67.39%`), `p50=7122.4 ms`, `peak=1504.3 MB` (`drop=440.7 MB`).

### Batería B — `golden_corpus_v2` (14 assets reales, `113` tokens; `CER`/`WER` sobre `local_01..04.png`)

| Configuración | Backend | Hit rate | `CER` | `WER` | `pdf_scanned` | `win_snip_lt960` | `p50` | `p95` | Pico priv. | Post-drop |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `v5_mobile_legacy` | CPU `4t` | `99/113` (`87.61%`) | `1.69%` | **`6.13%`** | `0.0%` (`0/5`) | `83.78%` | `718.3 ms` | `1014.8 ms` | **`42.0 MB`** | `22.8 MB` |
| `v5_mobile_tiled` | CPU `4t` | `105/113` (`92.92%`) | `2.17%` | `8.08%` | **`100.0%`** (`5/5`) | `91.89%` | `1173.5 ms` | `1738.1 ms` | `51.3 MB` | `24.9 MB` |
| `v6_tiny_tiled` | CPU `4t` | `106/113` (`93.81%`) | `2.31%` | `9.75%` | `80.0%` (`4/5`) | **`97.30%`** | **`378.6 ms`** | **`573.2 ms`** | `43.9 MB` | `24.6 MB` |
| **`v6_small_tiled`** | **CPU `4t`** | **`107/113` (`94.69%`)** | **`1.64%`** | `6.41%` | **`100.0%`** (`5/5`) | `91.89%` | `1070.8 ms` | `1649.8 ms` | `70.2 MB` | **`23.8 MB`** |
| `v6_medium_tiled` | CPU `4t` | `107/113` (`94.69%`) | `1.86%` | `6.96%` | **`100.0%`** (`5/5`) | `94.59%` | `4362.4 ms` | `47255.1 ms` | `175.9 MB` | `24.5 MB` |
| `v5_mobile_legacy` | DirectML | `99/113` (`87.61%`) | `2.04%` | `7.24%` | `0.0%` (`0/5`) | `83.78%` | `2395.8 ms` | `3147.7 ms` | `2035.7 MB` | `326.0 MB` |
| `v5_mobile_tiled` | DirectML | `105/113` (`92.92%`) | `2.17%` | `8.08%` | **`100.0%`** (`5/5`) | `91.89%` | `3881.2 ms` | `5957.4 ms` | `1343.1 MB` | `595.9 MB` |
| `v6_tiny_tiled` | DirectML | `106/113` (`93.81%`) | `2.31%` | `9.75%` | `80.0%` (`4/5`) | **`97.30%`** | `1904.8 ms` | `3073.3 ms` | `1053.7 MB` | `563.3 MB` |
| `v6_small_tiled` | DirectML | `107/113` (`94.69%`) | `1.64%` | `6.41%` | **`100.0%`** (`5/5`) | `91.89%` | `3943.6 ms` | `6279.5 ms` | `1938.5 MB` | `402.2 MB` |
| `v6_medium_tiled` | DirectML | `107/113` (`94.69%`) | `1.86%` | `6.96%` | **`100.0%`** (`5/5`) | `94.59%` | `8540.8 ms` | `11742.2 ms` | `2584.3 MB` | `297.3 MB` |

Desglose adicional `v6_small_tiled_cpu` en `golden_corpus_v2`: `local_real_code_es` `96.0%` (`24/25`, `CER=1.06%`, `WER=5.14%`), `local_real_ui_es` `100.0%` (`9/9`, `CER=5.82%`, `WER=14.58%`), `win_screen_dark` `94.74%` (`18/19`), `win_screen_light` `94.44%` (`17/18`), `win_snip_lt960` `91.89%` (`34/37`), `pdf_scanned` `100.0%` (`5/5`).

### Decisiones técnicas de Fase 2
- **Variante ganadora recomendada:** **`PP-OCRv6 Small` (`29.67 MiB`)** — mejor equilibrio global en capturas reales (`94.69%` hit rate, `CER=1.64%`, `pdf_scanned=100%`, `peak=70.2 MB`, `p50=1.07 s`). `v6_tiny` (`5.98 MiB`, `p50=379 ms`) queda como alternativa ultraligera; `v6_medium` (`132.24 MiB`) queda descartada por cola `p95=47–64 s` (`max=897 s` en Gate 1) sin mejora sobre `v6_small`. *`models\` y Cloudflare R2 (`models.usefovea.app`) permanecen en `v5` hasta aprobación explícita.*
- **Backend OCR (`OcrDevice`):** **se mantiene `OcrDevice::Cpu` (AVX2 `4t`)**. En `v6_small_tiled`, las salidas son numéricamente idénticas, pero DirectML es **`3.68×` más lento** (`p50=3943.6` vs `1070.8 ms`) y consume **`27.6×` más RAM privada** (`1938.5` vs `70.2 MB`, reteniendo `402.2 MB` tras liberar la sesión).
- **Compuerta Pista 5B (fine-tuning OCR en Colab Pro):** **NO necesaria (`PASS`)**. `v6_small_tiled_cpu` supera ambos umbrales en `golden_corpus_v2` (`94.69% >= 94.0%` y `CER 1.64% <= 3.0%`). Se reserva el cómputo de Colab Pro para la Pista 5A (`SigLIP 2 Text` bilingüe `EN ↔ ES`).

### Batería C — Gate 2 y RAM en bandeja vs. `v1.0.1` y `v1.0.2`

| Métrica | `v1.0.1` | `v1.0.2` (Fase 1) | Fase 2 (`feat/ocr-v6-pipeline`) | Presupuesto |
| :--- | :--- | :--- | :--- | :--- |
| RAM en bandeja (`tauri-app.exe --tray`, 5 s) | `7.35–7.57 MB` priv / `31.9 MB` WS | `7.42 MB` priv / `33.39 MB` WS | **`7.38 MB` priv / `20.5 MB` WS** | `< 80 MB` |
| Búsqueda híbrida `100k` (`99,500` mmap + `500` delta) | mean `12.02` · p50 `11.48` · p95 `16.22 ms` | mean `12.24` · p50 `11.90` · p95 `15.04 ms` | **mean `13.31` · p50 `13.03` · p95 `17.28 ms`** | `< 35 ms` |
| Rebuild `main.usearch` (`100k`, `0` GPU) | `39,172.8 ms` | `24,449.7 ms` | **`26,375.6 ms`** | — |
| Pico RAM `memex-worker.exe` (`SigLIP 2` + `v5` tiled) | `680.40 MB` | `680.05 MB` | **`713.71 MB`** | `< 1.2 GB` |
| CLI idle RAM (5 s post-shutdown) | `4.39 MB` priv / `13.19 MB` WS | `5.30 MB` priv / `28.52 MB` WS | **`4.87 MB` priv / `13.46 MB` WS** | `< 25 MB` priv |
| OCR PDF escaneado vía worker (`BUG-04`) | `0` chars | `0` chars | **`118` chars** (`failed: 0`, `3/3` págs.) | `> 0` chars |
| `memex-worker` residual tras cerrar app | `0` | `0` | **`0` procesos** | `0` |
| Reportes locales | `gate2_report.json` | `gate2_v102_report.json` | `gate2_v110_report.json`, `ocr_duel_{gate1_cpu,v2_cpu,v2_dml}.json` | — |

---

## 8. Fase 3 (`feat/ui-midcentury-editorial` → `v1.2.0`) — Rediseño `frontend-design` e Icono Lente/Ojo Arquitectónico

> **Galería visual Antes/Después:** [guias/GALERIA_FASE3_MIDCENTURY.md](./guias/GALERIA_FASE3_MIDCENTURY.md) (11 capturas + muestra de iconos y bandeja en `guias/galeria_fase3/`).

### Cambios principales
- **Sistema de temas y tipografía offline (`ui/src/theme.ts`, `ui/src/styles/tokens.css`, `ui/src/assets/fonts/`):** nuevo tema claro por defecto **`Galería` (`Gallery`)**, preservación de **`Papel`** y mejora de **`Charcoal`** con 3 niveles tonales reales (`--bg-base`, `--bg-surface`, `--bg-elevated`, `--surface-tint`, `--border-subtle`). Máximo **2 familias tipográficas** (`Newsreader` 600 Latin `23.84 kB` local offline + `Segoe UI Variable Text` con `tabular-nums`, sin tercera fuente monoespaciada en UI), `html { font-size: 16px }` (`0` texto `< 13px`), *sentence case* obligatorio (`0` micro-etiquetas `ALL CAPS`), micro-radios (`3/4/6px`), transiciones explícitas (`140–220ms`, respetando `prefers-reduced-motion`) y `filter: none !important` en toda imagen del usuario.
- **Spotlight (`ui/src/spotlight/`):** masthead de 2 filas sin recortes en `680×460` (`EN`/`ES`), inspector derecho sin cajas bordeadas anidadas (`--surface-tint`), vista **Lista (`Ctrl+L`)** con miniaturas ampliadas (`84×62 px`), resaltado `<mark>` verde de marca translúcido insensible a tildes (`highlight.ts`), metadato limpio `OCR · Visual` sin badge bordeado, ***Quick Look* interno (`Espacio` / clic en vista previa)**, pista `↵` en `Abrir`, barra inferior despejada con popover agrupado **`Atajos` / `Shortcuts`** (incluye edición inline de `Alt+Space`), selector de idioma y tema. Slot `--sidebar-slot-w` reservado para Fase 4.
- **Tablero Espacial WebGL2 (`ui/src/canvas/`):** barra superior despejada con menú desplegable en el título del tablero (`+ Tablero`, `Renombrar`, `Traer indexados`, `Eliminar`), único CTA primario (`+ Añadir archivos`), barra de zoom flotante inferior izquierda, textura compartida de sombra suave (`64×64`, `16,384 B` VRAM) para elevación en reposo/hover/arrastre, retícula de puntos editorial (`TilingSprite 32×32`, `4,096 B` VRAM), indicador de nota, multi-selección (`Shift+Clic` / `Shift+Arrastrar`) + alineación en rejilla (`G`), cámara persistente en `localStorage` por tablero, popover `ActiveCardOverlay` sin bordes anidados (`<= 1` overlay DOM) y diagnóstico oculto tras `Ctrl+Shift+D`.
- **Descarga de Modelos (`ui/src/onboarding/SetupView.svelte`):** lista con tinte sutil sin cajas anidadas ni numeración decorativa `01`/`02`/`03`, manifiesto `PP-OCRv6 Small` y ajuste vertical completo sin scroll a `960×680`.
- **Icono Lente / Ojo Arquitectónico (`viewBox="0 0 24 24"`, trazo `2.2`, iris `r=3.6`):** componente único [BrandMark.svelte](./ui/src/components/BrandMark.svelte) (`color: var(--ink)` explícito en `.brand-mark` `24×24` y `.empty-mark` `36×36`), favicon adaptativo [favicon.svg](./ui/public/favicon.svg) (`prefers-color-scheme`), iconos nativos regenerados (`32x32.png`, `128x128.png`, `128x128@2x.png`, `icon.png` `512px`, `icon.ico` de **7 capas** `16/24/32/48/64/128/256 px` en `tauri.conf.json`) e iconos transparentes `64×64` dedicados para la bandeja de Windows (`tray-icon-dark.png` / `tray-icon-light.png` según `SystemUsesLightTheme` vía `windows-sys` en `crates/tauri-app/src/lib.rs`, con fallback a `default_window_icon()`).
- **Ventana nativa (`crates/tauri-app/src/lib.rs`):** `Alt+Space` centra Spotlight en el monitor activo del cursor (`cursor_position` + `monitor_from_point`).

### QA visual automatizado, pruebas y estrés WebGL2 (`1,000` tarjetas)
- **Tests y compilación:** `cargo test --workspace` **`29/29`** aprobados (incluye `brand_and_tray_icons_are_valid` en `tauri-app`), `cargo fmt --check` limpio, `node --test` **`7/7`**, `pnpm check` `0` errores / `0` advertencias, `pnpm build` `916 ms` (`ui/dist/favicon.svg` emitido).
- **Auditoría DOM (`11` capturas en `680×460`, `800×560`, `960×680`, `1040×660`, `1280×800` + muestra `1280×860`):** `overflow=0`, `filteredImgs=0`, `sub13=0`, `upper=0`, `mono=0`, `transAll=0`, `overlays<=1`, `externalUrls=[]`, `consoleErrors=[]`, `fonts=["Fovea Serif"]`.
- **Estrés WebGL2 (`?view=canvas&stress=1000`, sweep `60` frames a `zoom=0.55`):** `59.23–60.03 FPS`, `p50=16.7 ms`, `p95=16.8–17.0 ms`, VRAM pico **`23.44 MiB / 128 MiB`**, retícula **`4,096 B`**, textura de sombra compartida **`16,384 B`**, `overlays=0`.

### Gate 2 (`SigLIP 2` + `PP-OCRv6 Small` local) y RAM en bandeja vs. `v1.0.1` / `v1.0.2` / `v1.1.0`

| Métrica | `v1.0.1` | `v1.0.2` (Fase 1) | `v1.1.0` (Fase 2, `v5` tiled) | `v1.2.0` (Fase 3, `v6_small` local) | Presupuesto |
| :--- | :---: | :---: | :---: | :---: | :---: |
| RAM en bandeja (`--tray`, 5 s) | `7.35–7.57 MB` / `31.9 MB` WS | `7.42 MB` / `33.39 MB` WS | `7.38 MB` / `20.5 MB` WS | **`7.58 MB` priv / `33.21 MB` WS** *(release final con icono 7 capas y tray adaptativo)* | `< 80 MB` |
| Búsqueda híbrida `100k` | mean `12.02` · p50 `11.48` · p95 `16.22 ms` | mean `12.24` · p50 `11.90` · p95 `15.04 ms` | mean `13.31` · p50 `13.03` · p95 `17.28 ms` | **mean `12.92` · p50 `12.50` · p95 `16.49 ms`** | `< 35 ms` |
| Rebuild `main.usearch` (`100k`) | `39,172.8 ms` | `24,449.7 ms` | `26,375.6 ms` | **`27,004.6 ms`** | — |
| Pico RAM `memex-worker.exe` | `680.40 MB` | `680.05 MB` | `713.71 MB` | **`721.31 MB`** | `< 1.2 GB` |
| CLI idle RAM (5 s) | `4.39 MB` / `13.19 MB` WS | `5.30 MB` / `28.52 MB` WS | `4.87 MB` / `13.46 MB` WS | **`4.77 MB` priv / `13.39 MB` WS** | `< 25 MB` priv |
| OCR PDF escaneado vía worker | `0` chars | `0` chars | `118` chars | **`111` chars** (`failed: 0`, `3/3` págs.) | `> 0` |
| `memex-worker` residual | `0` | `0` | `0` | **`0` procesos** | `0` |
| Reporte local | `gate2_report.json` | `gate2_v102_report.json` | `gate2_v110_report.json` | `gate2_v120_report.json` | — |

---

## 9. Fase 4 (`feat/fovea-folders-merge`, candidato `v1.3.0`) — Carpetas propias, transferencia *in-place* y fusión

> **Galería visual Antes/Después:** [guias/GALERIA_FASE4_CARPETAS_FUSION.md](./guias/GALERIA_FASE4_CARPETAS_FUSION.md) (`9` capturas en los 3 temas y tamaños compactos en `guias/galeria_fase4/`).

### Cambios principales
- **Persistencia retrocompatible (`core-db`, `memex-types`, `memex-cli`):** migración idempotente `CREATE TABLE IF NOT EXISTS` preservando el 100% de bases `memex.db` `v1.0.1–v1.2.0`: `collections` (`emerald | cobalt | ochre | carmine`), `collection_assets` (`WITHOUT ROWID`, `PRIMARY KEY (collection_id, asset_id)` e índice `idx_collection_assets_asset`) y `saved_searches`. `PRAGMA temp_store = MEMORY`, ampliación de `SearchFilter` con `collection_id: Option<i64>` y `UnitDetail` con `collection_ids`. Búsqueda híbrida filtrada usa `RoaringTreemap` + rango exacto `rowid >= min AND rowid <= max` en FTS5 + escaneo zero-copy `int8` (`get_ref().as_bytes()`) hasta `4,096` unidades (evitando la degradación de `usearch::filtered_search` a baja selectividad `1.6%`: `39.01 ms` → `7.40 ms`).
- **Comandos IPC tipados (`tauri-app` + `ui/src/bindings.ts` regenerado):** CRUD de carpetas (`list/create/rename/set_color/delete_collection`), asignación/remoción por lotes (`assign/remove_assets_to_collection`), transferencia *in-place* sin copias (`transfer_paths_to_collection`, `pick_files_for_collection`), exportación física opcional bajo consentimiento explícito con renombrado seguro ante colisión (`export_collection_to_folder`), `merge_collections` ACID con `INSERT OR IGNORE` + borrado en rango explícito, `merge_boards` desplazando nodos origen por `offset_x = (max_x_target + 120.0) - min_x_source`, `open_collection_in_board`, `populate_board_from_collection`, `pin_units_to_board`, `list/create/delete_saved_searches` y evento `CollectionsUpdatedEvent`.
- **UI en Spotlight y Tablero (`ui/src/*`):** barra lateral plegable `208px` (`Ctrl+Shift+E`, panel deslizante limpio en `<= 820px`) con *Todo el catálogo*, *Búsquedas fijadas*, *Carpetas de Fovea* (renombrado inline, 4 lacas, drop target desde Windows/tarjetas/carpetas, menú de acciones) y *Fuentes en disco*; selección múltiple (`Ctrl+Clic`/`Shift+Clic`) con barra contextual; diálogo reutilizable `MergeDialog.svelte` con etiquetas diferenciadas para carpetas/tableros; integración en Tablero (`Traer carpeta de Fovea…` y `Fusionar con otro tablero…`); y traducción completa `EN`/`ES` respetando tokens `v1.2.0` (`--lacquer-*`).

### Tests, QA visual, reglas duras y estrés WebGL2
- **Rust (`cargo test --workspace`):** **`37/37`** aprobadas (`core-db` `14/14` debug y `14/14` release, `core-indexer` `8/8`, `core-inference` `6/6`, `memex-cli` `1/1`, `tauri-app` `8/8`). `cargo fmt --check` limpio; `cargo clippy --workspace --all-targets` sin warnings nuevos (solo los 2 preexistentes).
- **Reglas duras (`cargo tree`):** `0` `tauri` en `memex-types`/`core-db`/`core-inference`/`core-indexer`; `0` dependencias directas de `ort`/`pdfium-render` en `tauri-app`. `landing/` y R2 sin tocar.
- **UI:** `node --test` **`12/12`**, `pnpm check` `0` errores / `0` advertencias, `pnpm build` `656 ms`.
- **Auditoría DOM (`9` capturas, `680×460` a `1280×800`):** `overflow=0`, `sub13=0`, `upper=0`, `mono=0`, `transAll=0`, `overlays=0`, `filtered=0`, `fontsLoaded=["Fovea Serif"]`, `consoleErrors=[]`, `externalUrls=[]`.
- **Estrés WebGL2 (`1,000` tarjetas, `60` frames a `zoom=0.55`, GPU hardware ANGLE):** **`60.00 FPS` (`59.995 FPS`)**, `p50=16.6 ms`, `p95=16.9 ms`, VRAM pico **`9.56 MiB / 128 MiB`**, retícula `4,096 B`, sombra compartida `16,384 B`.

### Gate 2 (`100k`), fusión, filtro por carpeta y RAM en bandeja vs. `v1.0.1–v1.2.0`

| Métrica | `v1.0.1` | `v1.0.2` (Fase 1) | `v1.1.0` (Fase 2) | `v1.2.0` (Fase 3) | Fase 4 (cand. `v1.3.0`) | Presupuesto |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| RAM en bandeja (`--tray`, 5 s) | `7.35–7.57 MB` / `31.9 MB` WS | `7.42 MB` / `33.39 MB` WS | `7.38 MB` / `20.5 MB` WS | `7.58 MB` / `33.21 MB` WS | **`7.62 MB` priv / `21.0 MB` WS** (`EXE 23.1 MB`) | `< 80 MB` |
| Búsqueda híbrida `100k` (sin filtro) | mean `12.02` · p95 `16.22 ms` | mean `12.24` · p95 `15.04 ms` | mean `13.31` · p95 `17.28 ms` | mean `12.92` · p95 `16.49 ms` | **mean `27.44` · p50 `26.17` · p95 `39.63 ms`** *(ver nota térmica)* | `< 35 ms` |
| Búsqueda híbrida `100k` (`collection_id`, `1,600` ítems) | — | — | — | — | **mean `7.40` · p50 `6.04` · p95 `13.85 ms`** | `< 35 ms` |
| `merge_collections` ACID (Windows NTFS) | — | — | — | — | **`1.568 ms`** *(aislado `1,000→600`)* · **`2.818 ms`** *(`gate2` `1,200→800`)* | instantáneo |
| Rebuild `main.usearch` (`100k`) | `39,172.8 ms` | `24,449.7 ms` | `26,375.6 ms` | `27,004.6 ms` | **`43,384.2 ms`** *(CPU throttled)* | — |
| Pico RAM `memex-worker.exe` | `680.40 MB` | `680.05 MB` | `713.71 MB` | `721.31 MB` | **`722.61 MB`** | `< 1.2 GB` |
| CLI idle RAM (5 s) | `4.39 MB` / `13.19 MB` WS | `5.30 MB` / `28.52 MB` WS | `4.87 MB` / `13.46 MB` WS | `4.77 MB` / `13.39 MB` WS | **`4.04 MB` priv / `13.21 MB` WS** | `< 25 MB` priv |
| OCR PDF escaneado vía worker | `0` chars | `0` chars | `118` chars | `111` chars | **`111` chars** (`failed: 0`, `3/3` págs.) | `> 0` |
| `memex-worker` residual | `0` | `0` | `0` | `0` | **`0` procesos** | `0` |
| Reporte local | `gate2_report.json` | `gate2_v102_report.json` | `gate2_v110_report.json` | `gate2_v120_report.json` | `gate2_v130_report.json` | — |

> *Nota sobre medición térmica:* la corrida completa de `gate2_v130_report.json` (`build = 43.4 s` vs. `27.0 s` en `v1.2.0`) registró estrangulamiento térmico del equipo (`Equilibrado` tras 13 min de compilaciones release), elevando temporalmente la búsqueda sin filtro (`mean 27.44 ms`); en el sondeo `20k` sin carga térmica, `lex_only` volvió a `5.98 ms` y `hybrid` a `6.90 ms`. Con el filtro `collection_id`, la búsqueda con `RoaringTreemap` + rango `rowid` en FTS5 + escaneo zero-copy `int8` alcanzó `mean=7.40 ms` / `p95=13.85 ms` incluso bajo esa misma condición.

---

## 10. Fase 5A (`exp/colab-foundry-siglip-es`, candidato `v1.4.0`) — Destilación Bilingüe `SigLIP 2 ES` + Validación Track 5C

Detalle completo en [docs/DIAGNOSTICO_FASE5_SIGLIP.md](./docs/DIAGNOSTICO_FASE5_SIGLIP.md).

- **Entrenamiento en Colab Pro (`L4`, `19 min`, visión congelada = `0` re-indexación):** `93,111` pares permisivos (`phiyodr/coco2017` + `opus-mt-en-es`, `google/smol`, `tatoeba` y `25,000` consultas cortas de escritorio/técnicas con `0` solapes literales con `golden_semantic_v2`), LoRA `r=16, alpha=32` en últimas 8 capas + `head`, poda BPE corregida a **`64,454` tokens** (`7,029` tokens españoles con diacríticos + cierre recursivo de `174,593` merges).
- **Validación local (`golden_semantic_v2`, 140 consultas, `SHA-256` verificado al 100%):**
  - **`P5A_INT8_SELECTIVE` (`174.57 MiB` texto+tok, ganador por defecto):** `ALL R@1 = 74.3%` (`+11.4 pp` vs `BASELINE_P2_FP16`, `+5.7 pp` vs `UNPRUNED_256K_FP16`), `MRR = 0.816`, `EN R@1 = 81.4%`, `ES R@1 = 67.1%` (`+20.0 pp`), `Cortas = 72.1%`, `Jerga = 82.6%`, `txt p50 = 21.0 ms`.
  - **`P5A_FP16` (`262.10 MiB`, alternativa conservada):** `ES R@1 = 74.3%` (`+27.2 pp`), `ES sin tilde = 72.3%`, brecha `EN − ES = -2.9 pp`, `txt p50 = 107.9 ms`.
- **Gate 2 `100k` y Fallback CPU (`staging_full`, `381.75 MiB` totales con `vision_model_fp16.onnx` + `PP-OCRv6 Small`):**
  - `cpu-fallback-e2e` (`FOVEA_FORCE_CPU=1`): `OK`, `0` fallos, `img_ocr=995 chars`, `pdf_ocr=620 chars`, pico `432.5 MB`, `Zero-Lock-In` verificado.
  - `gate2-bench 100k`: híbrida **`mean = 11.14 ms · p50 = 9.86 ms · p95 = 24.65 ms`**; por carpeta **`mean = 3.85 ms · p50 = 3.52 ms · p95 = 6.53 ms`**; pico worker **`692.91 MB`**; `SQLite integrity_check = true`; `Rename/Move` `0` GPU calls.
- **Estado CDN:** R2 (`models.usefovea.app`) y `%LOCALAPPDATA%\memex-dev\models\` siguen **sin tocar**; el borrador completo vive en `%LOCALAPPDATA%\memex-dev\models_candidate\models_v140_candidate.json`.
