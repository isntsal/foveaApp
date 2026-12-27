<script lang="ts">
  import { onMount } from "svelte";
  import { commands, events } from "../bindings";
  import {
    loadSavedLang,
    localizeDownloadStage,
    localizeModelRole,
    saveLang,
    STRINGS,
    type LangChoice,
  } from "../i18n";
  import type {
    ModelDownloadProgress_Serialize as ModelDownloadProgress,
    ModelFileStatus,
  } from "../bindings";

  type ThemeChoice = "paper" | "charcoal" | "auto";

  let { onReady }: { onReady?: () => void } = $props();

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let theme = $state<ThemeChoice>("paper");
  let lang = $state<LangChoice>(loadSavedLang());
  const t = $derived(STRINGS[lang]);
  let files = $state<ModelFileStatus[]>([]);
  let totalBytes = $state(0);
  let downloadedBytes = $state(0);
  let manifestUrl = $state("https://models.usefovea.app/models.json");
  let active = $state(false);
  let paused = $state(false);
  let completed = $state(false);
  let currentFile = $state<string | null>(null);
  let currentStage = $state("Ready to download");
  let errorMessage = $state<string | null>(null);

  function formatMb(bytes: number): string {
    if (bytes < 1024 * 1024) {
      return `${Math.max(1, Math.round(bytes / 1024))} KB`;
    }
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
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
    applyTheme(order[(order.indexOf(theme) + 1) % order.length]);
  }

  function setLang(next: LangChoice) {
    lang = next;
    saveLang(next);
  }

  function themeLabel(choice: ThemeChoice): string {
    if (choice === "paper") return t.themePaper;
    if (choice === "charcoal") return t.themeCharcoal;
    return t.themeAuto;
  }

  const pct = $derived(
    totalBytes > 0 ? Math.min(100, Math.round((downloadedBytes / totalBytes) * 100)) : 0,
  );

  const hasPartial = $derived(downloadedBytes > 0 && !completed);

  function applyPreviewDemo() {
    files = [
      {
        id: "text_model",
        filename: "text_model_pruned_int8.onnx",
        role: "Text encoder (EN/ES/Code INT8)",
        size_bytes: 125_325_000,
        downloaded_bytes: 125_325_000,
        present: true,
        verified: true,
      },
      {
        id: "tokenizer",
        filename: "tokenizer_pruned.json",
        role: "Pruned 50k tokenizer",
        size_bytes: 3_020_000,
        downloaded_bytes: 3_020_000,
        present: true,
        verified: true,
      },
      {
        id: "vision_model",
        filename: "vision_model_fp16.onnx",
        role: "Visual encoder (DirectML)",
        size_bytes: 186_130_000,
        downloaded_bytes: 72_000_000,
        present: false,
        verified: false,
      },
      {
        id: "ocr_det",
        filename: "pp-ocrv6_small_det.onnx",
        role: "OCR detector (PP-OCRv6 Small)",
        size_bytes: 9_880_512,
        downloaded_bytes: 0,
        present: false,
        verified: false,
      },
      {
        id: "ocr_rec",
        filename: "pp-ocrv6_small_rec.onnx",
        role: "OCR recognizer (PP-OCRv6 Small EN/ES)",
        size_bytes: 21_159_378,
        downloaded_bytes: 0,
        present: false,
        verified: false,
      },
      {
        id: "ocr_dict",
        filename: "ppocrv6_dict.txt",
        role: "OCR character table (PP-OCRv6 50 langs)",
        size_bytes: 74_947,
        downloaded_bytes: 0,
        present: false,
        verified: false,
      },
    ];
    totalBytes = files.reduce((acc, f) => acc + f.size_bytes, 0);
    downloadedBytes = files.reduce((acc, f) => acc + f.downloaded_bytes, 0);
    active = true;
    currentFile = "vision_model_fp16.onnx";
    currentStage = "Downloading";
  }

  async function refreshStatus() {
    if (!isTauri) {
      applyPreviewDemo();
      return;
    }
    const res = await commands.getModelStatus();
    if (res.status === "ok") {
      files = res.data.files;
      totalBytes = res.data.total_bytes;
      downloadedBytes = res.data.downloaded_bytes;
      manifestUrl = res.data.manifest_url;
      if (res.data.ready) {
        completed = true;
        currentStage = "Ready";
        onReady?.();
      }
    } else {
      errorMessage = res.error;
    }
  }

  async function handleStartOrResume() {
    errorMessage = null;
    if (!isTauri) {
      active = true;
      paused = false;
      currentStage = "Downloading (preview)";
      return;
    }
    active = true;
    paused = false;
    currentStage = "Fetching manifest";
    const res = await commands.startModelDownload(null);
    if (res.status === "error") {
      active = false;
      errorMessage = res.error;
    }
  }

  async function handlePause() {
    if (!isTauri) {
      active = false;
      paused = true;
      currentStage = "Paused";
      return;
    }
    await commands.cancelModelDownload();
  }

  function applyProgress(p: ModelDownloadProgress) {
    active = p.active;
    paused = p.paused;
    completed = p.completed;
    currentFile = p.current_file;
    currentStage = p.current_stage;
    if (p.total_bytes > 0) totalBytes = p.total_bytes;
    downloadedBytes = p.total_bytes_done;
    if (p.error) errorMessage = p.error;

    if (p.current_file) {
      files = files.map((f) => {
        if (f.filename !== p.current_file) return f;
        const done = Math.min(f.size_bytes, p.file_bytes_done ?? 0);
        const verified = p.current_stage === "Verified" || done >= f.size_bytes && p.completed;
        return {
          ...f,
          downloaded_bytes: done,
          present: verified || f.present,
          verified: verified || f.verified,
        };
      });
    }

    if (p.completed) {
      void refreshStatus();
    }
  }

  function fileStatusLabel(f: ModelFileStatus): string {
    if (f.verified) return t.stateVerified;
    if (active && currentFile === f.filename) return localizeDownloadStage(currentStage, lang);
    if (f.downloaded_bytes > 0) return t.stateSaved(formatMb(f.downloaded_bytes));
    return t.statePending;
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

    if (!isTauri) {
      const params = new URLSearchParams(window.location.search);
      const qTheme = params.get("theme");
      if (qTheme === "paper" || qTheme === "charcoal" || qTheme === "auto") {
        applyTheme(qTheme);
      }
      const qLang = params.get("lang");
      if (qLang === "en" || qLang === "es") {
        setLang(qLang);
      }
    }

    void refreshStatus();

    let unlisten: (() => void) | null = null;
    if (isTauri) {
      void events.modelDownloadProgressEvent
        .listen((ev) => {
          applyProgress(ev.payload);
        })
        .then((fn) => {
          unlisten = fn;
        });
    }

    const onStorage = (ev: StorageEvent) => {
      if (ev.key === "fovea-lang" && (ev.newValue === "en" || ev.newValue === "es")) {
        lang = ev.newValue;
      }
    };
    window.addEventListener("storage", onStorage);
    document.documentElement.lang = lang;

    return () => {
      window.removeEventListener("storage", onStorage);
      if (unlisten) unlisten();
    };
  });
