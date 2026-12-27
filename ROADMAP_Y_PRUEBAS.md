# Fovea — Hoja de Ruta y Bitácora de Pruebas

> **Rama estable:** `main` (etiqueta actual `v1.0.1`, base `v1.0.0`) · **Alcance actual:** Windows 10 y Windows 11 (`x64`)

## 1. Estado actual (`v1.0.1`)

- **Binario release local actualizado:** `%LOCALAPPDATA%\memex-dev\target\release\tauri-app.exe` + `memex-worker.exe` (usa datos locales de desarrollo en `%LOCALAPPDATA%\memex-dev\app_data`). *(La copia instalada en `%LOCALAPPDATA%\Fovea` sigue en `v1.0.0` hasta generar/reinstalar un nuevo paquete release).*
- **CDN de modelos (R2):** `https://models.usefovea.app` **activo** (`BASELINE_P2_FP16`, `312.21 MiB`, `6` archivos verificados por `SHA-256` con soporte `HTTP 206` reanudable).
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
