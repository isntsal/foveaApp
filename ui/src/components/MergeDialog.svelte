<script lang="ts">
  import { STRINGS, type LangChoice } from "../i18n";
  import { resolveMergeTargetId } from "../spotlight/selection";

  export interface MergeOption {
    id: number;
    name: string;
    count: number;
    color?: string;
  }

  let {
    mode,
    options,
    initialSourceId,
    initialTargetId = null,
    lang,
    busy = false,
    onConfirm,
    onClose,
  }: {
    mode: "collections" | "boards";
    options: MergeOption[];
    initialSourceId: number;
    initialTargetId?: number | null;
    lang: LangChoice;
    busy?: boolean;
    onConfirm: (sourceId: number, targetId: number, keepSource: boolean) => void;
    onClose: () => void;
  } = $props();

  const t = $derived(STRINGS[lang]);

  let sourceId = $state(0);
  let targetId = $state(0);
  let keepSource = $state(false);

  $effect(() => {
    const ids = options.map((o) => o.id);
    const validSrc = ids.includes(initialSourceId) ? initialSourceId : (ids[0] ?? 0);
    sourceId = validSrc;
    targetId = resolveMergeTargetId(ids, validSrc, initialTargetId) ?? 0;
    keepSource = false;
  });

  const sourceItem = $derived(options.find((o) => o.id === sourceId) ?? null);
  const targetItem = $derived(options.find((o) => o.id === targetId) ?? null);
  const targetChoices = $derived(options.filter((o) => o.id !== sourceId));
  const canConfirm = $derived(
    !busy && sourceId > 0 && targetId > 0 && sourceId !== targetId && options.length >= 2,
  );

  function handleSourceChange(nextSrc: number) {
    sourceId = nextSrc;
    if (targetId === nextSrc) {
      targetId = resolveMergeTargetId(options.map((o) => o.id), nextSrc, null) ?? 0;
    }
  }
</script>

<div
  class="merge-backdrop"
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  aria-label={mode === "collections" ? t.mergeFoldersTitle : t.mergeBoardsTitle}
  onclick={(e) => {
    if (e.target === e.currentTarget && !busy) onClose();
  }}
  onkeydown={(e) => {
    if (e.key === "Escape" && !busy) onClose();
  }}
