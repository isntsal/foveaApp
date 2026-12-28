<script lang="ts">
  import type {
    CollectionColor,
    CollectionSummary,
    SavedSearch_Serialize as SavedSearch,
    WatchedRootInfo,
  } from "../bindings";
  import { STRINGS, type LangChoice } from "../i18n";
  import { LACQUER_COLORS, lacquerVar } from "./selection";

  let {
    lang,
    totalUnits,
    collections,
    savedSearches,
    watchedRoots,
    activeCollectionId,
    activeRootId,
    dropTargetCollectionId = null,
    canSaveCurrentSearch = false,
    onSelectAll,
    onSelectCollection,
    onSelectRoot,
    onRemoveRoot,
    onWatchFolder,
    onCreateCollection,
    onRenameCollection,
    onSetCollectionColor,
    onDeleteCollection,
    onTransferFiles,
    onOpenCollectionInBoard,
    onOpenMergeModal,
    onExportCollectionMarkdown,
    onExportCollection,
    onAssignAssetsByDrop,
    onDropFolderOnFolder,
    onApplySavedSearch,
    onCreateSavedSearch,
    onDeleteSavedSearch,
    saveSearchTrigger = 0,
  }: {
    lang: LangChoice;
    totalUnits: number;
    collections: CollectionSummary[];
    savedSearches: SavedSearch[];
    watchedRoots: WatchedRootInfo[];
    activeCollectionId: number | null;
    activeRootId: number | null;
    dropTargetCollectionId?: number | null;
    canSaveCurrentSearch?: boolean;
    onSelectAll: () => void;
    onSelectCollection: (id: number) => void;
    onSelectRoot: (id: number) => void;
    onRemoveRoot: (id: number, path: string) => void;
    onWatchFolder: () => void;
    onCreateCollection: (name: string, color: CollectionColor) => void;
    onRenameCollection: (id: number, name: string) => void;
    onSetCollectionColor: (id: number, color: CollectionColor) => void;
    onDeleteCollection: (id: number) => void;
    onTransferFiles: (id: number) => void;
    onOpenCollectionInBoard: (id: number) => void;
    onOpenMergeModal: (sourceId: number, targetId?: number | null) => void;
    onExportCollectionMarkdown: (id: number) => void;
    onExportCollection: (id: number) => void;
    onAssignAssetsByDrop: (collectionId: number, assetIds: number[]) => void;
    onDropFolderOnFolder: (sourceId: number, targetId: number) => void;
    onApplySavedSearch: (saved: SavedSearch) => void;
    onCreateSavedSearch: (name: string) => void;
    onDeleteSavedSearch: (id: number) => void;
    saveSearchTrigger?: number;
  } = $props();

  const t = $derived(STRINGS[lang]);

  let creatingFolder = $state(false);
  let newFolderName = $state("");
  let newFolderColor = $state<CollectionColor>("emerald");

  let savingSearch = $state(false);
  let newSearchName = $state("");

  let menuCollectionId = $state<number | null>(null);
  let renamingCollectionId = $state<number | null>(null);
  let renameDraft = $state("");
  let confirmingDeleteId = $state<number | null>(null);
  let htmlDragOverId = $state<number | null>(null);
  let draggedFolderId = $state<number | null>(null);

  let lastTrigger = 0;
  $effect(() => {
    if (saveSearchTrigger > lastTrigger) {
      lastTrigger = saveSearchTrigger;
      savingSearch = true;
    }
  });

  function basename(path: string): string {
    const parts = path.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || path;
  }

  function colorLabel(c: CollectionColor): string {
    if (c === "cobalt") return t.colorCobalt;
    if (c === "ochre") return t.colorOchre;
    if (c === "carmine") return t.colorCarmine;
    return t.colorEmerald;
  }

  function submitNewFolder() {
    const clean = newFolderName.trim();
    if (!clean) {
      creatingFolder = false;
      return;
    }
    onCreateCollection(clean, newFolderColor);
    newFolderName = "";
    newFolderColor = "emerald";
    creatingFolder = false;
  }

  function submitRenameFolder() {
    const clean = renameDraft.trim();
    if (!clean || renamingCollectionId === null) {
      renamingCollectionId = null;
      return;
    }
    onRenameCollection(renamingCollectionId, clean);
    renamingCollectionId = null;
    renameDraft = "";
  }

  function submitSaveSearch() {
    const clean = newSearchName.trim();
    if (!clean) {
      savingSearch = false;
      return;
    }
    onCreateSavedSearch(clean);
    newSearchName = "";
    savingSearch = false;
  }

  function handleFolderDragOver(ev: DragEvent, targetId: number) {
    const types = Array.from(ev.dataTransfer?.types ?? []);
    if (
      types.includes("application/x-fovea-assets") ||
      types.includes("application/x-fovea-folder")
    ) {
      ev.preventDefault();
      if (ev.dataTransfer) {
        ev.dataTransfer.dropEffect = types.includes("application/x-fovea-folder")
          ? "move"
          : "copy";
      }
      htmlDragOverId = targetId;
    }
  }

  function handleFolderDrop(ev: DragEvent, targetId: number) {
    htmlDragOverId = null;
    const rawFolder = ev.dataTransfer?.getData("application/x-fovea-folder");
    if (rawFolder) {
      ev.preventDefault();
      const sourceId = Number.parseInt(rawFolder, 10);
      if (Number.isFinite(sourceId) && sourceId !== targetId) {
        onDropFolderOnFolder(sourceId, targetId);
      }
      draggedFolderId = null;
      return;
    }
    const rawAssets = ev.dataTransfer?.getData("application/x-fovea-assets");
    if (rawAssets) {
      ev.preventDefault();
      try {
        const parsed = JSON.parse(rawAssets) as unknown;
        if (Array.isArray(parsed)) {
          const ids = parsed.filter((v): v is number => typeof v === "number" && Number.isFinite(v));
          if (ids.length > 0) {
            onAssignAssetsByDrop(targetId, ids);
          }
        }
      } catch {
        // ignore malformed payload
      }
    }
  }

  function handleWindowMouseDown(ev: MouseEvent) {
    if (menuCollectionId === null) return;
    const target = ev.target as HTMLElement | null;
    if (!target?.closest(".col-menu-wrap")) {
      menuCollectionId = null;
      confirmingDeleteId = null;
    }
  }

  const isAllActive = $derived(activeCollectionId === null && activeRootId === null);
