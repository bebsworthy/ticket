<script lang="ts">
  // NewTicketComposer (UX review TCK-0033 G1) — the web's creation path:
  // one inline form over POST /api/tasks, exactly the CLI's `task new`
  // fields (title/status/theme/release). The API client shipped
  // taskCreate() from day one; this component finally calls it. Title is
  // the only required field — Enter submits, Escape closes, and a created
  // ticket reports back through onCreated so Board can toast + reveal it.
  import { untrack } from "svelte";
  import { taskCreate } from "../api/tasks.ts";
  import { themesList } from "../api/registry.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { PRIORITY_ORDER } from "../lib/priority.ts";
  import { STATUS_ORDER } from "../lib/statusColor.ts";
  import { parseRelease } from "../lib/release.ts";
  import type { ThemeRow } from "../api/types.ts";

  let {
    code,
    onCreated,
    onCancel,
  }: {
    code: string;
    /** The new id (Board toasts + clears filters that would hide it). */
    onCreated: (id: string) => void;
    onCancel: () => void;
  } = $props();

  // Captured ONCE (Board remounts per navigation — same pattern as the
  // other routes' code capture).
  const projectCode = untrack(() => code);

  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);
  $effect(() => {
    themes.mounted = true;
    return () => {
      themes.mounted = false;
    };
  });

  let title = $state("");
  let status = $state("todo");
  let theme = $state("");
  let release = $state("");
  let priority = $state("none");
  let busy = $state(false);
  let error = $state<string | null>(null);

  let titleEl: HTMLInputElement | undefined = $state();
  $effect(() => {
    titleEl?.focus(); // start typing immediately — the composer IS intent
  });

  async function submit(): Promise<void> {
    const name = title.trim();
    if (!name || busy) return;
    busy = true;
    error = null;
    // TCK-0054: the shared twin takes "3" or "R3"; junk stays undefined
    // and simply omits the field (the server default).
    const releaseNumber = parseRelease(release);
    try {
      const created = await taskCreate({
        title: name,
        status,
        priority,
        ...(theme ? { theme } : {}),
        ...(releaseNumber !== undefined ? { release: releaseNumber } : {}),
      });
      onCreated(created.id);
    } catch (cause) {
      error = (cause as Error).message;
    } finally {
      busy = false;
    }
  }
</script>

<form
  class="composer"
  data-testid="ticket-composer"
  onsubmit={(event) => {
    event.preventDefault();
    void submit();
  }}
>
  <div class="row">
    <input
      bind:this={titleEl}
      data-testid="composer-title"
      type="text"
      placeholder="new ticket — short and imperative, Enter to create"
      aria-label="title"
      bind:value={title}
      onkeydown={(event) => {
        // IME confirm-Enter is composition, not intent (keyCode 229 is the
        // Safari shadow) — the same guard RelationsPanel's picker uses.
        if (event.isComposing || event.keyCode === 229) return;
        if (event.key === "Enter") {
          event.preventDefault(); // stop implicit form submission from double-firing
          void submit();
          return;
        }
        if (event.key === "Escape") onCancel();
      }}
    />
    <button type="submit" class="primary" data-testid="composer-submit" disabled={!title.trim() || busy}>
      {busy ? "creating…" : "Create"}
    </button>
    <button type="button" class="ghost" data-testid="composer-cancel" onclick={onCancel}>Cancel</button>
  </div>
  <div class="row meta">
    <label>
      status
      <select data-testid="composer-status" bind:value={status}>
        {#each STATUS_ORDER as option (option)}
          <option value={option}>{option}</option>
        {/each}
      </select>
    </label>
    <label>
      theme
      <select data-testid="composer-theme" bind:value={theme}>
        <option value="">— none —</option>
        {#each themes.data ?? [] as row (row.slug)}
          <option value={row.slug}>{row.slug}</option>
        {/each}
      </select>
    </label>
    <label>
      release
      <!-- TCK-0054: "3" or "R3" both parse; the wire format stays numeric. -->
      <input
        data-testid="composer-release"
        type="text"
        inputmode="numeric"
        placeholder="none"
        bind:value={release}
      />
    </label>
    <label>
      priority
      <select data-testid="composer-priority" bind:value={priority}>
        {#each PRIORITY_ORDER as level (level)}
          <option value={level}>{level}</option>
        {/each}
      </select>
    </label>
  </div>
  {#if error}
    <p class="error" data-testid="composer-error">{error}</p>
  {/if}
</form>

<style>
  .composer {
    background: var(--tk-surface);
    border: 1px solid var(--tk-accent);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    margin-bottom: var(--tk-space-4);
    padding: var(--tk-space-3);
    box-shadow: 0 1px 2px rgb(31 35 40 / 6%);
  }
  .row {
    display: flex;
    gap: var(--tk-space-2);
  }
  .meta {
    flex-wrap: wrap;
  }
  input,
  select {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  input[aria-label="title"] {
    flex: 1;
    font-size: var(--tk-font-size);
  }
  label {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  button.primary:not(:disabled) {
    background: var(--tk-accent);
    border-color: var(--tk-accent);
    color: var(--tk-on-accent);
  }
  button.primary:not(:disabled):hover {
    filter: brightness(1.08);
  }
  button:disabled {
    cursor: default;
    opacity: 0.55;
  }
  button.ghost:hover {
    border-color: var(--tk-accent);
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
</style>
