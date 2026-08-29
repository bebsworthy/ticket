<script lang="ts">
  // Themes route (/:code/themes) — the theme MANAGER (TCK-0028): the
  // registry table with live usage counts, a create form whose slug
  // preview derives client-side via the themeSlug TWIN (the server
  // derives for truth; parity is e2e-pinned over 20 names), an edit
  // modal (name/description/color only — the slug is the stable identity,
  // shown read-only with the rationale), and a delete confirm step that
  // first fetches the referencers and renders the 409 guard's list with
  // links when the store refuses. Presentation only: every rule (slug
  // derivation, the delete guard, rename-safety) lives in the store layer
  // (TCK-0008); SSE `theme` events invalidate /api/themes so the table
  // (and every board chip) live-updates.
  import { untrack } from "svelte";
  import { AlertDialog, Dialog } from "bits-ui";
  import { themeAdd, themeDelete, themeRename, themesList } from "../api/registry.ts";
  import { tasksList } from "../api/tasks.ts";
  import { ApiError } from "../api/envelope.ts";
  import { invalidate, useQuery, projectKey } from "../state/queries.svelte.ts";
  import type { Ticket, ThemeRow } from "../api/types.ts";
  import { themeSlugPreview, deriveThemeSlug, SLUG_MAX } from "../lib/themeSlug.ts";

  let { code }: { code: string } = $props();
  const projectCode = untrack(() => code); // captured once (remount-per-nav)

  const themes = useQuery<ThemeRow[]>(projectKey(projectCode, "/api/themes"), themesList);

  $effect(() => {
    themes.mounted = true;
    return () => {
      themes.mounted = false;
    };
  });

  /** The `usage` column (non-deleted referrers; falls back to the older
   * wire without `usage` — the delete-guard count is a cousin, not the
   * same number, but better than nothing on a stale server). */
  function usageOf(row: ThemeRow): number {
    return row.usage ?? row.tickets ?? 0;
  }

  // T3 (TCK-0036): an accessible categorical ramp instead of one
  // hardcoded default; the picker previews the chip as it will render.
  const PRESETS = [
    "#0969da", "#7aa2f7", "#1a7f37", "#bf8700",
    "#cf222e", "#8250df", "#57606a", "#0ea5a4",
  ];

  // T2 (TCK-0035): used themes are the working set — first, loudest.
  // Zero-use themes fold into one quiet disclosure so 8 empty registry
  // rows never bury the 5 that matter.
  let showUnused = $state(false);
  let usedRows = $derived(
    (themes.data ?? [])
      .filter((row) => usageOf(row) > 0)
      .sort((a, b) => usageOf(b) - usageOf(a)),
  );
  let unusedRows = $derived((themes.data ?? []).filter((row) => usageOf(row) === 0));

  function refresh(): void {
    invalidate("/api/themes");
  }

  // --- create --------------------------------------------------------------------------

  let newName = $state("");
  let newDescription = $state("");
  let newColor = $state("");
  let createError = $state<string | null>(null);
  let creating = $state(false);

  let preview = $derived(themeSlugPreview(newName));

  // Display-side translation of the mirrored refusals (themeSlug.ts keeps
  // the SERVER wording for parity tests): the form speaks UI, not flags.
  // An EMPTY name is not an error state — it is the form at rest.
  let createHint = $derived.by(() => {
    if (newName.trim().length === 0 || preview.error === null) return null;
    if (deriveThemeSlug(newName).length === 0)
      return "a slug needs at least one letter or digit — try a different name";
    return `the derived slug would exceed ${SLUG_MAX} characters`;
  });

  async function submitCreate(): Promise<void> {
    if (creating || newName.trim().length === 0 || preview.error !== null) return;
    creating = true;
    createError = null;
    try {
      await themeAdd({
        name: newName,
        // NO explicit slug: the server derives for truth (the preview is
        // display-only) — that split is the parity acceptance's subject.
        description: newDescription.trim() || undefined,
        color: newColor.trim() || undefined,
      });
      newName = "";
      newDescription = "";
      newColor = "";
      refresh();
    } catch (cause) {
      // Collision refusals are server-side by design (the preview cannot
      // know the registry); everything else is the house envelope text.
      createError = (cause as Error).message;
    } finally {
      creating = false;
    }
  }

  // --- edit modal ----------------------------------------------------------------------

  let editing = $state<ThemeRow | null>(null);
  let editName = $state("");
  let editDescription = $state("");
  let editColor = $state("");
  let editError = $state<string | null>(null);
  let savingEdit = $state(false);

  function openEdit(row: ThemeRow): void {
    editing = row;
    editName = row.name;
    editDescription = row.description ?? "";
    editColor = row.color ?? "";
    editError = null;
  }

  function closeEdit(): void {
    editing = null;
    editError = null;
  }

  async function submitEdit(): Promise<void> {
    if (!editing || savingEdit || editName.trim().length === 0) return;
    savingEdit = true;
    editError = null;
    try {
      await themeRename(editing.slug, {
        name: editName.trim(),
        description: editDescription.trim() || null,
        color: editColor.trim() || null,
      });
      closeEdit();
      refresh();
    } catch (cause) {
      editError = (cause as Error).message;
    } finally {
      savingEdit = false;
    }
  }

  // --- delete: confirm step fetches referencers first, 409 renders the guard -----------

  interface Referrer {
    id: string;
    title: string;
  }

  let deleting = $state<ThemeRow | null>(null);
  /** The confirm step's own fetch (live tickets on this theme). */
  let liveReferrers = $state<Ticket[] | null>(null);
  let referrersLoading = $state(false);
  /** The 409 guard's authoritative list (tombstones included). */
  let refused = $state<Referrer[] | null>(null);
  let deleteError = $state<string | null>(null);
  let deletingBusy = $state(false);

  async function openDelete(row: ThemeRow): Promise<void> {
    deleting = row;
    refused = null;
    deleteError = null;
    liveReferrers = null;
    referrersLoading = true;
    try {
      // The confirm step fetches the referencers FIRST (no client-side
      // guard duplication — this is display, the store stays the guard).
      const data = await tasksList({ theme: [row.slug], limit: 50 });
      liveReferrers = data.rows;
    } catch {
      liveReferrers = []; // the fetch is advisory; the DELETE still runs
    } finally {
      referrersLoading = false;
    }
  }

  function closeDelete(): void {
    deleting = null;
    liveReferrers = null;
    refused = null;
    deleteError = null;
  }

  /** The rendered referencer list: the 409 response's rows when the store
   * refused, else the confirm step's live fetch. */
  let referrerRows = $derived.by(() => {
    if (refused !== null) return refused.map((row) => ({ id: row.id, title: row.title }));
    if (liveReferrers !== null)
      return liveReferrers.map((row) => ({ id: row.id, title: row.title }));
    return null;
  });

  async function submitDelete(): Promise<void> {
    if (!deleting || deletingBusy) return;
    deletingBusy = true;
    deleteError = null;
    try {
      await themeDelete(deleting.slug);
      closeDelete();
      refresh();
    } catch (cause) {
      if (cause instanceof ApiError && cause.status === 409) {
        // The store's delete guard: details.referrers is the authoritative
        // list (tombstoned referrers included — they block delete too).
        const details = cause.details as { referrers?: Referrer[] } | null;
        refused = details?.referrers ?? [];
      } else {
        deleteError = (cause as Error).message;
      }
    } finally {
      deletingBusy = false;
    }
  }
