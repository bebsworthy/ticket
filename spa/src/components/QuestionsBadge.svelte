<script lang="ts">
  // The nav's To decide badge query (TCK-t8a2: open questions not flagged
  // for clarification — the inbox's first tab), isolated so it can be
  // KEYED BY PROJECT (GATE-3 hardening): App mounts once per page load, but the badge's
  // data is project-scoped — wrapping this component in `{#key code}`
  // gives every project its own cache entry (projectKey) and its own
  // mount tracking, so a warm switch fetches the fresh project's count
  // instead of rendering the prior project's cached rows.
  import { untrack } from "svelte";
  import { useQuery, trackMounted, projectKey } from "../state/queries.svelte.ts";
  import { questionsInbox } from "../api/questions.ts";
  import { toDecideCount } from "../lib/questions.ts";
  import type { QuestionInboxData } from "../api/types.ts";

  let { code }: { code: string } = $props();

  // Captured ONCE (App remounts the badge per project via `{#key code}`
  // — same pattern as Board/Detail; `untrack` keeps it explicit and the
  // state_referenced_locally warning honest).
  const projectCode = untrack(() => code);

  // Same key family as the inbox route (the /api/questions prefix), so
  // question SSE events refresh the badge live.
  const open = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open"),
    () => questionsInbox(projectCode, ["open"]),
  );

  $effect(() => {
    trackMounted(open, true);
    return () => trackMounted(open, false);
  });

  const count = $derived(toDecideCount(open.data?.rows ?? []));
</script>

<!-- TCK-0100: just the number — the tab already says "Questions" (the
     old "Questions Q 2" said it twice); the tooltip spells it out. -->
{#if count > 0}
  <span class="badge" data-testid="nav-questions-badge" title={`${count} question${count === 1 ? "" : "s"} to decide`}>{count}</span>
{/if}

<style>
  .badge {
    background: color-mix(in srgb, var(--tk-status-doing) 18%, transparent);
    border: 1px solid var(--tk-status-doing);
    border-radius: 999px;
    color: var(--tk-status-doing-ink);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    line-height: 1.5;
    margin-left: var(--tk-space-1);
    min-width: 1.5em;
    padding: 0 var(--tk-space-1);
    text-align: center;
  }
</style>
