<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { commands, events } from "../bindings";
  import type {
    AssetKind,
    IndexingProgress_Serialize as IndexingProgress,
    SearchFilter_Deserialize as SearchFilter,
    SearchHit_Serialize as SearchHit,
    UnitDetail_Serialize as UnitDetail,
  } from "../bindings";

  type FilterChoice = "all" | AssetKind;
  type ThemeChoice = "auto" | "paper" | "charcoal";

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let query = $state("");
  let filterKind = $state<FilterChoice>("all");
  let hits = $state<SearchHit[]>([]);
  let selectedIndex = $state(0);
  let detail = $state<UnitDetail | null>(null);
  let elapsedMs = $state(0);
  let usedSemantic = $state(false);
  let totalUnits = $state(0);
  let shortcutLabel = $state("Alt+Space");
  let toast = $state<string | null>(null);
  let errorMessage = $state<string | null>(null);
  let pastedPreviewUrl = $state<string | null>(null);
  let progress = $state<IndexingProgress | null>(null);
  let theme = $state<ThemeChoice>("paper");

  let inputEl: HTMLInputElement | undefined = $state();
  let gridEl: HTMLDivElement | undefined = $state();
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let searchToken = 0;

  const selectedHit = $derived(hits[selectedIndex] ?? null);

  function basename(relPath: string): string {
    const parts = relPath.split(/[\\/]/);
    return parts[parts.length - 1] || relPath;
  }

  function thumbUrl(size: 256 | 640, key: string): string {
    return `http://thumb.localhost/${size}/${key}.webp`;
  }

  function rgbHex(value: number | null): string {
    if (value === null || value === undefined) return "var(--surface-subtle)";
    return `#${(value & 0xffffff).toString(16).padStart(6, "0")}`;
  }

  function currentFilter(): SearchFilter {
    return {
      root_id: null,
      kind: filterKind === "all" ? null : filterKind,
    };
  }

  function showToast(msg: string) {
    toast = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toast = null;
    }, 2000);
  }

  function applyTheme(next: ThemeChoice) {
    theme = next;
    try {
      localStorage.setItem("fovea-theme", next);
    } catch {
      // ignore storage errors
    }
    if (next === "paper") {
      document.documentElement.removeAttribute("data-theme");
    } else {
      document.documentElement.setAttribute("data-theme", next);
    }
  }

  function cycleTheme() {
    const order: ThemeChoice[] = ["paper", "charcoal", "auto"];
    const next = order[(order.indexOf(theme) + 1) % order.length];
    applyTheme(next);
  }

  function themeLabel(choice: ThemeChoice): string {
    if (choice === "paper") return "Paper";
    if (choice === "charcoal") return "Charcoal";
    return "Auto";
  }

  // Safe static preview fixture shown ONLY when opened outside Tauri (e.g. browser visual QA).
  function makePreviewDemo(): { hits: SearchHit[]; details: Record<number, UnitDetail> } {
    const escXml = (s: string) =>
      s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    const svgPlate = (bg: string, fg: string, title: string, lines: string[]) => {
      const body = lines
        .map(
          (l, idx) =>
            `<text x="24" y="${108 + idx * 32}" fill="${fg}" font-family="Consolas,monospace" font-size="18">${escXml(l)}</text>`,
        )
        .join("");
      return `data:image/svg+xml;utf8,${encodeURIComponent(
        `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="480" viewBox="0 0 640 480">
          <rect width="640" height="480" fill="${bg}"/>
          <rect x="0" y="0" width="640" height="48" fill="#232622"/>
          <text x="24" y="30" fill="#ECEAE4" font-family="Segoe UI,sans-serif" font-size="16" font-weight="600">${escXml(title)}</text>
          ${body}
        </svg>`,
      )}`;
    };

    const hitsData: SearchHit[] = [
      {
        unit_id: 1,
        asset_id: 1,
        root_id: 1,
        rel_path: "crates/core-inference/env.rs",
        kind: "image",
        unit_index: 0,
        score: 0.032,
        rank_vec: 1,
        rank_lex: 1,
        thumb_key: svgPlate(
          "#1B1D1A",
          "#4CA98A",
          "code_01_rust_directml.png",
          [
            "Session::builder(&env)?",
            "  .with_memory_pattern(false)?",
            "  .with_parallel_execution(false)?",
            "  .commit_from_file(model_path)?;",
          ],
        ),
        dominant_rgb: 0x1b1d1a,
        snippet: "DirectML session with memory pattern disabled and commit_from_file.",
      },
      {
        unit_id: 2,
        asset_id: 2,
        root_id: 1,
        rel_path: "diagrams/ingestion_pipeline.png",
        kind: "image",
        unit_index: 0,
        score: 0.029,
        rank_vec: 2,
        rank_lex: 3,
        thumb_key: svgPlate(
          "#F3F1EC",
          "#1F5E4B",
          "Ingestion Pipeline",
          [
            "[ NTFS Watcher ]  ->  [ Queue <= 4 ]",
            "[ Worker FP16  ]  ->  [ SQLite WAL ]",
            "Zero-Lock-In · 60s idle unload",
          ],
        ),
        dominant_rgb: 0xf3f1ec,
        snippet: "Ingestion pipeline diagram from NTFS watcher to SQLite WAL.",
      },
      {
        unit_id: 3,
        asset_id: 3,
        root_id: 1,
        rel_path: "specs/architecture_diagrams.pdf",
        kind: "pdf",
        unit_index: 1,
        score: 0.027,
        rank_vec: 3,
        rank_lex: 2,
        thumb_key: svgPlate(
          "#FAF9F6",
          "#171816",
          "architecture_diagrams.pdf (p. 2)",
          [
            "Vector Pipeline & Memory Curve",
            "Worker Peak: 680.4 MB (< 1.2 GB)",
            "Idle Tray Target: < 80 MB",
          ],
        ),
        dominant_rgb: 0xfaf9f6,
        snippet: "Vector pipeline diagram and worker memory lifecycle curve.",
      },
      {
        unit_id: 4,
        asset_id: 4,
        root_id: 1,
        rel_path: "notes/release_notes.md",
        kind: "text",
        unit_index: 0,
        score: 0.024,
        rank_vec: null,
        rank_lex: 4,
        thumb_key: null,
        dominant_rgb: null,
        snippet:
          "Local-first multimodal retrieval under 15 ms using SQLite WAL, FTS5 BM25, usearch HNSW mmap, and disposable workers.",
      },
      {
        unit_id: 5,
        asset_id: 5,
        root_id: 1,
        rel_path: "sql/schema_wal.png",
        kind: "image",
        unit_index: 0,
        score: 0.022,
        rank_vec: 5,
        rank_lex: 5,
        thumb_key: svgPlate(
          "#1B1D1A",
          "#ECEAE4",
          "code_04_sql_schema.png",
          [
            "PRAGMA journal_mode = WAL;",
            "CREATE VIRTUAL TABLE units_fts",
            "  USING fts5(extracted_text);",
          ],
        ),
        dominant_rgb: 0x1b1d1a,
        snippet: "SQLite WAL canonical schema with contentless FTS5 index.",
      },
      {
        unit_id: 6,
        asset_id: 6,
        root_id: 1,
        rel_path: "charts/ram_curve.png",
        kind: "image",
        unit_index: 0,
        score: 0.019,
        rank_vec: 6,
        rank_lex: null,
        thumb_key: svgPlate(
          "#EAE6DD",
          "#1F5E4B",
          "chart_02_ram_curve.png",
          [
            "Idle: 4.39 MB CLI private",
            "Search 100k: 12.02 ms hybrid",
            "Worker exit frees 100% Arc RAM",
          ],
        ),
        dominant_rgb: 0xeae6dd,
        snippet: "Private RAM lifecycle across idle, indexing, and worker shutdown.",
      },
    ];

    const details: Record<number, UnitDetail> = {};
    for (const h of hitsData) {
      details[h.unit_id] = {
        unit_id: h.unit_id,
        asset_id: h.asset_id,
        abs_path: `C:\\Users\\demo\\Docs\\${h.rel_path.replaceAll("/", "\\")}`,
        rel_path: h.rel_path,
        kind: h.kind,
        unit_index: h.unit_index,
        page_count: h.kind === "pdf" ? 3 : null,
        width: h.kind === "text" ? null : 1280,
        height: h.kind === "text" ? null : 720,
        thumb_key: h.thumb_key,
        dominant_rgb: h.dominant_rgb,
        extracted_text: h.snippet,
      };
    }
    return { hits: hitsData, details };
  }

  let demoData: { hits: SearchHit[]; details: Record<number, UnitDetail> } | null = null;

  function resolveImageSrc(size: 256 | 640, key: string): string {
    if (key.startsWith("data:")) return key;
    return thumbUrl(size, key);
  }

  async function runSearch(text: string) {
    const token = ++searchToken;
    errorMessage = null;

    if (!isTauri) {
      if (!demoData) demoData = makePreviewDemo();
      const q = text.trim().toLowerCase();
      const f = currentFilter();
      const filtered = demoData.hits.filter((h) => {
        if (f.kind && h.kind !== f.kind) return false;
        if (!q) return true;
        return (
          h.rel_path.toLowerCase().includes(q) ||
          h.snippet.toLowerCase().includes(q)
        );
      });
      hits = filtered;
      selectedIndex = 0;
      elapsedMs = q ? 11.4 : 1.2;
      usedSemantic = Boolean(q);
      totalUnits = demoData.hits.length;
      detail = filtered[0] ? demoData.details[filtered[0].unit_id] : null;
      return;
    }

    const res = await commands.searchAssets(text, currentFilter(), 60);
    if (token !== searchToken) return;
    if (res.status === "error") {
      errorMessage = res.error;
      return;
    }
    hits = res.data.hits;
    elapsedMs = res.data.elapsed_ms ?? 0;
    usedSemantic = res.data.used_semantic;
    totalUnits = res.data.total_indexed_units;
    selectedIndex = 0;
    await loadDetail(hits[0]?.unit_id ?? null);
  }

  function scheduleSearch(text: string) {
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      void runSearch(text);
    }, text.trim() ? 90 : 0);
  }

  async function loadDetail(unitId: number | null) {
    if (unitId === null) {
      detail = null;
      return;
    }
    if (!isTauri) {
      detail = demoData?.details[unitId] ?? null;
      return;
    }
    const res = await commands.getUnitDetail(unitId);
    if (res.status === "ok") {
      detail = res.data;
    }
  }

  async function selectIndex(next: number) {
    if (hits.length === 0) return;
    const clamped = Math.max(0, Math.min(hits.length - 1, next));
    if (clamped === selectedIndex && detail?.unit_id === hits[clamped].unit_id) return;
    selectedIndex = clamped;
    await loadDetail(hits[clamped].unit_id);
    await tick();
    const active = gridEl?.querySelector(`[data-plate-idx="${clamped}"]`);
    active?.scrollIntoView({ block: "nearest" });
  }

  async function openSelected() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Preview mode: open action disabled");
      return;
    }
    const res = await commands.openUnit(selectedHit.unit_id);
    if (res.status === "error") errorMessage = res.error;
  }

  async function pinSelectedToBoard() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Preview mode: pin disabled");
      return;
    }
    const res = await commands.pinUnitToBoard(selectedHit.unit_id, null);
    if (res.status === "ok") {
      showToast("Pinned to board");
    } else {
      errorMessage = res.error;
    }
  }

  function openBoardWindow() {
    if (!isTauri) {
      window.location.href = "/?view=canvas";
      return;
    }
    void commands.openCanvas(null);
  }

  async function revealSelected() {
    if (!selectedHit || !isTauri) return;
    const res = await commands.revealUnit(selectedHit.unit_id);
    if (res.status === "error") errorMessage = res.error;
  }

  async function copySelected() {
    if (!selectedHit) return;
    if (!isTauri) {
      showToast("Copied excerpt");
      return;
    }
    const res = await commands.copyUnitText(selectedHit.unit_id);
    if (res.status === "ok") {
      showToast(res.data);
    } else {
      errorMessage = res.error;
    }
  }

  async function addFolder() {
    if (!isTauri) {
      showToast("Preview mode: folder picker disabled");
      return;
    }
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked !== "string") return;
    const res = await commands.addWatchedFolder(picked);
    if (res.status === "ok") {
      showToast(`Watching ${basename(res.data.path)}`);
      void runSearch(query);
    } else {
      errorMessage = res.error;
    }
  }

  function clearVisualSearch() {
    if (pastedPreviewUrl) {
      URL.revokeObjectURL(pastedPreviewUrl);
      pastedPreviewUrl = null;
    }
    void runSearch(query);
  }

  async function handlePaste(event: ClipboardEvent) {
    const items = event.clipboardData?.items;
    if (!items) return;
    for (const item of items) {
      if (item.type.startsWith("image/")) {
        event.preventDefault();
        const file = item.getAsFile();
        if (!file) return;
        if (pastedPreviewUrl) URL.revokeObjectURL(pastedPreviewUrl);
        pastedPreviewUrl = URL.createObjectURL(file);

        if (!isTauri) {
          showToast("Visual query preview");
          return;
        }
        const buf = await file.arrayBuffer();
        const bytes = new Uint8Array(buf);
        let binary = "";
        for (let i = 0; i < bytes.length; i++) {
          binary += String.fromCharCode(bytes[i]);
        }
        const b64 = btoa(binary);
        const res = await commands.searchByImageBytes(b64, currentFilter(), 60);
        if (res.status === "ok") {
          hits = res.data.hits;
          elapsedMs = res.data.elapsed_ms ?? 0;
          usedSemantic = true;
          selectedIndex = 0;
          await loadDetail(hits[0]?.unit_id ?? null);
        } else {
          errorMessage = res.error;
        }
        return;
      }
    }
  }

  function gridColumns(): number {
    if (!gridEl) return 3;
    const tpl = getComputedStyle(gridEl).gridTemplateColumns;
    const count = tpl.split(" ").filter(Boolean).length;
    return Math.max(1, count);
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      if (pastedPreviewUrl) {
        clearVisualSearch();
      } else if (query.trim()) {
        query = "";
        void runSearch("");
      } else if (isTauri) {
        void commands.dismissSpotlight();
      }
      return;
    }

    if (event.key === "ArrowRight") {
      const inputFocused = document.activeElement === inputEl;
      if (inputFocused && inputEl && inputEl.selectionStart !== inputEl.value.length) return;
      event.preventDefault();
      void selectIndex(selectedIndex + 1);
    } else if (event.key === "ArrowLeft") {
      const inputFocused = document.activeElement === inputEl;
      if (inputFocused && inputEl && inputEl.selectionStart !== 0) return;
      event.preventDefault();
      void selectIndex(selectedIndex - 1);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      void selectIndex(selectedIndex + gridColumns());
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      void selectIndex(selectedIndex - gridColumns());
    } else if (event.key === "Enter" && event.ctrlKey) {
      event.preventDefault();
      void revealSelected();
    } else if (event.key === "Enter") {
      event.preventDefault();
      void openSelected();
    } else if (event.key.toLowerCase() === "c" && (event.ctrlKey || event.metaKey)) {
      const hasInputSel =
        document.activeElement === inputEl &&
        inputEl &&
        inputEl.selectionStart !== inputEl.selectionEnd;
      const winSel = window.getSelection()?.toString() ?? "";
      if (!hasInputSel && !winSel && selectedHit) {
        event.preventDefault();
        void copySelected();
      }
    }
  }

  function setFilter(next: FilterChoice) {
    filterKind = next;
    void runSearch(query);
    inputEl?.focus();
  }

  onMount(() => {
    try {
      const saved = (localStorage.getItem("fovea-theme") ??
        localStorage.getItem("memex-theme")) as ThemeChoice | null;
      if (saved === "paper" || saved === "charcoal" || saved === "auto") {
        applyTheme(saved);
      }
    } catch {
      // ignore storage errors
    }

    inputEl?.focus();
    void runSearch("");

    let unlisten: (() => void) | null = null;
    if (isTauri) {
      void commands.getAppStatus().then((res) => {
        if (res.status === "ok") {
          shortcutLabel = res.data.shortcut.replace("alt+space", "Alt+Space");
          totalUnits = res.data.total_units;
        }
      });
      void events.indexingProgressEvent
        .listen((ev) => {
          progress = ev.payload;
          if (!ev.payload.active && ev.payload.indexed_session > 0) {
            void runSearch(query);
          }
        })
        .then((fn) => {
          unlisten = fn;
        });
    }

    return () => {
      if (searchTimer) clearTimeout(searchTimer);
      if (toastTimer) clearTimeout(toastTimer);
      if (pastedPreviewUrl) URL.revokeObjectURL(pastedPreviewUrl);
      if (unlisten) unlisten();
    };
  });
