# Guía de Continuidad entre Chats, Ramas Git y Subida Privada a GitHub

Esta guía resuelve dos cosas:
1. Cómo continuar el refinamiento de **Fovea** en un **nuevo chat limpio** sin perder contexto.
2. Cómo trabajar con **ramas locales de Git** y subir el código a un repositorio **privado** de GitHub sin exponer datos ni publicar instaladores todavía.

---

## 1. Cómo se traslada tu rama de Git al cambiar de chat

**Git vive en tu disco local (`.git/`), no en la conversación.**
- Cuando abres un chat nuevo dentro del mismo workspace, el agente ve automáticamente tu rama activa, tus commits y tus cambios sin hacer nada especial.
- Si estás a mitad de una mejora en `fix/ajustes-spotlight` y cambias de chat, la rama sigue exactamente ahí. Solo basta pedirle al nuevo agente que revise `git status` y `git branch`.

---

## 2. Cuándo usar una rama de Git y cuándo NO hace falta

### SÍ crear una rama (`git switch -c ...`)
- Cambios en código fuente (`crates/` o `ui/`).
- Cambios en `landing/` (aunque no se desplieguen todavía a `usefovea.app`).
- Experimentos técnicos (ej. nuevos pesos de modelo, parámetros de búsqueda, cambios de diseño UI).
- Refactors o actualizaciones de dependencias.

### NO hace falta rama
- Usar Fovea instalada en `%LOCALAPPDATA%\Fovea`.
- Indexar tus carpetas personales o probar casos de uso (tus datos viven fuera del repositorio).
- Conversar ideas o planificar antes de editar archivos.
- Apuntar hallazgos breves en [ROADMAP_Y_PRUEBAS.md](../ROADMAP_Y_PRUEBAS.md) (se puede hacer directo en `main`).

### Flujo estándar de 4 pasos
```powershell
# 1. Crear una rama aislada desde main (prefijos: exp/, feat/, fix/)
git switch main
git switch -c fix/nombre-corto

# 2. Desarrollar y probar en local (sin tocar usefovea.app ni main)
git status
git add -A
git commit -m "fix: descripcion breve"

# 3A. Si los resultados convencen -> integrar en main
git switch main
git merge --no-ff fix/nombre-corto
git branch -d fix/nombre-corto

# 3B. Si el experimento NO convence -> descartar limpio sin ensuciar main
git switch main
git branch -D exp/nombre-corto
```

---

## 3. Prompt listo para copiar y pegar al abrir un nuevo chat

Con los documentos actuales del repositorio es **suficiente** para retomar el proyecto sin saturar el contexto. Pega este bloque como primer mensaje en el nuevo chat:

```text
Retomemos el refinamiento de Fovea (v1.0.0 baseline en Git local).
Lee únicamente estos archivos para contextualizarte sin re-investigar:
1. ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md
2. ROADMAP_Y_PRUEBAS.md
3. guias/GUIA_CONTINUIDAD_Y_GIT.md

(Lee guias/BENEFICIOS_GITHUB_STUDENT_PACK.md solo si vamos a tocar CI, auditoría de seguridad o herramientas externas.)

Ejecuta `git status` y `git branch` para confirmar el estado local.
Mantén las prohibiciones duras (0 `tauri` en crates core, 0 `ort`/PDFium en `tauri-app`, no editar `ui/src/bindings.ts` a mano, rutas fuera de OneDrive en `%LOCALAPPDATA%\memex-dev\`, tokens Mid-Century Editorial Precision).
Antes de editar código, crea una rama local (`exp/`, `feat/` o `fix/`) desde `main` y NO publiques cambios en `usefovea.app` hasta que yo lo apruebe.

Mi siguiente objetivo es: <describe aquí lo que probaste o quieres mejorar>.
```

---

## 4. Cómo subir el proyecto a GitHub en modo **PRIVADO**

### Qué se sube y qué NO se sube
- **SÍ se sube:** código fuente (`crates/`, `ui/`), `landing/`, `scripts/colab/`, `ARQUITECTURA_MAESTRA_MEMEX_LOCAL_FIRST.md`, `ROADMAP_Y_PRUEBAS.md`, `guias/` y `.cargo/config.toml.example`. Todo auditado sin rutas personales, sin correos, sin IDs de Cloudflare y sin secretos.
- **NO se sube (protegido por `.gitignore`):** `.cargo/config.toml`, `node_modules/`, `dist/`, `.wrangler/`, `bundle_stage/`, `target/`, `models/`, `*.onnx`, `*.usearch`, `*.db`, `__pycache__/`, `*.log`.

### Pasos para crear y subir el repositorio privado
1. En **github.com → New repository**:
   - Nombre sugerido: **`fovea`** (o `fovea-desktop`).
   - Visibilidad: **`Private`** *(importante para que nadie acceda ni instale nada todavía)*.
   - **No** marques *Add a README*, *Add .gitignore* ni *Choose a license* (el repo local ya los tiene).
2. Copia la URL HTTPS que te muestre GitHub (ej. `https://github.com/<tu-usuario>/fovea.git`) y ejecuta en PowerShell dentro de la carpeta del proyecto:
   ```powershell
   git remote add origin https://github.com/<tu-usuario>/fovea.git
   git push -u origin main
   git push origin v1.0.0
   ```
3. **Configuración recomendada en GitHub (1 minuto):**
   - Ve a **Settings → Code security** y activa **Dependabot alerts** y **Secret scanning**.
   - Ve a **Settings → Branches** y protege la rama **`main`** (opcional si trabajas solo, recomendado al usar PRs/CI).
   - **No** crees *GitHub Releases* ni publiques artefactos hasta que estés listo para abrir la beta.

*(Nota sobre desarrollo local en otro equipo: para compilar fuera de OneDrive, copia `.cargo/config.toml.example` a `.cargo/config.toml` y ajusta tu ruta `target-dir`. Para generar instaladores release, pasa `--config "$env:LOCALAPPDATA\memex-dev\tauri.release.conf.json"`.)*
