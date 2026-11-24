<script lang="ts">
  // ProjectSwitcher — the registry listing (GET /api/projects) as a select;
  // switching keeps the page you are on (TCK-jg75). Loads once on mount; the current selection follows the active route.
  //
  // TCK-0100: the route's project is ALWAYS an option — a server can serve
  // a project that isn't in the registry (an unregistered root, or a
  // registry that moved), and a <select> whose value matches no option
  // renders blank. The visible "Project" label is gone (the select names
  // itself); the accessible name stays. TCK-st5d: `All questions` (every
  // project's inbox, `/q`) is the last option, and the current one there
  // (`code` null). TCK-590a: the count beside a project is its open tickets.
  import { projectsList } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import { projectPath } from "../lib/ticketViews.svelte.ts";
  import type { ProjectRow } from "../api/types.ts";

  let { code }: { code: string | null } = $props();

  /** The `/q` route's segment; never a shortcode (those have two characters
   * or more). */
  const ALL_QUESTIONS = "q";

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
  const rows = $derived(Array.isArray(projects.data) ? projects.data : []);
  const listed = $derived(rows.some((project) => project.shortcode === code));

  function change(event: Event): void {
    const value = (event.currentTarget as HTMLSelectElement).value;
    if (value) router.go(value === ALL_QUESTIONS ? "/q" : projectPath(value));
  }
</script>

<label class="switcher">
  <span class="sr" data-testid="project-switcher-label">Project</span>
  <select data-testid="project-switcher" value={code ?? ALL_QUESTIONS} onchange={change} title="Switch project">
    {#if code !== null && !listed}
      <!-- Loading, or served-but-unregistered: the current project still
           shows (TCK-0100). -->
      <option value={code} data-testid="project-switcher-current">{code}</option>
    {/if}
    {#each rows as project (project.shortcode)}
      <option value={project.shortcode}>
        {project.shortcode}{project.open_tickets === null ? " (unavailable)" : ` · ${project.open_tickets}`}
      </option>
    {/each}
    <option value={ALL_QUESTIONS}>All questions</option>
  </select>
</label>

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
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
  }
  select {
    /* TCK-0043: no background meant a light UA-default island in dark
       mode; the text color itself comes from the base-layer inherit. */
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    padding: 2px var(--tk-select-pad-end) 2px var(--tk-space-2);
  }
</style>
