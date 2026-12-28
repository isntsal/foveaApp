# Pendientes Manuales Pre-Release — Fovea (Windows x64)

**Versión objetivo:** `v1.4.0` (sobre `main`).  
**Equipo de desarrollo donde se ejecutaron las pruebas automáticas:** Windows 11, Intel Core Ultra 7 155H, Intel Arc (`32.0.101.8801`), 16 GB RAM, con Microsoft Visual C++ Redistributable (`14.50.35719.0`) y toolchain Rust instalados.

---

## 1. Lo que SÍ quedó verificado automáticamente en este equipo

| Verificación | Resultado | Evidencia |
| :--- | :---: | :--- |
| **Fallback `DirectML → CPU` forzado (`FOVEA_FORCE_CPU=1`)** | OK | `memex-cli cpu-fallback-e2e` en ruta Unicode (`Carpeta de Prueba Año 2026 — Señalización`), imagen + PDF escaneado en español + nota `.md` con tildes y `ñ`: `directml_available=false`, `0` fallos, `img_ocr=995 chars`, `pdf_ocr=620 chars`, búsqueda híbrida válida, `sqlite_integrity_ok=true`, Zero-Lock-In intacto y pico `380.4 MB` (`< 1,200 MB`). Reporte: `%LOCALAPPDATA%\memex-dev\cpu_fallback_e2e_report.json`. |
| **Tabla de importaciones PE de binarios release** | OK (con hallazgo CRT) | `scripts/package-windows-release.ps1 -AuditOnly`: `onnxruntime*.dll` **no** aparece como dependencia externa (enlazado estáticamente dentro de `memex-worker.exe` vía `ort 2.0.0-rc.15`); `DirectML.dll` se empaqueta junto a `memex-worker.exe` en `resources/`; `pdfium.dll` se carga dinámicamente con ruta relativa a `current_exe()`. |
| **Prueba de arranque con `PATH` limpio** | OK | `memex-worker.exe` + `DirectML.dll` + `pdfium.dll` copiados a un sandbox aislado con `PATH=C:\Windows\System32;C:\Windows` y `FOVEA_FORCE_CPU=1`: `rc=0`, respuesta `text_embedding` de `768` dimensiones (`643` no-cero) y `ack` limpio al apagar. |
| **Resolución relativa de recursos en `tauri-app`** | OK | Test unitario `resolve_bundled_path_prefers_sibling_then_resources` en [`crates/tauri-app/src/state.rs`](../crates/tauri-app/src/state.rs) confirma prioridad `<exe_dir>` → `<exe_dir>\resources\` antes de cualquier ruta dev. |
| **Estructura del instalador MSI existente** | OK | `Fovea_0.1.0_x64_en-US.msi`: `tauri-app.exe` y `tauri_app_lib.dll` en `Fovea\`; `DirectML.dll`, `memex-worker.exe` y `pdfium.dll` en `Fovea\resources\`. |

### Hallazgos de empaquetado detectados y estado

1. **Dependencia de MSVC C++ Runtime (`MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll`, `VCRUNTIME140_1.dll`):**
   - `tauri-app.exe` importa dinámicamente `MSVCP140.dll` (`14.50.35719.0` en este equipo).
   - `memex-worker.exe` importa dinámicamente `MSVCP140.dll`, `MSVCP140_1.dll`, `VCRUNTIME140.dll` y `VCRUNTIME140_1.dll`.
   - `DirectML.dll` y `pdfium.dll` no requieren CRT externo.
   - **Acción recomendada pre-release:** ejecutar [`scripts/package-windows-release.ps1`](../scripts/package-windows-release.ps1) con `-IncludeVcRuntime` para copiar estas 4 DLLs app-local en `resources\` (y verificar `MSVCP140.dll` también al lado de `tauri-app.exe` o confirmar que el instalador declara/verifica el VC++ Redistributable x64) antes de distribuir a equipos Windows limpios.
2. **Overlay externo con ruta absoluta dev:**
   - `%LOCALAPPDATA%\memex-dev\tauri.release.conf.json` contenía una ruta absoluta local (`%LOCALAPPDATA%\memex-dev\bundle_stage\`).
   - Se añadió [`scripts/package-windows-release.ps1`](../scripts/package-windows-release.ps1), que resuelve `target_directory` vía `cargo metadata`, sincroniza `bundle_stage` y genera un overlay temporal dinámico cuando se usa `-BuildBundle` (incluyendo las DLLs CRT tanto en la raíz junto a `tauri-app.exe` como en `resources\` cuando se pasa `-IncludeVcRuntime`).
3. **Binarios e instaladores `v1.4.0` regenerados:**
   - Se regeneraron los binarios release (`memex-worker.exe`, `memex-cli.exe`, `tauri-app.exe`) y los instaladores `Fovea_1.4.0_x64_en-US.msi` y `Fovea_1.4.0_x64-setup.exe` mediante `scripts/package-windows-release.ps1 -BuildBundle -IncludeVcRuntime`.
4. **Versión del paquete alineada:**
   - [`Cargo.toml`](../Cargo.toml), [`crates/tauri-app/tauri.conf.json`](../crates/tauri-app/tauri.conf.json) y [`package.json`](../package.json) están alineados en `1.4.0`.

---

## 2. Matriz de pruebas que NO pueden ejecutarse en esta máquina

| Entorno | Motivo por el que no es verificable aquí | Qué riesgo cubre |
| :--- | :--- | :--- |
| **Windows Sandbox limpio (Windows 11 sin dev tools ni VC++ Redist)** | Esta máquina tiene `VC++ Redist 14.50`, Rust, WebView2 y drivers dev preinstalados. | Arranque de `tauri-app.exe` y `memex-worker.exe` sin `MSVCP140.dll` en `System32`, presencia de WebView2 Evergreen y permisos de instalación `currentUser`. |
| **VM sin GPU (Hyper-V / VirtualBox sin DirectML por hardware)** | Esta máquina posee GPU Intel Arc activa. | Detección real de ausencia de GPU DirectML sin `FOVEA_FORCE_CPU=1`, latencia CPU AVX2 real en hardware virtual y ausencia de crashes D3D12/DXGI. |
| **PC con GPU NVIDIA (RTX/GTX) o AMD (Radeon)** | Solo se dispone de Intel Arc (`32.0.101.8801`). | Compilación de shaders DirectML, pico de VRAM/RAM del worker (`< 1.2 GB`), precisión numérica FP16 y descarga determinista de memoria al cerrar el worker en drivers no-Intel. |

---

## 3. Protocolo paso a paso de validación manual pre-release

Ejecuta estos 6 pasos en **Windows Sandbox** (archivo `.wsb` con carpeta mapeada de solo lectura), en una **VM sin GPU** y en al menos una **PC con NVIDIA o AMD**.

### Paso 1 — Instalación limpia (`.msi` y `.exe` NSIS)
1. Copia `Fovea_<version>_x64_en-US.msi` y `Fovea_<version>_x64-setup.exe` al entorno limpio.
2. Ejecuta primero el instalador **NSIS (`.exe`)** y, en una segunda pasada limpia, el **MSI (`.msi`)**.
3. Verifica que SmartScreen no muestre errores inesperados (si aún no hay firma EV/OV, documentar el aviso esperado).
4. Comprueba el directorio instalado (`%LOCALAPPDATA%\Fovea\` en modo `currentUser` o `Program Files\Fovea\`):
   - Debe contener `tauri-app.exe`, `tauri_app_lib.dll` (si aplica) y la subcarpeta `resources\` con `memex-worker.exe`, `DirectML.dll` y `pdfium.dll` (más las DLLs CRT app-local si se construyó con `-IncludeVcRuntime`).
   - Verifica que `tauri-app.exe` abre sin errores de DLL faltante (`MSVCP140.dll`, `VCRUNTIME140.dll`, `WebView2Loader.dll`).

### Paso 2 — Primer arranque y descarga SHA-256 de modelos
1. Abre Fovea por primera vez con conexión a Internet y sin carpeta `%LOCALAPPDATA%\Fovea\models\`.
2. Confirma que aparece el asistente inicial apuntando a `models.usefovea.app` y muestra el progreso por archivo.
3. Pulsa **Pausar** a mitad de la descarga de un modelo grande (`vision_model_fp16.onnx` o `text_model_*.onnx`), comprueba que existe el archivo `.part` en `%LOCALAPPDATA%\Fovea\models\` y pulsa **Reanudar** (valida soporte HTTP `Range`).
4. Al finalizar, comprueba que todos los archivos quedan en estado verificado (`SHA-256` correcto, `0` archivos `.part` residuales) y que se creó `models.json`.

### Paso 3 — Indexación de imagen + PDF escaneado en español + ruta compleja
1. Crea una carpeta de prueba fuera de `Downloads`, por ejemplo:
   `C:\Pruebas Fovea\Año 2026 — Diseño & Señalización\`
2. Coloca dentro:
   - 1 captura PNG/JPG con texto legible en español e inglés (`Captura código oscuro — diseño año 2026.png`).
   - 1 PDF escaneado solo-imagen en español con tildes y `ñ` (`Especificación técnica — señalización año 2026.pdf`).
   - 1 nota Markdown UTF-8 (`Notas búsqueda rápida — ñandú.md`).
3. Calcula los hashes `SHA-256` previos en PowerShell:
   ```powershell
   Get-FileHash "C:\Pruebas Fovea\Año 2026 — Diseño & Señalización\*" -Algorithm SHA256
   ```
4. Añade la carpeta desde Fovea y espera a que el indicador de indexación llegue a `0` pendientes.
5. Verifica en `memex-worker.exe` (Administrador de tareas → Detalles → Memoria privada) que el pico durante el indexado permanece **por debajo de `1,200 MB`**.
6. Re-calcula `Get-FileHash` sobre los 3 archivos originales: los hashes, fechas y ubicaciones deben ser **idénticos** (Zero-Lock-In) y no deben existir archivos *sidecar* junto a ellos.

### Paso 4 — Búsqueda `Alt+Space` y Tablero Espacial
1. Cierra la ventana principal de Fovea (debe permanecer minimizada en la bandeja del sistema).
2. Pulsa el atajo global **`Alt+Space`**: Spotlight debe abrirse centrado y con el foco en el campo de búsqueda.
3. Prueba las siguientes consultas:
   - Sin tildes: `"codigo oscuro"`, `"busqueda rapida nandu"`, `"factura"`.
   - Con tildes: `"código oscuro"`, `"especificación técnica"`.
   - En inglés: `"dark code"`, `"technical document"`.
4. Confirma que se recuperan la imagen, el PDF escaneado y la nota con fragmentos OCR/texto coherentes y que al abrir una tarjeta se abre el archivo original.
5. Abre el Tablero Espacial (WebGL2) y confirma renderizado fluido sin pantalla negra ni errores de contexto WebGL en el equipo sin GPU / GPU externa.

### Paso 5 — Verificación de RAM en bandeja (`< 80 MB`) y `0` workers vivos
1. Cierra Spotlight y Tablero y espera **75 segundos** sin lanzar búsquedas ni indexar archivos (superando el TTL de inactividad de `60 s` de `memex-worker.exe`).
2. Ejecuta en PowerShell:
   ```powershell
   Get-Process tauri-app, memex-worker -ErrorAction SilentlyContinue |
     Select-Object Name, Id, @{N='PrivateMB';E={[math]::Round($_.PrivateMemorySize64/1MB,2)}}, @{N='WorkingSetMB';E={[math]::Round($_.WorkingSet64/1MB,2)}}
   ```
3. Criterios obligatorios:
   - `memex-worker`: **`0` procesos activos**.
   - `tauri-app` (bandeja en reposo): **`PrivateMB < 80 MB`**.

### Paso 6 — Desinstalación limpia
1. Desde **Configuración → Aplicaciones instaladas**, desinstala **Fovea**.
2. Confirma que:
   - Los binarios (`tauri-app.exe`, `resources\memex-worker.exe`, `DirectML.dll`, `pdfium.dll`), el acceso directo del menú Inicio y el proceso de bandeja desaparecen por completo.
   - Los archivos originales del usuario en `C:\Pruebas Fovea\Año 2026 — Diseño & Señalización\` siguen intactos (`Get-FileHash` idéntico).
   - Se decide y valida explícitamente la política sobre `%LOCALAPPDATA%\Fovea\` (conservar datos/modelos para reinstalaciones o documentar cómo eliminarlos manualmente).

---

## 4. Checklist final antes de publicar el release

- [x] Alinear `version = "1.4.0"` en [`Cargo.toml`](../Cargo.toml), [`crates/tauri-app/tauri.conf.json`](../crates/tauri-app/tauri.conf.json) y [`package.json`](../package.json).
- [x] Actualizar `default_expected_artifacts()` en [`crates/core-indexer/src/model_manager.rs`](../crates/core-indexer/src/model_manager.rs) con los 6 artefactos `v1.4.0` (`P5A_INT8_SELECTIVE` + `tokenizer_pruned.json` `64.5k` + `vision_model_fp16.onnx` + `PP-OCRv6 Small`) y sus hashes `SHA-256` verificados.
- [x] Reconstruir los instaladores `v1.4.0` con `powershell -ExecutionPolicy Bypass -File scripts/package-windows-release.ps1 -BuildBundle -IncludeVcRuntime` (DLLs CRT incluidas junto a `tauri-app.exe` y en `resources\`).
- [x] Publicar en `models.usefovea.app` (Cloudflare R2, bucket `fovea-models`) los 6 artefactos de `%LOCALAPPDATA%\memex-dev\models_candidate\staging_full\` y el manifiesto `models.json` (`release_id: "fovea-v1.4.0"`), verificados por HTTPS + `SHA-256`.
- [ ] Ejecutar el protocolo manual de la Sección 3 en Windows Sandbox limpio, VM sin GPU y PC con NVIDIA/AMD y registrar resultados (capturas, versión de driver y RAM en bandeja).
- [ ] Evaluar firma de código Authenticode para evitar advertencias de SmartScreen.

---

## 5. Post-`v1.4.0` (mejoras registradas)

- **Propuesta C — Plurales regulares del español en vocabulario SigLIP 2 podado:** incluir plurales frecuentes presentes en el vocabulario `256k` (`carros`, `coches`, etc.) en la siguiente iteración de poda/destilación BPE (ver [`docs/DIAGNOSTICO_FILTRO_CERO_RESULTADOS.md`](DIAGNOSTICO_FILTRO_CERO_RESULTADOS.md)).
