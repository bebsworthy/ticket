<script lang="ts">
  // One file (TCK-k59a): markdown as a document, anything else in the asset
  // viewer, read-only. Created anew for each path. `embedded`: a folder's
  // README, shown only if it is a document.
  //
  // A document that is gone, or that cannot be shown, still shows the comments
  // on it (TCK-qg4r). While one is being written, what is shown stays a
  // document that can be commented on.
  import { untrack } from "svelte";
  import { assetDownloadUrl } from "../../api/assets.ts";
  import { ApiError } from "../../api/envelope.ts";
  import { docComments, docFile, docRawUrl, type DocComment, type DocEntry, type DocFile } from "../../api/projectDocs.ts";
  import { humanSize, kindShort } from "../../lib/assetKind.ts";
  import { docHref, isMarkdownPath, nameOf, type DocIndex } from "../../lib/docLinks.ts";
  import { tooManyCells } from "../../lib/projectDocs.ts";
  import { isPlainClick, router } from "../../lib/router.svelte.ts";
  import { theme } from "../../lib/theme.svelte.ts";
  import { projectKey, refetch, trackMounted, useQuery } from "../../state/queries.svelte.ts";
  import Icon from "../Icon.svelte";
  import ProjectDocsEmpty from "./ProjectDocsEmpty.svelte";
  import ProjectDocsMarkdown from "./ProjectDocsMarkdown.svelte";

  let {
    code,
    path,
    listed,
    index,
    onrendered,
    onDraft,
    onToast,
    embedded = false,
  }: {
    code: string;
    path: string;
    /** Its row in the list, if it has one. */
    listed: DocEntry | undefined;
    index: DocIndex;
    onrendered: (root: HTMLElement) => void;
    onDraft: (unsaved: boolean) => void;
    onToast: (text: string) => void;
    embedded?: boolean;
  } = $props();

  // Captured once (see the header).
  const [project, at] = untrack(() => [code, path] as const);
  const key = projectKey(project, `/api/docs/file?path=${at}`);
  /** A document that is gone, which still has comments. */
  type Gone = { gone: true; comments: DocComment[] };
  const isGone = (value: DocFile | Gone): value is Gone => "gone" in value;

  async function load(): Promise<DocFile | Gone> {
    try {
      return await docFile(project, at);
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
  const raw = $derived(docRawUrl(project, at));

  /** Why a file is not shown as a document. */
  const note = $derived.by(() => {
    if (!present || !isMarkdownPath(at)) return "Read-only file, not in the tree";
    if (dense) return "Too many table cells to show as a document";
    return present.size > 1024 * 1024 ? `Too large to show as a document (${humanSize(present.size)})` : "Not UTF-8 text";
  });

  function toAll(event: MouseEvent): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(docHref(project, ""));
  }
</script>

{#snippet missing()}
  <ProjectDocsEmpty title="Not found" testid="docs-missing">
    <p><code>{at}</code> is not a file git sees in this project.</p>
    <a class="tk-btn tk-btn-secondary" href={docHref(project, "")} onclick={toAll}>All documents</a>
  </ProjectDocsEmpty>
{/snippet}

{#if embedded && content === undefined}
  <!-- The folder's list is enough. -->
{:else if shown}
  {#if present === undefined}
    {@render missing()}
  {:else if content === undefined || dense}
    <div class="bar" data-testid="docs-file-bar">
      <span class="kind">{kindShort({ filename: nameOf(at), kind: present.kind })}</span>
      <span class="note">{note}</span>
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
  }
  .bar a {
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
