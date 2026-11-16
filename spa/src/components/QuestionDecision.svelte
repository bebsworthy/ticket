<script lang="ts">
  // QuestionDecision (TCK-7v8m) — ONE question as a short design doc, top
  // to bottom, with the decision inline (the layout agreed 2026-11-14):
  // the question line, its Context (free markdown, any length), each
  // option as a full-width section (badges, the option's own markdown
  // body rendered as written, its own Approve at the end), and "None of
  // these, or not sure" (free answer, Need more context). The full page,
  // the inbox's expanded card and the detail panel all render this; the
  // page owns the header, the callers own answer/resolve/reopen blocks.
  //
  // Single choice: Approve on another option switches (TCK-6cbv), an
  // approved option offers Undo. Multiple choice: each option toggles
  // (Approve adds, Remove withdraws) and "Done → next" moves on.
  import type { QuestionView } from "../api/types.ts";
  import type { QuestionActions } from "../lib/questions.ts";
  import { isApprovable, isUndoable, shouldConfirmAnswerOverwrite } from "../lib/questions.ts";
  import { clearQuestionDraft, questionDrafts } from "../lib/questionDrafts.svelte.ts";
  import MarkdownView from "./MarkdownView.svelte";

  let {
    view,
    assetUrls,
    actions,
    pick = null,
    headingLevel = 2,
    disabled = false,
    compact = false,
  }: {
    view: QuestionView;
    assetUrls?: Map<string, string>;
    /** Absent: read-only (a resolved question, a deleted ticket). */
    actions?: QuestionActions;
    /** The keyboard pick (0-based) — tinted, with the Enter hint. */
    pick?: number | null;
    /** The question line's heading level; sections sit one below. */
    headingLevel?: number;
    /** The caller's own lock (an in-flight resolve, …). */
    disabled?: boolean;
    /** The dense form (inbox card, detail panel). */
    compact?: boolean;
  } = $props();

  const qTag = $derived(`h${Math.min(6, Math.max(1, headingLevel))}`);
  const sTag = $derived(`h${Math.min(6, Math.max(1, headingLevel + 1))}`);
  const live = $derived(actions !== undefined && view.status !== "resolved");
  const anyApproved = $derived(view.suggestions.some((suggestion) => suggestion.approved));
  const canClarify = $derived(
    live && actions?.clarify !== undefined && "clarify" in view && view.status === "open",
  );
  const draft = $derived(questionDrafts[view.id] ?? view.answer?.text ?? "");

  let busy = $state(false);
  /** The last failed write: which section sent it, and the message. */
  let failure = $state<{ at: number | "none"; message: string } | null>(null);
  const locked = $derived(busy || disabled);

  async function run(at: number | "none", write: () => Promise<unknown>): Promise<boolean> {
    if (locked) return false;
    busy = true;
    failure = null;
    try {
      await write();
      return true;
    } catch (cause) {
      failure = { at, message: (cause as Error).message };
      return false;
    } finally {
      busy = false;
    }
  }

  async function sendAnswer(): Promise<void> {
    if (!actions || locked) return;
    const text = draft;
    if (text.trim().length === 0) {
      failure = { at: "none", message: "empty answer text — write the answer first" };
      return;
    }
    if (shouldConfirmAnswerOverwrite(view.answer?.text ?? null, text)) {
      const overwrite = confirm(
        `Question ${view.id} already has an answer — overwrite it? (v1 keeps a single answer slot; the previous text is lost)`,
      );
      if (!overwrite) return;
    }
    if (await run("none", () => actions.answer(text))) clearQuestionDraft(view.id);
  }

  async function askClarify(): Promise<void> {
    const clarify = actions?.clarify;
    if (!clarify) return;
    const note = (questionDrafts[view.id] ?? "").trim();
    if (await run("none", () => clarify(note))) clearQuestionDraft(view.id);
  }
</script>

