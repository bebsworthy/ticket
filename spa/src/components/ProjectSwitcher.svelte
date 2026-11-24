<script lang="ts">
  // ProjectSwitcher — the project menu (a native select until TCK-f5at):
  // the mark and the project's code are one button; its rows are links to
  // the other projects and to every project's questions. Switching keeps
  // the page you are on (TCK-jg75).
  //
  // TCK-0100: the route's project is ALWAYS a row — a server can serve a
  // project that isn't in the registry. TCK-590a: the count beside a code
  // is its open tickets, live. The amber counts are questions to decide:
  // no global feed runs on project pages, so they are read each time the
  // menu opens, and a failed read only hides them.
  import { DropdownMenu } from "bits-ui";
  import { allQuestions } from "../api/questions.ts";
  import { projectsList } from "../api/registry.ts";
  import type { GlobalInboxData, ProjectRow } from "../api/types.ts";
  import { ownKeys } from "../lib/ownKeys.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { projectPath } from "../lib/ticketViews.svelte.ts";
  import { invalidate, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
  import Icon from "./Icon.svelte";
  import TicketMark from "./TicketMark.svelte";

  let { code, folded = false }: { code: string | null; folded?: boolean } = $props();

  // Registry-wide (not project-scoped — see the GATE-3 projectKey note in
  // state/queries.svelte.ts).
  const projects = useQuery<ProjectRow[]>("/api/projects", projectsList);
  $effect(() => {
    projects.mounted = true;
    return () => {
      projects.mounted = false;
    };
  });

  // Defensive over the cache (a mocked server can answer a non-array).
  const registered = $derived(Array.isArray(projects.data) ? projects.data : []);
  const none = $derived(projects.data !== undefined && registered.length === 0);
  /** `open` undefined: not known (unregistered, or still loading). */
  const rows = $derived([
    ...(code !== null && !registered.some((project) => project.shortcode === code)
      ? [{ code, open: undefined }]
      : []),
    ...registered.map((project) => ({ code: project.shortcode, open: project.open_tickets })),
  ]);

  const everyQuestion = $derived(router.route.name === "inbox");
  const label = $derived(code ?? (everyQuestion ? "All questions" : "Projects"));

  const QUESTIONS = "/api/questions?status=open";
  let open = $state(false);
  /** Read on open, and only then. */
  let questions = $state.raw<QueryEntry<GlobalInboxData> | null>(null);
  const toDecide = $derived.by(() => {
    const counts = questions?.error ? undefined : questions?.data?.projects;
    return new Map((Array.isArray(counts) ? counts : []).map((row) => [row.shortcode, row.to_decide ?? 0]));
  });
  const total = $derived([...toDecide.values()].reduce((sum, count) => sum + count, 0));

  // Bits mounts its focus scope again while the menu opens, and whenever the
  // content's props change after that. Each mount focuses the first row a
  // frame later, over a key pressed by then, and each unmount focuses the
  // button: the menu takes the focus once, and gives it back when it closes.
  let focused = false;
  function onOpenAutoFocus(event: Event): void {
    if (focused) event.preventDefault();
    focused = true;
  }
  function onCloseAutoFocus(event: Event): void {
    if (open) event.preventDefault();
  }

  function onOpenChange(next: boolean): void {
    if (!next) return;
    focused = false;
    void invalidate(QUESTIONS, true);
    questions = useQuery(QUESTIONS, () => allQuestions(["open"]));
  }

  function follow(event: MouseEvent, href: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    open = false;
    router.go(href);
  }
</script>

{#snippet amber(count: number)}
  {#if count > 0}
    <span class="count" title={`${count} question${count === 1 ? "" : "s"} to decide`}>{count}</span>
  {/if}
{/snippet}

<div class="switcher" class:folded>
  <DropdownMenu.Root bind:open {onOpenChange}>
    <DropdownMenu.Trigger
      type="button"
      class="trigger"
      title="Switch project"
      data-testid="project-switcher"
      data-code={code}
    >
      <TicketMark size={18} />
      <span class="sr">Project</span>
      <span class="code">{label}</span>
      {#if !folded}<span class="down"><Icon name="down" /></span>{/if}
    </DropdownMenu.Trigger>
    <DropdownMenu.Portal>
      <DropdownMenu.Content
        class="tk-menu project-menu"
        side={folded ? "right" : "bottom"}
        align="start"
        sideOffset={6}
        collisionPadding={8}
        strategy="fixed"
        preventScroll={false}
        loop
        data-own-keys
        data-testid="project-menu"
        {onOpenAutoFocus}
        {onCloseAutoFocus}
        onkeydown={ownKeys}
      >
        {#each rows as row (row.code)}
          {@const href = projectPath(row.code)}
          <DropdownMenu.Item
            class="tk-menu-item"
            textValue={row.code}
            onclick={(event: MouseEvent) => follow(event, href)}
          >
            {#snippet child({ props })}
              <a
                {...props}
                {href}
                aria-current={row.code === code ? "true" : undefined}
                data-code={row.code}
                data-testid="project-item"
              >
                <span class="tk-menu-check">{#if row.code === code}<Icon name="check" />{/if}</span>
                <span class="project-code">{row.code}</span>
                {#if row.open !== undefined}
                  <span class="project-open">{row.open === null ? "(unavailable)" : `${row.open} open`}</span>
                {/if}
                {@render amber(toDecide.get(row.code) ?? 0)}
              </a>
            {/snippet}
          </DropdownMenu.Item>
        {/each}
        {#if none}
          <p class="project-hint" data-testid="project-none">
            No project is registered: create one with <code>ticket init CODE</code>
          </p>
        {/if}
        <DropdownMenu.Separator class="tk-menu-sep" />
        <DropdownMenu.Item
          class="tk-menu-item"
          textValue="All questions"
          onclick={(event: MouseEvent) => follow(event, "/q")}
        >
          {#snippet child({ props })}
            <a
              {...props}
              href="/q"
              aria-current={everyQuestion ? "true" : undefined}
              data-testid="project-item-all"
            >
              <span class="tk-menu-check">{#if everyQuestion}<Icon name="check" />{/if}</span>
              <span class="project-code">All questions</span>
              {@render amber(total)}
            </a>
          {/snippet}
        </DropdownMenu.Item>
      </DropdownMenu.Content>
    </DropdownMenu.Portal>
  </DropdownMenu.Root>
</div>

<style>
  .sr {
    clip: rect(0 0 0 0);
    height: 1px;
    overflow: hidden;
    position: absolute;
    white-space: nowrap;
    width: 1px;
  }
  .switcher {
    flex: 1;
    min-width: 0;
  }
  .switcher.folded {
    flex: none;
  }
  /* Bits renders the trigger (no scope hash). */
  .switcher :global(.trigger) {
    align-items: center;
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    cursor: pointer;
    display: flex;
    font: inherit;
    font-weight: 600;
    gap: 10px;
    min-height: 32px;
    padding: 3px 8px 3px 10px;
    position: relative;
    width: 100%;
  }
  .switcher :global(.trigger:hover),
  .switcher :global(.trigger[data-state="open"]) {
    border-color: var(--tk-accent);
  }
  .switcher :global(.trigger[data-state="open"]) {
    background: color-mix(in srgb, var(--tk-accent) 14%, var(--tk-bg));
  }
  .switcher.folded :global(.trigger) {
    background: none;
    border-color: transparent;
    flex-direction: column;
    font-size: 10px;
    gap: 2px;
    padding: 4px 2px;
    width: 40px;
  }
  .code {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .down {
    color: var(--tk-text-muted);
    margin-left: auto;
  }
  /* The menu is portalled. */
  :global(.project-menu) {
    max-height: min(28rem, calc(100dvh - 1rem));
    max-width: calc(100vw - 16px);
    overflow-y: auto;
    width: 250px;
  }
  .project-code {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .project-open {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    white-space: nowrap;
  }
  .count {
    background: color-mix(in srgb, var(--tk-status-doing) 18%, transparent);
    border: 1px solid var(--tk-status-doing);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-xs);
    font-weight: 600;
    line-height: 1.4;
    margin-left: auto;
    min-width: 1.7em;
    padding: 0 var(--tk-space-1);
    text-align: center;
  }
  .project-hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding: var(--tk-space-2);
  }
  .project-hint code {
    font-family: var(--tk-font-mono);
  }
</style>
