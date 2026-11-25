<script lang="ts">
  // The documents as a tree (TCK-k59a), or as a flat list of what the filter
  // finds. Beside the page when there is room, else the Docs page itself
  // (`big`). Its rows are real links; folders fold, per viewer. A number is of
  // open comments (TCK-qg4r); a folded folder has that of what it hides.
  import { untrack } from "svelte";
  import type { DocEntry } from "../../api/projectDocs.ts";
  import { docHref, nameOf, newDocHref } from "../../lib/docLinks.ts";
  import { docTree, folderAt, folderCounts, marked, matchDocs, nearestFolder, type DocFolder } from "../../lib/projectDocs.ts";
  import { OpenFolders } from "../../lib/projectDocs.svelte.ts";
  import { isPlainClick, router } from "../../lib/router.svelte.ts";
  import Icon from "../Icon.svelte";

  let {
    code,
    files,
    counts,
    others,
    current,
    filter = $bindable(""),
    big = false,
  }: {
    code: string;
    /** Those the tree shows. */
    files: readonly DocEntry[];
    /** The open comments per path. */
    counts: Record<string, number>;
    /** What has some and is not in the tree. */
    others: readonly { path: string; missing: boolean }[];
    /** The path the page shows. */
    current: string;
    filter?: string;
    big?: boolean;
  } = $props();

  const tree = $derived(docTree(files));
  const sums = $derived(folderCounts(files, counts));
  const found = $derived(filter.trim() === "" ? null : matchDocs(files, filter));
  /** A new document goes where the page is. */
  const add = $derived(newDocHref(code, nearestFolder(tree, current)));
  const open = new OpenFolders(untrack(() => code));

  let rows: HTMLElement | undefined = $state();
  $effect(() => {
    const path = current;
    untrack(() => open.reveal(path, folderAt(tree, path) !== null));
  });
  $effect(() => {
    void current;
    void found;
    rows?.querySelector('[aria-current="page"]')?.scrollIntoView?.({ block: "nearest" });
  });

  let input: HTMLInputElement | undefined = $state();
  function clear(): void {
    filter = "";
    input?.focus();
  }

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(href);
  }
</script>

