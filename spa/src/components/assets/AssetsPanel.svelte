<script lang="ts">
  // AssetsPanel (TCK-sf0w; TCK-0088's grid before it) — the ticket page's
  // assets as a list: one row per asset (AssetRow), files added by the
  // button, a drop anywhere on the section or a paste anywhere on the page
  // that is not into text, each with its own upload row (UploadQueue).
  // `?asset=` and the viewer dialog are the host's (`onOpen`); the host
  // hands the viewer's header back here through `act`.
  //
  // Every write invalidates the ticket's query family, as the SSE `asset`
  // events (TCK-0087) do. A removal waits out its undo in
  // lib/assetRemoval.svelte.ts: the row stays, dimmed, until then.
  //
  // Keyboard: the list is one tab stop (roving); ↑/↓/Home/End move, Enter
  // opens, `c` copies, F2 renames, `.` opens the menu, Delete removes. No
  // key pressed in the panel reaches the page's shortcuts.
  //
  // TCK-c04z: `readonly` (a soft-deleted ticket) keeps the rows, the
  // viewer, copy, download and the versions.
  import { tick } from "svelte";
  import type { AssetRow as Asset } from "../../api/types.ts";
  import { assetDownloadUrl } from "../../api/assets.ts";
  import { isTextKind } from "../../lib/assetKind.ts";
  import { assetReference } from "../../lib/assetRefs.ts";
  import { removals } from "../../lib/assetRemoval.svelte.ts";
  import { clipboardName, uploadQueue } from "../../lib/assetUpload.svelte.ts";
  import { copyText } from "../../lib/clipboard.ts";
  import { assetUrlMap } from "../../lib/assetUrls.ts";
  import { compact } from "../../lib/compact.svelte.ts";
  import { inEditable, ownKeys } from "../../lib/ownKeys.ts";
  import { theme as colorTheme } from "../../lib/theme.svelte.ts";
  import { UNDO_MS } from "../../lib/undo.svelte.ts";
  import { invalidate } from "../../state/queries.svelte.ts";
  import type { AssetAction } from "./actions.ts";
  import AssetIcon from "./AssetIcon.svelte";
  import AssetRow from "./AssetRow.svelte";
  import UploadQueue from "./UploadQueue.svelte";

  type ToastAction = { label: string; run: () => void; testid?: string };

  let {
    id,
    code,
    assets = [],
    onToast = () => () => undefined,
    readonly = false,
    onOpen = () => undefined,
    editorDirty = $bindable(false),
  }: {
    /** The ticket. */
    id: string;
    /** Its project. */
    code: string | null;
    /** The task payload's assets (metadata; the bytes stream separately). */
    assets?: Asset[];
    /** Show a toast (for `ms`); the result takes it down. */
    onToast?: (text: string, actions?: ToastAction[], ms?: number) => () => void;
    /** TCK-c04z: a deleted ticket. */
    readonly?: boolean;
    /** Open the viewer on this asset (the host owns the dialog). */
    onOpen?: (aid: string) => void;
    /** The text editor holds unsaved changes (the host's leave guard). */
    editorDirty?: boolean;
  } = $props();

  /** Rows shown before "Show all". */
  const COLLAPSED = 8;

  const queue = $derived(uploadQueue(code, id));
  const urls = $derived(assetUrlMap(id, code, assets));
  const isLeaving = (asset: Asset): boolean => removals.has(code, id, asset.id);
  const live = $derived(assets.filter((asset) => !isLeaving(asset)));
  let showAll = $state(false);
  const visible = $derived(showAll ? assets : assets.slice(0, COLLAPSED));
  /** The rows the keyboard walks. */
  const reachable = $derived(visible.filter((asset) => !isLeaving(asset)));

  let section: HTMLElement | undefined = $state();
  let fileInput: HTMLInputElement | undefined = $state();
  let photoInput: HTMLInputElement | undefined = $state();
  let replaceInput: HTMLInputElement | undefined = $state();

  /** The row holding the list's tab stop. */
  let activeId = $state<string | null>(null);
  const tabStop = $derived(reachable.find((asset) => asset.id === activeId)?.id ?? reachable[0]?.id ?? null);
  let editing = $state<{ aid: string; what: "caption" | "rename" } | null>(null);
  let menuFor = $state<string | null>(null);
  let versionsFor = $state<string | null>(null);

  function focusRow(aid: string): void {
    section?.querySelector<HTMLElement>(`[data-asset-open="${aid}"]`)?.focus({ preventScroll: true });
  }

  /** Focus `aid`'s row unless something else took the focus meanwhile. */
  async function returnFocus(aid: string): Promise<void> {
    await tick();
    focusRow(aid);
  }

  // A delete arriving mid-edit drops what is open; a removal the panel
  // started is sent when the panel goes.
  $effect(() => {
    if (!readonly) return;
    editing = null;
    menuFor = null;
    dragged = 0;
    dragging = false;
  });
  const owner = {};
  $effect(() => () => removals.flush(owner));

  // --- adding -----------------------------------------------------------------------

  function add(files: Iterable<File>): void {
    if (readonly) return;
    for (const file of files) {
      queue.add(file, { live });
      showAll = true;
    }
  }

  function pickInto(input: HTMLInputElement): void {
    add(Array.from(input.files ?? []));
    input.value = ""; // the same file can be picked again
  }

  // A pasted file attaches to this ticket, except where the paste is text
  // being edited. A made-up name never asks about a clash: two screenshots
  // of one minute are two files.
  function onPaste(event: ClipboardEvent): void {
    if (readonly || event.defaultPrevented || inEditable(event.target)) return;
    const files = Array.from(event.clipboardData?.files ?? []);
    if (files.length === 0) return;
    event.preventDefault();
    for (const file of files) {
      const { name, generated } = clipboardName(file);
      const item = queue.add(file, { name, live: generated ? [] : live });
      showAll = true;
      item.result.then(
        (asset) => onToast(`attached ${asset.filename}`),
        () => undefined, // its row says why
      );
    }
  }

  // Dragging over the section's children fires enter/leave pairs.
  let dragDepth = 0;
  let dragging = $state(false);
  let dragged = $state(0);
  const carriesFiles = (event: DragEvent): boolean => !readonly && !!event.dataTransfer?.types.includes("Files");

  function onDragEnter(event: DragEvent): void {
    if (!carriesFiles(event)) return;
    event.preventDefault();
    dragDepth += 1;
    dragging = true;
    dragged = Array.from(event.dataTransfer?.items ?? []).filter((item) => item.kind === "file").length;
  }

  function onDragLeave(event: DragEvent): void {
    if (!dragging || !carriesFiles(event)) return;
    dragDepth -= 1;
    if (dragDepth <= 0) endDrag();
  }

  function onDrop(event: DragEvent): void {
    endDrag();
    if (readonly || !event.dataTransfer?.files.length) return;
    event.preventDefault();
    add(Array.from(event.dataTransfer.files));
  }

  function endDrag(): void {
    dragDepth = 0;
    dragging = false;
  }

  // --- the actions -------------------------------------------------------------------

  /** Do `action` to `asset`: the rows, their keys and the viewer's header. */
  export function act(action: AssetAction, asset: Asset): void {
    if (action === "open") {
      focusRow(asset.id); // where the viewer's Esc returns to
      onOpen(asset.id);
    } else if (action === "copy") void copyReference(asset);
    else if (action === "versions") versionsFor = asset.id;
    else if (action === "download") download(asset);
    else if (readonly) return;
    else if (action === "caption" || action === "rename") editing = { aid: asset.id, what: action };
    else if (action === "replace") chooseReplacement(asset);
    else if (action === "edit") editText(asset);
    else remove(asset);
  }

  async function copyReference(asset: Asset): Promise<void> {
    try {
      await copyText(assetReference(asset));
      onToast(`copied: ${assetReference(asset)}`);
    } catch {
      onToast(assetReference(asset)); // denied: the reference itself, to select
    }
  }

  function download(asset: Asset): void {
    const link = document.createElement("a");
    link.href = assetDownloadUrl(urls.get(asset.filename) ?? "");
    link.download = asset.filename;
    link.referrerPolicy = "no-referrer";
    link.click();
  }

  // The version the human saw when choosing the file is the one replaced.
  let replacing: Asset | null = null;
  function chooseReplacement(asset: Asset): void {
    replacing = asset;
    replaceInput?.click();
  }

  function onReplacement(input: HTMLInputElement): void {
    const file = input.files?.[0];
    const asset = replacing;
    input.value = "";
    replacing = null;
    if (!file || !asset || readonly) return;
    showAll = true;
    queue.add(file, { replaces: asset }).result.then(
      (row) => onToast(row.version === asset.version ? `${row.filename}: same bytes, still v${row.version}` : `replaced ${row.filename}, now v${row.version}`),
      () => undefined, // its row says why
    );
  }

  let textAsset = $state<Asset | null>(null);
  const textRow = $derived(textAsset && (assets.find((asset) => asset.id === textAsset!.id) ?? textAsset));
  let AssetTextEditor = $state<typeof import("./AssetTextEditor.svelte").default | null>(null);
  /** What the editor hands focus back to. */
  let editorOpener: HTMLElement | null = null;

  function editText(asset: Asset): void {
    if (!isTextKind(asset.kind)) return;
    editorOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    textAsset = asset;
    if (AssetTextEditor !== null) return;
    import("./AssetTextEditor.svelte").then(
      (module) => (AssetTextEditor = module.default),
      () => {
        textAsset = null;
        onToast("the text editor failed to load — reload the page");
      },
    );
  }

  async function closeEditor(): Promise<void> {
    textAsset = null;
    await tick();
    if (editorOpener?.isConnected) editorOpener.focus({ preventScroll: true });
  }

  function remove(asset: Asset): void {
    const at = reachable.findIndex((row) => row.id === asset.id);
    const next = reachable[at + 1] ?? reachable[at - 1];
    const hadFocus = section?.contains(document.activeElement) ?? false;
    const dismiss = onToast(
      `Removed ${asset.filename}`,
      [{ label: "Undo", run: () => removals.undo(asset), testid: "asset-undo" }],
      UNDO_MS,
    );
    removals.start({
      code,
      ticket: id,
      asset,
      owner,
      onSettled: dismiss,
      onError: (message) => onToast(message),
    });
    if (!hadFocus) return;
    if (next) void returnFocus(next.id);
    else section?.querySelector<HTMLElement>('[data-testid="asset-add"]')?.focus({ preventScroll: true });
  }

  // --- keyboard ----------------------------------------------------------------------

  function onKeydown(event: KeyboardEvent): void {
    if (inEditable(event.target)) return;
    const aid = (event.target as Element).closest<HTMLElement>("[data-asset-open]")?.dataset.assetOpen;
    const asset = reachable.find((row) => row.id === aid);
    if (asset && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey && rowKey(event.key, asset)) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    ownKeys(event);
  }

  /** The row's keys; true when `key` is one. */
  function rowKey(key: string, asset: Asset): boolean {
    const at = reachable.indexOf(asset);
    const move = (to: number): boolean => {
      const row = reachable[Math.min(Math.max(to, 0), reachable.length - 1)];
      if (row) focusRow(row.id);
      return true;
    };
    switch (key) {
      case "ArrowDown":
        return move(at + 1);
      case "ArrowUp":
        return move(at - 1);
      case "Home":
        return move(0);
      case "End":
        return move(reachable.length - 1);
      case "Escape":
        // Leave the list first; the next Escape is the page's.
        (document.activeElement as HTMLElement | null)?.blur();
        return true;
      case "Enter":
        act("open", asset);
        return true;
      case "c":
        act("copy", asset);
        return true;
      case ".":
        menuFor = asset.id;
        return true;
      case "F2":
        act("rename", asset);
        return true;
      case "Delete":
      case "Backspace": // a Mac keyboard's delete key
        act("remove", asset);
        return true;
      default:
        return false;
    }
  }
