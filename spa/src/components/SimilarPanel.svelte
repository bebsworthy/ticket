<script lang="ts">
  // SimilarPanel (TCK-0060) — the detail sidebar's related-work list:
  // GET /api/tasks/<id>/similar through the shared query cache (keyed
  // projectKey(code, path), so the existing invalidation sweeps — task
  // events' `/api/tasks/<id>` prefix, local saves, SSE — refetch it for
  // free; no new invalidation wiring).
  //
  // Rows are engine-tagged by the server and NEVER visually mixed:
  // embeddings rows show the cosine score bar (+ the CLI's Shares markers,
  // served per-row since TCK-0060), FTS-fallback rows (every default
  // build) show the title snippet — bm25 has no cosine scale. A click
  // navigates palette-style (router.go to the ticket); the current ticket
  // is filtered out defensively (the server excludes it structurally).
  // TCK-0082: rows the host already links carry an `already <kind>` marker
  // and dim (the `links` prop), and the heading counts the rows.
  // TCK-0095: the snippet's `«…»` hits render as <mark> (SnippetText);
  // the row tooltip gets the marker-free plain text.
  // Empty → the TCK-0052 invitation idiom; a plain error → the panel is
  // not rendered at all; a 409 needs-attention (stale embeddings index —
  // the CLI's exit-2 shape) still renders its rows with a
  // `ticket index build` hint, because the rows themselves are payload.
  import { ConflictError } from "../api/envelope.ts";
  import { linkAdd } from "../api/links.ts";
  import { taskSimilar } from "../api/tasks.ts";
  import type { LinkIds, SimilarData, SimilarEmbeddingsRow, SimilarFtsRow } from "../api/types.ts";
  import { router } from "../lib/router.svelte.ts";
  import { snippetPlain } from "../lib/snippet.ts";
  import { projectKey, useQuery } from "../state/queries.svelte.ts";
  import { untrack } from "svelte";
  import SnippetText from "./SnippetText.svelte";

  let {
    code,
    id,
    title,
    links = null,
    onChanged = undefined,
  }: {
    code: string;
    id: string;
    title: string;
    links?: LinkIds | null;
    /** Host refresh hook (TCK-0084) — fired after a `+ related` add lands,
     * so the refetch flips the row into its marked state. */
    onChanged?: () => void;
  } = $props();

  // The key captures code + id ONCE (the shell remounts Detail per
  // navigation); under the ticket family's prefix it inherits every
  // task/comment/question invalidation sweep. `untrack` keeps the
  // deliberate once-capture explicit (Detail.svelte's idiom).
  const ticketId = untrack(() => id);
  const projectCode = untrack(() => code);
  const key = projectKey(projectCode, `/api/tasks/${ticketId}/similar`);
  const similar = useQuery<SimilarData>(key, () => taskSimilar(ticketId));

  $effect(() => {
    similar.mounted = true;
    return () => {
      similar.mounted = false;
    };
  });

  /** The displayable payload: the 200 data, or the rows riding a 409
   * needs-attention (stale index — committed answer, not a failure). */
  let conflict = $derived(
    similar.error instanceof ConflictError
      ? ((similar.error as ConflictError).data as unknown as SimilarData)
      : null,
  );
  let data = $derived(similar.data ?? conflict);

  /** The per-engine view rows: self excluded (defensively — the server
   * already does), narrowed so the template never mixes score scales.
   * TCK-0082: `linked` names the link kind that already holds the row
   * (discovery is worthless when every suggestion is already linked — the
   * row is marked, never hidden). */
  type SimilarView =
    | { id: string; title: string; kind: "embeddings"; score: number; shares: string; linked: string | null }
    | { id: string; title: string; kind: "fts"; snippet: string; linked: string | null };

  /** The first link kind holding the row — the marker wording follows the
   * list's own label. Cross-kind duplicates are legal (the store permits
   * the cycle-closing add), so first match in list order is the marker. */
  function linkedKind(rowId: string): string | null {
    if (!links) return null;
    if (links.blocks.includes(rowId)) return "blocks";
    if (links.blocked_by.includes(rowId)) return "blocked-by";
    if (links.related.includes(rowId)) return "related";
    return null;
  }

  let views = $derived.by(() => {
    const engine = data?.engine ?? "fts";
    return (data?.rows ?? [])
      .filter((row) => row.id !== ticketId)
      .map((row): SimilarView =>
        engine === "embeddings"
          ? {
              id: row.id,
              title: row.title,
              kind: "embeddings",
              score: (row as SimilarEmbeddingsRow).score,
              shares: (row as SimilarEmbeddingsRow).shares,
              linked: linkedKind(row.id),
            }
          : {
              id: row.id,
              title: row.title,
              kind: "fts",
              snippet: (row as SimilarFtsRow).snippet,
              linked: linkedKind(row.id),
            },
      );
  });

  /** The embeddings staleness hint: the 409's warning lines, or per-row
   * stale flags on a fresh 200 (rows can be stale while the window's
   * aggregate still scores). Never hides the panel. */
  let staleIndex = $derived(
    (data?.warnings?.length ?? 0) > 0 ||
      (data?.rows ?? []).some((row) => "stale" in row && row.stale),
  );

  function open(rowId: string): void {
    router.go(`/${projectCode}/t/${rowId}`);
  }

  // --- the `+ related` affordance (TCK-0084) -----------------------------------

  let linking = $state<string | null>(null); // the row id currently POSTing
  let error = $state<string | null>(null);

  /** One click closes the loop: the suggestion becomes a `related` link;
   * the host refresh flips the row into its marked state. */
  async function linkAsRelated(rowId: string): Promise<void> {
    if (linking !== null) return;
    linking = rowId;
    error = null;
    try {
      await linkAdd(ticketId, "related", rowId);
      onChanged?.();
    } catch (cause) {
      error = (cause as Error).message;
    } finally {
      linking = null;
    }
  }
