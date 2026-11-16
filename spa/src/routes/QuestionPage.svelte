<script lang="ts">
  // The question page (/:code/q/:qid, TCK-7v8m) — one question in the
  // decision panel (TCK-paa6): ← Questions, then DecisionPanel with the
  // walk's prev/next and "N of M open" in its top row, the ticket line,
  // the option cards and Decide.
  //
  // - It reads the SAME cache entry as the inbox, so prev/next needs no
  //   fetch; a qid not in that list costs one lazy resolved-inbox call
  //   (read-only, or "No question …"). A legacy `q-000045` redirects to
  //   its live id through `was`.
  // - After a decision it offers undo (8 s, `u`) and advances at once to
  //   the next question waiting on you (lib/questionWalk.ts), or shows All
  //   caught up. The undo store is module level, so the toast survives the
  //   per-qid remount; an undo walks back to the restored question.
  // - Live updates refetch in place and never move the reader: a banner
  //   says what changed elsewhere (answered, handed back, edited).
  // - Keys: the panel owns 1–9, Enter, a, c and a box's Esc; the page
  //   keeps j/→ k/← (walk), o (the ticket), u (undo) and Esc (back).
  import { untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import {
    questionAnswer,
    questionApprove,
    questionClarify,
    questionUnanswer,
    questionUnapprove,
    questionUnclarify,
    questionsInbox,
  } from "../api/questions.ts";
  import { ConflictError } from "../api/envelope.ts";
  import type { AssetRow, QuestionInboxData, QuestionInboxRow, QuestionView } from "../api/types.ts";
  import { invalidate, projectKey, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { detailFocusLink, questionPageLink } from "../lib/questions.ts";
  import { advanceTarget, inboxOrder, inWalk, walk, walkPosition } from "../lib/questionWalk.ts";
  import type { DecisionActions, DecisionRecord } from "../lib/decisionModel.ts";
  import { undo } from "../lib/undo.svelte.ts";
  import { assetUrlMap, mentionsAssets, useTicketAssets } from "../lib/assetUrls.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import DecisionPanel from "../components/DecisionPanel.svelte";
  import UndoToast from "../components/UndoToast.svelte";

  let { code, qid }: { code: string; qid: string } = $props();

  const projectCode = untrack(() => code);
  const target = untrack(() => qid);
  const inboxPath = `/${projectCode}/q`;

  const inbox = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open&status=answered"),
    () => questionsInbox(["open", "answered"]),
  );
  $effect(() => {
    inbox.mounted = true;
    return () => {
      inbox.mounted = false;
    };
  });

  const rows = $derived(inbox.data?.rows ?? []);
  const listed = $derived(rows.find((row) => row.id === target));

  // A qid outside open + answered: one lazy look among the resolved
  // questions (also after the current one was resolved elsewhere).
  let resolvedRows = $state<QuestionInboxRow[] | null>(null);
  let resolvedLoading = false;
  $effect(() => {
    if (inbox.data === undefined || listed !== undefined) return;
    untrack(() => {
      if (resolvedLoading) return;
      resolvedLoading = true;
      questionsInbox(["resolved"])
        .then((data) => (resolvedRows = data.rows))
        .catch(() => (resolvedRows = []))
        .finally(() => (resolvedLoading = false));
    });
  });
  const resolvedRow = $derived(resolvedRows?.find((row) => row.id === target));
  const row: QuestionInboxRow | undefined = $derived(listed ?? resolvedRow);
  const missing = $derived(inbox.data !== undefined && listed === undefined && resolvedRows !== null && !resolvedRow);

  // TCK-0131: a legacy id (`q-000045`) names the live question as `was`.
  $effect(() => {
    if (row !== undefined) return;
    const legacy = rows.find((candidate) => candidate.was === target) ?? resolvedRows?.find((r) => r.was === target);
    if (legacy) router.replace(questionPageLink(projectCode, legacy.id));
  });

  const position = $derived(walkPosition(rows, target, row));
  const readOnly = $derived(row !== undefined && (row.status === "resolved" || row.ticket_deleted));

  // TCK-hg07: the ticket's asset list only when the markdown mentions one.
  let assets = $state<QueryEntry<{ assets: AssetRow[] }> | null>(null);
  const wantsAssets = $derived(
    row !== undefined &&
      mentionsAssets(row.question, row.context, ...row.suggestions.flatMap((s) => [s.text, s.detail])),
  );
  const assetTicket = $derived(wantsAssets && row ? row.ticket : null);
  $effect(() => {
    const ticket = assetTicket;
    if (ticket === null) return;
    const query = untrack(() => useTicketAssets(ticket, projectCode));
    query.mounted = true;
    assets = query;
    return () => {
      query.mounted = false;
    };
  });
  const assetUrls = $derived(
    row && assets ? assetUrlMap(row.ticket, projectCode, assets.data?.assets) : undefined,
  );

  // --- walking --------------------------------------------------------------------

  function go(qidTo: string | null): void {
    if (qidTo !== null) router.replace(questionPageLink(projectCode, qidTo));
  }

  function back(event?: MouseEvent): void {
    if (event && !isPlainClick(event)) return;
    event?.preventDefault();
    router.go(inboxPath);
  }

  function openTicket(): void {
    if (row) router.go(detailFocusLink(projectCode, row.ticket, row.id));
  }

  // A touch screen or a phone-width window gets the sticky Decide bar.
  // (jsdom ships no matchMedia; browsers always do.)
  const phoneQuery = typeof matchMedia === "function" ? new MediaQuery("(pointer: coarse), (max-width: 48rem)", false) : null;
  const coarse = $derived(phoneQuery?.current ?? false);

  /** The decision just recorded, when nothing is left to walk to. */
  let caughtUp = $state<string | null>(null);

  const stateLabel: Record<string, string> = {
    answered: "answered",
    waiting: "waiting on agent",
    resolved: "resolved",
  };
  const nav = $derived({
    pos: position.n !== null ? `${position.n} of ${position.m} open` : `${stateLabel[position.state]} · ${position.m} open`,
    prev: position.prev !== null ? () => go(position.prev) : undefined,
    next: position.next !== null ? () => go(position.next) : undefined,
  });

  // --- live updates: refetches land in place; a banner names the change ----------

  interface Sig {
    status: QuestionView["status"];
    waiting: boolean;
    walking: boolean;
    edited: string | null;
    approvals: number;
    options: string;
  }
  const sigOf = (view: QuestionView): Sig => ({
    status: view.status,
    waiting: (view.clarify ?? null) !== null,
    walking: inWalk(view),
    edited: view.edited ?? null,
    approvals: view.suggestions.filter((s) => s.approved).length,
    options: JSON.stringify(view.suggestions.map((s) => [s.text, s.detail ?? null])),
  });
  const sameSig = (a: Sig, b: Sig): boolean =>
    a.status === b.status && a.waiting === b.waiting && a.edited === b.edited && a.approvals === b.approvals && a.options === b.options;

  let baseline: Sig | null = null;
  let banner = $state<{ text: string; next: boolean } | null>(null);

  $effect(() => {
    const current = row;
    if (current === undefined) return;
    untrack(() => {
      const now = sigOf(current);
      const before = baseline;
      baseline = now;
      if (before === null || sameSig(before, now)) return;
      if (now.edited !== null && now.edited !== before.edited) {
        const by = current.edited_by ?? "the agent";
        const cleared = before.approvals > 0 && now.approvals === 0 && now.walking;
        banner = {
          text: cleared
            ? `Edited by ${by} just now — your approval was cleared, so it is open again`
            : `Edited by ${by} just now`,
          next: false,
        };
        return;
      }
      if (before.walking && !now.walking) {
        const what =
          now.status === "resolved"
            ? "Resolved"
            : now.waiting && now.status === "open"
              ? "Handed back to the agent"
              : "Answered";
        banner = { text: `${what} in another session`, next: true };
      }
    });
  });

  // --- the writes -------------------------------------------------------------------

  /** One write: a ConflictError committed (drift left) — it counts as
   * success. The response re-baselines the banner check, so our own
   * write never reads as "changed elsewhere". */
  async function write(send: () => Promise<QuestionView>): Promise<QuestionView | undefined> {
    try {
      const view = await send();
      baseline = sigOf(view);
      return view;
    } catch (cause) {
      if (!(cause instanceof ConflictError)) throw cause;
      baseline = null;
      return undefined;
    } finally {
      invalidate("/api/questions");
      banner = null;
    }
  }

  function ticketOf(): string {
    if (!row) throw new Error("the question is not loaded");
    return row.ticket;
  }

  const actions: DecisionActions = {
    approve: (n) => write(() => questionApprove(ticketOf(), target, n)),
    unapprove: (n) => write(() => questionUnapprove(ticketOf(), target, n)),
    answer: (text) => write(() => questionAnswer(ticketOf(), target, text)),
    unanswer: () => write(() => questionUnanswer(ticketOf(), target)),
    clarify: (note) => write(() => questionClarify(ticketOf(), target, note)),
    unclarify: () => write(() => questionUnclarify(ticketOf(), target)),
  };

  const snapshot = (): string[] => inboxOrder(rows).map((candidate) => candidate.id);

  function ondecided(record: DecisionRecord): void {
    undo.offer(record);
    const summary =
      record.kind === "clarify"
        ? "You asked the agent for more context."
        : record.kind === "answer"
          ? "You sent your answer."
          : `You decided: ${record.label}.`;
    // The current question is still listed (open + answered), so the
    // order at decision time places it.
    const next = advanceTarget(snapshot(), target, new Set(walk(rows).map((candidate) => candidate.id)));
    if (next !== null) go(next);
    else caughtUp = summary;
  }

  function restored(qidBack: string): void {
    if (qidBack === target) caughtUp = null;
    else go(qidBack);
  }

  // --- keys -------------------------------------------------------------------------

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest?.("input, textarea, select, [contenteditable]");
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented || typingInto(event)) return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (help.open || palette.open) return; // a modal owns the keyboard
    const live = row !== undefined && caughtUp === null;
    switch (event.key) {
      case "j":
      case "ArrowRight":
        if (!live || position.next === null) return;
        go(position.next);
        break;
      case "k":
      case "ArrowLeft":
        if (!live || position.prev === null) return;
        go(position.prev);
        break;
      case "o":
        if (!row) return;
        openTicket();
        break;
      case "u":
        if (undo.current === null) return;
        void undo.run().then((qidBack) => {
          if (qidBack !== null) restored(qidBack);
        });
        break;
      case "Escape":
        back();
        break;
      default:
        return;
    }
    event.preventDefault();
  }
