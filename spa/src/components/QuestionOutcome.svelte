<script lang="ts">
  // QuestionOutcome (TCK-y72z) — what an answered or resolved question was
  // decided as, one block under the question: the approved option(s)
  // ("✓ Option 2 · <title>"), or the free answer quoted, or both (the
  // answer then reads as a note on the choice), then a meta line
  // "answered <age> · by <actor>" dated from the server's derived
  // `decided` (`decisionDate`), never from the ask. The inbox card, the
  // ticket's Questions tab and the question page all render this; an
  // outcome of kind "none" renders nothing. TCK-t8a2: `waiting` (the
  // inbox's Waiting on agent rows) reads "answered <local date> · waiting
  // <age>" instead — how long the agent has had it. TCK-czk2: the answer is
  // markdown, kept in the line (AnswerText).
  import type { AssetRow, QuestionView } from "../api/types.ts";
  import { absoluteStamp, ageAgo, ageOf, decisionDate, localDate, outcomeOf } from "../lib/questions.ts";
  import ActorLabel from "./ActorLabel.svelte";
  import AnswerText from "./AnswerText.svelte";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import MarkdownView from "./MarkdownView.svelte";

  let {
    view,
    assetUrls,
    assets,
    onOpenAsset,
    refs,
    compact = false,
    waiting = false,
  }: {
    view: QuestionView;
    assetUrls?: Map<string, string>;
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    refs?: TicketRefs;
    /** The dense form (the ticket tab's collapsed card). */
    compact?: boolean;
    /** The Waiting on agent form of the meta line. */
    waiting?: boolean;
  } = $props();

  const outcome = $derived(outcomeOf(view));
  const date = $derived(decisionDate(view));
  const verb = $derived(view.status === "resolved" ? "resolved" : "answered");
</script>

{#if outcome.kind !== "none"}
  <div class="outcome" class:compact data-testid="q-outcome" data-kind={outcome.kind}>
    {#if outcome.approved.length > 0}
      <p class="choice">
        {#each outcome.approved as option, index (option.n)}
          {#if index > 0}<span class="sep" aria-hidden="true"> + </span>{/if}
          <span class="option" data-testid="q-outcome-option" data-n={option.n}>
            <span class="tick" aria-hidden="true">✓</span>
            Option {option.n} · <MarkdownView source={option.text} inline {assetUrls} {assets} {onOpenAsset} {refs} />
          </span>
        {/each}
      </p>
      {#if outcome.answer !== null}
        <div class="note" data-testid="q-outcome-note">
          <span class="label">note:</span> <AnswerText source={outcome.answer} inline {assetUrls} {assets} {onOpenAsset} {refs} />
        </div>
      {/if}
    {:else if outcome.answer !== null}
      <div class="free">
        <AnswerText
          source={outcome.answer}
          inline
          quoted
          {assetUrls}
          {assets}
          {onOpenAsset}
          {refs}
          testid="q-outcome-answer"
        />
        <span class="label">free-text answer</span>
      </div>
    {/if}
    <p class="meta" data-testid="q-outcome-meta">
      {verb}
      {#if date && waiting}
        <span title={absoluteStamp(date)} data-testid="q-outcome-date">{localDate(date)}</span>
        <span data-testid="q-outcome-waiting">· waiting {ageOf(date)}</span>
      {:else if date}<span title={absoluteStamp(date)} data-testid="q-outcome-date">{ageAgo(date)}</span>{/if}
      {#if view.answered_by}<span class="by">· by <ActorLabel actor={view.answered_by} /></span>{/if}
    </p>
  </div>
{/if}

<style>
  .outcome {
    border-left: 3px solid var(--tk-status-done);
    margin: var(--tk-space-2) 0 0;
    min-width: 0;
    padding-left: var(--tk-space-2);
  }
  .outcome p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .choice,
  .free {
    font-size: var(--tk-font-size);
  }
  .compact .choice,
  .compact .free {
    font-size: var(--tk-font-size-sm);
  }
  .tick {
    color: var(--tk-status-done);
    font-weight: 600;
  }
  .note {
    font-size: var(--tk-font-size-sm);
  }
  .label,
  .sep {
    color: var(--tk-text-muted);
  }
  .free .label {
    font-size: var(--tk-font-size-xs);
    margin-left: var(--tk-space-1);
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin-top: var(--tk-space-1);
  }
</style>
