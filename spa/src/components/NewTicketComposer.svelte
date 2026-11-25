<script lang="ts">
  // NewTicketComposer (UX review TCK-0033 G1) — the web's creation path:
  // one inline form over POST /api/tasks, exactly the CLI's `task new`
  // fields (title/status/theme/release). The API client shipped
  // taskCreate() from day one; this component finally calls it. Title is
  // the only required field — Enter submits, Escape closes, and a created
  // ticket reports back through onCreated so Board can toast + reveal it.
  //
  // TCK-0098: the composer is a POPOVER now (fixed under the shell bar,
  // over the board) — opening it never shifts the columns. It takes a
  // preset: the per-column "+" seeds the status, and the board's active
  // theme filter seeds the theme, so a create lands where the user was
  // looking.
  //
  // TCK-0116: a Parent field (a ticket id, optional) — `+ New child`
  // opens the composer with it filled (and the board's `?parent=` filter
  // seeds it too). The server validates it before creating anything.
  //
  // TCK-e97g: a Template select, when the project has one. A template sets
  // the status, theme and release that nobody chose here (a preset is
  // chosen); the server fills in the rest, description and spec included.
  import { untrack } from "svelte";
  import { taskCreate } from "../api/tasks.ts";
  import { themesList } from "../api/registry.ts";
  import { useQuery, projectKey } from "../state/queries.svelte.ts";
  import { STATUS_ORDER } from "../lib/statusColor.ts";
  import { parseRelease } from "../lib/release.ts";
  import { loadTemplates, usableTemplates } from "../lib/templates.ts";
  import type { ThemeRow, Ticket } from "../api/types.ts";

  let {
    code,
    initialStatus = null,
    initialTheme = null,
    initialParent = null,
    initialTemplate = null,
    onCreated,
    onCancel,
  }: {
    code: string;
    /** TCK-0098: the status preset (a column's "+"); read once on mount. */
    initialStatus?: string | null;
    /** TCK-0098: the theme preset (the board's theme filter); read once. */
    initialTheme?: string | null;
    /** TCK-0116: the parent preset (`+ New child`); read once. */
    initialParent?: string | null;
    /** TCK-e97g: the template preset (the palette); read once. */
    initialTemplate?: string | null;
    /** The new id + row (Board toasts, and clears filters only when the
     * new ticket would not show under them); TCK-0116: plus the whole
     * response (its parent hints) and the parent it was created under. */
    onCreated: (id: string, ticket: Ticket, data?: unknown, parent?: string | null) => void;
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

  const loaded = loadTemplates(projectCode);
  let templates = $derived(usableTemplates(loaded.data));

  let title = $state("");
  // Presets are seeds, not bindings: captured once (the composer remounts
  // per open), then the fields own the values. Null: not chosen.
  let statusPick = $state(untrack(() => initialStatus));
  let themePick = $state(untrack(() => initialTheme));
  let releasePick = $state<string | null>(null);
  let templateName = $state(untrack(() => initialTemplate ?? ""));
  let template = $derived(templates.find((row) => row.name === templateName));
  let status = $derived(statusPick ?? template?.status ?? "backlog");
  let theme = $derived(themePick ?? template?.theme ?? "");
  let release = $derived(releasePick ?? template?.release?.toString() ?? "");
  let parent = $state(untrack(() => initialParent ?? ""));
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
    // A template is applied by the server: only what was chosen is sent, an
    // emptied field as null.
    const fields = templateName
      ? {
          template: templateName,
          ...(statusPick !== null ? { status: statusPick } : {}),
          ...(themePick !== null ? { theme: themePick || null } : {}),
          ...(releasePick !== null ? { release: releaseNumber ?? null } : {}),
        }
      : {
          status,
          ...(theme ? { theme } : {}),
          ...(releaseNumber !== undefined ? { release: releaseNumber } : {}),
        };
    // TCK-0128: hash ids are case-sensitive in canonical form (code upper,
    // suffix lower) — send it as typed; the server canonicalizes.
    const parentId = parent.trim();
    try {
      const created = await taskCreate({
        title: name,
        ...fields,
        ...(parentId ? { parent: parentId } : {}),
      });
      onCreated(created.id, created.ticket, created, parentId || null);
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
  aria-label="new ticket"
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
      placeholder="New ticket — short and imperative, Enter to create"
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
    <button type="submit" class="tk-btn tk-btn-primary" data-testid="composer-submit" disabled={!title.trim() || busy}>
      {busy ? "Creating…" : "Create"}
    </button>
    <button type="button" class="tk-btn tk-btn-secondary" data-testid="composer-cancel" onclick={onCancel}>Cancel</button>
  </div>
  <div class="row meta">
    {#if templates.length > 0}
      <label class="tk-field-label">
        Template
        <select data-testid="composer-template" bind:value={templateName}>
          <option value="">— none —</option>
          {#each templates as row (row.name)}
            <option value={row.name}>{row.title}</option>
          {/each}
        </select>
      </label>
    {/if}
    <label class="tk-field-label">
      Status
      <select data-testid="composer-status" bind:value={() => status, (value) => (statusPick = value)}>
        {#each STATUS_ORDER as option (option)}
          <option value={option}>{option}</option>
        {/each}
      </select>
    </label>
    <label class="tk-field-label">
      Theme
      <select data-testid="composer-theme" bind:value={() => theme, (value) => (themePick = value)}>
        <option value="">— none —</option>
        {#each themes.data ?? [] as row (row.slug)}
          <option value={row.slug}>{row.slug}</option>
        {/each}
      </select>
    </label>
    <label class="tk-field-label">
      Release
      <!-- TCK-0054: "3" or "R3" both parse; the wire format stays numeric. -->
      <input
        data-testid="composer-release"
        type="text"
        inputmode="numeric"
        placeholder="none"
        bind:value={() => release, (value) => (releasePick = value)}
      />
    </label>
    <label class="tk-field-label">
      Parent
      <input
        data-testid="composer-parent"
        class="parent"
        type="text"
        placeholder="none"
        title="The parent ticket's ID — this ticket becomes its child"
        autocomplete="off"
        spellcheck="false"
        bind:value={parent}
      />
    </label>
  </div>
  {#if error}
    <p class="error" data-testid="composer-error">{error}</p>
  {/if}
</form>

<style>
  /* TCK-0098: a popover, not an in-flow block — fixed just under the
     shell bar, centered, over the board (the board below never moves).
     Under the toasts (200) and the bulk bar (150), over cards and menus. */
  .composer {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-accent);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    left: 50%;
    padding: var(--tk-space-3);
    position: fixed;
    top: 4.5rem;
    transform: translateX(-50%);
    width: min(40rem, calc(100vw - 2 * var(--tk-space-4)));
    z-index: 120;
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
    background-color: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  select {
    padding-right: var(--tk-select-pad-end);
  }
  input.parent {
    font-family: var(--tk-font-mono);
    width: 7.5rem;
  }
  input[aria-label="title"] {
    flex: 1;
    font-size: var(--tk-font-size);
  }
  /* TCK-0101: label type comes from .tk-field-label, buttons from the
     .tk-btn variants (tokens.css); only the row layout stays local. */
  label {
    align-items: center;
    display: flex;
    gap: var(--tk-space-1);
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
</style>