</script>

<section class="themes" data-testid="themes">
  <h1>{code} themes</h1>

  {#snippet themeRow(row: ThemeRow, unused: boolean)}
    <tr data-testid="themes-row" data-slug={row.slug} class:unused>
      <td>
        <span
          class="swatch"
          data-testid="theme-swatch"
          style={row.color ? `background: ${row.color}` : ""}
          title={row.color ?? "no color"}
        ></span>
      </td>
      <!-- T2 (TCK-0035): one identity cell — display name first, stable
           slug beside it; the empty description column is gone. -->
      <td data-testid="theme-name">
        {row.name}
        <code class="slug" data-testid="theme-slug" title="stable identity — references keep working across renames">
          {row.slug}
        </code>
      </td>
      <td>
        <a
          class="usage"
          data-testid="theme-usage"
          href={`/${encodeURIComponent(code)}?theme=${encodeURIComponent(row.slug)}`}
          title="non-deleted tickets on this theme — click to filter the board (the delete guard also counts tombstoned referrers: {row.tickets ?? 0})"
        >
          {usageOf(row)}
        </a>
      </td>
      <td class="actions">
        <button type="button" data-testid="theme-edit" data-slug={row.slug} onclick={() => openEdit(row)}>
          edit
        </button>
        <button type="button" data-testid="theme-delete" data-slug={row.slug} onclick={() => void openDelete(row)}>
          delete
        </button>
      </td>
    </tr>
  {/snippet}

  {#if themes.error}
    <p class="error" data-testid="themes-error">{(themes.error as Error).message}</p>
  {:else if themes.loading && !themes.data}
    <p data-testid="themes-loading">loading…</p>
  {:else}
    <!-- TCK-0078 (F11): overflow guard — long slugs/names scroll the
         wrapper instead of blowing the page out on narrow screens. -->
    <div class="tablescroll">
      <table data-testid="themes-table">
      <thead>
        <tr>
          <th>color</th>
          <th>theme</th>
          <th>in use</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        {#each usedRows as row (row.slug)}
          {@render themeRow(row, false)}
        {/each}
        {#if unusedRows.length > 0}
          <tr class="unused-toggle">
            <td colspan="4">
              <button
                type="button"
                data-testid="themes-unused-toggle"
                onclick={() => (showUnused = !showUnused)}
              >
                unused ({unusedRows.length}) {showUnused ? "▾" : "▸"}
              </button>
            </td>
          </tr>
          {#if showUnused}
            {#each unusedRows as row (row.slug)}
              {@render themeRow(row, true)}
            {/each}
          {/if}
        {/if}
      </tbody>
    </table>
    </div>
  {/if}

  <form class="create" data-testid="theme-create" onsubmit={(event) => { event.preventDefault(); void submitCreate(); }}>
    <h2>new theme</h2>
    <label>
      name
      <input
        data-testid="theme-create-name"
        type="text"
        required
        placeholder="Operations"
        value={newName}
        oninput={(event) => (newName = event.currentTarget.value)}
      />
    </label>
    <p class="slugline" data-testid="theme-slug-preview">
      {#if createHint !== null}
        <span class="error">{createHint}</span>
      {:else if newName.trim().length > 0}
        slug: <code class="slug">{preview.slug}</code>
      {:else}
        <span class="dim">slug derives from the name as you type</span>
      {/if}
    </p>
    <label>
      description
      <input
        data-testid="theme-create-description"
        type="text"
        placeholder="optional"
        value={newDescription}
        oninput={(event) => (newDescription = event.currentTarget.value)}
      />
    </label>
    <label class="colorline">
      color
      <input
        data-testid="theme-create-color-picker"
        type="color"
        value={/^#[0-9a-fA-F]{6}$/.test(newColor) ? newColor : PRESETS[0]}
        oninput={(event) => (newColor = event.currentTarget.value)}
      />
      <input
        data-testid="theme-create-color"
        type="text"
        placeholder="hex (optional)"
        value={newColor}
        oninput={(event) => (newColor = event.currentTarget.value)}
      />
    </label>
    <div class="swatches" role="group" aria-label="preset colors" data-testid="swatch-presets">
      {#each PRESETS as preset (preset)}
        <button
          type="button"
          class="swatch-btn"
          style={`background:${preset}`}
          title={preset}
          aria-label={`use ${preset}`}
          onclick={() => (newColor = preset)}
        ></button>
      {/each}
    </div>
    {#if newName.trim().length > 0}
      <p class="chipline" data-testid="theme-chip-preview">
        chip preview:
        <span
          class="chip-demo"
          style={/^#[0-9a-fA-F]{6}$/.test(newColor) ? `--c:${newColor}` : ""}
        >{newName}</span>
      </p>
    {/if}
    {#if createError}
      <p class="error" data-testid="theme-create-error">{createError}</p>
    {/if}
    <button
      type="submit"
      data-testid="theme-create-submit"
      disabled={creating || newName.trim().length === 0 || preview.error !== null}
    >
      {creating ? "creating…" : "create"}
    </button>
  </form>

  {#if editing}
    <!-- TCK-0069: Bits UI Dialog — focus trap/restore + Escape come from
         the primitive (the window-level Esc handler is gone). Content IS
         the overlay, so the old target === currentTarget check still
         dismisses on background clicks; renders inline (no portal) so
         test-scoped queries keep seeing the testids. -->
    <Dialog.Root open onOpenChange={(next) => { if (!next) closeEdit(); }}>
      <Dialog.Content
        class="overlay"
        data-testid="theme-edit-modal"
        aria-label="edit {editing.slug}"
        onclick={(event) => { if (event.target === event.currentTarget) closeEdit(); }}
      >
        <form
          class="modal"
          onsubmit={(event) => { event.preventDefault(); void submitEdit(); }}
        >
        <h2>edit {editing.slug}</h2>
        <p class="slugline">
          slug
          <code class="slug" data-testid="theme-edit-slug" title="stable identity — references keep working across renames">
            {editing.slug}
          </code>
          <span class="dim">(read-only — stable identity, references keep working across renames)</span>
        </p>
        <label>
          name
          <input
            data-testid="theme-edit-name"
            type="text"
            required
            value={editName}
            oninput={(event) => (editName = event.currentTarget.value)}
          />
        </label>
        <label>
          description
          <input
            data-testid="theme-edit-description"
            type="text"
            value={editDescription}
            oninput={(event) => (editDescription = event.currentTarget.value)}
          />
        </label>
        <label class="colorline">
          color
          <input
            data-testid="theme-edit-color-picker"
            type="color"
            value={/^#[0-9a-fA-F]{6}$/.test(editColor) ? editColor : PRESETS[0]}
            oninput={(event) => (editColor = event.currentTarget.value)}
          />
          <input
            data-testid="theme-edit-color"
            type="text"
            value={editColor}
            oninput={(event) => (editColor = event.currentTarget.value)}
          />
        </label>
        <div class="swatches" role="group" aria-label="preset colors">
          {#each PRESETS as preset (preset)}
            <button
              type="button"
              class="swatch-btn"
              style={`background:${preset}`}
              title={preset}
              onclick={() => (editColor = preset)}
            ></button>
          {/each}
        </div>
        {#if editError}
          <p class="error" data-testid="theme-edit-error">{editError}</p>
        {/if}
        <footer class="modalbar">
          <button type="button" data-testid="theme-edit-cancel" onclick={closeEdit}>cancel</button>
          <button type="submit" data-testid="theme-edit-save" disabled={savingEdit || editName.trim().length === 0}>
            {savingEdit ? "saving…" : "save"}
          </button>
        </footer>
        </form>
      </Dialog.Content>
    </Dialog.Root>
  {/if}

  {#if deleting}
    <!-- TCK-0069: the delete confirm is a Bits UI AlertDialog (the
         destructive-confirm primitive: focus trap/restore + Escape via the
         same layering as Dialog). Content IS the overlay; the manual
         target === currentTarget check keeps the old background-click
         dismiss. -->
    <AlertDialog.Root open onOpenChange={(next) => { if (!next) closeDelete(); }}>
      <AlertDialog.Content
        class="overlay"
        data-testid="theme-delete-modal"
        aria-label="delete {deleting.slug}"
        onclick={(event) => { if (event.target === event.currentTarget) closeDelete(); }}
      >
        <div class="modal">
        <h2>delete {deleting.slug}?</h2>
        {#if refused !== null}
          <div class="refused" data-testid="theme-delete-refused">
            <p class="error">the store refused: this theme is still referenced — remove references first or reassign via ticket edits.</p>
            {#if referrerRows !== null && referrerRows.length > 0}
              <ul data-testid="theme-referrers">
                {#each referrerRows as row (row.id)}
                  <li>
                    <a href={`/${encodeURIComponent(code)}/t/${encodeURIComponent(row.id)}`}>
                      <span class="mono">{row.id}</span> · {row.title}
                    </a>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
        {:else if referrersLoading}
          <p class="dim" data-testid="theme-delete-checking">checking references…</p>
        {:else if referrerRows !== null && referrerRows.length > 0}
          <p data-testid="theme-delete-confirm-list">
            {referrerRows.length} ticket(s) reference this theme:
          </p>
          <ul data-testid="theme-referrers">
            {#each referrerRows as row (row.id)}
              <li>
                <a href={`/${encodeURIComponent(code)}/t/${encodeURIComponent(row.id)}`}>
                  <span class="mono">{row.id}</span> · {row.title}
                </a>
              </li>
            {/each}
          </ul>
          <p class="dim">deletion will be refused until these are reassigned — the confirm below probes the store's guard.</p>
        {:else}
          <p data-testid="theme-delete-confirm-empty">no live tickets reference this theme.</p>
        {/if}
        {#if deleteError}
          <p class="error">{deleteError}</p>
        {/if}
        <footer class="modalbar">
          <button type="button" data-testid="theme-delete-cancel" onclick={closeDelete}>cancel</button>
          {#if refused === null}
            <button
              type="button"
              data-testid="theme-delete-confirm"
              disabled={deletingBusy}
              onclick={() => void submitDelete()}
            >
              {deletingBusy ? "deleting…" : "delete"}
            </button>
          {/if}
        </footer>
        </div>
      </AlertDialog.Content>
    </AlertDialog.Root>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-4);
  }
  .tablescroll {
    overflow-x: auto;
  }
  table {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-collapse: collapse;
  }
  th,
  td {
    border: 1px solid var(--tk-border);
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-2) var(--tk-space-3);
    text-align: left;
  }
  th {
    color: var(--tk-text-muted);
    text-transform: lowercase;
  }
  .swatch {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: inline-block;
    height: 1rem;
    vertical-align: middle;
    width: 1.25rem;
  }
  .slug {
    color: var(--tk-text-muted);
    cursor: help;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs, 11px);
    margin-left: var(--tk-space-1);
  }
  tr.unused .slug,
  tr.unused [data-testid="theme-name"] {
    color: var(--tk-text-muted);
  }
  .unused-toggle button {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0;
    text-transform: lowercase;
  }
  .unused-toggle button:hover {
    color: var(--tk-text);
  }
  a.usage {
    color: var(--tk-text);
    text-decoration: none;
  }
  a.usage:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .slugline {
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    margin: 0;
  }
  .dim {
    color: var(--tk-text-muted);
  }
  .actions {
    display: flex;
    gap: var(--tk-space-1);
    white-space: nowrap;
  }
  .actions button,
  .modalbar button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-2);
  }
  .actions button:hover,
  .modalbar button:hover:not(:disabled) {
    border-color: var(--tk-accent);
  }
  .actions button[data-testid="theme-delete"]:hover {
    border-color: var(--tk-danger);
    color: var(--tk-danger);
  }
  .create {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    margin-top: var(--tk-space-4);
    max-width: 26rem;
    padding: var(--tk-space-3);
  }
  .create h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    text-transform: lowercase;
  }
  .create label {
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  .create input,
  .modal input {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .colorline {
    align-items: center;
    flex-direction: row !important;
  }
  .colorline input[type="color"] {
    height: 1.75rem;
    padding: 2px;
    width: 2.5rem;
  }
  /* T3 (TCK-0036): preset ramp + honest chip preview */
  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .swatch-btn {
    border: 1px solid var(--tk-border);
    border-radius: 50%;
    cursor: pointer;
    height: 1.1rem;
    padding: 0;
    width: 1.1rem;
  }
  .swatch-btn:hover {
    outline: 2px solid var(--tk-accent);
  }
  .chipline {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    margin: 0;
  }
  .chip-demo {
    --c: var(--tk-text-muted);
    background: color-mix(in srgb, var(--c) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--c) 50%, transparent);
    border-radius: 999px;
    color: var(--tk-text);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs, 11px);
    padding: 1px var(--tk-space-2);
    white-space: nowrap;
  }
  .create button[type="submit"],
  .modalbar button[data-testid="theme-edit-save"],
  .modalbar button[data-testid="theme-delete-confirm"] {
    border-color: var(--tk-accent);
    width: max-content;
  }
  .create button:disabled,
  .modalbar button:disabled {
    cursor: default;
    opacity: 0.55;
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  /* TCK-0069: the overlay div itself is rendered by bits-ui (the class
     prop arrives verbatim — no Svelte scope hash), so its rule is reached
     through :global from the local .themes anchor; everything INSIDE the
     overlay is still this component's template. */
  .themes :global(.overlay) {
    align-items: center;
    background: color-mix(in srgb, var(--tk-bg) 70%, transparent);
    display: flex;
    inset: 0;
    justify-content: center;
    padding: var(--tk-space-4);
    position: fixed;
    z-index: 300;
  }
  .modal {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    max-height: 90vh;
    max-width: 30rem;
    overflow-y: auto;
    padding: var(--tk-space-4);
    width: 100%;
  }
  .modal h2 {
    font-size: var(--tk-font-size-lg);
    margin: 0;
  }
  .modal label {
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
  }
  .modalbar {
    display: flex;
    gap: var(--tk-space-2);
    justify-content: flex-end;
  }
  .refused p {
    margin: 0 0 var(--tk-space-2);
  }
  .refused ul,
  .modal ul {
    color: var(--tk-text);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    list-style: none;
    margin: 0;
    max-height: 14rem;
    overflow-y: auto;
    padding: 0;
  }
  .refused a,
  .modal ul a {
    color: var(--tk-accent);
    overflow-wrap: anywhere;
    text-decoration: none;
  }
  .refused a:hover,
  .modal ul a:hover {
    text-decoration: underline;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .modal > .dim,
  .modal > p {
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
</style>
