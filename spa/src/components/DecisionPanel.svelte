<script lang="ts">
  // DecisionPanel (TCK-paa6) — one question and its decision, the agreed
  // decision-queue layout (TCK-3q0b's mockup, sections 1-5 and 8), top to
  // bottom: the top row (qid, prev/next, Open ticket, Close), the ticket
  // line, the title, the asked line, the decided or clarify strip, the
  // context (or the dashed "no context" notice), the option cards, the
  // hints, the decide row, and one text box on demand.
  //
  // - Nothing is pre-selected; Decide stays inactive until a pick. Decide
  //   runs the minimal write plan (lib/decisionModel.ts) and reports the
  //   before/after snapshots through `ondecided`; the host offers undo and
  //   walks on. The panel never advances on its own.
  // - The display reads legacy rows too (lib/questionLegacy.ts): the
  //   first-sentence split and the "(recommended)" suffix, each with a note.
  // - Keys (lib/decisionKeys.ts) are installed only with `keys` (one panel
  //   per screen), on the window's CAPTURE phase so a box's Esc wins over a
  //   host's Esc. Cards own Enter/Space/arrows. Host keys stay with hosts.
  // - "edited after you saw it" is per browser (lib/questionSeen.ts).
  // - Per-question state is keyed by project + qid (TCK-st5d: one panel may
  //   walk several projects' questions), and a write names its question
  //   before it is sent: its result never lands on one selected meanwhile.
  import { tick, untrack } from "svelte";
  import type { AssetRow, QuestionView } from "../api/types.ts";
  import {
    choiceLabel,
    decideLabel,
    phaseOf,
    planWrites,
    runPlan,
    snapshotOf,
    type DecisionActions,
    type DecisionRecord,
    type Snapshot,
  } from "../lib/decisionModel.ts";
  import { cardKey, choose, decisionKey, type DecisionBox } from "../lib/decisionKeys.ts";
  import { displayQuestion, RECOMMENDED_NOTE, SPLIT_NOTE } from "../lib/questionLegacy.ts";
  import { editedSinceSeen, markSeen } from "../lib/questionSeen.ts";
  import { clearQuestionDraft, draftKey, questionDrafts } from "../lib/questionDrafts.svelte.ts";
  import { questionKey } from "../lib/questionKey.ts";
  import { absoluteStamp, ageAgo, decisionDate } from "../lib/questions.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { acceptFiles, placeholdersConfirmed, type InsertSurface } from "../lib/textInsert.ts";
  import ActorLabel from "./ActorLabel.svelte";
  import AnswerText from "./AnswerText.svelte";
  import AssetPicker from "./AssetPicker.svelte";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import MarkdownView from "./MarkdownView.svelte";

  type PanelView = QuestionView & { ticket: string; ticket_title?: string; ticket_deleted?: boolean };

  let {
    view,
    code,
    actions,
    assetUrls,
    assets,
    onOpenAsset,
    refs: given,
    nav,
    ticketLine = true,
    onopenticket,
    onclose,
    ondecided,
    keys = false,
    layout = "panel",
    headingLevel = 2,
    disabled = false,
  }: {
    view: PanelView;
    /** The question's project: its links, drafts and records. */
    code: string;
    /** The writes; absent = read-only (a resolved question, a deleted ticket). */
    actions?: DecisionActions;
    assetUrls?: Map<string, string>;
    /** The ticket's assets, for the embeds; a click on one asks the host. */
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    /** TCK-ag4w: the host's ticket references (default: `onopenticket`). */
    refs?: TicketRefs;
    /** Top-row prev/next and "N of M"; absent hides them. */
    nav?: { pos: string | null; prev?: () => void; next?: () => void };
    /** The small id + title line above the title. */
    ticketLine?: boolean;
    /** "Open ticket", the ticket-line id and ticket references. */
    onopenticket?: (ticket: string, from: string) => void;
    /** A top-row "Close esc". */
    onclose?: () => void;
    /** A decision, own-words answer or clarify landed. */
    ondecided?: (record: DecisionRecord) => void;
    /** Install the panel's window keys (exactly one panel per screen). */
    keys?: boolean;
    /** "phone": the Decide button sits in a sticky bottom bar. */
    layout?: "panel" | "phone";
    headingLevel?: number;
    /** The host's own lock (an in-flight resolve, …). */
    disabled?: boolean;
  } = $props();

  // The last view a write returned, shown until the host's refetch lands
  // (any new `view` prop drops it), so a decision never flashes back.
  let landed = $state.raw<QuestionView | null>(null);
  $effect.pre(() => {
    void view;
    untrack(() => (landed = null));
  });
  const key = $derived(questionKey(code, view.id));
  const current: PanelView = $derived(
    landed !== null && landed.id === view.id ? { ...view, ...landed, ticket: view.ticket } : view,
  );

  let root: HTMLElement | undefined = $state();
  let changing = $state(false);
  let selection = $state<number[]>([]);
  let box = $state<DecisionBox | null>(null);
  let busy = $state(false);
  let failure = $state.raw<{ key: string; message: string } | null>(null);
  const error = $derived(failure !== null && failure.key === key ? failure.message : null);

  // Per-question state resets when the panel is handed another question;
  // an agent edit that changes the options drops the choice.
  let shownKey: string | null = null;
  let shownOptions = "";
  $effect.pre(() => {
    const now = key;
    const options = JSON.stringify(view.suggestions.map((suggestion) => [suggestion.text, suggestion.detail ?? null]));
    untrack(() => {
      if (shownKey === now) {
        if (shownOptions !== options) {
          shownOptions = options;
          selection = [];
          changing = false;
        }
        return;
      }
      // A write that failed after the move keeps its message for the way back.
      if (failure !== null && failure.key === shownKey) failure = null;
      shownKey = now;
      shownOptions = options;
      changing = false;
      selection = [];
      box = null;
    });
  });

  // "edited after you saw it": read before this render records the stamp;
  // sticky for this question while it stays open.
  let marked = $state(false);
  let seenKey: string | null = null;
  $effect(() => {
    const shown = current;
    const now = key;
    const project = code;
    void shown.edited;
    untrack(() => {
      const since = editedSinceSeen(project, shown);
      marked = seenKey === now ? marked || since : since;
      if (seenKey !== now) {
        seenKey = now;
        markSeen(project, shown);
      }
    });
  });

  const display = $derived(displayQuestion(current));
  const phase = $derived(phaseOf(current, changing));
  const multiple = $derived(current.multiple === true);
  const live = $derived(actions !== undefined && current.status !== "resolved");
  const locked = $derived(busy || disabled);
  const canClarify = $derived(live && current.status === "open" && !changing);
  const deciding = $derived(phase === "deciding");
  const hTag = $derived(`h${Math.min(6, Math.max(1, headingLevel))}`);
  const subTag = $derived(`h${Math.min(6, Math.max(1, headingLevel + 1))}`);
  const label = $derived(decideLabel(display, selection, multiple));
  const decided = $derived(snapshotOf(current));
  const decidedAt = $derived(decisionDate(current));
  const refs = $derived<TicketRefs>(
    given ?? {
      code,
      self: current.ticket,
      onopen: onopenticket ? (id: string) => onopenticket(id, current.id) : undefined,
      readonly: view.ticket_deleted === true,
    },
  );

  function draft(which: DecisionBox): string {
    return questionDrafts[draftKey(code, current.id, which)] ?? "";
  }

  function setDraft(which: DecisionBox, text: string): void {
    questionDrafts[draftKey(code, current.id, which)] = text;
  }

  // TCK-xfx1: where an asset inserted into a box lands. The draft outlives
  // the box and the walk to another question; sent, it is gone.
  let boxArea = $state<HTMLTextAreaElement | null>(null);
  function boxSurface(which: DecisionBox): InsertSurface {
    const { id: qid, ticket } = current;
    const project = code;
    const at = key;
    const draftAt = draftKey(project, qid, which);
    return {
      code: project,
      ticket,
      read: () => questionDrafts[draftAt] ?? null,
      write: (text) => {
        questionDrafts[draftAt] = text;
      },
      area: () => (key === at && box === which ? boxArea : null),
      onError: (message) => (failure = { key: at, message }),
    };
  }

  async function openBox(which: DecisionBox): Promise<void> {
    box = which;
    failure = null;
    await tick();
    root?.querySelector<HTMLTextAreaElement>('[data-testid="q-box-text"]')?.focus();
  }

  function closeBox(): void {
    box = null;
  }

  function pick(n: number): void {
    if (!live || !deciding || locked) return;
    selection = choose(selection, n, multiple);
    // The note box belongs to a choice; with nothing chosen it is the
    // own-words box again.
    if (selection.length === 0 && box === "note") box = null;
  }

  function startChange(): void {
    changing = true;
    selection = [...decided.approved];
    box = null;
    failure = null;
  }

  function cancelChange(): void {
    changing = false;
    selection = [];
    box = null;
    failure = null;
  }

  /** The question a write is for, named before the write is sent. */
  function subject() {
    const { id: qid, ticket } = current;
    const project = code;
    const at = key;
    const many = multiple;
    return {
      key: at,
      /** Still the question on screen. */
      shown: () => at === key,
      fail: (message: string) => (failure = { key: at, message }),
      clearDraft: (which: DecisionBox) => clearQuestionDraft(draftKey(project, qid, which)),
      record: (kind: DecisionRecord["kind"], before: Snapshot, after: Snapshot, label: string): DecisionRecord => ({
        project,
        qid,
        ticket,
        kind,
        multiple: many,
        before,
        after,
        label,
      }),
    };
  }
  type Subject = ReturnType<typeof subject>;

  /** Back to an undecided panel — unless another question is shown by now. */
  function settle(at: Subject): void {
    if (!at.shown()) return;
    changing = false;
    selection = [];
    box = null;
  }

  /** Run the plan from the server's snapshot to `target`; true when every
   * write landed (or there was nothing to write). */
  async function apply(at: Subject, before: Snapshot, target: Snapshot): Promise<boolean> {
    if (!actions) return false;
    const plan = planWrites(before, target, multiple);
    if (plan.length === 0) return true;
    busy = true;
    failure = null;
    try {
      const result = await runPlan(plan, actions);
      if (result.last && at.shown()) landed = result.last;
      if (result.error) {
        at.fail(result.error.message);
        return false;
      }
      return true;
    } finally {
      busy = false;
    }
  }

  const normalized = (target: Snapshot): Snapshot => ({
    approved: [...new Set(target.approved)].sort((a, b) => a - b),
    answer: target.answer !== null && target.answer.trim().length > 0 ? target.answer : null,
  });

  async function decide(): Promise<void> {
    if (!live || !deciding || locked || selection.length === 0) return;
    const at = subject();
    const before = snapshotOf(current);
    const note = draft("note").trim();
    if (!placeholdersConfirmed(note)) return;
    const after = normalized({ approved: selection, answer: note.length > 0 ? note : before.answer });
    const text = choiceLabel(display, after.approved);
    const changed = planWrites(before, after, multiple).length > 0;
    if (!(await apply(at, before, after))) return;
    at.clearDraft("note");
    settle(at);
    if (changed) ondecided?.(at.record("decide", before, after, text));
  }

  async function sendAnswer(): Promise<void> {
    if (!live || !deciding || locked) return;
    const at = subject();
    const text = draft("answer").trim();
    if (text.length === 0) {
      at.fail("Write the answer first.");
      return;
    }
    if (!placeholdersConfirmed(text)) return;
    const before = snapshotOf(current);
    const after = normalized({ approved: [], answer: text });
    if (!(await apply(at, before, after))) return;
    at.clearDraft("answer");
    settle(at);
    ondecided?.(at.record("answer", before, after, "your answer"));
  }

  async function sendClarify(): Promise<void> {
    if (!actions || !canClarify || locked) return;
    const at = subject();
    const snapshot = snapshotOf(current);
    const note = draft("clarify").trim();
    if (!placeholdersConfirmed(note)) return;
    busy = true;
    failure = null;
    try {
      const result = await actions.clarify(note);
      if (isView(result) && at.shown()) landed = result;
    } catch (cause) {
      at.fail((cause as Error).message);
      return;
    } finally {
      busy = false;
    }
    at.clearDraft("clarify");
    settle(at);
    ondecided?.(at.record("clarify", snapshot, snapshot, "Asked for more context"));
  }

  async function withdraw(): Promise<void> {
    if (!actions || !live || locked) return;
    const at = subject();
    busy = true;
    failure = null;
    try {
      const result = await actions.unclarify();
      if (isView(result) && at.shown()) landed = result;
    } catch (cause) {
      at.fail((cause as Error).message);
    } finally {
      busy = false;
    }
  }

  function isView(value: unknown): value is QuestionView {
    return typeof value === "object" && value !== null && "status" in value && "suggestions" in value;
  }

  function send(): void {
    if (box === "answer") void sendAnswer();
    else if (box === "note") void decide();
    else if (box === "clarify") void sendClarify();
  }

  function openTicket(event?: MouseEvent): void {
    if (event && !isPlainClick(event)) return;
    event?.preventDefault();
    if (onopenticket) onopenticket(current.ticket, current.id);
    else router.go(`/${code}/t/${encodeURIComponent(current.ticket)}`);
  }

  // --- keys ---------------------------------------------------------------------------

  function keyState(event: KeyboardEvent) {
    const el = event.target as Element | null;
    return {
      optionCount: display.options.length,
      multiple,
      phase,
      selection,
      box,
      focusOnCard: !!el?.closest?.("[data-card]"),
      focusOnControl: !!el?.closest?.("a, button, summary, [role='button']"),
      typing: !!el?.closest?.("input, textarea, select, [contenteditable]"),
      modifier: event.metaKey || event.ctrlKey || event.altKey,
      overlay: help.open || palette.open,
      canClarify,
      live: live && !locked,
    };
  }

  function act(event: KeyboardEvent, action: ReturnType<typeof decisionKey>): void {
    switch (action.kind) {
      case "none":
        return;
      case "choose":
        pick(action.n);
        break;
      case "decide":
        void decide();
        break;
      case "open":
        void openBox(action.box);
        break;
      case "close":
        closeBox();
        break;
      case "send":
        send();
        break;
    }
    event.preventDefault();
  }

  function onWindowKeydown(event: KeyboardEvent): void {
    if (!keys || event.defaultPrevented) return;
    // TCK-srfk: keys typed inside the ticket drawer are the drawer's; so are
    // a surface's with shortcuts of its own (TCK-sf0w, lib/ownKeys.ts).
    if ((event.target as Element | null)?.closest?.(".peek, [data-own-keys]")) return;
    const state = keyState(event);
    if (state.typing) return; // the box's own handler
    act(event, decisionKey(event.key, state));
  }

  function onBoxKeydown(event: KeyboardEvent): void {
    act(event, decisionKey(event.key, { ...keyState(event), typing: true }));
  }

  function onCardKeydown(event: KeyboardEvent, n: number): void {
    // A link or an asset card in the option's text has its own Enter.
    const inner = (event.target as Element).closest("a, button") !== null;
    if (inner && (event.key === "Enter" || event.key === " ")) return;
    const action = cardKey(event.key, {
      n,
      count: display.options.length,
      multiple,
      modifier: event.metaKey || event.ctrlKey || event.altKey,
    });
    if (action.kind === "none") return;
    event.preventDefault();
    if (action.kind === "select") {
      pick(n);
      return;
    }
    if (action.select) pick(action.n);
    root?.querySelector<HTMLElement>(`[data-card="${action.n}"]`)?.focus();
  }

  const BOX_LABEL: Record<DecisionBox, string> = {
    answer: "Answer in your own words: this replaces choosing an option",
    note: "Add a note to your choice (optional): the agent reads both",
    clarify: 'What\'s missing? The agent revises the question; it comes back to "To decide".',
  };

  /** Roving tabindex: the first chosen card, else the first card. */
  const tabStop = $derived(selection.length > 0 ? selection[0]! : 1);