{#snippet text(value: string)}
  {#each marked(value, filter) as piece, i (i)}{#if i % 2 === 1}<mark>{piece}</mark>{:else}{piece}{/if}{/each}
{/snippet}

{#snippet count(open: number | undefined)}
  {#if open}
    {@const what = `${open} open ${open === 1 ? "comment" : "comments"}`}
    <span class="count" role="img" title={what} aria-label={what} data-testid="docs-count-open">{open}</span>
  {/if}
{/snippet}

{#snippet folder(at: DocFolder, depth: number)}
  {#each at.folders as child (child.path)}
    {@const shown = open.has(child.path)}
    <li>
      <button
        type="button"
        class="tr dir"
        style:--d={depth}
        aria-expanded={shown}
        title={child.path}
        data-path={child.path}
        onclick={() => open.toggle(child.path)}
      >
        <span class="tw"><Icon name={shown ? "down" : "right"} size={12} /></span>
        <span class="name">{nameOf(child.path)}</span>
        {#if !shown}{@render count(sums.get(child.path))}{/if}
      </button>
      {#if shown}<ul>{@render folder(child, depth + 1)}</ul>{/if}
    </li>
  {/each}
  {#each at.files as file (file.path)}
    {@const href = docHref(code, file.path)}
    {@const on = file.path === current}
    <li>
      <a
        class="tr"
        class:on
        style:--d={depth}
        {href}
        title={file.title ?? file.path}
        data-path={file.path}
        aria-current={on ? "page" : undefined}
        onclick={(event) => follow(event, href)}
      >
        <span class="tw"></span>
        <span class="name">{nameOf(file.path)}</span>
        {@render count(counts[file.path])}
      </a>
    </li>
  {/each}
{/snippet}

<div class="tree" class:big data-testid="docs-tree">
  <div class="top">
    <div class="filter" class:on={filter !== ""}>
      <Icon name="search" size={14} />
      <input
        type="text"
        aria-label="Filter documents by name or title"
        placeholder="Filter by name or title"
        autocomplete="off"
        spellcheck="false"
        data-testid="docs-filter"
        bind:this={input}
        bind:value={filter}
        onkeydown={(event) => {
          if (event.key !== "Escape" || filter === "") return;
          event.preventDefault();
          event.stopPropagation();
          clear();
        }}
      />
      {#if filter !== ""}
        <button type="button" class="clear" aria-label="Clear the filter" title="Clear (Esc)" data-testid="docs-filter-clear" onclick={clear}>
          <Icon name="close" size={12} />
        </button>
      {/if}
    </div>
    <a class="add" href={add} aria-label="New document" title="New document" data-testid="docs-add" onclick={(event) => follow(event, add)}>
      <Icon name="plus" size={14} />
    </a>
  </div>
  <nav class="rows" aria-label="Documents" bind:this={rows}>
    {#if found === null}
      <ul>{@render folder(tree, 0)}</ul>
      {#if files.length === 0}<p class="none">No documents in this project.</p>{/if}
      {#if others.length > 0}
        <section class="others" aria-label="Also commented" data-testid="docs-others">
          <h2>Also commented</h2>
          <ul>
            {#each others as other (other.path)}
              {@const href = docHref(code, other.path)}
              {@const on = other.path === current}
              <li>
                <a
                  class="hit"
                  class:on
                  {href}
                  data-path={other.path}
                  aria-current={on ? "page" : undefined}
                  onclick={(event) => follow(event, href)}
                >
                  <span class="hit-title"
                    ><span>{nameOf(other.path)}{#if other.missing}<i>missing</i>{/if}</span>{@render count(
                      counts[other.path],
                    )}</span
                  >
                  <span class="path">{other.path}</span>
                </a>
              </li>
            {/each}
          </ul>
        </section>
      {/if}
    {:else if found.length === 0}
      <p class="none" role="status" data-testid="docs-no-match">No document matches.</p>
    {:else}
      <ul data-testid="docs-matches">
        {#each found as file (file.path)}
          {@const href = docHref(code, file.path)}
          {@const on = file.path === current}
          <li>
            <a
              class="hit"
              class:on
              {href}
              data-path={file.path}
              aria-current={on ? "page" : undefined}
              onclick={(event) => follow(event, href)}
            >
              <span class="hit-title"
                ><span>{@render text(file.title ?? nameOf(file.path))}</span>{@render count(counts[file.path])}</span
              >
              <span class="path">{@render text(file.path)}</span>
            </a>
          </li>
        {/each}
      </ul>
    {/if}
  </nav>
</div>

<style>
  .tree {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
    padding: 12px 0 0;
  }
  .top {
    display: flex;
    flex: none;
    gap: 8px;
    margin: 0 12px;
  }
  .filter {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex: 1;
    gap: 8px;
    min-height: 28px;
    min-width: 0;
    padding: 0 4px 0 10px;
  }
  .add {
    align-items: center;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex: none;
    justify-content: center;
    width: 28px;
  }
  .add:hover {
    border-color: var(--tk-accent);
    color: var(--tk-text);
  }
  .filter.on,
  .filter:focus-within {
    border-color: var(--tk-accent);
  }
  .filter input {
    background: none;
    border: 0;
    color: var(--tk-text);
    flex: 1;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    min-width: 0;
    outline: none;
    padding: 0;
  }
  .filter input::placeholder {
    color: var(--tk-text-muted);
    opacity: 1;
  }
  .clear {
    align-items: center;
    background: none;
    border: 0;
    border-radius: 4px;
    color: inherit;
    cursor: pointer;
    display: flex;
    flex: none;
    height: 22px;
    justify-content: center;
    padding: 0;
    width: 22px;
  }
  .clear:hover {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    color: var(--tk-text);
  }
  .rows {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 8px 12px;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: 1px;
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .tr {
    align-items: center;
    background: none;
    border: 0;
    border-radius: var(--tk-radius);
    box-sizing: border-box;
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    font: inherit;
    font-size: 13px;
    gap: 6px;
    min-height: 26px;
    min-width: 0;
    padding: 2px 8px 2px calc(8px + var(--d) * 14px);
    text-align: left;
    text-decoration: none;
    width: 100%;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tw {
    color: var(--tk-text-muted);
    flex: none;
    width: 12px;
  }
  .dir {
    color: var(--tk-text-muted);
    font-weight: 500;
  }
  .tr:hover,
  .hit:hover {
    background: color-mix(in srgb, var(--tk-text) 6%, transparent);
  }
  .tr.on,
  .hit.on {
    background: color-mix(in srgb, var(--tk-accent) 13%, transparent);
  }
  .tr.on {
    font-weight: 600;
  }
  .tr:focus-visible,
  .hit:focus-visible {
    outline: 2px solid var(--tk-accent);
    outline-offset: -2px;
  }
  .hit {
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    display: flex;
    flex-direction: column;
    font-size: 13px;
    overflow-wrap: anywhere;
    padding: 6px 10px;
    text-decoration: none;
  }
  .hit-title {
    display: flex;
    gap: 6px;
    justify-content: space-between;
  }
  .count {
    background: color-mix(in srgb, var(--tk-comment) 24%, transparent);
    border-radius: 8px;
    color: var(--tk-text);
    flex: none;
    font-size: 11px;
    font-weight: 400;
    line-height: 16px;
    margin-left: auto;
    min-width: 16px;
    padding: 0 4px;
    text-align: center;
  }
  .others {
    border-top: 1px solid var(--tk-border);
    margin-top: 10px;
    padding-top: 10px;
  }
  .others h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-weight: 500;
    margin: 0 10px 4px;
  }
  .others i {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    font-style: normal;
    margin-left: 6px;
  }
  .path {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  mark {
    background: color-mix(in srgb, var(--tk-status-doing) 35%, transparent);
    color: inherit;
  }
  .none {
    color: var(--tk-text-muted);
    font-size: 13px;
    margin: 0;
    padding: 14px;
    text-align: center;
  }
  .big .tr {
    font-size: 14px;
    min-height: 40px;
  }
  .big .filter {
    min-height: 34px;
  }
  .big .top {
    min-height: 40px;
  }
  .big .add {
    width: 40px;
  }
  .big .rows {
    overflow: visible;
  }
  @media (pointer: coarse) {
    .tr {
      min-height: 40px;
    }
  }
</style>
