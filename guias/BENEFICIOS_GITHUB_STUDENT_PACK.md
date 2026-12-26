# Beneficios del GitHub Student Developer Pack Aplicables a Fovea

Referencia filtrada específicamente para una aplicación **de escritorio local-first** (`Rust` + `Tauri v2` + `Svelte 5` + `PixiJS v8` + `ONNX Runtime`), descartando herramientas diseñadas solo para servidores cloud.

> **Principio rector de privacidad:** Fovea promete ejecución **100% offline y cero telemetría** en la app de escritorio. Ninguna herramienta externa de analítica, errores o monitoreo debe enviarse desde `tauri-app.exe`.

---

## 1. Corto plazo — Calidad, CI, pruebas y seguridad

| Beneficio | Qué incluye (Student Pack) | Cómo aprovecharlo en Fovea |
| :--- | :--- | :--- |
| **GitHub Pro** | Repositorio **privado**, protección en `main`, `GitHub Actions` (`3,000` min/mes), **Dependabot** y **Secret Scanning** | Respaldo seguro en privado, compilación automática de instaladores `.exe`/`.msi` en CI (y a futuro builds de macOS sin tener Mac) y alertas automáticas de dependencias y secretos filtrados. |
| **Microsoft Azure** | `\$100` en crédito (sin tarjeta) | Levantar unas horas una VM con **Windows 10** para validar compatibilidad real (`DirectML.dll`, `WebView2`, `Alt+Space`) antes de anunciar soporte oficial Windows 10 & 11. También enlaza a futuro con *Azure Trusted Signing* para reducir avisos de SmartScreen. |
| **DeepScan** | `6` meses gratis | Análisis estático de bugs de runtime, nulls y condiciones de carrera en `ui/` (`TypeScript` / `Svelte 5` / `PixiJS v8`). |
| **CodeScene** | Cuenta de estudiante para repos privados | Identificar hotspots y deuda técnica en `crates/` y `ui/` antes de escalar funcionalidades. |
| **Codecov** | Gratis en repositorios públicos y privados (con Student Pack) | Medir qué módulos de `core-db`, `core-indexer`, `core-inference` y `ui/canvas` tienen cobertura real de pruebas. |
| **Simple Analytics** | Plan Starter gratis por `1` año (`100k` vistas/mes) | Útil **solo en `usefovea.app`** cuando reabras la landing: analítica sin cookies ni banners, coherente con la privacidad de Fovea. **Nunca integrar en la app de escritorio.** |
| **1Password** / **Doppler** | `2` años gratis (`1Password`) / plan Team estudiante (`Doppler`) | Resguardar credenciales de Name.com, Cloudflare, R2 y futuras claves de firma de código o CI sin tocar el código fuente. |
| **GitHub Desktop** / **GitKraken** | Gratis (`GitHub Desktop`) / `6` meses Pro (`GitKraken`) | Interfaz visual opcional para revisar diffs, ramas locales y merges sin depender solo de la terminal. |

---

## 2. Mediano plazo — Lanzamiento público y comercialización

| Beneficio | Qué incluye (Student Pack) | Cuándo y cómo usarlo |
| :--- | :--- | :--- |
| **Stripe** | `\$25` en créditos de comisiones | Si decides cobrar licencia perpetua directa desde `usefovea.app`. Antes de elegir, compara contra *Paddle* o *Lemon Squeezy* (gestionan impuestos globales automáticamente como Merchant of Record). |
| **BrowserStack** / **LambdaTest** / **Polypane** | `1` año (`BrowserStack` Automate Mobile / `Polypane`) o plan Lite (`LambdaTest`) | Verificar la landing `usefovea.app` en móviles, distintos tamaños de pantalla y navegadores antes del lanzamiento público. |
| **POEditor** | Plan Plus gratis por `1` año | Si más adelante decides localizar la interfaz de Fovea a varios idiomas (`i18n`) manteniendo el inglés como base. |
| **Visme** / **IconScout** | `3` meses Starter (`Visme`) / `60` iconos mensuales (`IconScout`) | Recursos puntuales para material promocional o documentación web cuando Fovea salga de beta privada. |

---

## 3. Auditoría real de vulnerabilidades y privacidad (aclaración clave)

### Por qué **NO** usar **AstraSecurity** para Fovea
- **AstraSecurity** está pensada para **sitios web con servidor, APIs o WordPress** (firewall + escáner web).
- `usefovea.app` es una web **100% estática** servida por Cloudflare Pages, y **Fovea** es un binario de escritorio nativo (`Rust`/`Tauri`) — Astra no audita dependencias `Cargo.lock` ni ejecutables Windows.

### Qué **SÍ** audita vulnerabilidades reales en Fovea (100% gratis)
1. **`cargo-audit`** — escanea `Cargo.lock` contra la base oficial de vulnerabilidades (RustSec CVEs).
2. **`cargo-deny`** — además de CVEs, bloquea automáticamente dependencias con licencias incompatibles (`GPL`/`AGPL`), protegiendo el stack `MIT` / `Apache-2.0` / `BSD-3-Clause` / `Zlib`.
3. **`pnpm audit`** — audita dependencias JS/TS (`pixi.js`, `svelte`, `rbush`, `vite`, `@tauri-apps/cli`).
4. **GitHub Dependabot + CodeQL** (incluidos en **GitHub Pro**) — escaneo automático en cada rama y PR dentro del repositorio privado.

### Por qué **NO** integrar **Sentry**, **Datadog** ni **New Relic** en la app de escritorio
- `Sentry` envía reportes de errores por red a la nube, rompiendo la promesa de **100% offline y cero telemetría**. (Solo tendría sentido como opción 100% *opt-in* manual en el futuro, nunca activa por defecto.)
- `Datadog` y `New Relic` están diseñados para infraestructura de servidores y no aplican a una app local-first.

---

## 4. Descartados para Fovea (para evitar ruido)

No aportan valor al modelo arquitectónico local-first actual: `Heroku`, `MongoDB Atlas`, `Appwrite`, `Clerk`, `LocalStack`, `Camber`, `Deepnote`, `Xojo`, `Vaadin`, `Blockchair`, `Carto`, `Arduino`, `Adafruit`, `Zyte`, `GoRails`, `SymfonyCasts`, `Themeisle`.

---

## 5. Checklist de activación por etapa

- **Etapa actual (Dogfooding privado):**
  - [ ] Activar **GitHub Pro** y subir el repositorio en modo **Private**.
  - [ ] Activar **Dependabot alerts** y **Secret scanning** en el repo.
  - [ ] Configurar `cargo-audit`, `cargo-deny` y `pnpm audit` en local o en GitHub Actions.
  - [ ] Usar **1Password** (o **Doppler**) para almacenar credenciales sensibles fuera del disco en texto plano.
- **Pre-lanzamiento (Windows 10 & 11):**
  - [ ] Crear VM temporal de **Windows 10** en **Microsoft Azure** y validar instalación limpia + `DirectML` + `Alt+Space`.
  - [ ] Revisar `usefovea.app` en móvil/desktop con **Polypane** o **BrowserStack**.
  - [ ] Opcional: conectar **DeepScan** / **CodeScene** / **Codecov** sobre el repo privado.
- **Lanzamiento público y monetización:**
  - [ ] Activar **Simple Analytics** exclusivamente en `usefovea.app` (nunca en la app desktop).
  - [ ] Evaluar **Stripe** (`\$25` crédito) frente a un Merchant of Record (*Paddle* / *Lemon Squeezy*).
  - [ ] Evaluar **POEditor** si se abre soporte multi-idioma en la interfaz.
