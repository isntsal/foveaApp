<script lang="ts">
  import type { UnitDetail_Serialize as UnitDetail } from "../bindings";
  import type { SelectedCardRect } from "./types";

  let {
    selection,
    detail,
    onOpen,
    onCopy,
    onReveal,
    onSaveNote,
    onRemove,
    onClose,
  }: {
    selection: SelectedCardRect;
    detail: UnitDetail | null;
    onOpen: () => void;
    onCopy: () => void;
    onReveal: () => void;
    onSaveNote: (note: string) => void;
    onRemove: () => void;
    onClose: () => void;
  } = $props();

  let noteDraft = $state("");
  let lastCardId = -1;

  $effect(() => {
    if (selection.card.id !== lastCardId) {
      lastCardId = selection.card.id;
      noteDraft = selection.card.note ?? "";
    }
  });

  const PANEL_W = 304;
  const PANEL_EST_H = 290;
  const MARGIN = 12;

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
    const maxTop = Math.max(MARGIN, selection.viewportH - PANEL_EST_H - MARGIN);
    const top = Math.max(MARGIN, Math.min(maxTop, selection.screenY));
    return { left, top };
  });

  const displayMeta = $derived.by(() => {
    const c = selection.card;
    if (c.kind === "pdf") {
      return c.pageCount
        ? `Page ${c.unitIndex + 1} of ${c.pageCount}`
        : `Page ${c.unitIndex + 1}`;
    }
    if (c.width && c.height) {
      return `${c.width} × ${c.height}`;
    }
    return "Text note";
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
    <button type="button" class="overlay-close" onclick={onClose} aria-label="Close card inspector">
      ×
    </button>
  </div>

  {#if excerptText}
    <pre class="overlay-excerpt">{excerptText}</pre>
  {/if}

  <label class="overlay-note-wrap">
    <span class="overlay-note-label">Note</span>
    <input
      class="overlay-note-input"
      type="text"
      placeholder="Add a reference note..."
      bind:value={noteDraft}
      onblur={commitNote}
      onkeydown={handleNoteKeydown}
    />
  </label>

  <div class="overlay-actions">
    <button type="button" class="primary-action" onclick={onOpen}>
      {selection.card.kind === "pdf" ? `Open page ${selection.card.unitIndex + 1}` : "Open"}
    </button>
    <button type="button" class="text-action" onclick={onCopy}>Copy</button>
    <button type="button" class="text-action" onclick={onReveal}>Reveal</button>
    <button type="button" class="text-action danger-action" onclick={onRemove}>Remove</button>
  </div>
</div>
