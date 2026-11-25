<script lang="ts">
  // AssetTextEditor (TCK-sf0w) — a text asset edited in place: a monospace
  // textarea, with the viewer's rendered preview of the unsaved text for
  // the kinds that render. A lazy chunk, opened from a row or the viewer.
  //
  // - Save PUTs the UTF-8 bytes over the version it opened (`If-Match`) and
  //   stays open. A 412 writes nothing and offers Reload (drop the edit),
  //   Overwrite (send it over the version that is current) or going on.
  // - Closing with unsaved changes asks first; so does leaving the page
  //   (`dirty`, the host's route guard).
  // - Read-only: a file over 1 MiB, binary bytes, and text with a U+FFFD
  //   (what the decoder leaves for bytes that are not UTF-8: saving would
  //   write it over them). A BOM and CRLF line ends are kept.
  import { Dialog } from "bits-ui";
  import { assetBytesUrl, assetReplace, assetVersions, staleAssetSha, type AssetVersion } from "../../api/assets.ts";
  import type { AssetRow } from "../../api/types.ts";
  import { actorText } from "../../lib/actor.ts";
  import { humanSize, kindColor, kindShort, KIND_META } from "../../lib/assetKind.ts";
  import { fetchAssetText, limitLabel, TEXT_LIMIT } from "../../lib/assetText.ts";
  import { ageAgo } from "../../lib/questions.ts";
  import { invalidate } from "../../state/queries.svelte.ts";
  import AssetViewer from "../AssetViewer.svelte";
  import AssetIcon from "./AssetIcon.svelte";

  let {
    ticketId,
    code,
    asset,
    assetUrls,
    scheme,
    dirty = $bindable(false),
    onSaved,
    onClose,
  }: {
    ticketId: string;
    code: string | null;
    /** The asset as its ticket has it now. */
    asset: AssetRow;
    assetUrls: Map<string, string>;
    scheme: "light" | "dark";
    /** Unsaved changes (the host's leave guard). */
    dirty?: boolean;
    onSaved: (asset: AssetRow) => void;
    onClose: () => void;
  } = $props();

  // What the text was loaded from: a save replaces exactly this.
  // svelte-ignore state_referenced_locally
  let base = $state.raw<{ sha256: string; version: number; size: number | null }>({
    sha256: asset.sha256,
    version: asset.version,
    size: asset.size,
  });
  let loadedText = $state<string | null>(null);
  let draft = $state("");
  let loadError = $state<string | null>(null);
  /** Why it cannot be edited (null: it can). */
  let locked = $state<string | null>(null);
  let bom = false;
  let crlf = false;

  let saving = $state(false);
  let saveError = $state<string | null>(null);
  let conflict = $state.raw<{ sha256: string; newest: AssetVersion | null } | null>(null);
  let confirmClose = $state(false);

  const unsaved = $derived(loadedText !== null && draft !== loadedText);
  $effect(() => {
    dirty = unsaved;
  });
  $effect(() => () => (dirty = false));

  let pass = new AbortController();
  $effect(() => () => pass.abort());

  async function load(): Promise<void> {
    pass.abort();
    const mine = (pass = new AbortController());
    loadError = null;
    locked = null;
    try {
      const url = assetUrls.get(asset.filename);
      if (url === undefined) throw new Error("this asset is gone");
      const result = await fetchAssetText(url, TEXT_LIMIT, mine.signal);
      if (mine.signal.aborted) return;
      const size = new TextEncoder().encode(result.text).length;
      bom = base.size !== null && size + 3 === base.size;
      crlf = /\r\n/.test(result.text) && !/(^|[^\r])\n/.test(result.text);
      if (result.binary) locked = "Not text: download to edit.";
      else if (result.truncated) locked = `Over ${limitLabel(TEXT_LIMIT)}: download to edit.`;
      else if (result.text.includes("\uFFFD")) locked = "Not valid UTF-8: download to edit.";
      loadedText = draft = previewText = result.text.replace(/\r\n/g, "\n");
    } catch (cause) {
      if (!mine.signal.aborted) loadError = cause instanceof Error ? cause.message : String(cause);
    }
  }

  const previews = $derived(
    asset.kind === "markdown" || asset.kind === "mermaid" || asset.kind === "html" || asset.kind === "svg",
  );
  // The preview follows the typing at a distance.
  let previewText = $state("");
  $effect(() => {
    const text = draft;
    const timer = setTimeout(() => (previewText = text), 200);
    return () => clearTimeout(timer);
  });
  void load();

  const lines = $derived(draft === "" ? 0 : draft.split("\n").length - (draft.endsWith("\n") ? 1 : 0));

  async function save(): Promise<void> {
    if (saving || !unsaved || locked !== null || conflict !== null) return;
    saving = true;
    saveError = null;
    const text = draft;
    const bytes = new Blob([bom ? "\uFEFF" : "", crlf ? text.replace(/\n/g, "\r\n") : text], { type: asset.mime });
    try {
      const { asset: row } = await assetReplace(ticketId, asset.id, bytes, base.sha256, { code });
      base = { sha256: row.sha256, version: row.version, size: row.size };
      loadedText = text;
      onSaved(row);
    } catch (cause) {
      const sha256 = staleAssetSha(cause);
      if (sha256 === null) saveError = cause instanceof Error ? cause.message : String(cause);
      else conflict = { sha256, newest: await versionOf(sha256) };
    } finally {
      saving = false;
    }
  }

  /** The version that is in the way (best effort: the prompt works without). */
  async function versionOf(sha256: string): Promise<AssetVersion | null> {
    void invalidate(`/api/tasks/${ticketId}`);
    try {
      const { versions } = await assetVersions(ticketId, asset.id, code);
      return versions.find((version) => version.sha256 === sha256) ?? null;
    } catch {
      return null;
    }
  }

  function reload(): void {
    if (conflict === null) return;
    const { sha256, newest } = conflict;
    base = { sha256, version: newest?.n ?? asset.version, size: newest?.size ?? null };
    conflict = null;
    loadedText = null;
    void load();
  }

  function overwrite(): void {
    if (conflict === null) return;
    base = { ...base, sha256: conflict.sha256 };
    conflict = null;
    void save();
  }

  /** Esc, Cancel, the close button: unsaved changes ask first. */
  function requestClose(): void {
    if (saving) return;
    if (unsaved) confirmClose = true;
    else onClose();
  }

  function onKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      event.stopPropagation(); // the page's ⌘S saves its own document
      void save();
    }
  }

  const heading = $derived(
    locked !== null
      ? `v${base.version} · ${humanSize(asset.size)} · read-only`
      : `Editing v${base.version} · ${humanSize(base.size ?? asset.size)}${unsaved ? " · unsaved changes" : ""}`,
  );
