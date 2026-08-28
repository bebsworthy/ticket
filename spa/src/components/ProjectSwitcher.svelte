<script lang="ts">
  // ProjectSwitcher — the registry listing (GET /api/projects) as a select;
  // switching navigates to the project's board (/:code). Loads once on
  // mount; the current selection follows the active route.
  import { projectsList } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import type { ProjectRow } from "../api/types.ts";

  let { code }: { code: string } = $props();

  // Registry-wide (not project-scoped — see the GATE-3 projectKey note in
  // state/queries.svelte.ts).
  const projects = useQuery<ProjectRow[]>("/api/projects", projectsList);

  $effect(() => {
    projects.mounted = true;
    return () => {
      projects.mounted = false;
    };
  });

  function change(event: Event): void {
    const value = (event.currentTarget as HTMLSelectElement).value;
    if (value) router.go(`/${value}`);
  }
</script>

<label class="switcher">
  <span class="label">project</span>
  <select data-testid="project-switcher" value={code} onchange={change}>
    {#if projects.loading && !projects.data}
      <option value={code}>{code}</option>
    {/if}
    {#each projects.data ?? [] as project (project.shortcode)}
      <option value={project.shortcode}>
        {project.shortcode}{project.tickets === null ? " (unavailable)" : ` · ${project.tickets}`}
      </option>
    {/each}
  </select>
</label>

<style>
  .switcher {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
  }
  select {
    /* TCK-0043: no background meant a light UA-default island in dark
       mode; the text color itself comes from the base-layer inherit. */
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    padding: 2px var(--tk-space-2);
  }
</style>
