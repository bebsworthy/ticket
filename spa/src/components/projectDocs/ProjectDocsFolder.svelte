<script lang="ts">
  // A folder's page (TCK-k59a): its README or index if it has one, then its
  // documents, then its folders.
  import type { DocEntry } from "../../api/projectDocs.ts";
  import { docHref, nameOf, type DocIndex } from "../../lib/docLinks.ts";
  import { frontPage, type DocFolder } from "../../lib/projectDocs.ts";
  import { isPlainClick, router } from "../../lib/router.svelte.ts";
  import ProjectDocsFile from "./ProjectDocsFile.svelte";

  let {
    code,
    folder,
    find,
    index,
    onrendered,
    onDraft,
    onToast,
  }: {
    code: string;
    folder: DocFolder;
    /** A document's row in the list as it is now. */
    find: (path: string) => DocEntry | undefined;
    index: DocIndex;
    onrendered: (root: HTMLElement) => void;
    onDraft: (unsaved: boolean) => void;
    onToast: (text: string) => void;
  } = $props();

  const front: DocEntry | null = $derived(frontPage(folder.files));

  function count(at: DocFolder): number {
    return at.files.length + at.folders.reduce((sum, child) => sum + count(child), 0);
  }

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }
</script>

{#snippet row(path: string, title: string, under: string)}
  {@const href = docHref(code, path)}
  <li>
    <a {href} data-path={path} onclick={(event) => follow(event, href)}>
      <span class="title">{title}</span>
      <span class="under">{under}</span>
    </a>
  </li>
{/snippet}

{#if front}
  {#key front.path}
    <ProjectDocsFile {code} path={front.path} listed={find(front.path)} {index} {onrendered} {onDraft} {onToast} embedded />
  {/key}
{/if}
<ul class:after={front !== null} data-testid="docs-folder" data-path={folder.path}>
  {#each folder.files as file (file.path)}
    {@render row(file.path, file.title ?? nameOf(file.path), nameOf(file.path))}
  {/each}
  {#each folder.folders as child (child.path)}
    {@const documents = count(child)}
    {@render row(child.path, `${nameOf(child.path)}/`, `${documents} ${documents === 1 ? "document" : "documents"}`)}
  {/each}
</ul>

<style>
  ul {
    list-style: none;
    margin: 0;
    max-width: 52rem;
    padding: 12px 32px 40px;
  }
  ul.after {
    border-top: 1px solid var(--tk-border);
  }
  li + li {
    border-top: 1px solid var(--tk-border);
  }
  a {
    color: var(--tk-text);
    display: flex;
    flex-direction: column;
    overflow-wrap: anywhere;
    padding: 10px 0;
    text-decoration: none;
  }
  .title {
    color: var(--tk-accent);
  }
  a:hover .title {
    text-decoration: underline;
  }
  .under {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  @media (max-width: 48rem) {
    ul {
      padding: 12px 16px 40px;
    }
  }
</style>
