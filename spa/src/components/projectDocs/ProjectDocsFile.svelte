<script lang="ts">
  // One file (TCK-k59a): markdown as a document, anything else in the asset
  // viewer, read-only. Created anew for each path. `embedded`: a folder's
  // README, shown only if it is a document.
  import { untrack } from "svelte";
  import { assetDownloadUrl } from "../../api/assets.ts";
  import { ApiError } from "../../api/envelope.ts";
  import { docFile, docRawUrl, type DocEntry, type DocFile } from "../../api/projectDocs.ts";
  import { humanSize, kindShort } from "../../lib/assetKind.ts";
  import { docHref, isMarkdownPath, nameOf, type DocIndex } from "../../lib/docLinks.ts";
  import { tooManyCells } from "../../lib/projectDocs.ts";
  import { isPlainClick, router } from "../../lib/router.svelte.ts";
  import { theme } from "../../lib/theme.svelte.ts";
  import { projectKey, refetch, useQuery } from "../../state/queries.svelte.ts";
  import Icon from "../Icon.svelte";
  import ProjectDocsEmpty from "./ProjectDocsEmpty.svelte";
  import ProjectDocsMarkdown from "./ProjectDocsMarkdown.svelte";

  let {
    code,
    path,
    listed,
    index,
    onrendered,
    embedded = false,
  }: {
    code: string;
    path: string;
    /** Its row in the list, if it has one. */
    listed: DocEntry | undefined;
    index: DocIndex;
    onrendered: (root: HTMLElement) => void;
    embedded?: boolean;
  } = $props();

  // Captured once (see the header).
  const [project, at] = untrack(() => [code, path] as const);
  const key = projectKey(project, `/api/docs/file?path=${at}`);
  const file = useQuery<DocFile>(key, () => docFile(project, at));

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
  const shown = $derived(problem === null ? file.data : undefined);
  /** A chunk of its own, as everywhere: most pages show no asset. */
  const viewer = () => import("../AssetViewer.svelte");
  const dense = $derived(shown?.content !== undefined && tooManyCells(shown.content));
  const raw = $derived(docRawUrl(project, at));

  /** Why a file is not shown as a document. */
  const note = $derived.by(() => {
    if (!shown || !isMarkdownPath(at)) return "Read-only file, not in the tree";
    if (dense) return "Too many table cells to show as a document";
    return shown.size > 1024 * 1024 ? `Too large to show as a document (${humanSize(shown.size)})` : "Not UTF-8 text";
  });

  function toAll(event: MouseEvent): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(docHref(project, ""));
  }
</script>

{#if shown?.content !== undefined && !dense}
  <ProjectDocsMarkdown {code} path={at} source={shown.content} {index} {onrendered} />
{:else if embedded}
  <!-- The folder's list is enough. -->
{:else if shown}
  {@const row = { filename: nameOf(at), kind: shown.kind, mime: shown.mime, size: shown.size }}
  <div class="bar" data-testid="docs-file-bar">
    <span class="kind">{kindShort(row)}</span>
    <span class="note">{note}</span>
    <a class="tk-btn tk-btn-secondary" href={assetDownloadUrl(raw)} download={row.filename} referrerpolicy="no-referrer" data-testid="docs-download">
      <Icon name="download" size={14} />Download
    </a>
  </div>
  <div class="viewer">
    {#await viewer() then { default: AssetViewer }}
      {#key shown.hash}
        <AssetViewer file={row} url={raw} contentKey={`docs:${project}/${at}@${shown.hash}`} scheme={theme.applied} view={isMarkdownPath(at) ? "source" : "rendered"} />
      {/key}
    {/await}
  </div>
{:else if problem === "missing"}
  <ProjectDocsEmpty title="Not found" testid="docs-missing">
    <p><code>{at}</code> is not a file git sees in this project.</p>
    <a class="tk-btn tk-btn-secondary" href={docHref(project, "")} onclick={toAll}>All documents</a>
  </ProjectDocsEmpty>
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
