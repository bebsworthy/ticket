<script lang="ts">
  // TicketRefMenu (TCK-ag4w) — what a ticket reference's button opens: link
  // the ticket the text is on to the one the reference names, as related,
  // blocks, blocked by or parent, through the Relations panel's own route
  // and rules. A kind that is already linked is ticked, and picking it does
  // nothing: links are removed in Relations.
  //
  // One instance in App, driven by lib/refMenu.svelte.ts. The menu stays
  // open after a link, so the tick, a cycle warning or a parent hint is
  // read where the link was made. A bottom sheet on a phone.
  import { DropdownMenu } from "bits-ui";
  import { cycleText, linkAdd, type LinkKindName } from "../api/links.ts";
  import { taskShow } from "../api/tasks.ts";
  import type { LinkIds } from "../api/types.ts";
  import { invalidateTaskLists } from "../events/feed.svelte.ts";
  import { compact } from "../lib/compact.svelte.ts";
  import { ownKeys } from "../lib/ownKeys.ts";
  import { hintTexts } from "../lib/parents.ts";
  import { refMenu, type RefMenuTarget } from "../lib/refMenu.svelte.ts";
  import { isOwnChild, linkedForKind } from "../lib/relationsPicker.ts";
  import { router } from "../lib/router.svelte.ts";
  import { invalidate } from "../state/queries.svelte.ts";

  const at = $derived(refMenu.open);
  let menuEl: HTMLElement | null = $state(null);
  let links = $state<LinkIds | null>(null);
  let busy = $state(false);
  let notes = $state<string[]>([]);
  let error = $state<string | null>(null);

  /** The links as they are now; answers for a menu since closed are dropped. */
  async function read(from: RefMenuTarget): Promise<void> {
    try {
      const data = await taskShow(from.self, from.code);
      if (refMenu.open === from) links = data.links;
    } catch (cause) {
      if (refMenu.open === from) error = (cause as Error).message;
    }
  }

  $effect(() => {
    const open = at;
    links = null;
    notes = [];
    error = null;
    busy = false;
    if (open) void read(open);
  });

  // As AssetMenu: the first item is focused here (preventScroll).
  $effect(() => {
    const menu = menuEl;
    if (!at || !menu) return;
    queueMicrotask(() => menu.querySelector<HTMLElement>('[role="menuitemcheckbox"]')?.focus({ preventScroll: true }));
  });

  // The menu hangs off the text: a scroll of the page under it closes it.
  $effect(() => {
    if (!at || compact.current) return;
    const onScroll = (event: Event): void => {
      if (menuEl && event.target instanceof Node && menuEl.contains(event.target)) return;
      close();
    };
    window.addEventListener("scroll", onScroll, true);
    return () => window.removeEventListener("scroll", onScroll, true);
  });

  // Another page: the chip is gone.
  $effect(() => {
    void router.route;
    return () => {
      refMenu.open = null;
    };
  });

  let closed: RefMenuTarget | null = null;
  function close(): void {
    closed = refMenu.open;
    refMenu.open = null;
  }

  // Bits re-mounts its focus scope while the menu opens, which calls this
  // too: only a closing menu hands the focus back.
  function onCloseAutoFocus(event: Event): void {
    event.preventDefault();
    closed?.refocus();
    closed = null;
  }

  interface Item {
    kind: LinkKindName;
    label: string;
    linked: boolean;
    note: string | null;
    disabled: boolean;
  }

  const items = $derived.by((): Item[] => {
    if (!at) return [];
    const id = at.target.id;
    const now = links;
    const linked = (kind: LinkKindName): boolean => now !== null && linkedForKind(id, kind, now);
    const child = now !== null && isOwnChild(id, now);
    const item = (kind: LinkKindName, label: string): Item => ({
      kind,
      label,
      linked: linked(kind),
      note: linked(kind) ? "linked" : null,
      disabled: false,
    });
    const parent = item("parent", `Child of ${id}`);
    if (child) {
      parent.note = "it is a child of this ticket";
      parent.disabled = true;
    } else if (!parent.linked && now?.parent) {
      parent.note = `replaces ${now.parent}`;
    }
    return [
      item("related", `Related to ${id}`),
      item("blocks", `Blocks ${id}`),
      item("blocked-by", `Blocked by ${id}`),
      parent,
    ];
  });

  async function pick(item: Item): Promise<void> {
    const from = refMenu.open;
    if (!from || item.linked || item.disabled || busy) return;
    busy = true;
    error = null;
    notes = [];
    try {
      const change = await linkAdd(from.self, item.kind, from.target.id, from.code);
      invalidate(`/api/tasks/${from.self}`);
      invalidateTaskLists();
      if (refMenu.open !== from) return;
      const cycle = cycleText(change);
      notes = [...(cycle === null ? [] : [cycle]), ...hintTexts(change)];
      await read(from);
    } catch (cause) {
      if (refMenu.open === from) error = (cause as Error).message;
    } finally {
      if (refMenu.open === from) busy = false;
    }
  }
