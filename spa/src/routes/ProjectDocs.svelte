<script lang="ts">
  // The project's documents (TCK-k59a, SPEC §7 "Documents"): the markdown git
  // sees, to read and to edit, and a new one (`?new`). One page for `/:code/docs` and everything below it, so
  // the tree keeps its scroll, folds and filter. `path` is a folder of
  // documents, or a file: what the server has for it decides the rest.
  //
  // Narrow (a phone, or under 960px): the tree is a page of its own.
  //
  // No event tells that a file changed: the list is fetched every few seconds
  // (lib/projectDocs.svelte.ts), and the open document when its stamp did.
  import { untrack } from "svelte";
  import type { DocEntry, DocList } from "../api/projectDocs.ts";
  import { docHref, docIndex, makesDoc, nameOf, newDocHref, openedFrom } from "../lib/docLinks.ts";
  import { noteScroll, scrollToRestore } from "../lib/docScroll.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { findAnchor } from "../lib/markdown/slugs.ts";
  import { docTree, folderAt, foldersOf, othersCommented, type DocFolder } from "../lib/projectDocs.ts";
  import { useDocList, watchDocList } from "../lib/projectDocs.svelte.ts";
  import { isPlainClick, parseRoute, router } from "../lib/router.svelte.ts";
  import { steady } from "../lib/steady.ts";
  import { trackMounted } from "../state/queries.svelte.ts";
  import Icon from "../components/Icon.svelte";
  import ProjectDocsEmpty from "../components/projectDocs/ProjectDocsEmpty.svelte";
  import ProjectDocsFile from "../components/projectDocs/ProjectDocsFile.svelte";
  import ProjectDocsFolder from "../components/projectDocs/ProjectDocsFolder.svelte";
  import ProjectDocsNew from "../components/projectDocs/ProjectDocsNew.svelte";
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

  /** The page makes a document, in the folder `path`. */
  const creating = $derived.by(() => {
    void router.route;
    void steps;
    return makesDoc(location.search);
  });
  /** The document the file was opened from, which opens one git ignores. */
  const from = $derived.by(() => {
    void router.route;
    void steps;
    return openedFrom(location.search);
  });
  // A step to or from either is no new route.
  let steps = $state(0);
  $effect(() => {
    const stepped = (): void => void (steps += 1);
    window.addEventListener("popstate", stepped);
    return () => window.removeEventListener("popstate", stepped);
  });

  /** A comment is being written, or the document edited: it stays on the
   * page. */
  let drafting = $state(false);
  let dirty = $state(false);
  const unsaved = $derived(drafting || dirty);
  let held: DocList | null = null;
  const data = $derived.by(
    steady(() => {
      if (!unsaved || held === null) held = list.data ?? null;
      return held;
    }),
  );
  const files: readonly DocEntry[] = $derived(data?.files ?? []);
  const inTree = $derived(files.filter((file) => !file.excluded));
  // Without the stamps: an edited file changes no link.
  const index = $derived.by(
    steady(() => ({ task_dir: data?.task_dir ?? "", files: files.map(({ path }) => ({ path })) })),
  );
  const links = $derived(docIndex(project, index));

  let filter = $state("");
  const narrow = $derived(layout.phone || layout.underRem(60, true));
  /** The document has less than 45rem: the tree has 17 of the page. */
  const tight = $derived(layout.underRem(narrow ? 45 : 62));
  const find = (wanted: string): DocEntry | undefined => list.data?.files.find((file) => file.path === wanted);
  const listed = $derived(files.find((file) => file.path === path));

  /** The folder at `path`, with what the tree shows of it, or else with what
   * it hides (a link leads to an excluded folder as well). */
  const folder: DocFolder | null = $derived(
    listed ? null : (folderAt(docTree(inTree), path) ?? folderAt(docTree(files), path)),
  );
  const crumbs = $derived(
    (creating && path !== "" ? [...foldersOf(path), path] : foldersOf(path)).map((at) => ({ at, page: links.folders.has(at) })),
  );
  /** In the tree: what is made there will show. */
  const growing = $derived(!creating && folder !== null && folderAt(docTree(inTree), path) !== null);
  const meta = $derived(
    folder && !creating && !(narrow && path === "") ? `${folder.files.length} ${folder.files.length === 1 ? "document" : "documents"}` : "",
  );

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }

  // --- comments -------------------------------------------------------------------

  /** The open ones per document, also while `data` is held. */
  const counts = $derived.by(steady(() => list.data?.comments ?? {}));
  const others = $derived(othersCommented(files, counts));

  $effect(() => {
    router.setLeaveGuard((to) => {
      const url = to === null ? null : new URL(to, location.origin);
      const route = url && parseRoute(url.pathname);
      const here = route?.name === "docs" && route.code === code && route.path === path;
      const search = url?.search ?? "";
      const stays = here && makesDoc(search) === creating && openedFrom(search) === from;
      if (stays) return null;
      const questions: string[] = [];
      if (drafting) questions.push("This comment is not saved — leave and lose it?");
      if (dirty) {
        questions.push(
          creating
            ? "This document is not created yet — leave? (kept as a draft)"
            : "This document has unsaved edits — leave? (kept as a draft)",
        );
      }
      return questions.length > 0 ? questions.join("\n") : null;
    });
    return () => router.setLeaveGuard(null);
  });

  let toasts = $state.raw<{ id: number; text: string }[]>([]);
  let toastSeq = 0;
  function toast(text: string): void {
    const id = ++toastSeq;
    toasts = [...toasts, { id, text }];
    setTimeout(() => (toasts = toasts.filter((row) => row.id !== id)), 6000);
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

<svelte:window
  onscroll={onScroll}
  onbeforeunload={(event) => {
    if (unsaved) event.preventDefault();
  }}
/>

{#snippet head()}
  <div class="head">
    <nav class="crumbs" aria-label="Path" data-testid="docs-crumbs">
      {#if path === "" && !creating}
        <b>Docs</b>
      {:else}
        {#if !narrow}
          <a href={docHref(project, "")} onclick={(event) => follow(event, docHref(project, ""))}>Docs</a><i>/</i>
        {/if}
        {#each crumbs as { at, page } (at)}
          {#if page}<a href={docHref(project, at)} onclick={(event) => follow(event, docHref(project, at))}>{nameOf(at)}</a
            >{:else}<span>{nameOf(at)}</span>{/if}<i>/</i>
        {/each}<b>{creating ? "New document" : nameOf(path)}</b>
      {/if}
    </nav>
    {#if meta}<span class="meta" data-testid="docs-count">{meta}</span>{/if}
    {#if growing}
      {@const href = newDocHref(project, path)}
      <a class="new" {href} data-testid="docs-new-here" onclick={(event) => follow(event, href)}>
        <Icon name="plus" size={12} />New document
      </a>
    {/if}
  </div>
{/snippet}

{#if data?.available}
  <div class="docs" class:narrow>
    {#if !narrow}
      <aside class="side"><ProjectDocsTree code={project} files={inTree} {counts} {others} current={path} bind:filter /></aside>
    {/if}
    {#if narrow && path === "" && !unsaved && !creating}
      <div class="page plain">
        <ProjectDocsTree code={project} files={inTree} {counts} {others} current={path} bind:filter big />
      </div>
    {:else}
      <div class="page" bind:this={content}>
        {#if narrow}
          <a class="back" href={docHref(project, "")} data-testid="docs-back" onclick={(event) => follow(event, docHref(project, ""))}>
            <Icon name="left" />All documents
          </a>
        {/if}
        {@render head()}
        {#if list.data?.comments_error}
          <p class="notice" role="status" data-testid="docs-comments-error">
            The comments on the documents cannot be read: {list.data.comments_error}
          </p>
        {/if}
        {#key JSON.stringify([creating, path, from])}
          {#if creating}
            <ProjectDocsNew
              code={project}
              folder={path}
              index={links}
              {tight}
              onDirty={(unsaved) => (dirty = unsaved)}
              onToast={toast}
            />
          {:else if folder}
            <ProjectDocsFolder
              code={project}
              {folder}
              {find}
              index={links}
              onrendered={onRendered}
              onDraft={(unsaved) => (drafting = unsaved)}
              onToast={toast}
            />
          {:else}
            <ProjectDocsFile
              code={project}
              {path}
              {from}
              listed={find(path)}
              index={links}
              onrendered={onRendered}
              onDraft={(unsaved) => (drafting = unsaved)}
              onDirty={(unsaved) => (dirty = unsaved)}
              onToast={toast}
              {tight}
            />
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

<div class="toasts" aria-live="polite">
  {#each toasts as entry (entry.id)}
    <div class="toast" data-testid="docs-toast">{entry.text}</div>
  {/each}
</div>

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
  .meta:not(:last-child) {
    margin-left: auto;
  }
  .new {
    align-items: center;
    color: var(--tk-accent);
    display: flex;
    gap: 4px;
    text-decoration: none;
  }
  .new:hover {
    text-decoration: underline;
  }
  @media (pointer: coarse) {
    .new {
      margin: -12px 0;
      padding: 12px 0;
    }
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
  /* Inset like the text, in the danger ink of the file's other problems. */
  .notice {
    border: 1px solid var(--tk-danger);
    border-radius: var(--tk-radius);
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 14px 32px 0;
    max-width: calc(46rem - 64px);
    overflow-wrap: anywhere;
    padding: 8px 12px;
  }
  /* As on a ticket's page. */
  .toasts {
    bottom: calc(var(--tk-space-4) + env(safe-area-inset-bottom, 0px));
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    position: fixed;
    right: calc(var(--tk-space-4) + env(safe-area-inset-right, 0px));
    z-index: 450;
  }
  .toast {
    background: var(--tk-text);
    border-radius: var(--tk-radius);
    color: var(--tk-bg);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    max-width: min(34rem, calc(100vw - 2 * var(--tk-space-4)));
    overflow-wrap: anywhere;
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  @media (max-width: 48rem) {
    .notice {
      margin: 12px 16px 0;
    }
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
