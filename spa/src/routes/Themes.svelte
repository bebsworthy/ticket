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
  //
  // TCK-0100 (layout + color pass): the create form sits BESIDE the table
  // on wide screens (stacked on narrow); color is one swatch row plus a
  // "Custom…" reveal for the hex field / native picker (three always-on
  // inputs before); a theme created with no color chosen gets the
  // least-used preset (lib/themeColors.ts — client-side, the server needs
  // nothing new); uncolored themes get an explicit one-click "Assign
  // colors" (never a silent mutation on load); "In use" counts route to
  // the board filtered by the theme.
  import { untrack } from "svelte";
  import { AlertDialog, Dialog } from "bits-ui";
  import { themeAdd, themeDelete, themeRename, themesList } from "../api/registry.ts";
  import { tasksList } from "../api/tasks.ts";
  import { ApiError } from "../api/envelope.ts";
  import { invalidate, useQuery, projectKey } from "../state/queries.svelte.ts";
  import type { Ticket, ThemeRow } from "../api/types.ts";
  import { themeSlugPreview, deriveThemeSlug, SLUG_MAX } from "../lib/themeSlug.ts";
  import { THEME_PRESETS, assignColors, isHexColor, isPreset, leastUsedPreset } from "../lib/themeColors.ts";
  import { lastLane } from "../lib/lastView.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";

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

  // T3 (TCK-0036): an accessible categorical ramp (THEME_PRESETS, now in
  // lib/themeColors.ts); the picker previews the chip as it will render.

  /** TCK-0100: the board filtered by a theme (TCK-0051's `?theme=<slug>`
   * serialization — lib/boardFilters.ts). */
  function boardFor(slug: string): string {
    return `/${encodeURIComponent(projectCode)}/${lastLane(projectCode)}?theme=${encodeURIComponent(slug)}`;
  }

  function follow(event: MouseEvent, path: string): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go(path);
  }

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
  /** TCK-0100: the color a create with NO chosen color gets. */
  let autoColor = $derived(leastUsedPreset(themes.data ?? []));
  let createCustom = $state(false);
  /** The color the chip preview (and the POST) will carry. */
  let createColor = $derived(newColor.trim() || autoColor);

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
        // TCK-0100: no chosen color → the least-used preset.
        color: createColor,
      });
      newName = "";
      newDescription = "";
      newColor = "";
      createCustom = false;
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
  let editCustom = $state(false);

  function openEdit(row: ThemeRow): void {
    editing = row;
    editName = row.name;
    editDescription = row.description ?? "";
    editColor = row.color ?? "";
    // A non-preset color opens with its hex field showing.
    editCustom = editColor !== "" && !isPreset(editColor);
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

  // --- assign colors (TCK-0100) -------------------------------------------------------

  let uncolored = $derived((themes.data ?? []).filter((row) => !row.color));
  let assigning = $state(false);
  let assignError = $state<string | null>(null);

  /** One click: every uncolored theme gets a preset (least-used first),
   * through the ordinary rename PATCH — display fields only, the slug and
   * every reference untouched. */
  async function submitAssign(): Promise<void> {
    if (assigning) return;
    const plan = assignColors(themes.data ?? []);
    if (plan.length === 0) return;
    assigning = true;
    assignError = null;
    try {
      for (const { slug, color } of plan) {
        await themeRename(slug, { color });
      }
    } catch (cause) {
      assignError = (cause as Error).message;
    } finally {
      assigning = false;
      refresh();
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

<section class="themes" class:wide={!layout.underRem(64)} data-testid="themes">
  <h1 class="tk-page-title">{code} themes</h1>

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
          href={boardFor(row.slug)}
          title="non-deleted tickets on this theme — click to filter the board (the delete guard also counts tombstoned referrers: {row.tickets ?? 0})"
          onclick={(event) => follow(event, boardFor(row.slug))}
        >
          {usageOf(row)}
        </a>
      </td>
      <!-- TCK-0100: the flex row lives INSIDE the cell — `display:flex`
           on the td itself broke the table's border model (the doubled
           borders). -->
      <td class="actions-cell">
        <div class="actions">
          <button type="button" class="tk-btn tk-btn-secondary tk-btn-sm" data-testid="theme-edit" data-slug={row.slug} onclick={() => openEdit(row)}>
            Edit
          </button>
          <button type="button" class="tk-btn tk-btn-danger tk-btn-sm" data-testid="theme-delete" data-slug={row.slug} onclick={() => void openDelete(row)}>
            Delete
          </button>
        </div>
      </td>
    </tr>
  {/snippet}

  <!-- TCK-0100: ONE color control — the preset swatches, a leading Auto
       (create: the least-used preset) or None (edit: clear) chip, and a
       "Custom…" reveal for the hex field + native picker. -->
  {#snippet colorPicker(
    prefix: "create" | "edit",
    value: string,
    set: (next: string) => void,
    custom: boolean,
    toggleCustom: () => void,
    auto: string | null,
  )}
    <div class="swatches" role="group" aria-label="Color" data-testid={`theme-${prefix}-swatches`}>
      {#if auto !== null}
        <button
          type="button"
          class="swatch-btn auto"
          class:sel={value === ""}
          aria-pressed={value === ""}
          style={`--c:${auto}`}
          title={`Auto — the least-used color (${auto})`}
          aria-label="automatic color"
          data-testid="theme-create-color-auto"
          onclick={() => set("")}
        >A</button>
      {:else}
        <button
          type="button"
          class="swatch-btn none"
          class:sel={value === ""}
          aria-pressed={value === ""}
          title="No color"
          aria-label="no color"
          data-testid="theme-edit-color-none"
          onclick={() => set("")}
        ></button>
      {/if}
      {#each THEME_PRESETS as preset (preset)}
        <button
          type="button"
          class="swatch-btn"
          class:sel={value.toLowerCase() === preset}
          aria-pressed={value.toLowerCase() === preset}
          style={`background:${preset}`}
          title={preset}
          aria-label={`use ${preset}`}
          data-testid={`theme-${prefix}-swatch`}
          data-color={preset}
          onclick={() => set(preset)}
        ></button>
      {/each}
      <button
        type="button"
        class="tk-btn tk-btn-ghost tk-btn-sm"
        aria-expanded={custom}
        data-testid={`theme-${prefix}-color-custom`}
        onclick={toggleCustom}
      >
        Custom…
      </button>
    </div>
    {#if custom}
      <div class="customline">
        <input
          data-testid={`theme-${prefix}-color-picker`}
          type="color"
          aria-label="pick a custom color"
          value={isHexColor(value) ? value : (auto ?? THEME_PRESETS[0])}
          oninput={(event) => set(event.currentTarget.value)}
        />
        <input
          data-testid={`theme-${prefix}-color`}
          type="text"
          aria-label="hex color"
          placeholder="#rrggbb"
          value={value}
          oninput={(event) => set(event.currentTarget.value)}
        />
      </div>
    {/if}
  {/snippet}

  <div class="layout">
  <div class="tablecol">
  {#if uncolored.length > 0 && !themes.error}
    <!-- TCK-0100: an explicit action — existing themes are never
         recolored behind the user's back. -->
    <p class="assignline" data-testid="themes-assign-colors-line">
      {uncolored.length === 1 ? "1 theme has" : `${uncolored.length} themes have`} no color — gray chips on the board.
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm"
        data-testid="themes-assign-colors"
        disabled={assigning}
        onclick={() => void submitAssign()}
      >
        {assigning ? "Assigning…" : "Assign colors"}
      </button>
    </p>
    {#if assignError}
      <p class="error" data-testid="themes-assign-error">{assignError}</p>
    {/if}
  {/if}

  {#if themes.error}
    <p class="error" data-testid="themes-error">{(themes.error as Error).message}</p>
  {:else if themes.loading && !themes.data}
    <p data-testid="themes-loading">Loading…</p>
  {:else}
    <!-- TCK-0078 (F11): overflow guard — long slugs/names scroll the
         wrapper instead of blowing the page out on narrow screens. -->
    <div class="tablescroll">
      <table data-testid="themes-table">
      <thead>
        <tr>
          <th>Color</th>
          <th>Theme</th>
          <th>In use</th>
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
                Unused ({unusedRows.length}) {showUnused ? "▾" : "▸"}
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
  </div>

  <form class="create" data-testid="theme-create" onsubmit={(event) => { event.preventDefault(); void submitCreate(); }}>
    <h2 class="tk-section-label">New theme</h2>
    <label class="tk-field-label">
      Name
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
        Slug: <code class="slug">{preview.slug}</code>
      {:else}
        <span class="dim">Slug derives from the name as you type</span>
      {/if}
    </p>
    <label class="tk-field-label">
      Description
      <input
        data-testid="theme-create-description"
        type="text"
        placeholder="Optional"
        value={newDescription}
        oninput={(event) => (newDescription = event.currentTarget.value)}
      />
    </label>
    <div class="field">
      <span class="tk-field-label">Color</span>
      {@render colorPicker(
        "create",
        newColor,
        (next) => (newColor = next),
        createCustom,
        () => (createCustom = !createCustom),
        autoColor,
      )}
    </div>
    {#if newName.trim().length > 0}
      <p class="chipline" data-testid="theme-chip-preview">
        Chip preview:
        <span
          class="chip-demo"
          style={isHexColor(createColor) ? `--c:${createColor}` : ""}
        >{newName}</span>
        {#if newColor.trim() === ""}<span class="dim">(auto color)</span>{/if}
      </p>
    {/if}
    {#if createError}
      <p class="error" data-testid="theme-create-error">{createError}</p>
    {/if}
    <button
      type="submit"
      class="tk-btn tk-btn-primary"
      data-testid="theme-create-submit"
      disabled={creating || newName.trim().length === 0 || preview.error !== null}
    >
      {creating ? "Creating…" : "Create"}
    </button>
  </form>
  </div>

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
        <h2>Edit {editing.slug}</h2>
        <p class="slugline">
          Slug
          <code class="slug" data-testid="theme-edit-slug" title="stable identity — references keep working across renames">
            {editing.slug}
          </code>
          <span class="dim">(read-only — stable identity, references keep working across renames)</span>
        </p>
        <label class="tk-field-label">
          Name
          <input
            data-testid="theme-edit-name"
            type="text"
            required
            value={editName}
            oninput={(event) => (editName = event.currentTarget.value)}
          />
        </label>
        <label class="tk-field-label">
          Description
          <input
            data-testid="theme-edit-description"
            type="text"
            value={editDescription}
            oninput={(event) => (editDescription = event.currentTarget.value)}
          />
        </label>
        <div class="field">
          <span class="tk-field-label">Color</span>
          {@render colorPicker(
            "edit",
            editColor,
            (next) => (editColor = next),
            editCustom,
            () => (editCustom = !editCustom),
            null,
          )}
        </div>
        {#if editError}
          <p class="error" data-testid="theme-edit-error">{editError}</p>
        {/if}
        <footer class="modalbar">
          <button type="button" class="tk-btn tk-btn-secondary" data-testid="theme-edit-cancel" onclick={closeEdit}>Cancel</button>
          <button type="submit" class="tk-btn tk-btn-primary" data-testid="theme-edit-save" disabled={savingEdit || editName.trim().length === 0}>
            {savingEdit ? "Saving…" : "Save"}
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
        <h2>Delete {deleting.slug}?</h2>
        {#if refused !== null}
          <div class="refused" data-testid="theme-delete-refused">
            <p class="error">The store refused: this theme is still referenced — remove references first or reassign via ticket edits.</p>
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
          <p class="dim" data-testid="theme-delete-checking">Checking references…</p>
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
          <p class="dim">Deletion will be refused until these are reassigned — the confirm below probes the store's guard.</p>
        {:else}
          <p data-testid="theme-delete-confirm-empty">No live tickets reference this theme.</p>
        {/if}
        {#if deleteError}
          <p class="error">{deleteError}</p>
        {/if}
        <footer class="modalbar">
          <button type="button" class="tk-btn tk-btn-secondary" data-testid="theme-delete-cancel" onclick={closeDelete}>Cancel</button>
          {#if refused === null}
            <button
              type="button"
              class="tk-btn tk-btn-danger"
              data-testid="theme-delete-confirm"
              disabled={deletingBusy}
              onclick={() => void submitDelete()}
            >
              {deletingBusy ? "Deleting…" : "Delete"}
            </button>
          {/if}
        </footer>
        </div>
      </AlertDialog.Content>
    </AlertDialog.Root>
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-page-title (tokens.css). */
  h1 {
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
    font-weight: 600;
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
    justify-content: flex-end;
    white-space: nowrap;
  }
  .actions-cell {
    width: 1%; /* shrink-to-fit: the identity column takes the slack */
  }
  /* TCK-0100: the table and the create form side by side on wide
     pages; stacked (form below) under 64rem. */
  .layout {
    align-items: start;
    display: grid;
    gap: var(--tk-space-5);
    grid-template-columns: minmax(0, 1fr);
  }
  .wide .layout {
    grid-template-columns: minmax(0, 1fr) 24rem;
  }
  .wide .create {
    position: sticky;
    top: var(--tk-space-4);
  }
  .tablecol {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    min-width: 0;
  }
  .tablecol table {
    width: 100%;
  }
  .assignline {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    margin: 0;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
  }
  .customline {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
  }
  .customline input[type="color"] {
    height: 1.75rem;
    padding: 2px;
    width: 2.5rem;
  }
  /* TCK-0101: row + modal actions are .tk-btn variants (tokens.css) —
     Delete and its confirm wear .tk-btn-danger. */
  .create {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    max-width: 32rem;
    padding: var(--tk-space-3);
  }
  .create label {
    display: flex;
    flex-direction: column;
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
  /* T3 (TCK-0036): preset ramp + honest chip preview */
  .swatches {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .swatch-btn {
    border: 1px solid var(--tk-border);
    border-radius: 50%;
    cursor: pointer;
    flex: none;
    height: 1.4rem;
    min-height: 0; /* the coarse-pointer floor would stretch the circle */
    padding: 0;
    width: 1.4rem;
  }
  .swatch-btn:hover {
    outline: 2px solid color-mix(in srgb, var(--tk-accent) 50%, transparent);
  }
  .swatch-btn.sel {
    outline: 2px solid var(--tk-accent);
    outline-offset: 1px;
  }
  /* Auto: the color it would pick, as a ring with an "A". */
  .swatch-btn.auto {
    background: var(--tk-surface);
    border: 2px solid var(--c);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    font-weight: 600;
    line-height: 1;
  }
  /* None: an empty circle with a slash. */
  .swatch-btn.none {
    background: linear-gradient(
      to top right,
      transparent calc(50% - 1px),
      var(--tk-text-muted) calc(50% - 1px),
      var(--tk-text-muted) calc(50% + 1px),
      transparent calc(50% + 1px)
    );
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
  .create button[type="submit"] {
    align-self: flex-start;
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
    font-weight: 600;
    margin: 0;
  }
  .modal label {
    display: flex;
    flex-direction: column;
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