</script>

<svelte:window onkeydowncapture={onWindowKeydown} />

{#snippet decideButton(where: string)}
  <button
    type="button"
    class="tk-btn tk-btn-primary decide-btn"
    data-testid={where === "bar" ? "q-decide-bar" : "q-decide"}
    disabled={selection.length === 0 || locked}
    onclick={() => void decide()}
  >
    {label}
    {#if keys && selection.length > 0}<kbd aria-hidden="true">↵</kbd>{/if}
  </button>
{/snippet}

<div
  class="panel"
  class:phone={layout === "phone"}
  data-testid="decision-panel"
  bind:this={root}
  data-qid={current.id}
  data-phase={phase}
  data-status={current.status}
>
  {#if nav || onopenticket || onclose}
  <div class="top" data-testid="q-top">
    <span class="mono qid">{current.id}</span>
    <span class="btns">
      {#if nav}
        {#if layout !== "phone"}
          <button
            type="button"
            class="tk-btn tk-btn-secondary tk-btn-sm"
            aria-label="Previous question"
            data-testid="q-nav-prev"
            disabled={!nav.prev}
            onclick={() => nav?.prev?.()}>‹</button
          >
        {/if}
        {#if nav.pos}<span class="pos" data-testid="q-nav-pos">{nav.pos}</span>{/if}
        {#if layout !== "phone"}
          <button
            type="button"
            class="tk-btn tk-btn-secondary tk-btn-sm"
            aria-label="Next question"
            data-testid="q-nav-next"
            disabled={!nav.next}
            onclick={() => nav?.next?.()}>›</button
          >
        {/if}
      {/if}
      {#if onopenticket}
        <button
          type="button"
          class="tk-btn tk-btn-secondary tk-btn-sm"
          data-testid="q-open-ticket"
          onclick={() => openTicket()}
          >{layout === "phone" ? "Ticket" : "Open ticket"}{#if keys && layout !== "phone"}<kbd aria-hidden="true">o</kbd>{/if}</button
        >
      {/if}
      {#if onclose}
        <button type="button" class="tk-btn tk-btn-secondary tk-btn-sm" data-testid="q-close" onclick={() => onclose?.()}
          >Close{#if keys}<kbd aria-hidden="true">esc</kbd>{/if}</button
        >
      {/if}
    </span>
  </div>
  {/if}

  {#if ticketLine}
    <p class="tline" data-testid="q-ticket-line">
      <a
        class="tid"
        href={`/${code}/t/${encodeURIComponent(current.ticket)}`}
        aria-label={`Open ticket ${current.ticket}${current.ticket_title ? `: ${current.ticket_title}` : ""}`}
        data-testid="q-ticket-id"
        onclick={openTicket}>{current.ticket}</a
      >
      {#if current.ticket_title}<span class="tt">{current.ticket_title}</span>{/if}
    </p>
  {/if}

  <svelte:element this={hTag} class="qtitle" data-testid="q-question">
    <MarkdownView source={display.title} inline {assetUrls} {assets} {onOpenAsset} {refs} />
  </svelte:element>

  <p class="asked" data-testid="q-asked">
    <span title={absoluteStamp(current.date)}>
      {#if current.asked_by}asked by <ActorLabel actor={current.asked_by} /> ·{:else}asked{/if}
      {ageAgo(current.date)}
    </span>
    {#if current.blocking}<span class="blk" data-testid="q-blocking">● blocking</span>{/if}
    {#if marked && current.edited}
      <span class="flag" data-testid="q-edited-marker" title={absoluteStamp(current.edited)}
        >● edited {ageAgo(current.edited)}, after you saw it</span
      >
    {/if}
    {#if current.revised}
      <span class="flag" data-testid="q-revised" title={absoluteStamp(current.revised)}>● revised {ageAgo(current.revised)}</span>
    {/if}
  </p>

  {#if phase === "decided" || phase === "resolved"}
    <div class="status ok" data-testid="q-status-decided">
      <b
        >{#if decided.approved.length > 0}✓ Decided:{:else if decided.answer !== null}✓ Answered in your words{:else}Resolved{/if}</b
      >
      {#if decided.approved.length > 0}<span data-testid="q-decided-choice">{choiceLabel(display, decided.approved)}</span>{/if}
      <span class="muted" data-testid="q-decided-meta">
        {#if current.answered_by || decidedAt}·{/if}
        {#if current.answered_by}by <ActorLabel actor={current.answered_by} />{#if decidedAt},{/if}{/if}
        {#if decidedAt}<span title={absoluteStamp(decidedAt)}>{ageAgo(decidedAt)}</span>{/if}
        · {#if phase === "resolved"}resolved{#if current.resolved_by}{" "}by <ActorLabel
              actor={current.resolved_by}
            />{/if}{:else}waiting for the agent{/if}
      </span>
      <span class="grow"></span>
      {#if phase === "decided" && live}
        <button
          type="button"
          class="tk-btn tk-btn-secondary tk-btn-sm"
          data-testid="q-change"
          disabled={locked}
          onclick={startChange}>Change</button
        >
      {/if}
      {#if decided.answer !== null}
        <div class="note" data-testid="q-decided-note">
          <AnswerText source={decided.answer} {assetUrls} {assets} {onOpenAsset} {refs} />
        </div>
      {/if}
    </div>
  {:else if phase === "clarify" && current.clarify}
    <div class="status wait" data-testid="q-status-clarify">
      <b>Asked for more context</b>
      <span class="muted"
        >· {#if current.clarify.by}by <ActorLabel actor={current.clarify.by} />,{/if}
        <span title={absoluteStamp(current.clarify.date)}>{ageAgo(current.clarify.date)}</span> · waiting for the agent to revise
        the question</span
      >
      <span class="grow"></span>
      {#if live}
        <button
          type="button"
          class="tk-btn tk-btn-secondary tk-btn-sm"
          data-testid="q-unclarify"
          disabled={locked}
          onclick={() => void withdraw()}>Withdraw</button
        >
      {/if}
      {#if current.clarify.note}
        <div class="note" data-testid="q-clarify-note">
          <AnswerText source={current.clarify.note} {assetUrls} {assets} {onOpenAsset} {refs} />
        </div>
      {/if}
    </div>
  {/if}

  {#if display.context !== null}
    <div class="ctx" data-testid="q-context">
      <svelte:element this={subTag} class="tk-section-label ctx-label">Context</svelte:element>
      <MarkdownView source={display.context} {assetUrls} {assets} {onOpenAsset} {refs} />
      {#if display.contextNote === "split"}
        <p class="splitnote" data-testid="q-split-note">{SPLIT_NOTE}</p>
      {/if}
    </div>
  {:else if deciding && !changing}
    <div class="ctx thin" data-testid="q-thin">
      <span class="ico" aria-hidden="true">?</span>
      <div>
        <b>The agent gave no context for this question.</b>
        {#if canClarify}
          <span class="muted"
            >You can decide anyway, or ask what's missing; that sets the clarify flag and sends your note.</span
          >
          <br />
          <button
            type="button"
            class="tk-btn tk-btn-ghost linkbtn"
            data-testid="q-thin-clarify"
            disabled={locked}
            onclick={() => void openBox("clarify")}>Ask for more context</button
          >
        {/if}
      </div>
    </div>
  {/if}

  {#if deciding}
    {#if display.options.length > 0}
      <div
        class="opts"
        role={multiple ? "group" : "radiogroup"}
        aria-label="Options"
        aria-disabled={!live || locked ? "true" : undefined}
        data-testid="q-options"
      >
        {#each display.options as option, index (index)}
          {@const n = index + 1}
          {@const checked = selection.includes(n)}
          <!-- The role is radio or checkbox (both interactive); the check
               cannot see through the expression. -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <div
            class="opt"
            class:multi={multiple}
            class:readonly={!live}
            role={multiple ? "checkbox" : "radio"}
            aria-checked={checked}
            aria-disabled={!live || locked ? "true" : undefined}
            tabindex={live && n === tabStop ? 0 : -1}
            data-card={n}
            data-testid="q-option"
            data-idx={index}
            data-checked={checked ? "true" : undefined}
            onclick={() => pick(n)}
            onkeydown={(event) => onCardKeydown(event, n)}
          >
            <span class="n" aria-hidden="true">{multiple ? (checked ? "✓" : "") : n}</span>
            <span class="body">
              <span class="h">
                <span class="otitle" data-testid="q-option-title"
                  ><MarkdownView source={option.title} inline {assetUrls} {assets} {onOpenAsset} {refs} /></span
                >
                {#if option.recommended}<span class="recb" data-testid="q-badge-recommended">Recommended</span>{/if}
                {#if current.default === n}<span class="defb" data-testid="q-badge-default">Default if unanswered</span>{/if}
              </span>
              {#if option.detail}
                <span class="d" data-testid="q-option-detail"
                  ><MarkdownView source={option.detail} {assetUrls} {assets} {onOpenAsset} {refs} /></span
                >
              {/if}
            </span>
          </div>
        {/each}
      </div>
    {/if}

    {#if display.recommendedNote}
      <p class="hint" data-testid="q-rec-note">{RECOMMENDED_NOTE}</p>
    {/if}
    {#if current.default != null}
      <p class="hint" data-testid="q-default-hint">If nobody answers, the agent proceeds with option {current.default}.</p>
    {:else if multiple}
      <p class="hint" data-testid="q-multi-hint">No default: the agent waits for you.</p>
    {/if}

    {#if box !== null && live}
      <div class="box" data-testid="q-box" data-box={box}>
        <label for={`q-box-${current.id}`}>{BOX_LABEL[box]}</label>
        <textarea
          bind:this={boxArea}
          id={`q-box-${current.id}`}
          data-testid="q-box-text"
          rows="3"
          placeholder={box === "answer" ? "Your answer" : box === "note" ? "Optional note" : "What would help you decide?"}
          value={draft(box)}
          oninput={(event) => setDraft(box!, event.currentTarget.value)}
          onkeydown={onBoxKeydown}
          {@attach acceptFiles(() => (box === null ? null : boxSurface(box)))}
        ></textarea>
        <div class="row2">
          {#if box === "answer"}
            <button
              type="button"
              class="tk-btn tk-btn-primary"
              data-testid="q-box-send"
              disabled={locked}
              onclick={() => void sendAnswer()}>Send answer</button
            >
          {:else if box === "clarify"}
            <button
              type="button"
              class="tk-btn tk-btn-primary"
              data-testid="q-box-send"
              disabled={locked}
              onclick={() => void sendClarify()}>Ask the agent</button
            >
          {/if}
          <button type="button" class="tk-btn tk-btn-secondary" data-testid="q-box-cancel" onclick={closeBox}
            >Cancel <kbd aria-hidden="true">esc</kbd></button
          >
          <AssetPicker surface={boxSurface(box)} testid="q-box-asset" />
        </div>
      </div>
    {/if}

    {#if live}
      <div class="decide" data-testid="q-decide-row">
        {#if layout !== "phone"}
          {@render decideButton("row")}
        {/if}
        <span class="secondary">
          <button
            type="button"
            class="tk-btn tk-btn-ghost linkbtn"
            data-testid="q-answer-open"
            disabled={locked}
            onclick={() => void openBox(selection.length > 0 ? "note" : "answer")}
            >{selection.length > 0 ? "Add a note" : "Answer in my own words"}{#if keys}<kbd aria-hidden="true">a</kbd>{/if}</button
          >
          {#if canClarify}
            <button
              type="button"
              class="tk-btn tk-btn-ghost linkbtn"
              data-testid="q-clarify-open"
              disabled={locked}
              onclick={() => void openBox("clarify")}>Ask for more context{#if keys}<kbd aria-hidden="true">c</kbd>{/if}</button
            >
          {/if}
          {#if changing}
            <button type="button" class="tk-btn tk-btn-ghost linkbtn" data-testid="q-change-cancel" onclick={cancelChange}
              >Keep the current decision</button
            >
          {/if}
        </span>
      </div>
    {/if}
  {/if}

  {#if error}
    <p class="error" data-testid="q-error" role="alert">{error}</p>
  {/if}

  {#if layout === "phone" && ((deciding && live) || nav?.prev || nav?.next)}
    <div class="stickybar" data-testid="q-stickybar">
      {#if nav}
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          aria-label="Previous question"
          data-testid="q-nav-prev"
          disabled={!nav.prev}
          onclick={() => nav?.prev?.()}>‹</button
        >
      {/if}
      {#if deciding && live}
        {@render decideButton("bar")}
      {:else}
        <span class="grow"></span>
      {/if}
      {#if nav}
        <button
          type="button"
          class="tk-btn tk-btn-secondary"
          aria-label="Next question"
          data-testid="q-nav-next"
          disabled={!nav.next}
          onclick={() => nav?.next?.()}>›</button
        >
      {/if}
    </div>
  {/if}
</div>

<style>
  .panel {
    min-width: 0;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .muted {
    color: var(--tk-text-muted);
  }
  kbd {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-bottom-width: 2px;
    border-radius: 4px;
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    line-height: 1.2;
    margin-left: 3px;
    padding: 0 4px;
  }
  @media (pointer: coarse) {
    kbd {
      display: none;
    }
  }
  .top {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-2);
    justify-content: space-between;
    margin-bottom: var(--tk-space-2);
  }
  .btns {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1);
  }
  .pos {
    padding: 0 var(--tk-space-1);
    white-space: nowrap;
  }
  .tline {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: 6px;
    margin: 0 0 2px;
    min-width: 0;
  }
  .tid {
    color: var(--tk-accent);
    font-family: var(--tk-font-mono);
    font-size: 0.92em;
    text-decoration: none;
    white-space: nowrap;
  }
  .tid:hover {
    text-decoration: underline;
  }
  .tt {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .qtitle {
    font-size: var(--tk-font-size-xl);
    font-weight: 650;
    line-height: 1.3;
    margin: 2px 0 6px;
    overflow-wrap: anywhere;
  }
  .phone .qtitle {
    font-size: var(--tk-font-size-lg);
  }
  .asked {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-xs);
    gap: var(--tk-space-2);
    margin: 0 0 var(--tk-space-3);
  }
  .blk {
    color: var(--tk-danger);
    font-weight: 600;
  }
  .flag {
    color: var(--tk-status-doing-ink);
    font-weight: 600;
  }
  .status {
    align-items: center;
    border: 1px solid;
    border-radius: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-1) var(--tk-space-2);
    margin-bottom: var(--tk-space-3);
    padding: 10px 12px;
  }
  .status.ok {
    background: color-mix(in srgb, var(--tk-status-done) 9%, var(--tk-surface));
    border-color: color-mix(in srgb, var(--tk-status-done) 60%, var(--tk-border));
  }
  .status.ok b {
    color: var(--tk-status-done);
  }
  .status.wait {
    background: color-mix(in srgb, var(--tk-accent) 8%, var(--tk-surface));
    border-color: color-mix(in srgb, var(--tk-accent) 50%, var(--tk-border));
  }
  .status.wait b {
    color: var(--tk-accent);
  }
  .status .muted {
    font-size: var(--tk-font-size-sm);
  }
  .grow {
    flex: 1;
  }
  .status .note {
    border-left: 3px solid var(--tk-border);
    flex-basis: 100%;
    font-size: var(--tk-font-size-sm);
    min-width: 0;
    padding-left: var(--tk-space-2);
  }
  .ctx {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 8px;
    margin-bottom: var(--tk-space-3);
    min-width: 0;
    padding: 12px 14px;
  }
  .ctx-label {
    margin-bottom: 6px;
  }
  .ctx :global(.md-render > :first-child) {
    margin-top: 0;
  }
  .ctx :global(.md-render > :last-child) {
    margin-bottom: 0;
  }
  .ctx :global(.md-render p),
  .ctx :global(.md-render ul),
  .ctx :global(.md-render ol) {
    margin: 0 0 var(--tk-space-2);
  }
  .ctx :global(.md-render ul),
  .ctx :global(.md-render ol) {
    padding-left: 20px;
  }
  .ctx :global(.md-render li > p) {
    margin: 0;
  }
  .ctx :global(.md-render :not(pre) > code),
  .d :global(.md-render :not(pre) > code) {
    background: color-mix(in srgb, var(--tk-text) 8%, transparent);
    border-radius: 3px;
    padding: 0 3px;
  }
  /* The context renders as written; wide tables and code scroll inside
     their own block, never the page. */
  .ctx :global(table),
  .d :global(table) {
    display: block;
    max-width: 100%;
    overflow-x: auto;
  }
  /* Cells keep their words (the renderer's break-anywhere would squeeze
     a wide table into the column instead of letting it scroll). */
  .ctx :global(table),
  .d :global(table) {
    overflow-wrap: normal;
  }
  .ctx :global(pre),
  .d :global(pre) {
    max-width: 100%;
    overflow-x: auto;
  }
  .ctx :global(img),
  .d :global(img) {
    max-width: 100%;
  }
  .splitnote {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 6px 0 0;
  }
  .thin {
    align-items: flex-start;
    border-style: dashed;
    display: flex;
    gap: var(--tk-space-3);
  }
  .thin .ico {
    background: color-mix(in srgb, var(--tk-status-doing) 20%, transparent);
    border-radius: 50%;
    color: var(--tk-status-doing-ink);
    display: grid;
    flex: none;
    font-weight: 700;
    height: 28px;
    place-items: center;
    width: 28px;
  }
  .thin {
    font-size: var(--tk-font-size-sm);
  }
  .thin b {
    display: block;
    margin-bottom: 2px;
  }
  .linkbtn {
    color: var(--tk-accent);
    font-size: var(--tk-font-size-sm);
    padding: 0;
  }
  .linkbtn:hover:not(:disabled) {
    background: none;
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .opts {
    display: grid;
    gap: var(--tk-space-2);
    margin: 0 0 var(--tk-space-2);
  }
  .opt {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 8px;
    cursor: pointer;
    display: grid;
    gap: 10px;
    grid-template-columns: 22px minmax(0, 1fr);
    padding: 10px 12px;
    text-align: left;
  }
  .opt:hover {
    border-color: color-mix(in srgb, var(--tk-accent) 55%, var(--tk-border));
  }
  .opt.readonly {
    cursor: default;
  }
  .opt.readonly:hover {
    border-color: var(--tk-border);
  }
  .opt[aria-checked="true"] {
    background: color-mix(in srgb, var(--tk-accent) 7%, var(--tk-surface));
    border-color: var(--tk-accent);
    box-shadow: 0 0 0 1px var(--tk-accent);
  }
  .opt .n {
    border: 1.5px solid var(--tk-border);
    border-radius: 50%;
    color: var(--tk-text-muted);
    display: grid;
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-xs);
    height: 22px;
    place-items: center;
    width: 22px;
  }
  .opt.multi .n {
    border-radius: 5px;
  }
  .opt[aria-checked="true"] .n {
    background: var(--tk-accent);
    border-color: var(--tk-accent);
    color: var(--tk-on-accent);
  }
  .body {
    min-width: 0;
  }
  .h {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    font-weight: 600;
    gap: var(--tk-space-2);
  }
  .otitle {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .d {
    color: var(--tk-text-muted);
    display: block;
    font-size: var(--tk-font-size-sm);
    margin-top: 3px;
  }
  .d :global(.md-render p) {
    margin: 0;
  }
  .d :global(.md-render ul),
  .d :global(.md-render ol) {
    margin: 4px 0 0;
    padding-left: 18px;
  }
  .recb,
  .defb {
    border: 1px solid;
    border-radius: 999px;
    font-size: var(--tk-font-size-xs);
    font-weight: 600;
    line-height: 18px;
    padding: 0 7px;
    white-space: nowrap;
  }
  .recb {
    border-color: color-mix(in srgb, var(--tk-status-done) 55%, transparent);
    color: var(--tk-status-done);
  }
  .defb {
    border-color: var(--tk-border);
    color: var(--tk-text-muted);
    font-weight: 500;
  }
  .hint {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    margin: 0 0 var(--tk-space-2);
  }
  .decide {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
    padding-top: var(--tk-space-1);
  }
  .decide-btn {
    font-weight: 600;
    padding: 6px 14px;
    white-space: normal;
  }
  .decide-btn:disabled {
    background: transparent;
    border: 1px dashed var(--tk-border);
    color: var(--tk-text-muted);
    opacity: 1;
  }
  .decide-btn kbd {
    background: none;
    border-color: currentColor;
    color: inherit;
    opacity: 0.8;
  }
  .secondary {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
  }
  .box {
    margin: var(--tk-space-2) 0 var(--tk-space-3);
  }
  .box label {
    color: var(--tk-text-muted);
    display: block;
    font-size: var(--tk-font-size-xs);
    margin-bottom: 4px;
  }
  .box textarea {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    font: inherit;
    min-height: 68px;
    padding: var(--tk-space-2);
    resize: vertical;
    width: 100%;
  }
  .row2 {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    margin-top: 6px;
  }
  .error {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
  }
  .stickybar {
    align-items: center;
    background: var(--tk-surface);
    border-top: 1px solid var(--tk-border);
    bottom: 0;
    display: flex;
    gap: 10px;
    margin-top: var(--tk-space-3);
    padding: 10px var(--tk-space-3);
    position: sticky;
    z-index: 2;
  }
  .stickybar .decide-btn {
    flex: 1;
  }
</style>
