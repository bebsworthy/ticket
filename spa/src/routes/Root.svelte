<script lang="ts">
  // Root route (/) — no project in the URL: read the project the server
  // booted in (GET /api/health `served`) and redirect to its board, so
  // every later API call names it in the path (TCK-nmah: the API itself
  // has no default project). A server started outside any project serves
  // none (`served: null`, TCK-ej25): no redirect, this page IS the answer.
  // Q2 (TCK-0036): when a human lands here the picker is a welcome panel —
  // project cards with their open-ticket counts (TCK-590a), the init hint for new ones. A failed health
  // check falls back to this listing too, and so does the header's mark
  // (TCK-r08t): whoever asked for the picker gets it, boot project or not.
  import { health, projectsList } from "../api/registry.ts";
  import { useQuery } from "../state/queries.svelte.ts";
  import { router } from "../lib/router.svelte.ts";
  import AllQuestionsLine from "../components/AllQuestionsLine.svelte";
  import TicketMark from "../components/TicketMark.svelte";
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

  const asked = router.pickerAskedFor(); // per visit: the route remounts

  // Redirect once the primary resolves, when there is one (replace, not
  // push — "/" is not a state the user should be able to go "back" into
  // mid-redirect).
  $effect(() => {
    if (!asked && status.data?.served) router.replace(`/${status.data.served}`);
  });

  function go(code: string): void {
    router.go(`/${code}`);
  }
</script>

<section class="root" data-testid="root">
  <h1 class="tk-page-title"><TicketMark size={26} />ticket</h1>
  <p class="tagline" data-testid="root-tagline">Pick a project</p>
  {#if status.data?.served}
    {@const served = (projects.data ?? []).find((row) => row.shortcode === status.data?.served)}
    <p class="primary-note" data-testid="root-primary">
      Serving <strong>{status.data.served}</strong>{#if served && served.open_tickets !== null}{" "}· {served.open_tickets} open{/if}
    </p>
  {:else if status.error}
    <p class="error" data-testid="root-error">{(status.error as Error).message}</p>
  {/if}
  {#if asked || status.error || (status.data && !status.data.served)}
    <AllQuestionsLine />
  {/if}
  <ul data-testid="project-list">
    {#each projects.data ?? [] as project (project.shortcode)}
      <li>
        <button type="button" data-testid="project-card" onclick={() => go(project.shortcode)}>
          <span class="code mono">{project.shortcode}</span>
          <span class="meta">
            {project.open_tickets === null ? "(unavailable)" : `${project.open_tickets} open`}
          </span>
        </button>
      </li>
    {/each}
  </ul>
  {#if projects.error}
    <!-- An unreadable registry is not an empty one (TCK-ej25). -->
    <p class="error" data-testid="projects-error">{(projects.error as Error).message}</p>
  {:else if (projects.data ?? []).length === 0 && !projects.loading}
    <p class="hint">
      None yet — create one with
      <code>ticket init CODE --path ./your-repo</code>
    </p>
  {/if}
</section>

<style>
  /* TCK-0101: type from .tk-page-title; "ticket" is the product's
     lowercase wordmark (authored that way — no text-transform). */
  h1 {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
    letter-spacing: 0.02em;
    margin: var(--tk-space-4) 0 0;
  }
  .tagline,
  .hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-1) 0 0;
  }
  .hint code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .primary-note {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
    list-style: none;
    margin: var(--tk-space-5) 0 0;
    padding: 0;
  }
  button {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    cursor: pointer;
    display: flex;
    flex-direction: column;
    font: inherit;
    gap: var(--tk-space-1);
    min-width: 12rem;
    padding: var(--tk-space-3) var(--tk-space-4);
    text-align: left;
  }
  button:hover {
    border-color: var(--tk-accent);
  }
  .code {
    color: var(--tk-text);
    font-size: var(--tk-font-size-lg);
    font-weight: 600;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
  }
  .error {
    color: var(--tk-danger);
  }
</style>
