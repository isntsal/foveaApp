# Conectar Fovea por MCP local (`stdio`, solo lectura)

`memex-cli mcp-serve` expone el índice local de Fovea mediante el protocolo **Model Context Protocol (JSON-RPC 2.0 sobre `stdin`/`stdout`)**, sin abrir puertos TCP/HTTP, 100% offline y en modo estricto de **solo lectura**:

- **Acceso concurrente seguro:** abre `memex.db` con `SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON` y carga `main.usearch` sin retener bloqueos `MapViewOfFile` en Windows, de modo que funciona en paralelo mientras `tauri-app.exe` está abierto o compactando el índice.
- **Worker perezoso:** `memex-worker.exe` solo se inicia cuando una consulta usa modo `"hybrid"` o `"visual"` y se apaga automáticamente tras el TTL de inactividad (por defecto `60 s`) o al cerrar `stdin`.
- **Protocolo limpio:** todos los diagnósticos se escriben en `stderr`; `stdout` emite únicamente mensajes JSON-RPC 2.0 válidos.
- **Zero-Lock-In:** nunca modifica, mueve ni duplica archivos del usuario ni escribe en SQLite.

---

## Ruta típica del binario en Windows

- **Desarrollo local:** `%LOCALAPPDATA%\memex-dev\target\release\memex-cli.exe`
  (por ejemplo: `C:\\Users\\TU_USUARIO\\AppData\\Local\\memex-dev\\target\\release\\memex-cli.exe`).
- **Compilación rápida:**
  ```powershell
  cargo build --release -p memex-cli
  ```

---

## Configuración en clientes MCP

Reemplaza `TU_USUARIO` por tu usuario de Windows (o apunta a la ruta donde hayas colocado `memex-cli.exe`).

### Claude Desktop
Archivo: `%APPDATA%\Claude\claude_desktop_config.json`

```json
{
  "mcpServers": {
    "fovea": {
      "command": "C:\\Users\\TU_USUARIO\\AppData\\Local\\memex-dev\\target\\release\\memex-cli.exe",
      "args": ["mcp-serve"]
    }
  }
}
```

### Cursor
Archivo: `.cursor/mcp.json` (por proyecto) o `%USERPROFILE%\.cursor\mcp.json` (global)

```json
{
  "mcpServers": {
    "fovea": {
      "command": "C:\\Users\\TU_USUARIO\\AppData\\Local\\memex-dev\\target\\release\\memex-cli.exe",
      "args": ["mcp-serve"]
    }
  }
}
```

### Antigravity
Archivo: `%USERPROFILE%\.gemini\antigravity\mcp_config.json`

```json
{
  "mcpServers": {
    "fovea": {
      "command": "C:\\Users\\TU_USUARIO\\AppData\\Local\\memex-dev\\target\\release\\memex-cli.exe",
      "args": ["mcp-serve"]
    }
  }
}
```

---

## Opciones opcionales de CLI

Si deseas indicar rutas explícitas (por ejemplo, una base de datos de pruebas o modelos alternativos), pásalas dentro de `"args"`:

```json
"args": [
  "mcp-serve",
  "--data-dir", "C:\\Users\\TU_USUARIO\\AppData\\Local\\Fovea\\data",
  "--models-dir", "C:\\Users\\TU_USUARIO\\AppData\\Local\\Fovea\\models",
  "--worker-exe", "C:\\Users\\TU_USUARIO\\AppData\\Local\\Fovea\\resources\\memex-worker.exe",
  "--idle-timeout-secs", "60"
]
```

Si omites los flags, `memex-cli mcp-serve` resuelve automáticamente `FOVEA_DATA_DIR`/`MEMEX_DATA_DIR`, `%LOCALAPPDATA%\Fovea\data` o `%LOCALAPPDATA%\memex-dev\app_data`.

---

## Herramientas expuestas (solo lectura)

| Herramienta | Parámetros | Qué devuelve |
| :--- | :--- | :--- |
| `search_fovea` | `query` (req), `mode` (`hybrid` \| `lexical` \| `visual`, default `hybrid`), `kind` opcional, `collection_id` opcional, `limit` (default `10`, máx `30`) | Ruta original, título, tipo, página (si es PDF), score y extracto OCR |
| `get_unit_detail` | `unit_id` (req) | Metadatos completos, texto OCR íntegro y nombres de colecciones/tableros asociados |
| `list_collections_and_boards` | *(ninguno)* | Colecciones, búsquedas guardadas y tableros con sus conteos |
| `get_board_items` | `board_id` (req) | Nodos del tablero ordenados con ruta original, nota adjunta y resumen |

---

## Prueba rápida desde PowerShell 5.1

```powershell
$exe = "$env:LOCALAPPDATA\memex-dev\target\release\memex-cli.exe"
$payload = @(
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"smoke","version":"1.0"}}}'
  '{"jsonrpc":"2.0","method":"notifications/initialized"}'
  '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_collections_and_boards","arguments":{}}}'
) -join "`n"

$payload | & $exe mcp-serve
```