</script>

{#if data}
  <div class="similar" data-testid="similar-panel">
    <!-- TCK-0082: the row count rides the heading (the relations h4 idiom).
         The space is an EXPRESSION — Svelte's whitespace collapsing eats a
         literal one at a block boundary, and the textContent pins want
         `similar N`. -->
    <h2>similar{#if views.length > 0}<span class="count">{" "}{views.length}</span>{/if}</h2>

    {#if error}
      <p class="error" data-testid="similar-error">{error}</p>
    {/if}

    {#if staleIndex}
      <p class="stale" data-testid="similar-stale">
        ⚠ index stale — run <code>ticket index build</code>
      </p>
    {/if}

    {#if views.length === 0}
      <div class="empty" data-testid="similar-empty">
        <p class="headline">nothing shares this ticket's title words</p>
        <p class="dim">
          from the CLI: <code>ticket search "{title}" --scope title</code>
        </p>
      </div>
    {:else}
      <ul>
        {#each views as row (row.id)}
          <li>
            <!-- TCK-0084: the wrapper exists so `+ related` can sit beside
                 the row — buttons never nest, and the row button keeps the
                 `similar-row` testid (it IS the navigation). -->
            <div class="rowwrap">
              <button
                type="button"
                class="row"
                class:fts={row.kind === "fts"}
                class:linked={row.linked !== null}
                data-testid="similar-row"
                data-id={row.id}
                data-engine={row.kind}
                data-linked={row.linked ?? undefined}
                title={row.kind === "embeddings"
                  ? `cosine ${row.score.toFixed(2)}${row.shares !== "-" ? ` · ${row.shares}` : ""}`
                  : snippetPlain(row.snippet)}
                onclick={() => open(row.id)}
              >
                <span class="id">{row.id}</span>
                <span class="title">{row.title}</span>
                {#if row.linked}
                  <span class="linked-mark" data-testid="similar-linked">already {row.linked}</span>
                {/if}
                {#if row.kind === "embeddings"}
                  <span
                    class="scorebar"
                    aria-hidden="true"
                    data-testid="similar-score"
                    style={`--score:${Math.round(Math.max(0, Math.min(1, row.score)) * 100)}%`}
                  >
                    <span class="fill"></span>
                  </span>
                  <!-- TCK-0084: the score rides VISIBLE beside the bar —
                       the bar alone reads as task progress. -->
                  <span class="scoretext" data-testid="similar-score-text">{row.score.toFixed(2)}</span>
                  {#if row.shares !== "-"}
                    <span class="extra">{row.shares}</span>
                  {/if}
                {:else}
                  <span class="extra"><SnippetText text={row.snippet} /></span>
                {/if}
              </button>
              {#if !row.linked}
                <button
                  type="button"
                  class="addbtn"
                  data-testid="similar-link"
                  data-id={row.id}
                  disabled={linking !== null}
                  title="link this ticket as related"
                  onclick={() => void linkAsRelated(row.id)}
                >
                  {linking === row.id ? "…" : "+ related"}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .similar {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
  }
  h2 {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    text-transform: lowercase;
  }
  .stale {
    color: var(--tk-status-doing);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .stale code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    align-items: baseline;
    background: none;
    border: 1px solid transparent;
    border-radius: var(--tk-radius);
    column-gap: var(--tk-space-2);
    cursor: pointer;
    display: flex;
    flex-wrap: wrap;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-1);
    row-gap: 0;
    text-align: left;
    width: 100%;
  }
  .row:hover {
    background: var(--tk-surface);
    border-color: var(--tk-border);
  }
  .row:hover .title {
    color: var(--tk-accent);
  }
  .id {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
  }
  .count {
    color: var(--tk-text-muted);
  }
  /* TCK-0082: a row the host already links dims and names its kind —
     the suggestion is marked, never hidden, and stays navigable. */
  .row.linked {
    opacity: 0.7;
  }
  .linked-mark {
    color: var(--tk-text-muted);
    font-style: italic;
  }
  /* TCK-0084: the row wrapper lets `+ related` sit beside the navigable
     row without nesting buttons. */
  .rowwrap {
    align-items: flex-start;
    display: flex;
    gap: var(--tk-space-1);
    width: 100%;
  }
  .rowwrap .row {
    flex: 1 1 auto;
    /* min-width: 0 — the automatic minimum would otherwise size the row
       to its full nowrap title and push `+ related` out of the sidebar. */
    min-width: 0;
    width: auto;
  }
  .addbtn {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    flex: 0 0 auto;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .addbtn:hover:not(:disabled) {
    border-color: var(--tk-accent);
    color: var(--tk-accent);
  }
  .addbtn:disabled {
    cursor: default;
    opacity: 0.55;
  }
  .scoretext {
    align-self: center;
    color: var(--tk-text-muted);
    flex: 0 0 auto;
    font-family: var(--tk-font-mono);
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .title {
    color: var(--tk-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The cosine bar (embeddings rows only) — a fixed-width track the fill
     scales by --score; FTS rows carry the snippet instead, never a bar. */
  .scorebar {
    align-self: center;
    background: color-mix(in srgb, var(--tk-border) 55%, transparent);
    border-radius: var(--tk-radius);
    flex: 0 0 4rem;
    height: 6px;
    overflow: hidden;
  }
  .scorebar .fill {
    background: var(--tk-accent);
    display: block;
    height: 100%;
    width: var(--score);
  }
  .extra {
    color: var(--tk-text-muted);
    flex-basis: 100%;
    font-size: var(--tk-font-size-sm);
    overflow-wrap: anywhere;
    white-space: normal;
  }
  .empty {
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
    text-align: center;
  }
  .empty .headline {
    color: var(--tk-text);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .empty .dim {
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .empty code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
</style>