</script>

<div class="setup-shell">
  <header class="setup-header">
    <svg class="brand-mark" viewBox="0 0 32 32" aria-hidden="true">
      <rect x="6" y="4" width="19" height="14" fill="var(--border)" />
      <rect x="4" y="8" width="19" height="15" fill="var(--surface)" stroke="var(--ink)" stroke-width="1.5" />
      <rect x="8" y="13" width="11" height="2" fill="var(--ink)" />
      <rect x="8" y="17.5" width="7" height="2" fill="var(--ink-muted)" />
      <rect x="4" y="25.5" width="24" height="3.2" fill="var(--accent)" />
    </svg>
    <span class="setup-brand">Fovea</span>
  </header>

  <main class="setup-main">
    <section class="setup-panel" aria-label="First-run local model setup">
      <div class="setup-intro">
        <h1 class="setup-title">{t.setupTitle}</h1>
        <p class="setup-subtitle">{t.setupSubtitle}</p>
        <div class="double-rule setup-rule" aria-hidden="true"></div>
      </div>

      <div class="progress-block">
        <div class="progress-meta">
          <span>{localizeDownloadStage(currentStage, lang)}{currentFile ? ` · ${currentFile}` : ""}</span>
          <span>{formatMb(downloadedBytes)} / {formatMb(totalBytes)} ({pct}%)</span>
        </div>
        <div class="progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
          <div class="progress-fill" style:width="{pct}%"></div>
        </div>
      </div>

      <div class="manifest-table" role="table" aria-label="Model artifacts">
        {#each files as f (f.filename)}
          <div class="manifest-row" role="row">
            <div class="row-primary" role="cell">
              <span class="row-name">{f.filename}</span>
              <span class="row-role">{localizeModelRole(f.id, f.role, lang)}</span>
            </div>
            <span class="row-size" role="cell">{formatMb(f.size_bytes)}</span>
            <span class={["row-state", f.verified && "verified"]} role="cell">
              {fileStatusLabel(f)}
            </span>
          </div>
        {/each}
      </div>

      {#if errorMessage}
        <p class="setup-error">{errorMessage}</p>
      {/if}

      <div class="setup-actions">
        {#if completed}
          <button type="button" class="primary-action" onclick={() => onReady?.()}>
            {t.setupOpenFovea}
          </button>
        {:else if active}
          <button type="button" class="secondary-action" onclick={() => void handlePause()}>
            {t.setupPause}
          </button>
        {:else}
          <button type="button" class="primary-action" onclick={() => void handleStartOrResume()}>
            {errorMessage
              ? t.setupRetry
              : hasPartial || paused
                ? t.setupResume
                : t.setupDownload(formatMb(totalBytes))}
          </button>
        {/if}
        <span class="source-note">{t.setupSource} {manifestUrl}</span>
      </div>

      <div class="setup-pillars" role="list">
        <div class="setup-pillar" role="listitem">
          <span class="pillar-num">01</span>
          <strong class="pillar-title">{t.setupCol1Title}</strong>
          <p class="pillar-body">{t.setupCol1Body}</p>
        </div>
        <div class="setup-pillar" role="listitem">
          <span class="pillar-num">02</span>
          <strong class="pillar-title">{t.setupCol2Title}</strong>
          <p class="pillar-body">{t.setupCol2Body}</p>
        </div>
        <div class="setup-pillar" role="listitem">
          <span class="pillar-num">03</span>
          <strong class="pillar-title">{t.setupCol3Title}</strong>
          <p class="pillar-body">{t.setupCol3Body}</p>
        </div>
      </div>
    </section>
  </main>

  <footer class="setup-footer">
    <span>{t.setupFooter}</span>
    <div style="display:flex;align-items:center;gap:8px;">
      <div class="lang-toggle" role="group" aria-label={t.langToggleTitle} title={t.langToggleTitle}>
        <button type="button" class="lang-btn" aria-pressed={lang === "en"} onclick={() => setLang("en")}>EN</button>
        <button type="button" class="lang-btn" aria-pressed={lang === "es"} onclick={() => setLang("es")}>ES</button>
      </div>
      <button type="button" class="theme-toggle" onclick={cycleTheme} title={t.themeToggleTitle}>
        {themeLabel(theme)}
      </button>
    </div>
  </footer>
</div>
