<script lang="ts">
  import type { UnitDetail_Serialize as UnitDetail } from "../bindings";
  import { STRINGS, type LangChoice } from "../i18n";
  import type { SelectedCardRect } from "./types";

  let {
    selection,
    detail,
    lang = "en",
    onOpen,
    onCopy,
    onReveal,
    onSaveNote,
    onRemove,
    onClose,
  }: {
    selection: SelectedCardRect;
    detail: UnitDetail | null;
    lang?: LangChoice;
    onOpen: () => void;
    onCopy: () => void;
    onReveal: () => void;
    onSaveNote: (note: string) => void;
    onRemove: () => void;
    onClose: () => void;
  } = $props();

  const t = $derived(STRINGS[lang]);

  let noteDraft = $state("");
  let lastCardId = -1;

  $effect(() => {
    if (selection.card.id !== lastCardId) {
      lastCardId = selection.card.id;
      noteDraft = selection.card.note ?? "";
    }
  });

  const PANEL_W = 304;
  const MARGIN = 12;
  let panelH = $state(320);

  const pos = $derived.by(() => {
    const rightSpace = selection.viewportW - (selection.screenX + selection.screenW + MARGIN);
    let left: number;
    if (rightSpace >= PANEL_W + MARGIN) {
      left = selection.screenX + selection.screenW + MARGIN;
    } else if (selection.screenX - PANEL_W - MARGIN >= MARGIN) {
      left = selection.screenX - PANEL_W - MARGIN;
    } else {
      left = Math.max(MARGIN, selection.viewportW - PANEL_W - MARGIN);
    }
    const maxTop = Math.max(MARGIN, selection.viewportH - panelH - MARGIN);
    const top = Math.max(MARGIN, Math.min(maxTop, selection.screenY));
    return { left, top };
  });

  const displayMeta = $derived.by(() => {
    const c = selection.card;
    if (c.kind === "pdf") {
      return c.pageCount
        ? t.pageOf(c.unitIndex + 1, c.pageCount)
        : `p. ${c.unitIndex + 1}`;
    }
    if (c.width && c.height) {
      return `${c.width} × ${c.height}`;
    }
    return t.textNote;
  });

  const excerptText = $derived(
    (detail?.extracted_text || selection.card.snippet || "").trim(),
  );

  function commitNote() {
    onSaveNote(noteDraft);
  }

  function handleNoteKeydown(ev: KeyboardEvent) {
    ev.stopPropagation();
    if (ev.key === "Enter" && !ev.shiftKey) {
      ev.preventDefault();
      commitNote();
      (ev.currentTarget as HTMLInputElement).blur();
    } else if (ev.key === "Escape") {
      ev.preventDefault();
      onClose();
    }
  }
</script>

<div
  class="active-overlay"
  data-active-overlay="1"
  role="dialog"
  tabindex="-1"
  aria-label={selection.card.title}
  bind:clientHeight={panelH}
  style:left="{Math.round(pos.left)}px"
  style:top="{Math.round(pos.top)}px"
  onpointerdown={(e) => e.stopPropagation()}
  onwheel={(e) => e.stopPropagation()}
>
  <div class="overlay-head">
    <div class="overlay-titles">
      <h2 class="overlay-title">{selection.card.title}</h2>
      <p class="overlay-path">{selection.card.relPath}</p>
      <p class="overlay-meta">{displayMeta}</p>
    </div>
    <button type="button" class="overlay-close" onclick={onClose} aria-label={t.closeInspectorAria}>
      ×
    </button>
  </div>

  {#if excerptText}
    <pre class="overlay-excerpt">{excerptText}</pre>
  {/if}

  <label class="overlay-note-wrap">
    <span class="overlay-note-label">{t.noteLabel}</span>
    <input
      class="overlay-note-input"
      type="text"
      placeholder={t.notePlaceholder}
      bind:value={noteDraft}
      onblur={commitNote}
      onkeydown={handleNoteKeydown}
    />
  </label>

  <div class="overlay-actions">
    <button type="button" class="primary-action" onclick={onOpen}>
      {selection.card.kind === "pdf" ? t.openPage(selection.card.unitIndex + 1) : t.open}
    </button>
    <button type="button" class="text-action" onclick={onCopy}>{t.copy}</button>
    <button type="button" class="text-action" onclick={onReveal}>{t.reveal}</button>
    <button type="button" class="text-action danger-action" onclick={onRemove}>{t.remove}</button>
  </div>
</div>
