<script lang="ts">
  // Detail route (/:code/t/:id) — meta via GET /api/tasks/{id}, desc and
  // spec rendered through MarkdownView (the ported position-tracking
  // renderer). The "check sync" probe surfaces the conflict UI: a seeded
  // 409 (ok:true) renders data.conflicts[].commands verbatim as copyable
  // code lines; drift-warning 409s (no conflicts) render the warnings.
  import { contentGet, taskShow } from "../api/tasks.ts";
  import { syncAudit } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import { ConflictError } from "../api/envelope.ts";
  import type { ContentData, TaskShowData } from "../api/types.ts";
  import MarkdownView from "../components/MarkdownView.svelte";
  import StatusBadge from "../components/StatusBadge.svelte";
  import ThemeChip from "../components/ThemeChip.svelte";
  import ConflictCommands from "../components/ConflictCommands.svelte";
  import { untrack } from "svelte";

  let { code, id }: { code: string; id: string } = $props();

  // Query keys capture `id` ONCE (the shell remounts this component per
  // navigation via `{#key route}` — a same-instance id change is not a
  // supported transition). `untrack` makes the init-time capture explicit
  // instead of a state_referenced_locally warning.
  const ticketId = untrack(() => id);

  const show = useQuery<TaskShowData>(`/api/tasks/${ticketId}`, () => taskShow(ticketId));
  const desc = useQuery<ContentData>(`/api/tasks/${ticketId}/desc`, () => contentGet(ticketId, "desc"));
  const spec = useQuery<ContentData>(`/api/tasks/${ticketId}/spec`, () => contentGet(ticketId, "spec"));

  $effect(() => {
    for (const entry of [show, desc, spec]) entry.mounted = true;
    return () => {
      for (const entry of [show, desc, spec]) entry.mounted = false;
    };
  });

  // The sync probe: 409 ok:true -> ConflictError with the byte-pinned
  // commands; 200 -> a quiet "clean" line; other errors surface raw.
  let syncConflict = $state<{ commands: string[]; reason: string } | null>(null);
  let syncState = $state<"idle" | "checking" | "clean" | "warned" | "error">("idle");
  let syncError = $state<string | null>(null);

  async function checkSync(): Promise<void> {
    syncState = "checking";
    syncConflict = null;
    syncError = null;
    try {
      await syncAudit();
      syncState = "clean";
    } catch (error) {
      if (error instanceof ConflictError) {
        syncState = "warned";
        const first = error.conflicts[0];
        syncConflict = {
          commands: error.commands,
          reason: first ? `${first.path} — ${first.reason}` : (error.data.warnings ?? []).join("; "),
        };
      } else {
        syncState = "error";
        syncError = (error as Error).message;
      }
    }
  }
</script>

<section class="detail" data-testid="detail">
  {#if show.error}
    <p class="error" data-testid="detail-error">{(show.error as Error).message}</p>
  {:else if show.data}
    {@const ticket = show.data.ticket}
    <header class="meta">
      <h1 data-testid="detail-title">{ticket.title}</h1>
      <p class="facts">
        <span class="id">{ticket.id}</span>
        <StatusBadge status={ticket.status} />
        {#if ticket.theme}
          <ThemeChip slug={ticket.theme} />
        {/if}
        {#if ticket.release !== null}
          <span>release {ticket.release}</span>
        {/if}
        <span>{show.data.open_comments} open comments</span>
        <span>{show.data.open_questions} open questions</span>
      </p>
    </header>

    <div class="sync" data-testid="sync-probe">
      <button type="button" onclick={() => void checkSync()} disabled={syncState === "checking"}>
        {syncState === "checking" ? "checking…" : "check sync"}
      </button>
      {#if syncState === "clean"}
        <span class="clean">clean — no conflicts</span>
      {/if}
      {#if syncState === "error"}
        <span class="error">{syncError}</span>
      {/if}
    </div>
    {#if syncConflict}
      <ConflictCommands commands={syncConflict.commands} reason={syncConflict.reason} />
    {/if}

    <article>
      <h2>description</h2>
      {#if desc.data}
        <MarkdownView source={desc.data.content} />
      {:else if desc.error}
        <p class="error">{(desc.error as Error).message}</p>
      {/if}
    </article>
    <article>
      <h2>spec</h2>
      {#if spec.data}
        <MarkdownView source={spec.data.content} />
      {:else if spec.error}
        <p class="error">{(spec.error as Error).message}</p>
      {/if}
    </article>
  {:else}
    <p data-testid="detail-loading">loading {id}…</p>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0;
  }
  h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    text-transform: lowercase;
  }
  .meta {
    border-bottom: 1px solid var(--tk-border);
    margin-bottom: var(--tk-space-4);
    padding-bottom: var(--tk-space-3);
  }
  .facts {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
  }
  .id {
    font-family: var(--tk-font-mono);
  }
  .sync {
    align-items: center;
    display: flex;
    gap: var(--tk-space-3);
  }
  .sync button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    padding: 2px var(--tk-space-2);
  }
  .clean {
    color: var(--tk-status-done);
    font-size: var(--tk-font-size-sm);
  }
  article {
    margin-bottom: var(--tk-space-5);
    max-width: 60rem;
  }
  .error {
    color: var(--tk-danger);
  }
</style>