>
  <div class="merge-card">
    <div class="merge-head">
      <h2 class="merge-title">
        {mode === "collections" ? t.mergeFoldersTitle : t.mergeBoardsTitle}
      </h2>
      <button
        type="button"
        class="merge-close"
        aria-label={t.cancelBtn}
        disabled={busy}
        onclick={onClose}
      >
        ×
      </button>
    </div>

    {#if options.length < 2}
      <p class="merge-notice">
        {mode === "collections" ? t.mergeDialogNeedTwoFolders : t.mergeDialogNeedTwoBoards}
      </p>
      <div class="merge-actions">
        <button type="button" class="merge-btn-secondary" onclick={onClose}>{t.cancelBtn}</button>
      </div>
    {:else}
      <div class="merge-fields">
        <label class="merge-field">
          <span class="merge-label">{t.mergeSourceLabel}</span>
          <select
            class="merge-select"
            value={sourceId}
            onchange={(e) => handleSourceChange(Number((e.currentTarget as HTMLSelectElement).value))}
          >
            {#each options as opt (opt.id)}
              <option value={opt.id}>{opt.name} ({opt.count})</option>
            {/each}
          </select>
        </label>

        <label class="merge-field">
          <span class="merge-label">{t.mergeTargetLabel}</span>
          <select
            class="merge-select"
            value={targetId}
            onchange={(e) => (targetId = Number((e.currentTarget as HTMLSelectElement).value))}
          >
            {#each targetChoices as opt (opt.id)}
              <option value={opt.id}>{opt.name} ({opt.count})</option>
            {/each}
          </select>
        </label>
      </div>

      <div class="merge-summary">
        <span class="merge-counts">
          {t.mergeSummaryCount(sourceItem?.count ?? 0, targetItem?.count ?? 0)}
        </span>
        <span class="merge-notice">
          {mode === "collections" ? t.mergeFoldersNotice : t.mergeBoardsNotice}
        </span>
      </div>

      <div class="merge-radios" role="radiogroup" aria-label={t.mergeSourceLabel}>
        <label class="merge-radio">
          <input
            type="radio"
            name="merge-keep-source"
            checked={!keepSource}
            onchange={() => (keepSource = false)}
          />
          <span>{t.mergeAbsorbOption}</span>
        </label>
        <label class="merge-radio">
          <input
            type="radio"
            name="merge-keep-source"
            checked={keepSource}
            onchange={() => (keepSource = true)}
          />
          <span>{mode === "collections" ? t.mergeKeepFolderOption : t.mergeKeepBoardOption}</span>
        </label>
      </div>

      <div class="merge-actions">
        <button type="button" class="merge-cancel" disabled={busy} onclick={onClose}>
          {t.cancelBtn}
        </button>
        <button
          type="button"
          class="merge-confirm"
          disabled={!canConfirm}
          onclick={() => onConfirm(sourceId, targetId, keepSource)}
        >
          {t.mergeConfirmBtn}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .merge-backdrop {
    position: absolute;
    inset: 0;
    z-index: 60;
    background: var(--backdrop);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }

  .merge-card {
    width: min(420px, 100%);
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-elevated);
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    color: var(--ink);
  }

  .merge-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding-bottom: 10px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .merge-title {
    margin: 0;
    font-family: var(--font-serif);
    font-size: var(--text-heading);
    font-weight: 600;
    letter-spacing: -0.015em;
    color: var(--ink);
  }

  .merge-close {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-size: var(--text-heading);
    line-height: 1;
    padding: 0 2px;
    cursor: pointer;
    transition: color 140ms var(--ease-out);
  }

  .merge-close:hover {
    color: var(--ink);
  }

  .merge-fields {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .merge-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .merge-label {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--ink-muted);
  }

  .merge-select {
    width: 100%;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
    color: var(--ink);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    padding: 7px 10px;
    outline: none;
    transition: border-color 140ms var(--ease-out);
  }

  .merge-select:focus {
    border-color: var(--accent);
  }

  .merge-summary {
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    background: var(--surface-tint);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .merge-counts {
    font-size: var(--text-sm);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--ink);
  }

  .merge-notice {
    margin: 0;
    font-size: var(--text-sm);
    line-height: 1.45;
    color: var(--ink-muted);
  }

  .merge-radios {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .merge-radio {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: var(--text-sm);
    color: var(--ink);
    cursor: pointer;
  }

  .merge-radio input {
    accent-color: var(--accent);
    margin: 0;
  }

  .merge-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 12px;
    padding-top: 10px;
    border-top: 1px solid var(--border-subtle);
  }

  .merge-cancel,
  .merge-btn-secondary {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 500;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    transition: color 140ms var(--ease-out), background-color 140ms var(--ease-out);
  }

  .merge-cancel:hover,
  .merge-btn-secondary:hover {
    color: var(--ink);
    background: var(--surface-tint);
  }

  .merge-confirm {
    appearance: none;
    border: 1px solid var(--accent);
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--on-accent);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 600;
    padding: 6px 14px;
    cursor: pointer;
    transition: background-color 150ms var(--ease-out), border-color 150ms var(--ease-out);
  }

  .merge-confirm:hover:not(:disabled) {
    background: var(--accent-hover);
    border-color: var(--accent-hover);
  }

  .merge-confirm:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  @media (prefers-reduced-motion: reduce) {
    .merge-close,
    .merge-select,
    .merge-cancel,
    .merge-btn-secondary,
    .merge-confirm {
      transition: none;
    }
  }
</style>
