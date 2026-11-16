<script lang="ts">
  // The question page (/:code/q/:qid, TCK-7v8m) — one question read like a
  // short design doc with the decision inline (the layout agreed
  // 2026-11-14): a header (← Questions, prev/next with "N of M open", the
  // ticket, blocking, asker, age), then QuestionDecision (question,
  // Context, one full-width section per option with its own Approve, and
  // "None of these, or not sure").
  //
  // - It reads the SAME cache entry as the inbox, so prev/next needs no
  //   fetch; a qid not in that list costs one lazy resolved-inbox call
  //   (read-only, or "No question …"). A legacy `q-000045` redirects to
  //   its live id through `was`.
  // - After a decision it advances at once to the next question waiting
  //   on you (lib/questionWalk.ts), or shows All caught up. A multiple
  //   choice question advances on "Done → next" only.
  // - Live updates refetch in place and never move the reader: a banner
  //   says what changed elsewhere (answered, handed back, edited).
  // - Keys (lib/questionKeys.ts): j/→ k/← walk, 1–9 pick, Enter approves
  //   the pick, o opens the ticket, Esc drops the pick then goes back.
  import { tick, untrack } from "svelte";
  import {
    questionAnswer,
    questionApprove,
    questionClarify,
    questionUnapprove,
    questionUnclarify,
    questionsInbox,
  } from "../api/questions.ts";
  import { ConflictError } from "../api/envelope.ts";
  import type { AssetRow, QuestionInboxData, QuestionInboxRow, QuestionView } from "../api/types.ts";
  import { invalidate, projectKey, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import { absoluteStamp, ageAgo, decisionDate, detailFocusLink, questionPageLink } from "../lib/questions.ts";
  import { advanceTarget, inboxOrder, inWalk, walk, walkPosition } from "../lib/questionWalk.ts";
  import { questionKey } from "../lib/questionKeys.ts";
  import { assetUrlMap, mentionsAssets, useTicketAssets } from "../lib/assetUrls.ts";
  import { help } from "../lib/help.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import QuestionDecision from "../components/QuestionDecision.svelte";
  import QuestionOutcome from "../components/QuestionOutcome.svelte";
  import type { QuestionActions } from "../lib/questions.ts";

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
  // TCK-y72z: the meta line's decision date (approvals included).
  const decided = $derived(row ? decisionDate(row) : null);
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

  /** The decision just recorded, when nothing is left to walk to. */
  let caughtUp = $state<string | null>(null);

  function advance(snapshot: string[], summary: string): void {
    const next = advanceTarget(snapshot, target, new Set(walk(rows).map((candidate) => candidate.id)));
    if (next !== null) go(next);
    else caughtUp = summary;
  }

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
  let pick = $state<number | null>(null);

  $effect(() => {
    const current = row;
    if (current === undefined) return;
    untrack(() => {
      const now = sigOf(current);
      const before = baseline;
      baseline = now;
      if (before === null || sameSig(before, now)) return;
      if (before.options !== now.options) pick = null;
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
  async function write(send: () => Promise<QuestionView>): Promise<void> {
    try {
      baseline = sigOf(await send());
    } catch (cause) {
      if (!(cause instanceof ConflictError)) throw cause;
      baseline = null;
    } finally {
      invalidate("/api/questions");
    }
    banner = null;
  }

  const snapshot = (): string[] => inboxOrder(rows).map((candidate) => candidate.id);

  const actions: QuestionActions = {
    approve: async (n) => {
      if (!row) return;
      const { ticket, multiple } = row;
      const text = row.suggestions[n - 1]?.text ?? "";
      const before = snapshot();
      await write(() => questionApprove(ticket, target, n));
      pick = null;
      if (!multiple) advance(before, `You approved option ${n} — ${text}.`);
    },
    unapprove: async (n) => {
      if (!row) return;
      const ticket = row.ticket;
      await write(() => questionUnapprove(ticket, target, n));
      pick = null;
    },
    answer: async (text) => {
      if (!row) return;
      const ticket = row.ticket;
      const before = snapshot();
      await write(() => questionAnswer(ticket, target, text));
      advance(before, "You sent your answer.");
    },
    clarify: async (note) => {
      if (!row) return;
      const ticket = row.ticket;
      const before = snapshot();
      await write(() => questionClarify(ticket, target, note));
      advance(before, "You asked the agent for more context.");
    },
    unclarify: async () => {
      if (!row) return;
      const ticket = row.ticket;
      await write(() => questionUnclarify(ticket, target));
    },
    done: () => {
      const approved = (row?.suggestions ?? []).flatMap((s, index) => (s.approved ? [index + 1] : []));
      advance(snapshot(), `You approved option${approved.length === 1 ? "" : "s"} ${approved.join(", ")}.`);
    },
  };

  // --- keys -------------------------------------------------------------------------

  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target as Element | null;
    return !!el?.closest?.("input, textarea, select, [contenteditable]");
  }

  async function focusPick(index: number): Promise<void> {
    await tick();
    const section = document.querySelector(`[data-testid="q-option"][data-idx="${index}"]`);
    if (section && typeof section.scrollIntoView === "function") section.scrollIntoView({ block: "nearest" });
    section?.querySelector<HTMLButtonElement>("button")?.focus();
  }

  function onKeydown(event: KeyboardEvent): void {
    if (event.defaultPrevented || typingInto(event)) return;
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    if (help.open || palette.open) return; // a modal owns the keyboard
    // A focused link/button owns its own Enter (the picked option's
    // button is focused, so Enter there IS the approve).
    if (event.key === "Enter" && (event.target as Element | null)?.closest?.("a, button")) return;
    const live = row !== undefined && caughtUp === null;
    const action = questionKey(event.key, {
      options: live ? row.suggestions : [],
      multiple: row?.multiple === true,
      actionable: live && !readOnly,
      pick,
      hasPrev: live && position.prev !== null,
      hasNext: live && position.next !== null,
    });
    switch (action.kind) {
      case "none":
        return;
      case "prev":
        go(position.prev);
        break;
      case "next":
        go(position.next);
        break;
      case "pick":
        pick = action.index;
        void focusPick(action.index);
        break;
      case "approve":
        void actions.approve(action.index + 1).catch(() => undefined);
        break;
      case "unapprove":
        void actions.unapprove?.(action.index + 1).catch(() => undefined);
        break;
      case "open":
        if (!row) return;
        openTicket();
        break;
      case "unpick":
        pick = null;
        (document.activeElement as HTMLElement | null)?.blur?.();
        break;
      case "back":
        back();
        break;
    }
    event.preventDefault();
  }

  const stateLabel: Record<string, string> = {
    answered: "answered",
    waiting: "waiting on agent",
    resolved: "resolved",
  };
</script>

<svelte:window onkeydown={onKeydown} />

{#snippet walker(where: string)}
  <span class="walk" data-testid={`qp-walk-${where}`}>
    <button
      type="button"
      class="tk-btn tk-btn-secondary step"
      aria-label="Previous question"
      data-testid="qp-prev"
      disabled={position.prev === null || caughtUp !== null}
      onclick={() => go(position.prev)}>‹</button
    >
    <span class="pos" data-testid="qp-position">
      {#if position.n !== null}
        {position.n} of {position.m} open
      {:else}
        {stateLabel[position.state]} · {position.m} open
      {/if}
    </span>
    <button
      type="button"
      class="tk-btn tk-btn-secondary step"
      aria-label="Next question"
      data-testid="qp-next"
      disabled={position.next === null || caughtUp !== null}
      onclick={() => go(position.next)}>›</button
    >
  </span>
{/snippet}

<section class="page" data-testid="question-page" data-qid={target}>
  <nav class="nav" aria-label="Question navigation">
    <a class="back" href={inboxPath} data-testid="qp-back" onclick={back}>← Questions</a>
    {#if row && caughtUp === null}
      {@render walker("top")}
    {/if}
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
    <article class="doc" data-testid="qp-doc" data-status={row.status}>
      <p class="meta" data-testid="qp-meta">
        <a
          class="mono"
          href={detailFocusLink(projectCode, row.ticket, row.id)}
          data-testid="qp-ticket"
          onclick={(event) => {
            if (!isPlainClick(event)) return;
            event.preventDefault();
            openTicket();
          }}>{row.ticket}</a
        >
        · <span data-testid="qp-ticket-title">{row.ticket_title}</span>
        {#if row.blocking}· <span class="warn" data-testid="qp-blocking">blocking</span>{/if}
        {#if row.asked_by}· <span data-testid="qp-asker">asked by {row.asked_by}</span>{/if}
        · <span title={absoluteStamp(row.date)}>asked {ageAgo(row.date)}</span>
        {#if row.status !== "open" && decided}· <span title={absoluteStamp(decided)} data-testid="qp-decided"
            >{row.status === "resolved" ? "resolved" : "answered"} {ageAgo(decided)}</span
          >{/if}
        {#if row.ticket_deleted}· <span class="warn">ticket deleted</span>{/if}
      </p>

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
      {#if row.status === "resolved"}
        <p class="banner" data-testid="qp-resolved">
          Resolved — this decision is final here. To change it, reopen it from
          <a href={detailFocusLink(projectCode, row.ticket, row.id)} onclick={(event) => {
            if (!isPlainClick(event)) return;
            event.preventDefault();
            openTicket();
          }}>{row.ticket}</a>.
        </p>
      {/if}

      <QuestionDecision view={row} {assetUrls} actions={readOnly ? undefined : actions} {pick} headingLevel={1} />

      {#if row.status !== "open"}
        <!-- TCK-y72z: the shared outcome block (options, free answer, note). -->
        <QuestionOutcome view={row} {assetUrls} />
      {/if}
    </article>

    <!-- Mobile: the header's prev/next again, under the decision. -->
    <nav class="bottom" aria-label="Question navigation (bottom)">
      {@render walker("bottom")}
    </nav>
  {/if}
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
  .walk {
    align-items: center;
    display: inline-flex;
    gap: var(--tk-space-2);
  }
  .pos {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    white-space: nowrap;
  }
  .step {
    min-width: 2rem;
  }
  .doc {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: 12px;
    min-width: 0;
    padding: var(--tk-space-4) var(--tk-space-5);
  }
  .meta {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    overflow-wrap: anywhere;
  }
  .meta a {
    color: var(--tk-accent);
    text-decoration: none;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .warn {
    color: var(--tk-status-doing-ink);
  }
  .banner {
    background: color-mix(in srgb, var(--tk-accent) 10%, transparent);
    border-radius: var(--tk-radius);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-2) 0 0;
    padding: var(--tk-space-1) var(--tk-space-2);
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
  /* The bottom bar is for touch: a fine pointer has the header and j/k. */
  .bottom {
    display: none;
  }
  @media (pointer: coarse) {
    .bottom {
      display: flex;
      justify-content: center;
      margin-top: var(--tk-space-3);
    }
  }
  @media (max-width: 48rem) {
    .doc {
      padding: var(--tk-space-3);
    }
  }
</style>