</script>

<svelte:window onpaste={onPaste} />

<!-- The keys are the rows' (each a button); the drop has the Add button. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  class="assets"
  class:dragging
  data-own-keys
  data-testid="assets-panel"
  aria-label="Assets"
  bind:this={section}
  onkeydown={onKeydown}
  ondragenter={onDragEnter}
  ondragover={(event) => {
    if (carriesFiles(event)) event.preventDefault();
  }}
  ondragleave={onDragLeave}
  ondrop={onDrop}
>
  {#if dragging}
    <span class="drop-label" data-testid="asset-drop-label"
      >Drop {dragged === 0 ? "files" : dragged === 1 ? "1 file" : `${dragged} files`} to attach to {id}</span
    >
  {/if}
  <div class="head">
    <h2 class="tk-section-label">
      Assets{#if live.length > 0}{" "}<span class="count" data-testid="asset-count">{live.length}</span>{/if}
    </h2>
    {#if !readonly && !compact.current}
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm"
        data-testid="asset-add"
        disabled={dragging}
        onclick={() => fileInput?.click()}><AssetIcon name="up" />Add</button
      >
    {/if}
  </div>

  {#if assets.length > 0}
    <ul class="list" data-testid="asset-list" aria-label="Assets">
      {#each visible as asset (asset.id)}
        <AssetRow
          {asset}
          ticketId={id}
          {code}
          url={urls.get(asset.filename) ?? ""}
          tabbable={asset.id === tabStop}
          {readonly}
          leaving={isLeaving(asset)}
          editing={editing?.aid === asset.id ? editing.what : null}
          bind:menuOpen={() => menuFor === asset.id, (open) => (menuFor = open ? asset.id : null)}
          versionsOpen={versionsFor === asset.id}
          onAction={(action) => act(action, asset)}
          onFocus={() => (activeId = asset.id)}
          onEditDone={() => {
            editing = null;
            void returnFocus(asset.id);
          }}
          onVersionsClose={() => (versionsFor = null)}
          onReturnFocus={() => focusRow(asset.id)}
        />
      {/each}
    </ul>
  {/if}
  {#if !readonly}
    <UploadQueue {queue} {assets} />
  {/if}
  {#if assets.length > COLLAPSED}
    <button
      type="button"
      class="tk-btn tk-btn-ghost tk-btn-sm showall"
      aria-expanded={showAll}
      data-testid="asset-show-all"
      onclick={() => (showAll = !showAll)}>{showAll ? "Show fewer" : `Show all ${live.length}`}</button
    >
  {/if}

  {#if readonly}
    {#if assets.length === 0}<p class="none" data-testid="asset-none">No assets</p>{/if}
  {:else}
    {#if assets.length === 0 && queue.items.length === 0}
      <div class="empty-zone" data-testid="asset-empty">
        <AssetIcon name="up" size={22} />
        <p class="big">Drop files here</p>
        <p>
          or <button type="button" class="link" data-testid="asset-choose" onclick={() => fileInput?.click()}>choose files</button>, or
          paste a screenshot
        </p>
        <p class="keys">Images, SVG, HTML, Markdown, Mermaid, JSON, PDF, text · up to 16 MiB each</p>
      </div>
    {:else if !compact.current}
      <p class="dropfoot">
        <AssetIcon name="up" /><span
          >Drop, paste or <button type="button" class="link" data-testid="asset-choose" onclick={() => fileInput?.click()}
            >choose</button
          > to add</span
        >
      </p>
    {/if}
    {#if compact.current}
      <div class="phone-add">
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          data-testid="asset-add"
          onclick={() => fileInput?.click()}><AssetIcon name="up" />Add files</button
        >
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          data-testid="asset-photo"
          onclick={() => photoInput?.click()}>Photo</button
        >
      </div>
      <input
        bind:this={photoInput}
        type="file"
        accept="image/*"
        capture
        hidden
        data-testid="asset-photo-input"
        onchange={(event) => pickInto(event.currentTarget)}
      />
    {/if}
    <input
      bind:this={fileInput}
      type="file"
      multiple
      hidden
      data-testid="asset-add-input"
      onchange={(event) => pickInto(event.currentTarget)}
    />
    <input
      bind:this={replaceInput}
      type="file"
      hidden
      data-testid="asset-replace-input"
      onchange={(event) => onReplacement(event.currentTarget)}
    />
  {/if}
</section>

{#if textRow && AssetTextEditor && !readonly}
  {#key textRow.id}
    <AssetTextEditor
      ticketId={id}
      {code}
      asset={textRow}
      assetUrls={urls}
      scheme={colorTheme.applied}
      bind:dirty={editorDirty}
      onSaved={(row) => {
        void invalidate(`/api/tasks/${id}`);
        onToast(`saved ${row.filename}, now v${row.version}`);
      }}
      onClose={() => void closeEditor()}
    />
  {/key}
{/if}

<style>
  .assets {
    border-top: 1px solid var(--tk-border);
    padding-top: 10px;
    position: relative;
  }
  .assets.dragging::after {
    background: color-mix(in srgb, var(--tk-accent) 8%, transparent);
    border: 2px dashed var(--tk-accent);
    border-radius: 8px;
    content: "";
    inset: 4px 0 -6px -6px;
    pointer-events: none;
    position: absolute;
  }
  .drop-label {
    background: var(--tk-accent);
    border-radius: 999px;
    bottom: -18px;
    box-shadow: var(--tk-shadow-pop);
    color: var(--tk-on-accent);
    font-size: var(--tk-font-size-sm);
    font-weight: 500;
    left: 50%;
    padding: 4px 10px;
    pointer-events: none;
    position: absolute;
    transform: translateX(-50%);
    white-space: nowrap;
    z-index: 2;
  }
  .head {
    align-items: center;
    display: flex;
    gap: 8px;
    justify-content: space-between;
  }
  .count {
    font-weight: 400;
    margin-left: 4px;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
  }
  .showall {
    margin-top: 4px;
  }
  .none {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 6px 0 0;
  }
  .empty-zone {
    border: 1.5px dashed var(--tk-border);
    border-radius: 8px;
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin-top: 8px;
    padding: 18px 12px;
    text-align: center;
  }
  .empty-zone p {
    margin: 0;
  }
  .empty-zone .big {
    color: var(--tk-text);
    font-weight: 500;
    margin: 6px 0 2px;
  }
  .empty-zone .keys {
    font-size: var(--tk-font-size-xs);
    margin-top: 6px;
  }
  .dropfoot {
    align-items: center;
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-xs);
    gap: 6px;
    margin: 6px 0 0;
    padding: 7px 8px;
  }
  .link {
    background: none;
    border: 0;
    color: var(--tk-accent);
    cursor: pointer;
    font: inherit;
    padding: 0;
    text-decoration: underline;
  }
  .phone-add {
    display: flex;
    gap: 8px;
    margin-top: 8px;
  }
  .phone-add .tk-btn {
    flex: 1;
    min-height: 40px;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .showall {
      min-height: 40px;
    }
    .empty-zone .link {
      min-height: 40px;
    }
  }
</style>