</script>

{#snippet list(open: RefMenuTarget)}
  <p class="ref-menu-title">
    <span class="mono">{open.target.id}</span> {open.target.title}
  </p>
  <p class="ref-menu-from">Link <span class="mono">{open.self}</span> as</p>
  {#each items as item (item.kind)}
    <DropdownMenu.CheckboxItem
      class="tk-menu-item"
      bind:checked={() => item.linked, () => {}}
      closeOnSelect={false}
      disabled={item.disabled}
      data-testid={`ref-menu-${item.kind}`}
      onSelect={() => void pick(item)}
    >
      <span class="tk-menu-check" aria-hidden="true">{item.linked ? "✓" : ""}</span>
      <span>{item.label}</span>
      {#if item.note}<span class="ref-menu-note">{item.note}</span>{/if}
    </DropdownMenu.CheckboxItem>
  {/each}
  <div role="status">
    {#each notes as note (note)}
      <p class="ref-menu-message" data-testid="ref-menu-note">{note}</p>
    {/each}
  </div>
  {#if error}<p class="ref-menu-message bad" role="alert" data-testid="ref-menu-error">{error}</p>{/if}
{/snippet}

{#if at}
  <DropdownMenu.Root
    open
    onOpenChange={(next) => {
      if (!next) close();
    }}
  >
    <DropdownMenu.Portal>
      {#if compact.current}
        <div class="tk-sheet-scrim" role="presentation" onclick={close}></div>
        <DropdownMenu.ContentStatic
          class="tk-sheet ref-menu-sheet"
          bind:ref={menuEl}
          loop
          data-own-keys
          data-testid="ref-menu"
          data-sheet
          aria-label={`Link ${at.target.id}`}
          onkeydown={ownKeys}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          {@render list(at)}
        </DropdownMenu.ContentStatic>
      {:else}
        <DropdownMenu.Content
          class="tk-menu ref-menu"
          bind:ref={menuEl}
          loop
          align="start"
          side="bottom"
          sideOffset={4}
          collisionPadding={8}
          strategy="fixed"
          preventScroll={false}
          customAnchor={{ getBoundingClientRect: () => at.rect }}
          data-own-keys
          data-testid="ref-menu"
          aria-label={`Link ${at.target.id}`}
          onkeydown={ownKeys}
          onOpenAutoFocus={(event: Event) => event.preventDefault()}
          {onCloseAutoFocus}
        >
          {@render list(at)}
        </DropdownMenu.Content>
      {/if}
    </DropdownMenu.Portal>
  </DropdownMenu.Root>
{/if}

<style>
  /* Bits renders these elements, in a portal: no scope hash reaches them. */
  :global(.ref-menu) {
    max-width: min(22rem, calc(100vw - 16px));
    min-width: 15rem;
  }
  .ref-menu-title {
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
    padding: 2px 8px 0;
  }
  .ref-menu-from {
    border-bottom: 1px solid var(--tk-border);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0 0 4px;
    padding: 2px 8px 6px;
  }
  .ref-menu-note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin-left: auto;
    text-align: right;
  }
  .ref-menu-message {
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-xs);
    margin: 4px 0 2px;
    overflow-wrap: anywhere;
    padding: 0 8px;
  }
  .ref-menu-message.bad {
    color: var(--tk-danger);
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
</style>