</script>

<svelte:window
  onbeforeunload={(event) => {
    if (!unsaved) return;
    event.preventDefault();
    event.returnValue = "";
  }}
/>

<Dialog.Root
  open
  onOpenChange={(next) => {
    if (!next) requestClose();
  }}
>
  <Dialog.Portal>
    <Dialog.Content
      class="asset-editor-overlay"
      data-own-keys
      data-testid="asset-editor"
      aria-label={`Edit ${asset.filename}`}
      escapeKeydownBehavior="close"
      interactOutsideBehavior="ignore"
      onEscapeKeydown={(event) => {
        event.preventDefault();
        if (confirmClose) confirmClose = false;
        else requestClose();
      }}
      onOpenAutoFocus={(event) => event.preventDefault()}
      onCloseAutoFocus={(event) => event.preventDefault()}
      onkeydown={onKeydown}
    >
      <div class="dlg" data-testid="asset-editor-dialog">
        <header class="head">
          <span class="badge" style:--kc={kindColor(asset.kind)} title={KIND_META[asset.kind].label}>{kindShort(asset)}</span>
          <div class="title">
            <div class="name">
              <Dialog.Title class="asset-editor-fn" data-testid="asset-editor-title">{asset.filename}</Dialog.Title>
              <span class="ver" data-testid="asset-editor-version">v{base.version}</span>
              {#if unsaved}<span class="dirty" title="unsaved changes"></span>{/if}
            </div>
            <p class="meta" data-testid="asset-editor-meta">{heading}</p>
          </div>
          <div class="tools">
            <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="asset-editor-cancel" onclick={requestClose}
              >Cancel</button
            >
            {#if locked === null}
              <button
                type="button"
                class="tk-btn tk-btn-primary tk-btn-sm"
                data-testid="asset-editor-save"
                disabled={!unsaved || saving || conflict !== null}
                onclick={() => void save()}>{saving ? "Saving…" : "Save"}</button
              >
            {/if}
            <button
              type="button"
              class="tk-iconbtn"
              aria-label="Close (Esc)"
              title="Close (Esc)"
              data-testid="asset-editor-close"
              onclick={requestClose}><AssetIcon name="x" /></button
            >
          </div>
        </header>
        {#if confirmClose}
          <div class="bar" role="alert" data-testid="asset-editor-unsaved">
            <span class="warn"><AssetIcon name="warn" /></span>
            <span class="msg"><b>Unsaved changes.</b> Close and lose them?</span>
            <button
              type="button"
              class="tk-btn tk-btn-danger tk-btn-sm"
              data-testid="asset-editor-discard"
              onclick={onClose}>Discard changes</button
            >
            <button
              type="button"
              class="tk-btn tk-btn-ghost tk-btn-sm"
              data-testid="asset-editor-stay"
              onclick={() => (confirmClose = false)}>Keep editing</button
            >
          </div>
        {:else if conflict !== null}
          <div class="bar" role="alert" data-testid="asset-editor-conflict">
            <span class="warn"><AssetIcon name="warn" /></span>
            <span class="msg"
              ><b>Changed elsewhere.</b> <span class="mono">{asset.filename}</span>
              {#if conflict.newest}is now v{conflict.newest.n} ({conflict.newest.by ? `${actorText(conflict.newest.by, true)}, ` : ""}{ageAgo(conflict.newest.at)}).{:else}has a newer version.{/if}
              Your save was not written.</span
            >
            <button
              type="button"
              class="tk-btn tk-btn-secondary tk-btn-sm"
              data-testid="asset-editor-reload"
              onclick={reload}><AssetIcon name="retry" />Reload{conflict.newest ? ` v${conflict.newest.n}` : ""}</button
            >
            <button
              type="button"
              class="tk-btn tk-btn-danger tk-btn-sm"
              data-testid="asset-editor-overwrite"
              onclick={overwrite}>Overwrite{conflict.newest ? ` as v${conflict.newest.n + 1}` : ""}</button
            >
            <button
              type="button"
              class="tk-btn tk-btn-ghost tk-btn-sm"
              data-testid="asset-editor-keep"
              onclick={() => (conflict = null)}>Keep editing</button
            >
          </div>
        {:else if saveError !== null || locked !== null}
          <div class="bar" class:quiet={locked !== null} role="alert" data-testid="asset-editor-notice">
            <span class="warn"><AssetIcon name={locked !== null ? "lock" : "warn"} /></span>
            <span class="msg">{locked ?? saveError}</span>
          </div>
        {/if}
        <div class="split" class:alone={!previews}>
          {#if loadError !== null}
            <p class="note" role="alert">{loadError}</p>
          {:else if loadedText === null}
            <p class="note">Loading…</p>
          {:else}
            <textarea
              aria-label={`${asset.filename} source`}
              data-testid="asset-editor-text"
              spellcheck="false"
              autocapitalize="off"
              readonly={locked !== null}
              bind:value={draft}
              oninput={() => (confirmClose = false)}
              {@attach (area) => area.focus({ preventScroll: true })}
            ></textarea>
            {#if previews}
              <div class="preview" data-testid="asset-editor-preview">
                <p class="lbl">Preview</p>
                <AssetViewer
                  file={asset}
                  url={assetUrls.get(asset.filename) ?? assetBytesUrl(ticketId, asset.id)}
                  contentKey={`${ticketId}/${asset.id}@${asset.sha256}`}
                  {assetUrls}
                  {scheme}
                  view="rendered"
                  text={previewText}
                />
              </div>
            {/if}
          {/if}
        </div>
        <footer class="foot">
          <span data-testid="asset-editor-status"
            >{KIND_META[asset.kind].label} · UTF-8 · {lines} {lines === 1 ? "line" : "lines"}</span
          >
          <span class="keys"><kbd class="tk-kbd">⌘S</kbd> save · <kbd class="tk-kbd">Esc</kbd> close</span>
        </footer>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* Bits renders these elements, in a portal: no scope hash reaches them. */
  :global(.asset-editor-overlay) {
    background: rgb(0 0 0 / 55%);
    box-sizing: border-box;
    display: grid;
    inset: 0;
    padding: var(--tk-space-5);
    place-items: center;
    position: fixed;
    z-index: 410;
  }
  .dlg {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 10px;
    box-shadow: var(--tk-shadow-pop);
    display: flex;
    flex-direction: column;
    height: 100%;
    max-width: 100%;
    min-height: 0;
    overflow: hidden;
    width: min(940px, 100%);
  }
  .head {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    padding: 8px 10px 8px 14px;
  }
  .badge {
    background: color-mix(in srgb, var(--kc) 14%, transparent);
    border-radius: 4px;
    color: var(--kc);
    flex: none;
    font: 600 10px/1.6 var(--tk-font-mono);
    padding: 0 6px;
  }
  .title {
    flex: 1 1 12rem;
    min-width: 0;
  }
  .name {
    align-items: center;
    display: flex;
    gap: 6px;
    min-width: 0;
  }
  .name :global(.asset-editor-fn) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size);
    font-weight: 600;
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ver {
    border: 1px solid var(--tk-border);
    border-radius: 999px;
    color: var(--tk-text-muted);
    flex: none;
    font: 500 10px/1.5 var(--tk-font-mono);
    padding: 0 5px;
  }
  .dirty {
    background: var(--tk-status-doing);
    border-radius: 50%;
    flex: none;
    height: 7px;
    width: 7px;
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0;
  }
  .tools {
    align-items: center;
    display: flex;
    gap: 4px;
  }
  .bar {
    align-items: center;
    background: color-mix(in srgb, var(--tk-danger) 10%, var(--tk-surface));
    border-bottom: 1px solid color-mix(in srgb, var(--tk-danger) 40%, var(--tk-border));
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: 6px 10px;
    padding: 8px 14px;
  }
  .bar.quiet {
    background: color-mix(in srgb, var(--tk-status-doing) 10%, var(--tk-surface));
    border-bottom-color: var(--tk-border);
  }
  .warn {
    color: var(--tk-danger);
    display: flex;
  }
  .quiet .warn {
    color: var(--tk-text-muted);
  }
  .msg {
    flex: 1 1 260px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .msg b {
    color: var(--tk-danger);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .split {
    display: grid;
    flex: 1;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    min-height: 0;
  }
  .split.alone {
    grid-template-columns: minmax(0, 1fr);
  }
  textarea {
    background: var(--tk-bg);
    border: 0;
    border-right: 1px solid var(--tk-border);
    box-sizing: border-box;
    color: var(--tk-text);
    font: 12px/1.6 var(--tk-font-mono);
    height: 100%;
    outline: none;
    padding: 12px 14px;
    resize: none;
    tab-size: 2;
    width: 100%;
  }
  .alone textarea {
    border-right: 0;
  }
  .preview {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
  }
  .lbl {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    letter-spacing: 0.06em;
    margin: 0;
    padding: 12px 18px 6px;
    text-transform: uppercase;
  }
  .note {
    color: var(--tk-text-muted);
    margin: 0;
    padding: var(--tk-space-4);
  }
  .foot {
    align-items: center;
    border-top: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: 8px;
    justify-content: space-between;
    padding: 8px 14px;
  }
  @media (max-width: 767.98px), (pointer: coarse) {
    .dlg .tk-btn {
      min-height: 40px;
    }
  }
  @media (max-width: 767.98px) {
    .tools {
      margin-left: auto;
    }
    :global(.asset-editor-overlay) {
      padding: 0;
    }
    .dlg {
      border: 0;
      border-radius: 0;
    }
    .split {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr) minmax(0, 1fr);
    }
    .split.alone {
      grid-template-rows: minmax(0, 1fr);
    }
    textarea {
      border-bottom: 1px solid var(--tk-border);
      border-right: 0;
    }
    .tools :global(.tk-btn),
    .bar .tk-btn {
      min-height: 40px;
    }
    .keys {
      display: none;
    }
  }
</style>
