<script lang="ts">
  // The project's documents (TCK-k59a, SPEC §7 "Documents"): the markdown git
  // sees, read-only. One page for `/:code/docs` and everything below it, so
  // the tree keeps its scroll, folds and filter. `path` is a folder of
  // documents, or a file: what the server has for it decides the rest.
  //
  // Narrow (a phone, or under 960px): the tree is a page of its own.
  //
  // No event tells that a file changed: the list is fetched every few seconds
  // (lib/projectDocs.svelte.ts), and the open document when its stamp did.
  import { untrack } from "svelte";
  import type { DocEntry } from "../api/projectDocs.ts";
  import { docHref, docIndex, nameOf } from "../lib/docLinks.ts";
  import { noteScroll, scrollToRestore } from "../lib/docScroll.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { findAnchor } from "../lib/markdown/slugs.ts";
  import { docTree, folderAt, foldersOf, type DocFolder } from "../lib/projectDocs.ts";
  import { useDocList, watchDocList } from "../lib/projectDocs.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { steady } from "../lib/steady.ts";
  import { trackMounted } from "../state/queries.svelte.ts";
  import Icon from "../components/Icon.svelte";
  import ProjectDocsEmpty from "../components/projectDocs/ProjectDocsEmpty.svelte";
  import ProjectDocsFile from "../components/projectDocs/ProjectDocsFile.svelte";
  import ProjectDocsFolder from "../components/projectDocs/ProjectDocsFolder.svelte";
  import ProjectDocsTree from "../components/projectDocs/ProjectDocsTree.svelte";

  let { code, path }: { code: string; path: string } = $props();

  const project = untrack(() => code); // the shell keys this page by it
  const list = useDocList(project);
  $effect(() => {
    trackMounted(list, true);
    const stop = watchDocList(project, list);
    return () => {
      stop();
      trackMounted(list, false);
    };
  });

  const data = $derived.by(steady(() => list.data ?? null));
  const files: readonly DocEntry[] = $derived(data?.files ?? []);
  const inTree = $derived(files.filter((file) => !file.excluded));
  // Without the stamps: an edited file changes no link.
  const index = $derived.by(
    steady(() => ({ task_dir: data?.task_dir ?? "", files: files.map(({ path }) => ({ path })) })),
  );
  const links = $derived(docIndex(project, index));

  let filter = $state("");
  const narrow = $derived(layout.phone || layout.underRem(60, true));
  const listed = $derived(files.find((file) => file.path === path));

  /** The folder at `path`, with what the tree shows of it, or else with what
   * it hides (a link leads to an excluded folder as well). */
  const folder: DocFolder | null = $derived(
    listed ? null : (folderAt(docTree(inTree), path) ?? folderAt(docTree(files), path)),
  );
  const crumbs = $derived(foldersOf(path).map((at) => ({ at, page: links.folders.has(at) })));
  const meta = $derived(
    folder && !(narrow && path === "") ? `${folder.files.length} ${folder.files.length === 1 ? "document" : "documents"}` : "",
  );

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }

  // --- where to scroll ------------------------------------------------------------

  let content: HTMLElement | undefined = $state();
  type Goal = { y: number } | { fragment: string };
  /** Where to scroll once the document is there. */
  let goal: Goal | null = null;
  let lastY = 0;

  function onScroll(): void {
    lastY = window.scrollY;
    noteScroll();
  }

  function scrollTo(y: number): void {
    document.documentElement.scrollTop = y;
    lastY = window.scrollY;
  }

  /** Scroll to the goal; whether it could be reached. */
  function reach(): boolean {
    if (goal === null) return true;
    if ("y" in goal) {
      scrollTo(goal.y);
      return Math.abs(window.scrollY - goal.y) < 2;
    }
    const target = content && findAnchor(content, goal.fragment);
    target?.scrollIntoView?.({ block: "start" });
    return target != null;
  }

  function aim(): void {
    const y = scrollToRestore();
    const fragment = location.hash.slice(1);
    goal = y !== null ? { y } : fragment !== "" ? { fragment } : { y: 0 };
    if ("fragment" in goal) scrollTo(0); // unless it is found
    if (reach()) goal = null;
  }

  $effect(() => {
    void router.route;
    untrack(aim);
  });
  // A step to another fragment of the same document is no new route.
  $effect(() => {
    window.addEventListener("popstate", aim);
    return () => window.removeEventListener("popstate", aim);
  });

  function onRendered(): void {
    if (goal !== null) {
      reach();
      goal = null;
    } else if (Math.abs(window.scrollY - lastY) > 1) {
      scrollTo(lastY); // a fresh render of the document being read
    }
  }
