<script lang="ts">
  // The question page (/:code/q/:qid, TCK-7v8m) — one question in the
  // decision panel (TCK-paa6): ← Questions, then DecisionPanel with the
  // walk's prev/next and "N of M" in its top row, the ticket line, the
  // option cards and Decide. TCK-t8a2: it is the inbox's single-question
  // host and its phone layout (mockup section 8).
  //
  // - It reads the SAME cache entry as the inbox, so prev/next needs no
  //   fetch; a qid not in that list costs one lazy resolved-inbox call
  //   (read-only, or "No question …"). A legacy `q-000045` redirects to
  //   its live id through `was`.
  // - The walk is the inbox's To decide list in triage order
  //   (lib/questionWalk.ts), so N of M matches the list.
  // - After a decision it offers undo (8 s, `u`) and, after ADVANCE_MS,
  //   moves to the next question to decide, or shows the inbox's "Nothing
  //   to decide". The undo store is module level, so the toast survives
  //   the per-qid remount; an undo walks back to the restored question.
  // - Live updates refetch in place and never move the reader: a banner
  //   says what changed elsewhere (answered, handed back, edited).
  // - Phone (pointer: coarse or ≤ 48rem): the panel's top row is `qid · N
  //   of M · Ticket`, and prev/next sit only in the sticky bottom bar
  //   around Decide.
  // - Keys (lib/inboxKeys.ts `pageKey`): the panel owns 1–9, Enter, a, c
  //   and a box's Esc; the page keeps j/→ k/← (walk), o (the ticket), u
  //   (undo) and Esc (back).
  // - TCK-srfk: "Open ticket" (phone: "Ticket"), the ticket-line id, a
  //   linkified id and `o` open the ticket in the peek drawer (`?peek=`,
  //   lib/peek.svelte.ts), "opened from <qid>", full screen at ≤ 48rem.
  //   Esc order: a panel box, then the drawer (focus back to its opener),
  //   then back to the inbox. Keys typed inside the drawer stay its own.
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
  import { layout } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { actorText } from "../lib/actor.ts";
  import { detailFocusLink, questionMarkdown, questionPageLink } from "../lib/questions.ts";
  import {
    ADVANCE_MS,
    advanceTarget,
    inWalk,
    toDecide,
    triageOrder,
    waitingOnAgent,
    walk,
    walkPosition,
  } from "../lib/questionWalk.ts";
  import { pageKey } from "../lib/inboxKeys.ts";
  import type { DecisionActions, DecisionRecord } from "../lib/decisionModel.ts";
  import { undo, type UndoOffer } from "../lib/undo.svelte.ts";
  import { assetIndex, assetUrlMap, mentionsAssets, useTicketAssets } from "../lib/assetUrls.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import AssetViewerHost from "../components/AssetViewerHost.svelte";
  import DecisionPanel from "../components/DecisionPanel.svelte";
  import NothingToDecide from "../components/NothingToDecide.svelte";
  import UndoToast from "../components/UndoToast.svelte";
  import PeekDrawer from "../components/PeekDrawer.svelte";
  import { createPeek, inDrawer, openerFor } from "../lib/peek.svelte.ts";
  import type { ProjectFeed } from "../events/feed.svelte.ts";

  let { code, qid, feed }: { code: string; qid: string; feed: ProjectFeed } = $props();

  const projectCode = untrack(() => code);
  const target = untrack(() => qid);
  const inboxPath = `/${projectCode}/q`;

  const inbox = useQuery<QuestionInboxData>(
    projectKey(projectCode, "/api/questions?status=open&status=answered"),
    () => questionsInbox(projectCode, ["open", "answered"]),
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
      questionsInbox(projectCode, ["resolved"])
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
  const wantsAssets = $derived(row !== undefined && mentionsAssets(...questionMarkdown(row)));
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
  const assetRows = $derived(assets ? assetIndex(assets.data?.assets) : undefined);
  /** The embed the viewer is open at (TCK-xfx1). */
  let viewing = $state<string | null>(null);

  // --- walking --------------------------------------------------------------------

  function go(qidTo: string | null): void {
    if (qidTo === null) return;
    cancelAdvance();
    router.replace(questionPageLink(projectCode, qidTo));
  }

  function back(event?: MouseEvent): void {
    if (event && !isPlainClick(event)) return;
    event?.preventDefault();
    router.go(inboxPath);
  }

  // The ticket drawer (TCK-srfk): the panel stays live beside it.
  const peek = createPeek({ restoreFocus: true });

  function openTicket(ticket: string | undefined = row?.ticket): void {
    if (ticket !== undefined) peek.show(ticket, openerFor());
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
    pos: position.n !== null ? `${position.n} of ${position.m}` : `${stateLabel[position.state]} · ${position.m} to decide`,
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
        const by = current.edited_by ? actorText(current.edited_by) : "the agent";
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
    approve: (n) => write(() => questionApprove(projectCode, ticketOf(), target, n)),
    unapprove: (n) => write(() => questionUnapprove(projectCode, ticketOf(), target, n)),
    answer: (text) => write(() => questionAnswer(projectCode, ticketOf(), target, text)),
    unanswer: () => write(() => questionUnanswer(projectCode, ticketOf(), target)),
    clarify: (note) => write(() => questionClarify(projectCode, ticketOf(), target, note)),
    unclarify: () => write(() => questionUnclarify(projectCode, ticketOf(), target)),
  };

  let advanceTimer: ReturnType<typeof setTimeout> | null = null;

  function cancelAdvance(): void {
    if (advanceTimer !== null) clearTimeout(advanceTimer);
    advanceTimer = null;
  }

  $effect(() => cancelAdvance);

  function ondecided(record: DecisionRecord): void {
    undo.offer(record);
    const summary =
      record.kind === "clarify"
        ? "You asked the agent for more context."
        : record.kind === "answer"
          ? "You sent your answer."
          : `You decided: ${record.label}.`;
    // The To decide order at decision time, with the current question in
    // its place (a refetch may already have moved it out).
    const snapshot = triageOrder(rows.filter((candidate) => toDecide(candidate) || candidate.id === target)).map(
      (candidate) => candidate.id,
    );
    cancelAdvance();
    advanceTimer = setTimeout(() => {
      advanceTimer = null;
      const live = walk(rows).map((candidate) => candidate.id);
      const next = advanceTarget(snapshot, target, live);
      if (next !== null) go(next);
      else caughtUp = summary;
    }, ADVANCE_MS);
  }

  function restored(offer: UndoOffer): void {
    if (offer.project !== projectCode) return; // decided in another project
    cancelAdvance();
    if (offer.qid === target) caughtUp = null;
    else go(offer.qid);
  }

  const waitingCount = $derived(rows.filter(waitingOnAgent).length);

  // --- keys -------------------------------------------------------------------------

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest?.("input, textarea, select, [contenteditable]");
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented) return;
    if (help.open || palette.open || viewing !== null) return; // a modal owns the keyboard
    if (peek.onEscape(event) || inDrawer(event)) return; // the drawer's keys
    if (typingInto(event)) return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const action = pageKey(event.key, {
      prev: position.prev,
      next: position.next,
      live: row !== undefined && caughtUp === null,
      loaded: row !== undefined,
      canUndo: undo.current !== null,
    });
    switch (action.kind) {
      case "none":
        return;
      case "go":
        go(action.id);
        break;
      case "open":
        openTicket();
        break;
      case "undo":
        void undo.run().then((offer) => {
          if (offer !== null) restored(offer);
        });
        break;
      case "back":
        cancelAdvance();
        back();
        break;
    }
    event.preventDefault();
  }
