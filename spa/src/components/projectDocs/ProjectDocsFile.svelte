<script lang="ts">
  // One file (TCK-k59a): markdown as a document, anything else in the asset
  // viewer, read-only, and so is what git ignores (TCK-tgxb): it opens `from`
  // a document that links to it. Created anew for each path and `from`.
  // `embedded`: a folder's README, shown only if it is a document.
  //
  // A document that is gone, or that cannot be shown, still shows the comments
  // on it (TCK-qg4r). While one is being written, what is shown stays a
  // document that can be commented on.
  //
  // TCK-pk5y: the document is edited here, with the ticket editor's pane. What
  // is being edited stays what it is while the file changes, and goes nowhere:
  // a save says which file it was made from, by its hash.
  import { tick, untrack } from "svelte";
  import { assetDownloadUrl } from "../../api/assets.ts";
  import { ApiError } from "../../api/envelope.ts";
  import { docComments, docFile, docRawUrl, docSave, type DocComment, type DocEntry, type DocFile } from "../../api/projectDocs.ts";
  import { humanSize, kindShort } from "../../lib/assetKind.ts";
  import { textChanged } from "../../lib/commentSubject.ts";
  import { docHref, isMarkdownPath, nameOf, type DocIndex } from "../../lib/docLinks.ts";
  import { canonicalLineCount, EditorPane } from "../../lib/editor.svelte.ts";
  import { help } from "../../lib/help.svelte.ts";
  import { inEditable } from "../../lib/ownKeys.ts";
  import { palette } from "../../lib/palette.svelte.ts";
  import { tooManyCells } from "../../lib/projectDocs.ts";
  import { isPlainClick, router } from "../../lib/router.svelte.ts";
  import { steady } from "../../lib/steady.ts";
  import { theme } from "../../lib/theme.svelte.ts";
  import { invalidate, projectKey, refetch, trackMounted, useQuery } from "../../state/queries.svelte.ts";
  import Icon from "../Icon.svelte";
  import { STALE_TEXT } from "../StaleNotice.svelte";
  import ProjectDocsEditor from "./ProjectDocsEditor.svelte";
  import ProjectDocsEmpty from "./ProjectDocsEmpty.svelte";
  import ProjectDocsMarkdown from "./ProjectDocsMarkdown.svelte";

  let {
    code,
    path,
    from,
    listed,
    index,
    onrendered,
    onDraft,
    onDirty = () => {},
    onToast,
    tight = false,
    embedded = false,
  }: {
    code: string;
    path: string;
    /** The document it was opened from, if the address says so. */
    from?: string;
    /** Its row in the list, if it has one. */
    listed: DocEntry | undefined;
    index: DocIndex;
    onrendered: (root: HTMLElement) => void;
    onDraft: (unsaved: boolean) => void;
    /** Whether there are edits that are not saved. */
    onDirty?: (unsaved: boolean) => void;
    onToast: (text: string) => void;
    /** A narrow page. */
    tight?: boolean;
    embedded?: boolean;
  } = $props();

  // Captured once (see the header).
  const [project, at, opener] = untrack(() => [code, path, from] as const);
  const key = projectKey(project, `/api/docs/file?path=${at}${opener === undefined ? "" : `&from=${opener}`}`);
  /** A document that is gone, which still has comments. */
  type Gone = { gone: true; comments: DocComment[] };
  const isGone = (value: DocFile | Gone): value is Gone => "gone" in value;

  async function load(): Promise<DocFile | Gone> {
    try {
      return await docFile(project, at, opener);
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 404) {
        const left = await docComments(project, at).catch(() => null);
        if (left !== null && left.rows.length > 0) return { gone: true, comments: left.rows };
      }
      throw cause;
    }
  }
  const file = useQuery<DocFile | Gone>(key, load);
  // A comment was written, here or elsewhere.
  $effect(() => {
    trackMounted(file, true);
    return () => trackMounted(file, false);
  });

  // Shown at once when it was seen before, and then as it is now; again each
  // time the list says that it changed, came or went.
  let seen: string | null | undefined = untrack(() => (file.loading ? (listed?.stamp ?? null) : undefined));
  $effect(() => {
    const stamp = listed?.stamp ?? null;
    if (stamp === seen) return;
    seen = stamp;
    untrack(() => void refetch(key));
  });

  const problem: "missing" | "failed" | null = $derived.by(() => {
    if (file.error instanceof ApiError && file.error.status === 404) return "missing";
    return file.error !== undefined && file.data === undefined ? "failed" : null;
  });
  const current = $derived(problem === null ? file.data : undefined);
  let drafting = $state(false);
  let commentable: DocFile | undefined;
  const shown = $derived.by(() => {
    if (current && !isGone(current) && current.content !== undefined && current.comments_error === undefined) {
      return (commentable = current);
    }
    return drafting && commentable ? commentable : current;
  });
  const present = $derived(shown && !isGone(shown) ? shown : undefined);
  /** A chunk of its own, as everywhere: most pages show no asset. */
  const viewer = () => import("../AssetViewer.svelte");
  const content = $derived(present?.content);
  const dense = $derived(content !== undefined && tooManyCells(content));
  const raw = $derived(docRawUrl(project, at, opener));

  // A new set renders the document again.
  const opens = $derived.by(steady(() => present?.ignored_links ?? []));
  const ignored: ReadonlySet<string> = $derived(new Set(opens));

  /** Why a file is not shown as a document. */
  const note = $derived.by(() => {
    if (!present || !isMarkdownPath(at)) return "Read-only file, not in the tree";
    if (dense) return "Too many table cells to show as a document";
    return present.size > 1024 * 1024 ? `Too large to show as a document (${humanSize(present.size)})` : "Not UTF-8 text";
  });

  // --- editing -----------------------------------------------------------------------

  const pane = untrack(() => (embedded ? null : new EditorPane<string>(`docs.${project}`, at)));
  let editing = $state(false);
  let saving = $state(false);
  const dirty = $derived(editing && pane !== null && pane.dirty);
  $effect(() => onDirty(dirty));
  $effect(() => () => onDirty(false));

  /** What there is to edit. */
  const source = $derived(current && !isGone(current) && current.content !== undefined ? current : undefined);
  const refused = $derived(source?.edit_refused);
  /** The file whose text the pane has. */
  let taken: string | null = null;
  $effect(() => {
    const now = source;
    if (now) untrack(() => take(now));
    else if (problem === "missing" || current) untrack(() => !dirty && (editing = false));
  });

  function take(now: DocFile): void {
    if (pane === null || now.content === undefined || now.hash === taken) return;
    const first = taken === null;
    taken = now.hash;
    if (!first && pane.dirty && !pane.stale && now.content === pane.base) {
      // Only bytes that the text does not show: the edits are on it as well.
      if (pane.loadedRevision !== null) pane.rebase(pane.loadedRevision, now.hash);
      return;
    }
    pane.onServerContent(now.content, now.hash);
    if (first && pane.dirty && now.edit_refused === undefined) editing = true; // a draft was kept
    if (!first) pane.onExternalEvent();
  }

  async function startEditing(): Promise<void> {
    if (pane === null || source === undefined || refused !== undefined) return;
    editing = true;
    await tick();
    document.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')?.focus({ preventScroll: true });
  }

  function edit(): void {
    if (drafting) router.ask("This comment is not saved — leave and lose it?", () => void startEditing());
    else void startEditing();
  }

  function done(): void {
    if (pane === null) return;
    if (!dirty) editing = false;
    else {
      router.ask("This document has unsaved edits — leave the editor and lose them?", () => {
        pane.revert();
        editing = false;
      });
    }
  }

  async function reload(): Promise<void> {
    await refetch(key);
    if (source === undefined || file.error !== undefined) {
      onToast("the file cannot be read — draft kept");
      return;
    }
    take(source);
    pane?.revert();
  }

  async function save(): Promise<void> {
    if (pane === null || saving || !dirty) return;
    saving = true;
    const lines = canonicalLineCount(pane.base);
    try {
      const saved = await docSave(project, { path: at, hash: pane.saveRevision ?? "", content: pane.draft });
      const text = saved.content ?? "";
      taken = saved.hash;
      pane.markSaved(saved.hash, text);
      editing = pane.dirty; // what was typed in the meantime
      file.data = saved;
      onToast(`${at}: ${lines} → ${canonicalLineCount(text)} lines`);
      void invalidate("/api/docs");
    } catch (cause) {
      if (textChanged(cause)) {
        pane.onStaleSave(cause.details.hash);
        void invalidate("/api/docs");
        onToast(STALE_TEXT);
      } else {
        onToast(`save failed — draft kept: ${cause instanceof Error ? cause.message : String(cause)}`);
      }
    } finally {
      saving = false;
    }
  }

  /** What has keys of its own. */
  const FLOATING = '[data-testid="comment-thread"], [data-testid="comment-composer"], [data-own-keys]';

  function onWindowKeydown(event: KeyboardEvent): void {
    if (pane === null || event.altKey) return;
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
      if (!editing) return;
      event.preventDefault();
      void save();
      return;
    }
    if (event.key !== "e" || event.metaKey || event.ctrlKey || event.shiftKey || event.defaultPrevented) return;
    if (inEditable(event.target) || palette.open || help.open || document.querySelector(FLOATING)) return;
    if (editing || source === undefined || refused !== undefined) return;
    event.preventDefault();
    edit();
  }

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

