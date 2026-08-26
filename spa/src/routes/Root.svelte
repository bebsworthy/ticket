<script lang="ts">
  // Root route (/) — no project in the URL: resolve the server's primary
  // via GET /api/health and redirect to its board (deep-linkable state
  // lives under /:code/...). A failed health check falls back to the
  // switcher listing (a user can still pick a project).
  import { health, projectsList } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import type { HealthData, ProjectRow } from "../api/types.ts";

  // Registry/server-wide queries (NOT project-scoped — deliberately
  // un-keyed by project; the GATE-3 scoping covers per-project rows only).
  const status = useQuery<HealthData>("/api/health", health);
  const projects = useQuery<ProjectRow[]>("/api/projects", projectsList);

  $effect(() => {
    status.mounted = true;
    projects.mounted = true;
    return () => {
      status.mounted = false;
      projects.mounted = false;
    };
  });

  // Redirect once the primary resolves (replace, not push — "/" is not a
  // state the user should be able to go "back" into mid-redirect).
  $effect(() => {
    if (status.data?.project) router.replace(`/${status.data.project}`);
  });

  function go(code: string): void {
    router.go(`/${code}`);
  }
</script>

<section class="root" data-testid="root">
  <h1>ticket</h1>
  {#if status.data}
    <p data-testid="root-primary">
      serving <strong>{status.data.project}</strong> · {status.data.tickets} tickets ·{" "}
      {status.data.themes} themes
    </p>
  {:else if status.error}
    <p class="error" data-testid="root-error">{(status.error as Error).message}</p>
  {/if}
  <ul>
    {#each projects.data ?? [] as project (project.shortcode)}
      <li>
        <button type="button" onclick={() => go(project.shortcode)}>
          {project.shortcode}
          {project.tickets === null ? "(unavailable)" : `· ${project.tickets} tickets`}
        </button>
      </li>
    {/each}
  </ul>
</section>

<style>
  h1 {
    font-size: var(--tk-font-size-lg);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: var(--tk-space-4) 0 0;
    padding: 0;
  }
  button {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    font: inherit;
    padding: var(--tk-space-2) var(--tk-space-3);
    text-align: left;
  }
  button:hover {
    border-color: var(--tk-accent);
  }
  .error {
    color: var(--tk-danger);
  }
</style>
