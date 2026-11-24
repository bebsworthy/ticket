<script lang="ts">
  // Why similar rows are not (all) ranked by meaning, and the one click
  // that changes it (TCK-1qaa): under the palette's list and in the
  // similar panel. The server downloads nothing until that click.
  import { onDestroy, untrack } from "svelte";
  import { indexBuild, indexState, type IndexState } from "../api/similarity.ts";
  import type { SimilarReason } from "../api/types.ts";

  let {
    reason,
    onReady,
    onPress = undefined,
  }: {
    /** "stale": ranked by meaning, from an index that is behind. */
    reason: SimilarReason | "stale";
    /** What was missing is there: ask again. */
    onReady: () => void;
    /** The button was pressed (it goes away). */
    onPress?: () => void;
  } = $props();

  const POLL_MS = 1500;
  /** While nothing is running: the server's own indexing comes soon. */
  const IDLE_POLL_MS = 3000;

  let index = $state<IndexState | null>(null);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let asked = 0; // only the last request's answer lands
  let worked = false; // a build was seen running
  let told = false;

  let job = $derived(index?.job ?? null);
  let active = $derived(job !== null && ["queued", "downloading", "indexing"].includes(job.state));
  let stale = $derived(index?.tickets?.stale ?? 0);

  function land(next: IndexState): void {
    index = next;
    error = null;
    const behind = next.tickets?.stale ?? 0;
    const pending = active || (next.automatic && next.model?.present === true && behind > 0);
    worked ||= active;
    if (pending) {
      timer = setTimeout(poll, active ? POLL_MS : IDLE_POLL_MS);
      return;
    }
    // A model that is there and does not load looks ready; only a build
    // says otherwise.
    const ready =
      next.model?.present === true &&
      behind === 0 &&
      next.job?.state === "idle" &&
      (worked || reason !== "engine_failed");
    if (ready && !told) {
      told = true;
      onReady();
    }
  }

  async function ask(request: () => Promise<IndexState>, failed: (cause: Error) => void): Promise<void> {
    if (timer) clearTimeout(timer);
    timer = null;
    const mine = ++asked;
    try {
      const next = await request();
      if (mine === asked) land(next);
    } catch (cause) {
      if (mine === asked) failed(cause as Error);
    }
  }

  function poll(): void {
    // Offline: try again later.
    void ask(indexState, () => (timer = setTimeout(poll, IDLE_POLL_MS)));
  }

  function build(): void {
    told = false;
    worked = true;
    onPress?.();
    void ask(indexBuild, (cause) => (error = cause.message));
  }

  $effect(() => {
    const known = reason;
    untrack(() => {
      told = false;
      if (known !== "not_compiled" && known !== "busy") poll();
    });
  });
  onDestroy(() => {
    asked += 1;
    if (timer) clearTimeout(timer);
  });

  const percent = (done: number, total: number): number =>
    total > 0 ? Math.min(100, Math.round((done / total) * 100)) : 0;

  let size = $derived(Math.round((index?.model?.size ?? 0) / 1_000_000));

  /** What is wrong, in one line; null once nothing is. */
  let line = $derived.by((): string | null => {
    if (reason === "not_compiled" || index?.available === false) {
      return "Matching words only: this build has no similarity engine.";
    }
    if (reason === "busy") return "Too many searches at once: matching words.";
    if (index === null) return null;
    if (job?.state === "failed") return `Similarity is not ready: ${job.error ?? "the build failed"}`;
    if (!index.model?.present) return "Matching words only: the similarity model is not downloaded.";
    if (reason === "engine_failed") return "Matching words only: the similarity model does not load.";
    if (stale === 0) return null;
    const count = `${stale} ${stale === 1 ? "ticket is" : "tickets are"} not in the similarity index yet.`;
    return reason === "index_missing" ? `Matching words only: ${count}` : count;
  });

  let action = $derived.by((): string | null => {
    if (!index?.available) return null;
    if (job?.state === "failed") return "Try again";
    if (!index.model?.present) return `Enable similarity (${size} MB download)`;
    return reason === "engine_failed" ? "Repair" : "Index now";
  });

  let progress = $derived.by((): string => {
    if (job?.state === "downloading") {
      return `Downloading the similarity model… ${percent(job.done, job.total)}%`;
    }
    if (job?.state === "indexing" && job.total > 0) return `Indexing tickets… ${job.done} of ${job.total}`;
    return job?.state === "queued" ? "Waiting to start…" : "Preparing…";
  });
</script>

{#if active && job}
  <div class="notice" data-testid="similarity-notice" data-state={job.state}>
    <span role="status">{progress}</span>
    <progress max="100" value={job.total > 0 ? percent(job.done, job.total) : undefined}></progress>
  </div>
{:else if line}
  <div class="notice" data-testid="similarity-notice" data-state={job?.state ?? "idle"}>
    <span class:failed={job?.state === "failed"}>{line}</span>
    {#if action}
      <button
        type="button"
        class="tk-btn tk-btn-secondary tk-btn-sm"
        data-testid="similarity-enable"
        onclick={build}
      >
        {action}
      </button>
    {/if}
    {#if error}<span class="failed" data-testid="similarity-error">{error}</span>{/if}
  </div>
{/if}

<style>
  .notice {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1) var(--tk-space-2);
  }
  .notice span {
    overflow-wrap: anywhere;
  }
  .failed {
    color: var(--tk-danger);
  }
  progress {
    accent-color: var(--tk-accent);
    flex: 1 1 6rem;
    height: 6px;
    min-width: 4rem;
  }
</style>