<div class="decision" class:compact data-testid="question-decision" data-qid={view.id}>
  <svelte:element this={qTag} class="qline" data-testid="q-question">
    <MarkdownView source={view.question} inline {assetUrls} />
  </svelte:element>
  {#if view.multiple}
    <p class="hint" data-testid="q-multiple">Multiple choice — pick any</p>
  {/if}

  {#if view.context}
    <div class="context" data-testid="q-context">
      <svelte:element this={sTag} class="shead">Context</svelte:element>
      <MarkdownView source={view.context} {assetUrls} />
    </div>
  {/if}

  {#each view.suggestions as suggestion, index (index)}
    {@const n = index + 1}
    {@const picked = pick === index}
    <section
      class="option"
      class:approved={suggestion.approved}
      class:picked
      data-testid="q-option"
      data-idx={index}
      data-approved={suggestion.approved ? "true" : undefined}
      data-picked={picked ? "true" : undefined}
    >
      <svelte:element this={sTag} class="shead">
        <span class="otitle" data-testid="q-option-title">Option {n} · <MarkdownView source={suggestion.text} inline {assetUrls} /></span>
        {#if suggestion.recommended}
          <span class="badge rec" data-testid="q-badge-recommended">recommended</span>
        {/if}
        {#if view.default === n}
          <span class="badge def" data-testid="q-badge-default">default if unanswered</span>
        {/if}
      </svelte:element>
      {#if suggestion.detail}
        <div class="detail" data-testid="q-option-detail"><MarkdownView source={suggestion.detail} {assetUrls} /></div>
      {/if}
      <div class="row">
        {#if suggestion.approved}
          <span class="tag" data-testid="q-option-approved">✓ approved</span>
          {#if actions?.unapprove && isUndoable(view, index)}
            {@const unapprove = actions.unapprove}
            <button
              type="button"
              class="tk-btn tk-btn-secondary tk-btn-sm"
              data-testid="q-option-undo"
              data-idx={index}
              aria-label={view.multiple ? `Remove option ${n}` : `Undo approval of option ${n}`}
              disabled={locked}
              onclick={() => void run(index, () => unapprove(n))}
            >
              {view.multiple ? "Remove" : "Undo"}
            </button>
          {/if}
        {:else if actions && isApprovable(view, index)}
          {@const approve = actions.approve}
          <button
            type="button"
            class="tk-btn tk-btn-secondary"
            data-testid="q-option-approve"
            data-idx={index}
            disabled={locked}
            onclick={() => void run(index, () => approve(n))}
          >
            <span aria-hidden="true">✓</span> Approve option {n}
          </button>
        {/if}
        {#if picked && live}
          <span class="pickhint" data-testid="q-pick-hint">
            ↵ to {suggestion.approved ? "remove" : "approve"} · esc to cancel
          </span>
        {/if}
      </div>
      {#if failure && failure.at === index}
        <p class="error" data-testid="q-error">{failure.message}</p>
      {/if}
    </section>
  {/each}

  {#if live && actions}
    <section class="option none" data-testid="q-none">
      <svelte:element this={sTag} class="shead">None of these, or not sure</svelte:element>
      {#if view.clarify}
        <p class="flagged" data-testid="q-clarify-note">
          Waiting on the agent — you asked for more context{view.clarify.note ? `: ${view.clarify.note}` : ""}
          {#if actions.unclarify}
            {@const unclarify = actions.unclarify}
            <button
              type="button"
              class="tk-btn tk-btn-ghost tk-btn-sm"
              data-testid="q-unclarify"
              disabled={locked}
              onclick={() => void run("none", unclarify)}>Withdraw</button
            >
          {/if}
        </p>
      {/if}
      <textarea
        rows={compact ? 2 : 3}
        placeholder="Answer in your own words, or say what's missing"
        aria-label="Your answer, or what is missing"
        data-testid="q-answer-text"
        value={draft}
        oninput={(event) => (questionDrafts[view.id] = event.currentTarget.value)}
      ></textarea>
      <div class="row">
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          data-testid="q-answer-send"
          disabled={locked}
          onclick={() => void sendAnswer()}>Send answer</button
        >
        {#if canClarify && !view.clarify}
          <button
            type="button"
            class="tk-btn tk-btn-secondary"
            data-testid="q-clarify"
            disabled={locked}
            onclick={() => void askClarify()}>Need more context</button
          >
        {/if}
        {#if view.multiple && anyApproved && actions.done}
          {@const done = actions.done}
          <button type="button" class="tk-btn tk-btn-primary done" data-testid="q-done" disabled={locked} onclick={() => done()}
            >Done → next</button
          >
        {/if}
      </div>
      {#if failure && failure.at === "none"}
        <p class="error" data-testid="q-error">{failure.message}</p>
      {/if}
    </section>
  {/if}
</div>

<style>
  .decision {
    min-width: 0;
  }
  .qline {
    font-size: var(--tk-font-size-xl);
    font-weight: 500;
    line-height: 1.35;
    margin: var(--tk-space-2) 0 var(--tk-space-1);
    overflow-wrap: anywhere;
  }
  .compact .qline {
    font-size: var(--tk-font-size);
    font-weight: 600;
    margin: 0 0 var(--tk-space-1);
  }
  .shead {
    font-size: var(--tk-font-size-lg);
    font-weight: 500;
    line-height: 1.4;
    margin: var(--tk-space-4) 0 var(--tk-space-1);
    overflow-wrap: anywhere;
  }
  .compact .shead {
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
    margin: var(--tk-space-2) 0 var(--tk-space-1);
  }
  .option {
    border-top: 1px solid var(--tk-border);
    margin-top: var(--tk-space-4);
    padding-top: var(--tk-space-3);
  }
  .option .shead {
    margin-top: 0;
  }
  .compact .option {
    margin-top: var(--tk-space-2);
    padding-top: var(--tk-space-2);
  }
  .option.approved .otitle {
    color: var(--tk-status-done);
  }
  .option.picked {
    background: color-mix(in srgb, var(--tk-accent) 8%, transparent);
    box-shadow: inset 3px 0 0 var(--tk-accent);
    padding-left: var(--tk-space-3);
  }
  /* Option bodies and the context render as written; wide tables and
     code scroll inside their own block, never the page. */
  .context :global(table),
  .detail :global(table) {
    display: block;
    max-width: 100%;
    overflow-x: auto;
  }
  .context :global(pre),
  .detail :global(pre) {
    max-width: 100%;
    overflow-x: auto;
  }
  .context :global(img),
  .detail :global(img) {
    max-width: 100%;
  }
  .compact .context,
  .compact .detail {
    font-size: var(--tk-font-size-sm);
  }
  .badge {
    border-radius: 6px;
    font-size: var(--tk-font-size-xs);
    font-weight: 400;
    margin-left: var(--tk-space-1);
    padding: 1px var(--tk-space-2);
    vertical-align: middle;
    white-space: nowrap;
  }
  .rec {
    background: color-mix(in srgb, var(--tk-accent) 16%, transparent);
    color: var(--tk-accent);
  }
  .def {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    color: var(--tk-text-muted);
  }
  .hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .row {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    margin-top: var(--tk-space-2);
  }
  .done {
    margin-left: auto;
  }
  .tag {
    color: var(--tk-status-done);
    font-size: var(--tk-font-size-sm);
    font-weight: 600;
  }
  .pickhint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
  }
  textarea {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    min-height: 4rem;
    padding: var(--tk-space-1) var(--tk-space-2);
    resize: vertical;
    width: 100%;
  }
  .compact textarea {
    min-height: 2.5rem;
  }
  .flagged {
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-2);
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-1) 0 0;
  }
</style>
