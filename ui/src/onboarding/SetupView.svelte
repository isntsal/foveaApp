<script lang="ts">
  import { onMount } from "svelte";
  import { commands, events } from "../bindings";
  import BrandMark from "../components/BrandMark.svelte";
  import {
    loadSavedLang,
    localizeDownloadStage,
    localizeModelRole,
    saveLang,
    STRINGS,
    type LangChoice,
  } from "../i18n";
  import {
    applyThemeChoice,
    loadSavedTheme,
    normalizeTheme,
    parsePreviewThemeParam,
    THEME_STORAGE_KEY,
    type ThemeChoice,
  } from "../theme";
  import type {
    ModelDownloadProgress_Serialize as ModelDownloadProgress,
    ModelFileStatus,
  } from "../bindings";

  let { onReady }: { onReady?: () => void } = $props();

  const isTauri =
    typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let theme = $state<ThemeChoice>(loadSavedTheme());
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
  let step = $state<"models" | "screenshots">("models");
  let detectedScreenshotsDir = $state<string | null>(null);
  let watchingScreenshots = $state(false);
  let checkedScreenshots = false;

  function normalizeFolderKey(p: string): string {
    return p.trim().replaceAll("/", "\\").replace(/\\+$/, "").toLowerCase();
  }

  async function proceedAfterModelsReady() {
    if (checkedScreenshots) return;
    checkedScreenshots = true;
    if (!isTauri) {
      onReady?.();
      return;
    }
    try {
      const dirRes = await commands.detectDefaultScreenshotsDir();
      if (!dirRes) {
        onReady?.();
        return;
      }
      const statusRes = await commands.getAppStatus();
      if (statusRes.status === "ok") {
        const targetKey = normalizeFolderKey(dirRes);
        const alreadyWatched = statusRes.data.watched_roots.some(
          (r) => r.enabled && normalizeFolderKey(r.path) === targetKey,
        );
        if (alreadyWatched) {
          onReady?.();
          return;
        }
      }
      detectedScreenshotsDir = dirRes;
      step = "screenshots";
    } catch {
      onReady?.();
    }
  }

  async function handleWatchScreenshots() {
    if (!detectedScreenshotsDir || watchingScreenshots) return;
    errorMessage = null;
    if (!isTauri) {
      onReady?.();
      return;
    }
    watchingScreenshots = true;
    try {
      const res = await commands.addWatchedFolder(detectedScreenshotsDir);
      if (res.status === "ok") {
        onReady?.();
      } else {
        errorMessage = res.error;
        watchingScreenshots = false;
      }
    } catch (err) {
      errorMessage = err instanceof Error ? err.message : String(err);
      watchingScreenshots = false;
    }
  }

  function handleSkipScreenshots() {
    onReady?.();
  }

  function formatMb(bytes: number): string {
    if (bytes < 1024 * 1024) {
      return `${Math.max(1, Math.round(bytes / 1024))} KB`;
    }
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function setTheme(next: ThemeChoice, persist = true) {
    theme = next;
    applyThemeChoice(next, persist);
  }

  function setLang(next: LangChoice) {
    lang = next;
    saveLang(next);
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
        await proceedAfterModelsReady();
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
        const verified = p.current_stage === "Verified" || (done >= f.size_bytes && p.completed);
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
    setTheme(loadSavedTheme(), false);

    if (!isTauri) {
      const sp = new URLSearchParams(window.location.search);
      const qTheme = parsePreviewThemeParam(window.location.search);
      if (qTheme) setTheme(qTheme, false);
      const qLang = sp.get("lang");
      if (qLang === "en" || qLang === "es") setLang(qLang);
      if (sp.get("step") === "screenshots") {
        detectedScreenshotsDir = "C:\\Users\\demo\\Pictures\\Screenshots";
        step = "screenshots";
        completed = true;
        return;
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
      } else if (ev.key === THEME_STORAGE_KEY) {
        const next = normalizeTheme(ev.newValue);
        if (next) setTheme(next, false);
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
    <BrandMark />
    <span class="setup-brand">Fovea</span>
  </header>

  <main class="setup-main">
    <section
      class={["setup-panel", step === "screenshots" && "setup-panel-compact"]}
      aria-label="First-run local model setup"
    >
      {#if step === "screenshots" && detectedScreenshotsDir}
        <div class="setup-intro">
          <h1 class="setup-title">{t.setupScreenshotsTitle}</h1>
          <p class="setup-subtitle">{t.setupScreenshotsSubtitle}</p>
        </div>

        <div class="screenshots-path-block">
          <span class="screenshots-path-label">{t.setupScreenshotsPathLabel}</span>
          <span class="screenshots-path-value">{detectedScreenshotsDir}</span>
        </div>

        {#if errorMessage}
          <p class="setup-error">{errorMessage}</p>
        {/if}

        <div class="setup-actions screenshots-actions">
          <button
            type="button"
            class="primary-action"
            disabled={watchingScreenshots}
            onclick={() => void handleWatchScreenshots()}
          >
            {watchingScreenshots ? t.setupWatchScreenshotsBusy : t.setupWatchScreenshots}
          </button>
          <button
            type="button"
            class="quiet-action"
            disabled={watchingScreenshots}
            onclick={handleSkipScreenshots}
          >
            {t.setupNotNow}
          </button>
        </div>
      {:else}
      <div class="setup-intro">
        <h1 class="setup-title">{t.setupTitle}</h1>
        <p class="setup-subtitle">{t.setupSubtitle}</p>
      </div>

      <div class="progress-block">
        <div class="progress-meta">
          <span>{localizeDownloadStage(currentStage, lang)}{currentFile ? ` · ${currentFile}` : ""}</span>
          <span class="tabular">{formatMb(downloadedBytes)} / {formatMb(totalBytes)} ({pct}%)</span>
        </div>
        <div class="progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
          <div class="progress-fill" style:width="{pct}%"></div>
        </div>
      </div>

      <div class="manifest-list" role="table" aria-label="Model artifacts" aria-busy={files.length === 0 && !errorMessage}>
        {#if files.length === 0 && !errorMessage}
          {#each [0, 1, 2, 3, 4, 5] as s (s)}
            <div class="manifest-row manifest-row-skeleton" role="row">
              <div class="row-primary" role="cell">
                <div class="skeleton-block skeleton-line row-skel-name"></div>
                <div class="skeleton-block skeleton-line row-skel-role"></div>
              </div>
              <div class="skeleton-block skeleton-line row-skel-size" role="cell"></div>
              <div class="skeleton-block skeleton-line row-skel-state" role="cell"></div>
            </div>
          {/each}
        {:else}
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
        {/if}
      </div>

      {#if errorMessage}
        <p class="setup-error">{errorMessage}</p>
      {/if}

      <div class="setup-actions">
        {#if completed}
          <button type="button" class="primary-action" onclick={() => void proceedAfterModelsReady()}>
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
          <strong class="pillar-title">{t.setupCol1Title}</strong>
          <p class="pillar-body">{t.setupCol1Body}</p>
        </div>
        <div class="setup-pillar" role="listitem">
          <strong class="pillar-title">{t.setupCol2Title}</strong>
          <p class="pillar-body">{t.setupCol2Body}</p>
        </div>
        <div class="setup-pillar" role="listitem">
          <strong class="pillar-title">{t.setupCol3Title}</strong>
          <p class="pillar-body">{t.setupCol3Body}</p>
        </div>
      </div>
      {/if}
    </section>
  </main>

  <footer class="setup-footer">
    <span>{step === "screenshots" ? t.zeroLockInShort : t.setupFooter}</span>
    <div class="footer-controls">
      <div class="lang-toggle" role="group" aria-label={t.langToggleTitle} title={t.langToggleTitle}>
        <button type="button" class="lang-btn" aria-pressed={lang === "en"} onclick={() => setLang("en")}>EN</button>
        <button type="button" class="lang-btn" aria-pressed={lang === "es"} onclick={() => setLang("es")}>ES</button>
      </div>
      <select
        class="theme-select"
        aria-label={t.themeToggleTitle}
        title={t.themeToggleTitle}
        value={theme}
        onchange={(e) => {
          const val = normalizeTheme((e.currentTarget as HTMLSelectElement).value);
          if (val) setTheme(val);
        }}
      >
        <option value="gallery">{t.themeGallery}</option>
        <option value="paper">{t.themePaper}</option>
        <option value="charcoal">{t.themeCharcoal}</option>
      </select>
    </div>
  </footer>
</div>