</script>

<svelte:window onscroll={onScroll} />

{#snippet head()}
  <div class="head">
    <nav class="crumbs" aria-label="Path" data-testid="docs-crumbs">
      {#if path === ""}
        <b>Docs</b>
      {:else}
        {#if !narrow}
          <a href={docHref(project, "")} onclick={(event) => follow(event, docHref(project, ""))}>Docs</a><i>/</i>
        {/if}
        {#each crumbs as { at, page } (at)}
          {#if page}<a href={docHref(project, at)} onclick={(event) => follow(event, docHref(project, at))}>{nameOf(at)}</a
            >{:else}<span>{nameOf(at)}</span>{/if}<i>/</i>
        {/each}<b>{nameOf(path)}</b>
      {/if}
    </nav>
    {#if meta}<span class="meta" data-testid="docs-count">{meta}</span>{/if}
  </div>
{/snippet}

{#if data?.available}
  <div class="docs" class:narrow>
    {#if !narrow}
      <aside class="side"><ProjectDocsTree code={project} files={inTree} current={path} bind:filter /></aside>
    {/if}
    {#if narrow && path === ""}
      <div class="page plain">
        <ProjectDocsTree code={project} files={inTree} current={path} bind:filter big />
      </div>
    {:else}
      <div class="page" bind:this={content}>
        {#if narrow}
          <a class="back" href={docHref(project, "")} data-testid="docs-back" onclick={(event) => follow(event, docHref(project, ""))}>
            <Icon name="left" />All documents
          </a>
        {/if}
        {@render head()}
        {#key path}
          {#if folder}
            <ProjectDocsFolder code={project} {folder} index={links} onrendered={onRendered} />
          {:else}
            <ProjectDocsFile code={project} {path} {listed} index={links} onrendered={onRendered} />
          {/if}
        {/key}
      </div>
    {/if}
  </div>
{:else if data}
  <ProjectDocsEmpty title="No documents to show" testid="docs-unavailable">
    <p>Documents are listed from git, and {data.reason}.</p>
  </ProjectDocsEmpty>
{:else if list.error !== undefined}
  <ProjectDocsEmpty title="Could not list the documents" testid="docs-error">
    <p>{list.error instanceof Error ? list.error.message : String(list.error)}</p>
  </ProjectDocsEmpty>
{:else}
  <p class="loading">Loading…</p>
{/if}

<style>
  .docs {
    display: flex;
    flex: 1;
    min-width: 0;
  }
  .side {
    border-right: 1px solid var(--tk-border);
    flex: none;
    height: 100vh;
    height: 100dvh;
    position: sticky;
    top: 0;
    width: 272px;
  }
  .side :global(.tree) {
    box-sizing: border-box;
    height: 100%;
  }
  .page {
    background: var(--tk-surface);
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .page.plain {
    background: none;
  }
  .page :global([id^="doc-"]) {
    scroll-margin-top: 12px;
  }
  .head {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: 4px 12px;
    justify-content: space-between;
    padding: 14px 32px;
  }
  .crumbs {
    display: flex;
    flex-wrap: wrap;
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .crumbs a {
    color: inherit;
    text-decoration: none;
  }
  .crumbs a:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .crumbs i {
    font-style: normal;
    margin: 0 5px;
    opacity: 0.6;
  }
  .crumbs b {
    color: var(--tk-text);
  }
  .back {
    align-items: center;
    border-bottom: 1px solid var(--tk-border);
    background: var(--tk-bg);
    color: var(--tk-accent);
    display: flex;
    gap: 6px;
    padding: 12px 14px;
    text-decoration: none;
  }
  .narrow .head {
    border-bottom: 0;
    padding: 12px 16px 0;
  }
  .loading {
    color: var(--tk-text-muted);
    margin: 0;
    padding: 16px;
  }
  @media (min-width: 48.01rem) {
    .narrow .head {
      padding-left: 32px;
      padding-right: 32px;
    }
  }
</style>