</script>

<svelte:window onmousedown={handleWindowMouseDown} />

<nav class="sidebar-pane" aria-label={t.foldersSidebarBtn}>
  <div class="sb-section">
    <button
      type="button"
      class={["sb-row", isAllActive && "active"]}
      aria-current={isAllActive ? "true" : undefined}
      onclick={onSelectAll}
    >
      <span class="sb-row-label">{t.sidebarAllItems}</span>
      <span class="sb-count">{totalUnits}</span>
    </button>
  </div>

  <div class="sb-section">
    <div class="sb-head">
      <span class="sb-title">{t.sidebarSavedSearches}</span>
      {#if canSaveCurrentSearch}
        <button
          type="button"
          class="sb-add-btn"
          title={t.saveSearchTitle}
          aria-label={t.saveSearchBtn}
          onclick={() => (savingSearch = !savingSearch)}
        >
          +
        </button>
      {/if}
    </div>

    {#if savingSearch}
      <form
        class="sb-inline-form"
        onsubmit={(e) => {
          e.preventDefault();
          submitSaveSearch();
        }}
      >
        <input
          class="sb-input"
          type="text"
          bind:value={newSearchName}
          placeholder={t.saveSearchPlaceholder}
          spellcheck="false"
        />
        <div class="sb-form-actions">
          <button type="submit" class="sb-mini-primary">{t.saveBtn}</button>
          <button type="button" class="sb-mini-ghost" onclick={() => (savingSearch = false)}>
            {t.cancelBtn}
          </button>
        </div>
      </form>
    {/if}

    {#if savedSearches.length === 0 && !savingSearch}
      <p class="sb-empty">{t.sidebarEmptySearches}</p>
    {:else}
      {#each savedSearches as saved (saved.id)}
        <div class="sb-item-wrap">
          <button
            type="button"
            class="sb-row"
            onclick={() => onApplySavedSearch(saved)}
            title={saved.query || saved.name}
          >
            <span class="sb-row-label">{saved.name}</span>
          </button>
          <button
            type="button"
            class="sb-icon-btn sb-hover-btn"
            aria-label={t.remove}
            title={t.remove}
            onclick={() => onDeleteSavedSearch(saved.id)}
          >
            ×
          </button>
        </div>
      {/each}
    {/if}
  </div>

  <div class="sb-section sb-section-grow">
    <div class="sb-head">
      <span class="sb-title">{t.sidebarFoveaFolders}</span>
      <button
        type="button"
        class="sb-add-btn"
        title={t.newFolderBtn}
        aria-label={t.newFolderBtn}
        onclick={() => {
          creatingFolder = !creatingFolder;
          renamingCollectionId = null;
        }}
      >
        +
      </button>
    </div>

    {#if creatingFolder}
      <form
        class="sb-inline-form"
        onsubmit={(e) => {
          e.preventDefault();
          submitNewFolder();
        }}
      >
        <input
          class="sb-input"
          type="text"
          bind:value={newFolderName}
          placeholder={t.folderNamePlaceholder}
          spellcheck="false"
        />
        <div class="sb-swatches" role="radiogroup" aria-label={t.folderColorLabel}>
          {#each LACQUER_COLORS as c (c)}
            <button
              type="button"
              class={["sb-swatch", newFolderColor === c && "selected"]}
              style:background={lacquerVar(c)}
              aria-label={colorLabel(c)}
              aria-checked={newFolderColor === c}
              role="radio"
              onclick={() => (newFolderColor = c)}
            ></button>
          {/each}
        </div>
        <div class="sb-form-actions">
          <button type="submit" class="sb-mini-primary">{t.createBtn}</button>
          <button type="button" class="sb-mini-ghost" onclick={() => (creatingFolder = false)}>
            {t.cancelBtn}
          </button>
        </div>
      </form>
    {/if}

    {#if collections.length === 0 && !creatingFolder}
      <p class="sb-empty">{t.sidebarEmptyFolders}</p>
    {:else}
      {#each collections as col (col.id)}
        {#if renamingCollectionId === col.id}
          <form
            class="sb-inline-form"
            onsubmit={(e) => {
              e.preventDefault();
              submitRenameFolder();
            }}
          >
            <input
              class="sb-input"
              type="text"
              bind:value={renameDraft}
              placeholder={t.folderNamePlaceholder}
              spellcheck="false"
            />
            <div class="sb-form-actions">
              <button type="submit" class="sb-mini-primary">{t.saveBtn}</button>
              <button
                type="button"
                class="sb-mini-ghost"
                onclick={() => (renamingCollectionId = null)}
              >
                {t.cancelBtn}
              </button>
            </div>
          </form>
        {:else}
          <div
            class={[
              "sb-item-wrap",
              "col-menu-wrap",
              (dropTargetCollectionId === col.id || htmlDragOverId === col.id) && "drop-active",
              draggedFolderId === col.id && "dragging",
            ]}
            data-collection-id={col.id}
            role="group"
            ondragover={(e) => handleFolderDragOver(e, col.id)}
            ondragleave={() => {
              if (htmlDragOverId === col.id) htmlDragOverId = null;
            }}
            ondrop={(e) => handleFolderDrop(e, col.id)}
          >
            <button
              type="button"
              class={["sb-row", activeCollectionId === col.id && "active"]}
              aria-current={activeCollectionId === col.id ? "true" : undefined}
              draggable="true"
              ondragstart={(e) => {
                draggedFolderId = col.id;
                e.dataTransfer?.setData("application/x-fovea-folder", String(col.id));
                if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
              }}
              ondragend={() => {
                draggedFolderId = null;
                htmlDragOverId = null;
              }}
              onclick={() => onSelectCollection(col.id)}
              ondblclick={() => {
                renamingCollectionId = col.id;
                renameDraft = col.name;
              }}
            >
              <span class="sb-dot" style:background={lacquerVar(col.color_tag)}></span>
              <span class="sb-row-label">{col.name}</span>
              <span class="sb-count">{col.asset_count}</span>
            </button>

            <button
              type="button"
              class="sb-icon-btn sb-menu-trigger"
              aria-label={t.folderActionsAria}
              aria-expanded={menuCollectionId === col.id}
              onclick={() => {
                confirmingDeleteId = null;
                menuCollectionId = menuCollectionId === col.id ? null : col.id;
              }}
            >
              ⋯
            </button>

            {#if menuCollectionId === col.id}
              <div class="col-popover" role="menu" aria-label={col.name}>
                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item"
                  onclick={() => {
                    menuCollectionId = null;
                    onTransferFiles(col.id);
                  }}
                >
                  {t.transferFilesAction}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item"
                  onclick={() => {
                    menuCollectionId = null;
                    onOpenCollectionInBoard(col.id);
                  }}
                >
                  {t.openFolderInBoard}
                </button>
                {#if collections.length >= 2}
                  <button
                    type="button"
                    role="menuitem"
                    class="col-pop-item"
                    onclick={() => {
                      menuCollectionId = null;
                      onOpenMergeModal(col.id, null);
                    }}
                  >
                    {t.mergeIntoFolder}
                  </button>
                {/if}
                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item"
                  onclick={() => {
                    menuCollectionId = null;
                    renamingCollectionId = col.id;
                    renameDraft = col.name;
                  }}
                >
                  {t.renameBoardBtn}
                </button>
                <div class="col-pop-divider"></div>
                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item"
                  onclick={() => {
                    menuCollectionId = null;
                    onExportCollectionMarkdown(col.id);
                  }}
                >
                  {t.exportFolderMarkdown}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item"
                  onclick={() => {
                    menuCollectionId = null;
                    onExportCollection(col.id);
                  }}
                >
                  {t.exportFolderCopy}
                </button>

                <div class="col-pop-divider"></div>
                <div class="col-pop-colors">
                  {#each LACQUER_COLORS as c (c)}
                    <button
                      type="button"
                      class={["sb-swatch", col.color_tag === c && "selected"]}
                      style:background={lacquerVar(c)}
                      aria-label={colorLabel(c)}
                      title={colorLabel(c)}
                      onclick={() => {
                        onSetCollectionColor(col.id, c);
                      }}
                    ></button>
                  {/each}
                </div>
                <div class="col-pop-divider"></div>

                <button
                  type="button"
                  role="menuitem"
                  class="col-pop-item danger"
                  onclick={() => {
                    if (confirmingDeleteId !== col.id) {
                      confirmingDeleteId = col.id;
                      return;
                    }
                    confirmingDeleteId = null;
                    menuCollectionId = null;
                    onDeleteCollection(col.id);
                  }}
                >
                  {confirmingDeleteId === col.id ? t.deleteFolderConfirm : t.deleteFolderAction}
                </button>
              </div>
            {/if}
          </div>
        {/if}
      {/each}
    {/if}
  </div>

  <div class="sb-section">
    <div class="sb-head">
      <span class="sb-title">{t.sidebarDiskSources}</span>
      <button
        type="button"
        class="sb-add-btn"
        title={t.watchFolderTitle}
        aria-label={t.watchFolder}
        onclick={onWatchFolder}
      >
        +
      </button>
    </div>

    {#each watchedRoots as root (root.id)}
      <div class="sb-item-wrap">
        <button
          type="button"
          class={["sb-row", activeRootId === root.id && "active"]}
          aria-current={activeRootId === root.id ? "true" : undefined}
          title={root.path}
          onclick={() => onSelectRoot(root.id)}
        >
          <span class="sb-row-label">{basename(root.path)}</span>
          <span class="sb-count">{root.asset_count}</span>
        </button>
        <button
          type="button"
          class="sb-icon-btn sb-hover-btn"
          aria-label={t.remove}
          title={t.remove}
          onclick={() => onRemoveRoot(root.id, root.path)}
        >
          ×
        </button>
      </div>
    {/each}
  </div>
</nav>

<style>
  .sidebar-pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    background: var(--bg-surface);
    border-right: 1px solid var(--border-subtle);
    padding: 12px 10px;
    gap: 12px;
  }

  .sb-section {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .sb-section + .sb-section {
    padding-top: 10px;
    border-top: 1px solid var(--border-subtle);
  }

  .sb-section-grow {
    flex: 1 0 auto;
  }

  .sb-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 0 6px 2px;
  }

  .sb-title {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--ink-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .sb-add-btn {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-family: var(--font-sans);
    font-size: var(--text-base);
    font-weight: 600;
    line-height: 1;
    width: 22px;
    height: 22px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 140ms var(--ease-out), color 140ms var(--ease-out);
  }

  .sb-add-btn:hover {
    background: var(--surface-tint);
    color: var(--accent);
  }

  .sb-item-wrap {
    position: relative;
    display: flex;
    align-items: center;
    gap: 2px;
    border-radius: var(--radius-sm);
    transition: background-color 140ms var(--ease-out);
  }

  .sb-item-wrap.drop-active {
    background: var(--accent-tint);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .sb-item-wrap.dragging {
    opacity: 0.55;
  }

  .sb-row {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 500;
    padding: 5px 7px;
    border-radius: var(--radius-sm);
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 7px;
    text-align: left;
    cursor: pointer;
    transition: background-color 140ms var(--ease-out), color 140ms var(--ease-out);
  }

  .sb-row:hover {
    background: var(--surface-tint);
  }

  .sb-row.active {
    background: var(--accent-tint);
    color: var(--accent);
    font-weight: 600;
  }

  .sb-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
  }

  .sb-row-label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .sb-count {
    font-size: var(--text-sm);
    color: var(--ink-muted);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
  }

  .sb-row.active .sb-count {
    color: var(--accent);
  }

  .sb-icon-btn {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-family: var(--font-sans);
    font-size: var(--text-base);
    line-height: 1;
    width: 22px;
    height: 26px;
    border-radius: var(--radius-sm);
    cursor: pointer;
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background-color 140ms var(--ease-out), color 140ms var(--ease-out), opacity 140ms var(--ease-out);
  }

  .sb-icon-btn:hover {
    background: var(--surface-tint);
    color: var(--ink);
  }

  .sb-hover-btn {
    opacity: 0;
  }

  .sb-item-wrap:hover .sb-hover-btn,
  .sb-hover-btn:focus-visible {
    opacity: 1;
  }

  .sb-menu-trigger {
    opacity: 0.72;
  }

  .sb-item-wrap:hover .sb-menu-trigger,
  .sb-menu-trigger[aria-expanded="true"] {
    opacity: 1;
  }

  .sb-empty {
    margin: 2px 6px 4px;
    font-size: var(--text-sm);
    line-height: 1.4;
    color: var(--ink-muted);
  }

  .sb-inline-form {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 6px;
    border-radius: var(--radius-sm);
    background: var(--surface-tint);
  }

  .sb-input {
    width: 100%;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--bg-surface);
    color: var(--ink);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    padding: 5px 7px;
    outline: none;
    transition: border-color 140ms var(--ease-out);
  }

  .sb-input:focus {
    border-color: var(--accent);
  }

  .sb-swatches,
  .col-pop-colors {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .col-pop-colors {
    padding: 4px 8px;
  }

  .sb-swatch {
    appearance: none;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid transparent;
    padding: 0;
    cursor: pointer;
    transition: transform 140ms var(--ease-out), border-color 140ms var(--ease-out);
  }

  .sb-swatch:hover {
    transform: scale(1.12);
  }

  .sb-swatch.selected {
    border-color: var(--ink);
  }

  .sb-form-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .sb-mini-primary {
    appearance: none;
    border: 1px solid var(--accent);
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--on-accent);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 600;
    padding: 3px 9px;
    cursor: pointer;
  }

  .sb-mini-ghost {
    appearance: none;
    border: none;
    background: transparent;
    color: var(--ink-muted);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 500;
    padding: 3px 6px;
    cursor: pointer;
  }

  .sb-mini-ghost:hover {
    color: var(--ink);
  }

  .col-popover {
    position: absolute;
    left: 6px;
    top: calc(100% + 4px);
    z-index: 45;
    width: 208px;
    max-height: 300px;
    overflow-y: auto;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow-elevated);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .col-pop-item {
    appearance: none;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--ink);
    font-family: var(--font-sans);
    font-size: var(--text-sm);
    font-weight: 500;
    padding: 5px 8px;
    text-align: left;
    cursor: pointer;
    transition: background-color 140ms var(--ease-out), color 140ms var(--ease-out);
  }

  .col-pop-item:hover {
    background: var(--surface-tint);
  }

  .col-pop-item.danger {
    color: var(--error);
  }

  .col-pop-divider {
    height: 1px;
    background: var(--border-subtle);
    margin: 4px 2px;
  }

  @media (prefers-reduced-motion: reduce) {
    .sb-add-btn,
    .sb-item-wrap,
    .sb-row,
    .sb-icon-btn,
    .sb-input,
    .sb-swatch,
    .col-pop-item {
      transition: none;
    }
  }
</style>