</script>

<svelte:window onkeydown={onKeydown} onpopstate={peek.onPopState} />

<section class="page" class:docked={peek.id !== null && layout.docks} data-testid="question-page" data-qid={target}>
  <nav class="nav" aria-label="Question navigation">
    <a class="back" href={inboxPath} data-testid="qp-back" onclick={back}>← Questions</a>
  </nav>

  {#if inbox.error && !inbox.data}
    <p class="error" data-testid="qp-error">{(inbox.error as Error).message}</p>
  {:else if caughtUp !== null}
    <article class="doc caught" data-testid="qp-caught-up">
      <NothingToDecide
        where={`in ${projectCode}`}
        waiting={waitingCount}
        onshowwaiting={() => router.go(`${inboxPath}?tab=waiting`)}
      >
        <p class="summary" data-testid="qp-caught-summary">{caughtUp}</p>
      </NothingToDecide>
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
              if (row) router.go(detailFocusLink(projectCode, row.ticket, row.id));
            }}>{row.ticket}</a
          >.
        </p>
      {/if}

      <DecisionPanel
        view={row}
        code={projectCode}
        {assetUrls}
        assets={assetRows}
        onOpenAsset={(aid) => (viewing = aid)}
        actions={readOnly ? undefined : actions}
        {nav}
        onopenticket={(ticket) => openTicket(ticket)}
        {ondecided}
        keys
        layout={coarse ? "phone" : "panel"}
        headingLevel={1}
      />
    </article>
  {/if}
  {#if peek.id !== null}
    <PeekDrawer
      code={projectCode}
      id={peek.id}
      {feed}
      onclose={peek.close}
      onopenticket={(ticket) => openTicket(ticket)}
      from={row?.id ?? target}
      docked
    />
  {/if}
  <UndoToast onundone={restored} />
  {#if viewing !== null && row}
    <AssetViewerHost
      ticketId={row.ticket}
      code={projectCode}
      assets={assets?.data?.assets ?? []}
      aid={viewing}
      onMove={(aid) => (viewing = aid)}
      onClose={() => (viewing = null)}
    />
  {/if}
</section>

<style>
  .page {
    margin: 0 auto;
    max-width: 760px;
    min-width: 0;
  }
  /* TCK-srfk: with the ticket drawer docked (see PeekDrawer), the page
     moves left and yields the drawer's width. */
  .page.docked {
    margin-left: 0;
    margin-right: max(0px, calc(min(44rem, (100vw - var(--shell-side, 0px)) / 2) - (100vw - var(--shell-side, 0px) - 100%) / 2 + var(--tk-space-3)));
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
  .summary {
    margin: 0;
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
