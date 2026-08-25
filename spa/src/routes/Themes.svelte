<script lang="ts">
  // Themes route (/:code) — GET /api/themes rendered as the registry table
  // (slug, name, description, color swatch, referrer count).
  import { themesList } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import type { ThemeRow } from "../api/types.ts";
  import ThemeChip from "../components/ThemeChip.svelte";

  let { code }: { code: string } = $props();

  const themes = useQuery<ThemeRow[]>("/api/themes", themesList);

  $effect(() => {
    themes.mounted = true;
    return () => {
      themes.mounted = false;
    };
  });
</script>

<section class="themes" data-testid="themes">
  <h1>{code} themes</h1>
  {#if themes.error}
    <p class="error" data-testid="themes-error">{(themes.error as Error).message}</p>
  {:else if themes.loading && !themes.data}
    <p data-testid="themes-loading">loading…</p>
  {:else}
    <table data-testid="themes-table">
      <thead>
        <tr><th>theme</th><th>name</th><th>description</th><th>tickets</th></tr>
      </thead>
      <tbody>
        {#each themes.data ?? [] as theme (theme.slug)}
          <tr data-testid="themes-row">
            <td><ThemeChip slug={theme.slug} color={theme.color} /></td>
            <td>{theme.name}</td>
            <td>{theme.description ?? ""}</td>
            <td>{theme.tickets ?? "—"}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
    margin: 0 0 var(--tk-space-4);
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
  .error {
    color: var(--tk-danger);
  }
</style>