{#snippet actions()}
  {#if refused !== undefined}
    <span data-testid="docs-edit-refused">Cannot be edited here: {refused}</span>
  {:else}
    <button type="button" class="tk-btn tk-btn-primary" data-testid="editor-edit" title="edit (e)" onclick={edit}>Edit</button>
  {/if}
{/snippet}

{#snippet missing()}
  <ProjectDocsEmpty title="Not found" testid="docs-missing">
    <p><code>{at}</code> is not a file git sees in this project.</p>
    <a class="tk-btn tk-btn-secondary" href={docHref(project, "")} onclick={(event) => follow(event, docHref(project, ""))}>All documents</a>
  </ProjectDocsEmpty>
{/snippet}

{#if editing && pane}
  <ProjectDocsEditor
    {code}
    path={at}
    {pane}
    {saving}
    gone={source === undefined && (problem !== null || current !== undefined)}
    comments={source?.comments ?? []}
    {index}
    {ignored}
    {tight}
    onsave={() => void save()}
    ondone={done}
    onreload={() => void reload()}
    {onToast}
  />
{:else if embedded && content === undefined}
  <!-- The folder's list is enough. -->
{:else if shown}
  {#if present === undefined}
    {@render missing()}
  {:else if content === undefined || dense}
    <div class="bar" data-testid="docs-file-bar">
      <span class="kind">{kindShort({ filename: nameOf(at), kind: present.kind })}</span>
      {#if present.linked_from !== undefined}
        {@const href = docHref(project, present.linked_from)}
        <span class="note" data-testid="docs-ignored-note">
          Git ignores this file; <a {href} onclick={(event) => follow(event, href)}>{present.linked_from}</a> links to it
        </span>
      {:else}
        <span class="note">{note}</span>
      {/if}
      <a class="tk-btn tk-btn-secondary" href={assetDownloadUrl(raw)} download={nameOf(at)} referrerpolicy="no-referrer" data-testid="docs-download">
        <Icon name="download" size={14} />Download
      </a>
    </div>
  {/if}
  {#if isMarkdownPath(at)}
    <!-- The same one while the file comes and goes: a comment's draft is in it. -->
    <ProjectDocsMarkdown
      {code}
      path={at}
      {content}
      revision={present?.hash}
      comments={shown.comments ?? []}
      readonly={present?.comments_error !== undefined}
      plain={dense}
      {index}
      {ignored}
      actions={!embedded && source ? actions : undefined}
      {onrendered}
      onDraft={(unsaved) => {
        drafting = unsaved;
        onDraft(unsaved);
      }}
      {onToast}
    />
  {/if}
  {#if present && content === undefined}
    {@const row = { filename: nameOf(at), kind: present.kind, mime: present.mime, size: present.size }}
    <div class="viewer">
      {#await viewer() then { default: AssetViewer }}
        {#key present.hash}
          <AssetViewer file={row} url={raw} contentKey={`docs:${project}/${at}@${present.hash}`} scheme={theme.applied} view={isMarkdownPath(at) ? "source" : "rendered"} />
        {/key}
      {/await}
    </div>
  {/if}
{:else if problem === "missing"}
  {@render missing()}
{:else if problem === "failed"}
  <ProjectDocsEmpty title="Could not load this file" testid="docs-failed">
    <p>{file.error instanceof Error ? file.error.message : String(file.error)}</p>
  </ProjectDocsEmpty>
{:else}
  <p class="loading">Loading…</p>
{/if}

<style>
  .bar {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: 10px;
    padding: 12px 32px;
  }
  .kind {
    background: color-mix(in srgb, var(--tk-kind-text) 12%, transparent);
    border-radius: 4px;
    color: var(--tk-kind-text);
    font: 600 10px var(--tk-font-mono);
    padding: 3px 5px;
  }
  .note {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .note a {
    color: var(--tk-accent);
  }
  .bar > a {
    text-decoration: none;
  }
  .viewer {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex: 1;
    margin: 0 32px 32px;
    min-width: 0;
    overflow: hidden;
  }
  .loading {
    color: var(--tk-text-muted);
    margin: 0;
    padding: 16px 32px;
  }
  @media (max-width: 48rem) {
    .bar {
      padding: 12px 16px;
    }
    .viewer {
      margin: 0 16px 16px;
    }
    .loading {
      padding: 16px;
    }
  }
</style>