</script>

<svelte:window onkeydown={handleKeydown} onpaste={handlePaste} />

<div class="shell">
  <header class="search-bar">
    <svg class="brand-mark" viewBox="0 0 32 32" aria-hidden="true">
      <rect x="6" y="4" width="19" height="14" fill="var(--border)" />
      <rect x="4" y="8" width="19" height="15" fill="var(--surface)" stroke="var(--ink)" stroke-width="1.5" />
      <rect x="8" y="13" width="11" height="2" fill="var(--ink)" />
      <rect x="8" y="17.5" width="7" height="2" fill="var(--ink-muted)" />
      <rect x="4" y="25.5" width="24" height="3.2" fill="var(--accent)" />
    </svg>

    <div class="search-input-wrap">
      <input
        bind:this={inputEl}
        bind:value={query}
        oninput={() => scheduleSearch(query)}
        class="search-input"
        type="text"
        spellcheck="false"
        autocomplete="off"
        placeholder="Search screenshots, diagrams, PDFs, or paste an image (Ctrl+V)"
      />
    </div>

    <div class="segmented" role="group" aria-label="Filter by file type">
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filterKind === "all"}
        onclick={() => setFilter("all")}>All</button
      >
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filterKind === "image"}
        onclick={() => setFilter("image")}>Images</button
      >
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filterKind === "pdf"}
        onclick={() => setFilter("pdf")}>PDF</button
      >
      <button
        type="button"
        class="seg-btn"
        aria-pressed={filterKind === "text"}
        onclick={() => setFilter("text")}>Notes</button
      >
    </div>

    <button type="button" class="folder-link" onclick={openBoardWindow}>
      Board
    </button>
    <button type="button" class="folder-link" onclick={() => void addFolder()}>
      Add folder
    </button>
  </header>

  {#if pastedPreviewUrl}
    <div class="visual-strip">
      <img src={pastedPreviewUrl} alt="Pasted visual query" />
      <span>Searching by pasted image similarity</span>
      <button type="button" class="clear-link" onclick={clearVisualSearch}>Clear</button>
    </div>
  {/if}

  <main class="workspace">
    <section class="grid-pane" aria-label="Search results">
      {#if errorMessage}
        <p class="error-line">{errorMessage}</p>
      {/if}

      {#if hits.length === 0}
        <div class="empty-state">
          <h2>{totalUnits === 0 ? "No folders indexed yet" : "No matching files"}</h2>
          <p>
            {totalUnits === 0
              ? "Add a local folder to index screenshots, diagrams, PDFs, and notes offline without moving your files."
              : "Try a shorter term, switch the type filter, or paste an image from your clipboard."}
          </p>
        </div>
      {:else}
        <div class="plate-grid" bind:this={gridEl}>
          {#each hits as hit, idx (hit.unit_id)}
            <button
              type="button"
              data-plate-idx={idx}
              class={["plate", idx === selectedIndex && "selected"]}
              onclick={() => void selectIndex(idx)}
              ondblclick={() => void openSelected()}
            >
              <div class="plate-frame" style:background={rgbHex(hit.dominant_rgb)}>
                {#if hit.thumb_key}
                  <img
                    src={resolveImageSrc(256, hit.thumb_key)}
                    alt={basename(hit.rel_path)}
                    loading="lazy"
                    decoding="async"
                  />
                {:else}
                  <div class="plate-text-well"><span>{hit.snippet || basename(hit.rel_path)}</span></div>
                {/if}
              </div>
              <div class="plate-caption">
                <span class="plate-name">{basename(hit.rel_path)}</span>
                {#if hit.kind === "pdf"}
                  <span class="plate-page">p. {hit.unit_index + 1}</span>
                {/if}
              </div>
            </button>
          {/each}
        </div>
      {/if}
    </section>

    <aside class="preview-pane" aria-label="Selected item preview">
      {#if detail}
        {#if detail.thumb_key}
          <div class="preview-media" style:background={rgbHex(detail.dominant_rgb)}>
            <img
              src={resolveImageSrc(640, detail.thumb_key)}
              alt={basename(detail.rel_path)}
            />
          </div>
        {/if}

        <div>
          <h2 class="preview-title">{basename(detail.rel_path)}</h2>
          <p class="preview-path">{detail.rel_path}</p>
          <p class="preview-meta">
            {#if detail.kind === "pdf" && detail.page_count}
              Page {detail.unit_index + 1} of {detail.page_count}
            {:else if detail.width && detail.height}
              {detail.width} × {detail.height}
            {:else}
              Text document
            {/if}
          </p>
        </div>

        {#if detail.extracted_text.trim()}
          <pre class="preview-excerpt">{detail.extracted_text}</pre>
        {/if}

        <div class="preview-actions">
          <button type="button" class="primary-action" onclick={() => void openSelected()}>
            {detail.kind === "pdf" ? `Open page ${detail.unit_index + 1}` : "Open"}
          </button>
          <button type="button" class="text-action" onclick={() => void copySelected()}>
            Copy text
          </button>
          <button type="button" class="text-action" onclick={() => void pinSelectedToBoard()}>
            Pin to board
          </button>
          <button type="button" class="text-action" onclick={() => void revealSelected()}>
            Reveal in folder
          </button>
        </div>
      {:else}
        <div class="empty-state">
          <p>Select a result to inspect its text and open it directly.</p>
        </div>
      {/if}
    </aside>
  </main>

  <footer class="status-footer">
    <div class="footer-left">
      <span>
        {hits.length} {hits.length === 1 ? "result" : "results"} · {elapsedMs.toFixed(1)} ms{usedSemantic ? " · hybrid" : ""}
      </span>
      {#if progress?.active}
        <span>Indexing ({progress.queued} queued)</span>
      {/if}
      {#if toast}
        <span class="footer-toast">{toast}</span>
      {/if}
    </div>

    <div class="footer-right">
      <span class="footer-hints">
        {shortcutLabel} · Enter open · Ctrl+C copy · Esc close
      </span>
      <button type="button" class="theme-toggle" onclick={cycleTheme} title="Switch theme">
        {themeLabel(theme)}
      </button>
    </div>
  </footer>
</div>
