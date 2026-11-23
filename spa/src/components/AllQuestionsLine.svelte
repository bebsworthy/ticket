<script lang="ts">
  // The picker's way into the cross-project inbox (TCK-st5d): `N to decide
  // across all projects`, nothing while there is none or it can't be read.
  import { untrack } from "svelte";
  import { allQuestions } from "../api/questions.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { invalidate, trackMounted, useQuery } from "../state/queries.svelte.ts";
  import type { GlobalInboxData } from "../api/types.ts";

  const KEY = "/api/questions?status=open";
  // No feed runs on the picker: start from a fresh count, never a cached one.
  untrack(() => void invalidate(KEY, true));
  const open = useQuery<GlobalInboxData>(KEY, () => allQuestions(["open"]));

  $effect(() => {
    trackMounted(open, true);
    return () => trackMounted(open, false);
  });

  // Defensive over the cache (a mocked server can answer anything).
  const projects = $derived(Array.isArray(open.data?.projects) ? open.data.projects : []);
  const count = $derived(projects.reduce((sum, project) => sum + (project.to_decide ?? 0), 0));

  function follow(event: MouseEvent): void {
    if (!isPlainClick(event)) return;
    event.preventDefault();
    router.go("/q");
  }
</script>

{#if count > 0 && !open.error}
  <p class="line">
    <a href="/q" data-testid="root-all-questions" onclick={follow}>{count} to decide across all projects</a>
  </p>
{/if}

<style>
  .line {
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-3) 0 0;
  }
  a {
    color: var(--tk-accent);
    text-decoration: none;
  }
  a:hover {
    text-decoration: underline;
  }
</style>