</script>

<svelte:window onkeydown={onKeydown} />

<section class="page" data-testid="question-page" data-qid={target}>
  <nav class="nav" aria-label="Question navigation">
    <a class="back" href={inboxPath} data-testid="qp-back" onclick={back}>← Questions</a>
  </nav>

  {#if inbox.error && !inbox.data}
    <p class="error" data-testid="qp-error">{(inbox.error as Error).message}</p>
  {:else if caughtUp !== null}
    <article class="doc caught" data-testid="qp-caught-up">
      <h1 class="tk-page-title">All caught up</h1>
      <p>{caughtUp}</p>
      <p class="muted">No other question is waiting on you in {projectCode}.</p>
      <a class="tk-btn tk-btn-secondary" href={inboxPath} onclick={back}>← Questions</a>
    </article>
  {:else if missing}
    <article class="doc" data-testid="qp-notfound">
      <h1 class="tk-page-title">No question {target} in {projectCode}</h1>
      <a class="tk-btn tk-btn-secondary" href={inboxPath} onclick={back}>← Questions</a>
    </article>
  {:else if row === undefined}
    <div class="doc" data-testid="qp-loading" role="status">
      <span class="tk-skel-line" style="width:40%"></span>
      <span class="tk-skel-line" style="width:80%"></span>
    </div>
  {:else}
    <article class="qdoc" data-testid="qp-doc" data-status={row.status}>
      {#if banner}
        <p class="banner" data-testid="qp-banner" role="status">
          {banner.text}
          {#if banner.next && position.next !== null}
            · <button type="button" class="tk-btn tk-btn-ghost tk-btn-sm" data-testid="qp-banner-next" onclick={() => go(position.next)}
              >Next →</button
            >
          {/if}
        </p>
      {/if}
      {#if row.ticket_deleted}
        <p class="banner" data-testid="qp-deleted">The ticket {row.ticket} is deleted, so this question is read-only.</p>
      {/if}
      {#if row.status === "resolved"}
        <p class="banner" data-testid="qp-resolved">
          Resolved — this decision is final here. To change it, reopen it from
          <a
            href={detailFocusLink(projectCode, row.ticket, row.id)}
            aria-label={`Open ticket ${row.ticket}: ${row.ticket_title}`}
            onclick={(event) => {
              if (!isPlainClick(event)) return;
              event.preventDefault();
              openTicket();
            }}>{row.ticket}</a
          >.
        </p>
      {/if}

      <DecisionPanel
        view={row}
        code={projectCode}
        {assetUrls}
        actions={readOnly ? undefined : actions}
        {nav}
        onopenticket={(ticket) => router.go(ticket === row?.ticket ? detailFocusLink(projectCode, ticket, target) : `/${projectCode}/t/${encodeURIComponent(ticket)}`)}
        {ondecided}
        keys
        layout={coarse ? "phone" : "panel"}
        headingLevel={1}
      />
    </article>
  {/if}
  <UndoToast onundone={restored} />
</section>

<style>
  .page {
    margin: 0 auto;
    max-width: 760px;
    min-width: 0;
  }
  .nav {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    justify-content: space-between;
    margin-bottom: var(--tk-space-3);
  }
  .back {
    color: var(--tk-text-muted);
    text-decoration: none;
  }
  .back:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .doc {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 12px;
    min-width: 0;
    padding: var(--tk-space-4) var(--tk-space-5);
  }
  .banner {
    background: color-mix(in srgb, var(--tk-accent) 10%, transparent);
    border-radius: var(--tk-radius);
    font-size: var(--tk-font-size-sm);
    margin: 0 0 var(--tk-space-3);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  /* The decision panel draws its own cards and strips on the page. */
  .qdoc {
    min-width: 0;
  }
  .caught p {
    margin: var(--tk-space-2) 0;
  }
  .muted {
    color: var(--tk-text-muted);
  }
  .error {
    color: var(--tk-danger);
  }
  @media (max-width: 48rem) {
    .doc {
      padding: var(--tk-space-3);
    }
  }
</style>
