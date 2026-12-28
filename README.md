# Fovea

**Local-first multimodal visual memory, OCR search, and spatial board for Windows.**

[Download v1.4.0 for Windows (Free)](https://github.com/isntsal/foveaApp/releases/latest) · [Website (`usefovea.app`)](https://usefovea.app) · [Local MCP Setup](docs/MCP_SETUP.md)

Fovea indexes your screenshots, images, scanned PDFs, and Markdown notes **100% offline** — combining bilingual visual-semantic retrieval (**SigLIP 2 EN/ES**), high-resolution tiled OCR (**PP-OCRv6 Small**), full-text search (**SQLite WAL + FTS5 BM25**), and an infinite **WebGL2 Spatial Board** under a strict **Zero-Lock-In** architecture: your original files are never moved, duplicated, or modified on disk.

---

## Download & Install (Windows 10 / 11 x64)

Download the latest free native installer from [**GitHub Releases (`v1.4.0`)**](https://github.com/isntsal/foveaApp/releases/latest):

- **`Fovea_1.4.0_x64-setup.exe`** (`25.5 MiB`) — Standard NSIS installer *(recommended for most users)*.
- **`Fovea_1.4.0_x64_en-US.msi`** (`35.1 MiB`) — Windows Installer package.
- **`SHA256SUMS.txt`** — Verified checksums for both installers.

On first launch, Fovea downloads the SHA-256 verified local AI models (`381.8 MiB`, resumable) from `models.usefovea.app` and runs **100% offline** thereafter with zero telemetry.

---

## Interface — Architectural Monochrome (`v1.4.0`)

Fovea ships with three high-contrast themes (**Galería**, **Papel**, and **Charcoal**), an instant global Spotlight (`Alt+Space`), Fovea folders, and a GPU-accelerated spatial canvas.

### Spotlight — Galería (Light)
![Fovea Spotlight in Galería theme](docs/assets/spotlight_gallery.png)

### Spotlight — Charcoal (Dark)
![Fovea Spotlight in Charcoal theme](docs/assets/spotlight_charcoal.png)

### Spatial Board — WebGL2 Canvas
![Fovea Spatial Board in Charcoal theme](docs/assets/spatial_board_charcoal.png)

---

## Measured Benchmarks (`v1.4.0`)

All metrics were measured locally on Windows 11 x64 (`memex-worker` disposable subprocess + SQLite WAL + `usearch` HNSW):

| Metric | Measured Result | Notes |
| :--- | :---: | :--- |
| **Idle Tray RAM** | **`7.7 MB`** | `0` active inference workers after `60 s` idle TTL |
| **Hybrid Search Latency (`100k` units)** | **`< 10 ms`** | FTS5 BM25 + `usearch` HNSW INT8 with RRF fusion |
| **OCR Recall (Images + Scanned PDFs)** | **`96.3%`** | `PP-OCRv6 Small` with high-resolution tiled detection & reading order |
| **Bilingual Multimodal Retrieval (EN/ES)** | **`74.3% R@1` / `90.7% R@5`** | Distilled SigLIP 2 `P5A_INT8_SELECTIVE` (`64.5k` BPE) + frozen FP16 vision encoder |
| **File Integrity (Zero-Lock-In)** | **`100%` untouched** | Original paths, timestamps, and SHA-256 hashes preserved; zero sidecar files |

---

## Local MCP Server (Read-Only, `stdio`)

Fovea includes a built-in **Model Context Protocol** server (`memex-cli mcp-serve`) so local AI clients (**Claude Desktop**, **Cursor**, **Antigravity**) can search your visual/OCR catalog and inspect boards offline without opening any network port or locking the database:

- Strict read-only SQLite access (`SQLITE_OPEN_READ_ONLY` + `PRAGMA query_only = ON`).
- Lazy `memex-worker` lifecycle with automatic idle shutdown.
- Tools exposed: `search_fovea`, `get_unit_detail`, `list_collections_and_boards`, `get_board_items`.

See [docs/MCP_SETUP.md](docs/MCP_SETUP.md) for client configuration snippets and smoke tests.

---

## Architecture Overview

```text
crates/
├── memex-types      # Shared IPC, DB, and manifest types
├── core-db          # SQLite WAL + FTS5 BM25 + usearch HNSW + Markdown export
├── core-inference   # ONNX Runtime (DirectML / CPU fallback), SigLIP 2, PP-OCRv6
├── core-indexer     # NTFS watcher, PDFium rasterizer, WebP thumbs, resumable SHA-256 downloader
├── memex-worker     # Disposable inference subprocess (exits cleanly after 60 s idle)
├── memex-cli        # Diagnostics, benchmarks, and read-only MCP stdio server
└── tauri-app        # Native Windows tray app, global shortcut, custom thumb:// protocol
ui/                  # Svelte 5 + TypeScript + PixiJS WebGL2 spatial canvas
scripts/             # Windows release packager, PE DLL auditor, and Colab distillation scripts
```

---

## Development & Building (Windows x64)

### Prerequisites
- Rust toolchain (Edition 2024) + MSVC Build Tools
- Node.js 22+ and `pnpm`
- `pdfium.dll` placed under `%LOCALAPPDATA%\memex-dev\bin\pdfium.dll` (or passed via `-PdfiumDll`)

### Common Commands

```powershell
# Frontend typecheck and production build
pnpm check
pnpm build

# Rust workspace tests
cargo test --workspace

# Build release worker, CLI, and Windows installers (.msi / .exe) with app-local VC++ runtime
cargo build --release -p memex-worker -p memex-cli
powershell -ExecutionPolicy Bypass -File scripts/package-windows-release.ps1 -BuildBundle -IncludeVcRuntime
```

See [docs/MCP_SETUP.md](docs/MCP_SETUP.md) for local MCP integration details.

---

## License

Licensed under the **Apache License 2.0**.
