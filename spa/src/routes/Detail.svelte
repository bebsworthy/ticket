<script lang="ts">
  // Detail route (/:code/t/:id) — the ticket editor (TCK-0025): a tabbed
  // source/preview split over the CANONICALIZED draft (the ADR port's
  // canonicalizeDocument twin — what the preview shows is what a save
  // lands), explicit Save (PUT desc|spec|report) with the mutation-summary toast
  // (incl. the re-anchor counts), a localStorage crash guard, and the
  // last-write-wins concurrency etiquette (clean pane → silent refetch,
  // dirty pane → sticky "changed externally" banner, sidebar always live
  // via optimistic PATCHes with rollback + the board's currency guard).
  // The relations panel is the shared RelationsPanel (TCK-0028 embeds the
  // same component); the Questions tab is the human's answering surface
  // (TCK-0027): status-grouped questions with approve/answer/resolve.
  //
  // TCK-0099 (detail UX pass): a `CODE / status / ID` breadcrumb leads the
  // header; the doc pane's actions live in ONE sticky toolbar at its top
  // (read: Edit · Copy brief · threads chip; edit: Save · Revert · Done)
  // with the comments filter at its right edge, and `e` starts an edit
  // session on the active document; a Comments tab lists every thread
  // beside Questions; question text and suggestions render inline
  // markdown; questions decide in the shared DecisionPanel (TCK-paa6); the sync internals
  // sit behind a quiet Details disclosure at the sidebar's foot.
  //
  // TCK-c04z: a soft-deleted ticket (the show payload's `deleted`) renders
  // a deleted banner with Restore and every pane read-only — one
  // `isDeleted` flag, so a refetch (SSE `deleted`/`restored`) flips the
  // page both ways. The server still accepts writes; this is a UI guard.
  //
  // TCK-srfk: with questions to decide, a banner above the tabs (`N open
  // questions · <first> · Decide`) opens the DecisionPanel as a side
  // column (`?decide=<qid>`, one history entry, Back or Esc closes it):
  // the page narrows, nothing is dimmed, and under 900px the column
  // stacks below. A decision offers undo and, after ADVANCE_MS, moves to
  // this ticket's next question, closing after the last. Embedded in a
  // question's drawer (`fromQuestion`), the header names the question
  // instead: `N open questions · you are deciding <qid>`.
  import { tick, untrack } from "svelte";
  import {
    contentGet,
    contentSet,
    taskBrief,
    taskChain,
    taskRestore,
    taskShow,
    taskUpdate,
  } from "../api/tasks.ts";
  import {
    questionAnswer,
    questionApprove,
    questionClarify,
    questionReopen,
    questionResolve,
    questionUnanswer,
    questionUnapprove,
    questionUnclarify,
    questionsList,
  } from "../api/questions.ts";
  import { themesList, syncAudit } from "../api/registry.ts";
  import { useQuery, invalidate, projectKey, type QueryEntry } from "../state/queries.svelte.ts";
  import { ConflictError, isStaleWrite, staleCurrentRevision } from "../api/envelope.ts";
  import { enqueueWrite } from "../lib/writeQueue.ts";
  import type {
    ContentData,
    ContentSetData,
    ContentTarget,
    QuestionListData,
    QuestionView,
    TaskBriefData,
    TaskChainData,
    TaskShowData,
    ThemeRow,
  } from "../api/types.ts";
  import { invalidateTaskLists, type ProjectFeed, type SseEvent } from "../events/feed.svelte.ts";
  import { copyText } from "../lib/clipboard.ts";
  import { layout } from "../lib/layout.svelte.ts";
  import { isPlainClick, router } from "../lib/router.svelte.ts";
  import type { TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import { palette } from "../lib/palette.svelte.ts";
  import { help } from "../lib/help.svelte.ts";
  import { STATUS_ORDER, statusColor } from "../lib/statusColor.ts";
  import {
    absoluteStamp,
    ageAgo,
    ageOf,
    decisionDate,
    groupQuestions,
    parseQuestionsParams,
    questionPageLink,
    resolveFocusQid,
  } from "../lib/questions.ts";
  import { formatRelease, parseRelease } from "../lib/release.ts";
  import {
    EditorPane,
    applyMetaResponse,
    claimMetaPatch,
    formatContentSummary,
    isCurrentMetaPatch,
    layerMeta,
    rollbackMetaPatch,
    type MetaField,
    type MetaOverrides,
    type MetaValue,
  } from "../lib/editor.svelte.ts";
  import {
    blockedLine,
    blockerAction,
    noSpecLine,
    openBlockers,
    specEditHref,
    todoWithoutSpec,
  } from "../lib/advice.ts";
  import { DOC_NAMES, docTitle, isDocument, perDocument } from "../lib/documents.ts";
  import { fixFor, hintsOf, hintTexts, type FixAction } from "../lib/parents.ts";
  import { reasonTarget, type ReasonTarget } from "../lib/reason.ts";
  import { notesOn } from "../lib/statusNotes.ts";
  import { newTicketIn, originOf, views } from "../lib/ticketViews.svelte.ts";
  import { consumeRestore, detailCommands } from "../lib/detailCommands.svelte.ts";
  import { holdOf } from "../lib/lease.ts";
  import { currentTime } from "../state/now.svelte.ts";
  import ActorLabel from "../components/ActorLabel.svelte";
  import ToastReason from "../components/ToastReason.svelte";
  import AnswerText from "../components/AnswerText.svelte";
  import CommentableDoc from "../components/CommentableDoc.svelte";
  import RelationsPanel from "../components/RelationsPanel.svelte";
  import AssetsPanel from "../components/assets/AssetsPanel.svelte";
  import AssetActions from "../components/assets/AssetActions.svelte";
  import AssetCaption from "../components/assets/AssetCaption.svelte";
  import { theme as colorTheme } from "../lib/theme.svelte.ts";
  import { removals } from "../lib/assetRemoval.svelte.ts";
  import { assetIndex, assetUrlMap } from "../lib/assetUrls.ts";
  import { steady } from "../lib/steady.ts";
  import { acceptFiles, insertAtCaret, placeholdersConfirmed, type InsertSurface } from "../lib/textInsert.ts";
  import AssetPicker from "../components/AssetPicker.svelte";
  import type { AssetRow } from "../api/types.ts";
  import SimilarPanel from "../components/SimilarPanel.svelte";
  import ConflictCommands from "../components/ConflictCommands.svelte";
  import MarkdownView from "../components/MarkdownView.svelte";
  import DecisionPanel from "../components/DecisionPanel.svelte";
  import QuestionOutcome from "../components/QuestionOutcome.svelte";
  import type { DecisionActions, DecisionRecord } from "../lib/decisionModel.ts";
  import UndoToast from "../components/UndoToast.svelte";
  import { undo, type UndoOffer } from "../lib/undo.svelte.ts";
  import { createPeek } from "../lib/peek.svelte.ts";
  import { ADVANCE_MS, advanceTarget, inboxOrder, toDecide } from "../lib/questionWalk.ts";
  import { displayQuestion } from "../lib/questionLegacy.ts";
  import {
    COMMENT_FILTERS,
    commentThreads,
    filterFlags,
    firstThread,
    openCommentCount,
    visibleComments,
    type CommentFilter,
  } from "../lib/commentDoc.ts";
  import type { CommentView } from "../api/types.ts";

  let {
    code,
    id,
    feed,
    embedded = false,
    fromQuestion,
    onopenticket,
  }: {
    code: string;
    id: string;
    feed: ProjectFeed;
    /** TCK-0111: rendered inside the board's peek drawer — single-column
     * layout, and Esc belongs to the board (it closes the peek). */
    embedded?: boolean;
    /** TCK-srfk: embedded in a question's ticket drawer — the qid being
     * decided, named in the header in place of the decide banner. */
    fromQuestion?: string;
    /** TCK-ag4w: the drawer's host shows another ticket in it. Without it a
     * ticket reference goes to that ticket's page. */
    onopenticket?: (id: string) => void;
  } = $props();

  // Query keys capture the id and project ONCE (the shell remounts this
  // component per navigation via `{#key route}`); `untrack` keeps the
  // capture explicit. Keys are project-scoped (GATE-3 hardening) — the
  // ticket family is inherently id-scoped (ids embed the shortcode), but
  // uniform projectKey'd entries close the class for every surface.
  const ticketId = untrack(() => id);
  const projectCode = untrack(() => code);
  const key = (path: string): string => projectKey(projectCode, path);

  const show = useQuery<TaskShowData>(key(`/api/tasks/${ticketId}`), () => taskShow(ticketId));
  // TCK-c04z: the ONE read-only switch (see the header note).
  const isDeleted = $derived(show.data?.deleted === true);
  /** TCK-ag4w: the references in this ticket's texts. */
  const refs = $derived<TicketRefs>({
    code: projectCode,
    self: show.data?.ticket.id ?? ticketId,
    onopen: onopenticket,
    readonly: isDeleted,
  });
  // TCK-0128: reached by a legacy alias (`/TCK/t/TCK-0042`) or a
  // non-canonical spelling — swap the URL for the canonical id the server
  // answered with (the route remounts on the canonical id, so every key,
  // event match and link below uses it). The peek drawer keeps its URL.
  $effect(() => {
    const canonical = show.data?.ticket.id;
    if (!embedded && canonical !== undefined && canonical !== ticketId) {
      router.replace(
        `/${encodeURIComponent(projectCode)}/t/${encodeURIComponent(canonical)}${location.search}${location.hash}`,
      );
    }
  });
  // TCK-071v: one fetched content per document (`lib/documents.ts`).
  const contents = perDocument((target) =>
    useQuery<ContentData>(key(`/api/tasks/${ticketId}/${target}`), () => contentGet(ticketId, target)),
  );
  const themes = useQuery<ThemeRow[]>(key("/api/themes"), themesList);
  // TCK-0088: filename → byte-route URL for the document
  // renderer's canonical `assets/<name>` image and link references (they
  // render on GitHub as mirror-relative links; here they rewrite to the API
  // route). One builder, `assetUrlMap` (via `assetBytesUrl`), so the URL names the project
  // (TCK-nmah: an <img src> sends no header).
  // TCK-hg07: the same map reaches every markdown surface here — the
  // editor preview, comment bodies and the Q&A text/suggestions.
  const assetUrls = $derived.by(steady(() => assetUrlMap(ticketId, projectCode, show.data?.assets)));

  // The transitive blocked-by path (TCK-0028): the sidebar's chain line.
  // Keyed under the ticket family so every task/link invalidation (SSE and
  // local — refreshLinks sweeps the `/api/tasks/<id>` prefix) refetches it.
  const chain = useQuery<TaskChainData>(key(`/api/tasks/${ticketId}/chain`), () =>
    taskChain(ticketId),
  );
  // The paste-ready agent briefing (TCK-0064): fetched eagerly under the
  // ticket-family prefix (every task/link invalidation sweep refetches it),
  // so Copy brief never waits on a cold fetch. TCK-c04z: only once the
  // ticket is known to be live — the route 404s on a tombstone — and
  // unmounted while it is deleted (a restore mounts it again).
  const briefWanted = $derived(show.data !== undefined && !isDeleted);
  let brief = $state<QueryEntry<TaskBriefData> | null>(null);
  $effect(() => {
    if (!briefWanted) return;
    const entry = untrack(() =>
      useQuery<TaskBriefData>(key(`/api/tasks/${ticketId}/brief`), () => taskBrief(ticketId)),
    );
    entry.mounted = true;
    brief = entry;
    return () => {
      entry.mounted = false;
      brief = null;
    };
  });

  // The Questions tab's three status lists (the ticket-scoped route takes
  // ONE status per call — the CLI `--status` surface). Keys live under the
  // ticket family prefix, so the feed's question events (and every local
  // mutation's invalidation sweep) refetch all three.
  const qOpen = useQuery<QuestionListData>(
    key(`/api/tasks/${ticketId}/questions?status=open`),
    () => questionsList(projectCode, ticketId, "open"),
  );
  const qAnswered = useQuery<QuestionListData>(
    key(`/api/tasks/${ticketId}/questions?status=answered`),
    () => questionsList(projectCode, ticketId, "answered"),
  );
  const qResolved = useQuery<QuestionListData>(
    key(`/api/tasks/${ticketId}/questions?status=resolved`),
    () => questionsList(projectCode, ticketId, "resolved"),
  );

  $effect(() => {
    const entries = [show, ...Object.values(contents), themes, chain, qOpen, qAnswered, qResolved];
    for (const entry of entries) entry.mounted = true;
    return () => {
      for (const entry of entries) entry.mounted = false;
    };
  });

  // --- the editor panes ------------------------------------------------------------

  const panes = perDocument((target) => new EditorPane(ticketId, target));
  const allPanes = Object.values(panes);
  const anyDirty = (): boolean => allPanes.some((pane) => pane.dirty);

  // --- the comment surface (TCK-0026) -------------------------------------------------
  //
  // The preview pane renders through CommentableDoc (one component for the
  // read view and the preview); the visible rows ride the show query (SSE
  // comment events invalidate `/api/tasks/<id>` — the prefix also covers
  // it — so highlights and the header count update live). Soft-removed
  // comments have no API listing (the CLI's `comment list --all` has no
  // route twin): the DELETE response is kept as a session tombstone,
  // visible only under the `show removed` toggle (deep-linkable via
  // `?all=1`).
  //
  // TCK-0099: the toggle folded into ONE comments filter with cumulative
  // levels — open (the default: resolved threads step out of the reading
  // view) → + resolved → + removed (`?all=1` still lands on the top
  // level). The doc overlays, the threads chip, and the Comments tab all
  // read the same filter.

  let commentFilter = $state<CommentFilter>(
    new URLSearchParams(location.search).get("all") === "1" ? "all" : "open",
  );
  const showRemoved = $derived(filterFlags(commentFilter).showRemoved);
  const showResolved = $derived(filterFlags(commentFilter).showResolved);
  let removedComments = $state<CommentView[]>([]);

  function noteRemoved(comment: CommentView): void {
    if (!removedComments.some((row) => row.id === comment.id)) {
      removedComments = [...removedComments, comment];
    }
  }

  // Server content -> panes: clean pane adopts (silent refetch), dirty
  // pane never merges (the sticky stale banner is the offer to reload).
  for (const pane of allPanes) {
    $effect(() => {
      const data = contents[pane.tab].data;
      if (data?.content !== undefined) pane.onServerContent(data.content, data.revision ?? null);
    });
  }

  /** TCK-0137: this view's own write moved the ticket `from` → `to`;
   * drafts based on `from` follow (our own write never stales them). */
  function rebasePanes(from: string | null | undefined, to: string): void {
    for (const pane of allPanes) pane.rebase(from, to);
    if (from && titleRevision === from) titleRevision = to;
  }

  /** TCK-0137: the stale-write toast (the write was refused, nothing
   * changed on the server). */
  const STALE_TEXT = "changed elsewhere — reload sources, or save again to overwrite";

  type Tab = ContentTarget | "comments" | "questions";
  // The Questions deep link (`?tab=questions&focus=q-000045`, the inbox's
  // row target): read ONCE at mount — the shell remounts per navigation.
  const deepLink = untrack(() => parseQuestionsParams(location.search));
  let tab = $state<Tab>(deepLink.tab ?? "desc");
  let focusQid = $state(deepLink.focus);

  // D4 (TCK-0035): the document reads by default — the split source/
  // preview editor appears only for explicit Edit sessions (`?edit=1`
  // deep-links straight in). A DIRTY pane forces editing back on so a
  // recovered draft can never hide behind the read view.
  let editing = $state(untrack(() => new URLSearchParams(location.search).get("edit") === "1"));

  $effect(() => {
    if (!editing && activePane?.dirty) editing = true;
  });

  // TCK-xfx1: where an asset inserted into a pane's source lands. An upload
  // holds its pane: the human may be on the other tab when it is in. Done
  // editing (or gone), the file just stays attached.
  let sourceArea = $state<HTMLTextAreaElement | null>(null);
  let gone = false;
  $effect(() => () => {
    gone = true;
  });
  const sourceSurface = (pane: EditorPane): InsertSurface => ({
    code: projectCode,
    ticket: ticketId,
    read: () => (gone || !editing || isDeleted ? null : pane.draft),
    write: (text) => pane.setDraft(text),
    area: () => (activePane === pane ? sourceArea : null),
  });
  const surfaces = perDocument((target) => sourceSurface(panes[target]));

  /** The document on screen (Comments and Questions have no pane). */
  const activePane = $derived(isDocument(tab) ? panes[tab] : null);

  /** Show `next`; `then` runs once it is shown. A dirty pane asks first
   * (TCK-hr1p). */
  function switchTab(next: Tab, then?: () => void): void {
    const show = (): void => {
      tab = next;
      then?.();
    };
    if (next !== tab && activePane?.dirty) {
      router.ask(`The ${tab} pane has unsaved changes — leave it? (kept as a draft)`, show);
    } else show();
  }

  // --- toasts ------------------------------------------------------------------------

  // TCK-0116: a toast may carry actions (the parent-hint fix).
  type ToastAction = { label: string; run: () => void; testid?: string };
  // TCK-s19b: `reason` is the change its Add reason is about; `held` while
  // that form is open.
  interface Toast {
    id: number;
    text: string;
    actions: ToastAction[];
    reason?: ReasonTarget;
    held?: boolean;
  }
  let toasts = $state<Toast[]>([]);
  let toastSeq = 0;

  /** Show a toast for `ms`; the result takes it down early. */
  function toast(
    text: string,
    actions: ToastAction[] = [],
    ms = actions.length > 0 ? 9000 : 6000,
    reason?: ReasonTarget,
  ): () => void {
    const id = ++toastSeq;
    toasts = [...toasts, { id, text, actions, reason }];
    setTimeout(() => {
      toasts = toasts.filter((row) => row.id !== id || row.held);
    }, ms);
    return () => dismissToast(id);
  }

  function dismissToast(id: number): void {
    toasts = toasts.filter((row) => row.id !== id);
  }

  // --- advice (TCK-0116, TCK-ma7j, TCK-8aa8) ------------------------------------------------

  /** A mutation response carried §4.4 parent hints, left a ticket in todo
   * without a spec or started a blocked one: toast the message, with a
   * one-click fix built from the first hint, the two ways out of a missing
   * spec and the way to the blocker. False when it carried none. */
  function showHints(data: unknown): boolean {
    const hints = hintsOf(data);
    const bare = todoWithoutSpec(data);
    const started = openBlockers(data);
    if (hints.length === 0 && bare.length === 0 && started.length === 0) return false;
    const actions: ToastAction[] = [];
    const id = bare[0];
    if (id !== undefined) {
      actions.push(
        { label: "Write spec", run: () => writeSpec(id), testid: "toast-write-spec" },
        {
          label: "Move to backlog",
          run: () => void applyFix({ parent: id, to: "backlog" }),
          testid: "toast-park",
        },
      );
    }
    const open = blockerAction(started);
    if (open) {
      actions.push({
        label: open.label,
        run: () => router.go(`/${projectCode}/t/${encodeURIComponent(open.id)}`),
        testid: "toast-open-blocker",
      });
    }
    if (hints.length > 0) {
      const fix = fixFor(hints[0]!);
      actions.push({ label: fix.label, run: () => void applyFix(fix), testid: "toast-fix" });
    }
    const lines = [
      ...(bare.length > 0 ? [noSpecLine(bare)] : []),
      ...(started.length > 0 ? [blockedLine(started)] : []),
      ...hintTexts(data),
    ];
    toast(lines.join("\n"), actions, undefined, reasonTarget(data));
    return true;
  }

  /** This ticket's spec in the editor, or another ticket's page. */
  function writeSpec(id: string): void {
    if (id !== ticketId) {
      router.go(specEditHref(id));
      return;
    }
    switchTab("spec", () => void startEditing());
  }

  /** The fix: move the parent to the suggestion — through patchMeta when
   * the parent is THIS ticket (optimistic, guarded), else a plain PATCH
   * plus the refreshes a parent move needs here (the family + lists). */
  async function applyFix(fix: Pick<FixAction, "parent" | "to">): Promise<void> {
    if (fix.parent === ticketId) {
      await patchMeta("status", fix.to);
      return;
    }
    try {
      const result = await taskUpdate(fix.parent, JSON.stringify({ status: fix.to }));
      invalidate(`/api/tasks/${fix.parent}`);
      invalidate(`/api/tasks/${ticketId}`);
      invalidateTaskLists();
      if (!showHints(result)) toast(`${fix.parent} → ${fix.to}`);
    } catch (error) {
      if (error instanceof ConflictError) {
        invalidate(`/api/tasks/${fix.parent}`);
        toast((error.data.warnings ?? []).join("; ") || "committed — needs attention");
      } else {
        toast((error as Error).message);
      }
    }
  }

  /** Where Esc and the breadcrumb go: the page this ticket was opened from
   * — in the peek, the view underneath (closing it). */
  const backHref = $derived(embedded ? views.home(projectCode) : originOf(projectCode).url);

  /** `+ New child`: the board's composer, preset to this parent (a board
   * or list under the peek has it; anywhere else goes there). */
  function newChild(): void {
    newTicketIn(projectCode, { parent: ticketId });
  }

  // --- the agent brief (TCK-0064) ------------------------------------------------------

  /** Copy the fetched briefing verbatim to the clipboard (the button is
   * disabled until the query lands, so the exact bytes are always there). */
  async function copyBrief(): Promise<void> {
    const text = brief?.data?.brief;
    if (text === undefined) return;
    try {
      await copyText(text);
      toast("briefing copied");
    } catch (error) {
      toast(`copy failed: ${(error as Error).message}`);
    }
  }

  /** TCK-0076: the id line's click — the clipboard gets the one-line
   * `<ID> — <title>` agent-prompt header (the q-000009 payload), never
   * the whole brief. Clipboard failure falls back to a toast carrying
   * the same bytes (Board's copyId contract). */
  async function copyIdLine(): Promise<void> {
    if (!ticket) return;
    const text = `${ticketId} — ${ticket.title}`;
    try {
      await copyText(text);
      toast(`copied ${text}`);
    } catch {
      toast(text);
    }
  }

  // --- the title edit (TCK-0077) -------------------------------------------------------

  let editingTitle = $state(false);
  let titleDraft = $state("");
  let renamingTitle = $state(false);
  let titleInputEl: HTMLInputElement | null = $state(null);

  function openTitleEdit(): void {
    if (!ticket || isDeleted) return;
    titleDraft = ticket.title;
    titleRevision = ticket.revision; // TCK-0137: what the rename is based on
    titleOverwrite = null;
    editingTitle = true;
  }

  $effect(() => {
    // The composer's contract: the editor IS intent — it mounts focused
    // with the current title preselected.
    if (editingTitle) {
      titleInputEl?.focus();
      titleInputEl?.select();
    }
  });

  /** The rename save (Enter / blur): the wire path, validation, mirror,
   * and SSE are the server's; this view registers its own revision so
   * the open panes never banner their own echo. A validation failure
   * toasts and keeps the editor open; a 409 committed, so it closes. */
  // TCK-0137: a rename refused as stale keeps the editor open; the next
  // save is the explicit overwrite against the reported current revision.
  let titleOverwrite = $state<string | null>(null);
  let titleRevision = $state<string | null>(null);

  async function saveTitle(): Promise<void> {
    if (!ticket || !editingTitle || renamingTitle || isDeleted) return;
    if (titleDraft === ticket.title) {
      editingTitle = false; // nothing changed — close quietly
      titleOverwrite = null;
      return;
    }
    renamingTitle = true;
    try {
      const result = await enqueueWrite(ticketId, () => {
        const expected = titleOverwrite ?? titleRevision ?? show.data?.ticket.revision;
        return taskUpdate(
          ticketId,
          JSON.stringify(expected ? { title: titleDraft, expect_revision: expected } : { title: titleDraft }),
        ).then((result) => ({ result, expected }));
      }).then(({ result, expected }) => {
        rebasePanes(expected, result.ticket.revision);
        return result;
      });
      knownRevs.add(result.ticket.revision);
      if (show.data) show.data = { ...show.data, ticket: result.ticket };
      editingTitle = false;
      titleOverwrite = null;
      toast(`renamed ${ticketId}`);
    } catch (error) {
      if (isStaleWrite(error)) {
        // Nothing was written: keep the draft and the editor open.
        titleOverwrite = staleCurrentRevision(error);
        invalidate(`/api/tasks/${ticketId}`);
        toast(STALE_TEXT);
      } else if (error instanceof ConflictError) {
        invalidate(`/api/tasks/${ticketId}`);
        toast((error.data.warnings ?? []).join("; ") || "committed — needs attention");
        editingTitle = false;
      } else {
        toast((error as Error).message);
      }
    } finally {
      renamingTitle = false;
    }
  }

  // --- the save flow ------------------------------------------------------------------

  let saving = $state(false);

  async function save(pane: EditorPane): Promise<void> {
    if (saving || !pane.dirty || isDeleted) return;
    if (!placeholdersConfirmed(pane.draft, pane.base)) return;
    saving = true;
    try {
      let data: ContentSetData;
      try {
        data = await enqueueWrite(ticketId, () =>
          contentSet(ticketId, pane.tab, pane.draft, pane.saveRevision),
        );
      } catch (error) {
        if (isStaleWrite(error)) {
          // TCK-0137: refused, nothing written — the draft stays; a save
          // made while stale is the explicit overwrite.
          pane.onStaleSave(staleCurrentRevision(error));
          invalidate(`/api/tasks/${ticketId}`);
          toast(STALE_TEXT);
          return;
        }
        if (error instanceof ConflictError) {
          // 409 ok:true — the write COMMITTED with drift remaining: the
          // payload is the content data plus the drift warnings.
          data = error.data as unknown as ContentSetData;
          for (const warning of error.data.warnings ?? []) toast(warning);
        } else {
          // NEVER lose keystrokes: the draft (and its crash guard) stays.
          toast(`save failed — draft kept: ${(error as Error).message}`);
          return;
        }
      }
      // The other panes' drafts were based on the pre-save revision too.
      rebasePanes(data.old_revision, data.new_revision);
      pane.markSaved(data.new_revision);
      editing = false; // D4: a clean save lands back on the read view
      knownRevs.add(data.new_revision); // suppress our own SSE echo
      toast(formatContentSummary(data));
      if (show.data) {
        show.data = {
          ...show.data,
          ticket: {
            ...show.data.ticket,
            revision: data.new_revision,
            [`${pane.tab}_hash`]: data.new_hash,
          },
        };
      }
      invalidate(`/api/tasks/${ticketId}`); // authoritative refresh everywhere
    } finally {
      saving = false;
    }
  }

  function reloadSources(pane: EditorPane): void {
    invalidate(`/api/tasks/${ticketId}`);
    pane.revert(); // base already holds the latest server bytes
  }

  // --- keyboard: ⌘S / Esc / Tab-in-source ----------------------------------------------

  // Typing targets win (the house rule — Board.svelte carries the twin).
  // `instanceof` because a synthetic dispatch ON window targets the Window
  // itself, which has no .closest (jsdom unit tests do exactly that).
  function typingInto(event: KeyboardEvent): boolean {
    const el = event.target;
    return el instanceof Element && el.closest("input, textarea, select, [contenteditable]") !== null;
  }

  // Detail-local floating surfaces own their keys (Esc ladder, `e`).
  const FLOATING =
    '[data-testid="relations-picker"], [data-testid="comment-thread"], [data-testid="comment-composer"], [data-testid="asset-viewer"], [data-testid="asset-editor"], [data-testid="asset-menu"], [data-testid="asset-versions"], [data-testid="asset-picker"]';

  /** TCK-0099: open the edit session on the active document and put the
   * caret in the source (the `e` key and the toolbar's Edit). */
  async function startEditing(): Promise<void> {
    if (!activePane || isDeleted) return;
    editing = true;
    await tick();
    document.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')?.focus({ preventScroll: true });
  }

  function onWindowKeydown(event: KeyboardEvent): void {
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "s") {
      event.preventDefault();
      if (activePane?.dirty && !saving && !isDeleted) void save(activePane);
      return;
    }
    // TCK-0099: `e` = edit the active document (the board's `c` rules:
    // never while typing, never with a modifier, never under an overlay).
    if (event.key === "e" && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
      if (event.defaultPrevented || typingInto(event) || palette.open || help.open) return;
      if (!activePane || editing || isDeleted || document.querySelector(FLOATING)) return;
      event.preventDefault();
      void startEditing();
      return;
    }
    // TCK-srfk: `u` = undo the last decision (the toast's key).
    if (event.key === "u" && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
      if (embedded || undo.current === null || event.defaultPrevented || typingInto(event)) return;
      if (palette.open || help.open || openAssetId !== null) return;
      event.preventDefault();
      void undo.run().then((offer) => {
        if (offer !== null) restoredDecision(offer);
      });
      return;
    }
    // TCK-0048: esc (detail) — back to where the ticket was opened from
    // (TCK-jg75), per the `?` sheet. One function on purpose (TCK-0069 rewraps these surfaces with Bits UI).
    if (event.key !== "Escape" || event.metaKey || event.ctrlKey || event.altKey) return;
    if (embedded) return; // TCK-0111: the board's Esc closes the peek
    if (event.defaultPrevented) return; // a focused surface consumed it (palette input, picker search, editor blur)
    if (typingInto(event)) return; // typing targets win (house rule, Board.svelte)
    if (palette.open || help.open) return; // the global overlays close themselves on their own Esc
    // detail-local floating surfaces keep v1 ownership of their own Esc — TCK-0069 rewraps these
    if (document.querySelector(FLOATING)) return;
    // TCK-srfk: the side column closes first.
    if (deciding) {
      event.preventDefault();
      closeDecide();
      return;
    }
    if (saving) return; // never yank the route mid-PUT
    event.preventDefault();
    router.go(backHref); // the leave guard prompts when a pane is dirty
  }

  function onBeforeUnload(event: BeforeUnloadEvent): void {
    if (anyDirty()) {
      event.preventDefault();
      event.returnValue = ""; // the legacy trigger for the native dialog
    }
  }

  function onSourceKeydown(event: KeyboardEvent & { currentTarget: EventTarget & HTMLTextAreaElement }): void {
    const pane = activePane;
    if (!pane) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.currentTarget.blur();
      return;
    }
    if (
      event.key === "Tab" &&
      !event.shiftKey &&
      !event.metaKey &&
      !event.ctrlKey &&
      !event.altKey
    ) {
      // Plain textarea floor (spec: mono + tab support): insert a literal
      // tab at the caret; the canonicalizer owns every other byte rule.
      event.preventDefault();
      insertAtCaret(event.currentTarget, "\t", (text) => pane.setDraft(text));
    }
  }

  // --- SSE etiquette (last-write-wins v1) ----------------------------------------------

  // Revisions this view WROTE (PUT/PATCH responses + the loaded row): a
  // task event carrying one is our own echo — the refetch it triggers is
  // enough, never a "changed externally" banner.
  const knownRevs = new Set<string>();

  $effect(() => {
    const revision = show.data?.ticket.revision;
    if (revision) knownRevs.add(revision);
  });

  $effect(() => {
    return feed.subscribe((event: SseEvent) => {
      const forThisTicket =
        (event.type === "task" && event.id === ticketId) ||
        ((event.type === "comment" || event.type === "question") && event.ticket === ticketId);
      if (!forThisTicket) return;
      if (event.type === "task" && event.rev !== undefined && knownRevs.has(event.rev)) return;
      for (const pane of allPanes) pane.onExternalEvent();
    });
  });

  // --- route-leave dirty guard ----------------------------------------------------------

  $effect(() => {
    router.setLeaveGuard(() => {
      const questions: string[] = [];
      if (assetEditorDirty) questions.push("This asset has unsaved edits — leave and lose them?");
      if (anyDirty()) questions.push("This ticket has unsaved edits — leave? (kept as a draft)");
      return questions.length > 0 ? questions.join("\n") : null;
    });
    return () => router.setLeaveGuard(null);
  });

  // --- metadata sidebar: immediate PATCH, optimistic + rollback, guarded -----------------

  let metaOverrides = $state<MetaOverrides>({});
  let metaSeqs: Record<string, number> = {};

  let ticket = $derived(show.data ? layerMeta(show.data.ticket, metaOverrides) : null);
  let hold = $derived(ticket && holdOf(ticket, currentTime()));

  // The header facts line (TCK-0034): computed once, phrased inline.
  const openComments = $derived(show.data ? openCommentCount(show.data.comments) : 0);

  // The read view's per-pane thread chip (TCK-0061): the open threads on
  // the ACTIVE pane's target — the same visible-row rule the overlays use
  // (drifted open rows count, removed excluded unless the toggle reveals
  // them), scoped to this pane instead of the whole ticket. The chip jumps
  // via the CommentableDoc handle's openThreadFor (first thread in
  // document order).
  let docview: { openThreadFor: (commentId: string) => boolean } | undefined = $state();
  const paneRows = $derived.by(() => {
    const paneTab = activePane?.tab;
    if (!show.data || !paneTab) return [];
    return visibleComments(
      show.data.comments.filter((row) => row.target === paneTab),
      removedComments.filter((row) => row.target === paneTab),
      showRemoved,
      showResolved,
    );
  });

  // TCK-0099: the Comments tab — every visible thread on every document
  // (the filter's levels apply), description first, anchor order within.
  const threadRows = $derived(
    show.data
      ? commentThreads(visibleComments(show.data.comments, removedComments, showRemoved, showResolved))
      : [],
  );

  /** One excerpt line for a thread row's quoted anchor (whitespace runs
   * collapse; long anchors cap at 120 chars). */
  function excerpt(text: string): string {
    const flat = text.replace(/\s+/g, " ").trim();
    const chars = [...flat];
    return chars.length > 120 ? `${chars.slice(0, 119).join("")}…` : flat;
  }

  /** A Comments-tab row click: switch to the thread's document, then open
   * its popover on the anchor (the threads chip's jump, TCK-0061). A
   * dirty pane has no overlays (the lock), so it says so instead. */
  function jumpToComment(row: CommentView): void {
    switchTab(row.target, () => void openThread(row));
  }

  async function openThread(row: CommentView): Promise<void> {
    const target = row.target;
    await tick();
    if (!docview?.openThreadFor(row.id)) {
      toast(
        panes[target].dirty
          ? "save or revert the draft to see its comments"
          : `${row.id} has no anchor in the ${DOC_NAMES[target]}`,
      );
    }
  }
  const paneThreads = $derived(openCommentCount(paneRows));
  const firstThreadId = $derived(firstThread(paneRows));
  const threadsNoun = $derived(paneThreads === 1 ? "thread" : "threads");

  // TCK-0052: the empty pane's invitation — trim() so whitespace-only
  // counts as empty, and the lines chip hides with it (a "1 lines" chip
  // under the invitation is the same noise the fix removes).
  const paneEmpty = $derived(activePane !== null && activePane.canonical.trim() === "");
  const EMPTY_PROMPTS: Record<ContentTarget, string> = {
    desc: "what does done look like?",
    spec: "what does done look like?",
    report: "what changed, and what was decided?",
  };
  /** The empty pane's CLI twin: `report template` prints the sections as a
   * ready-to-paste `report set`. */
  const emptyCli = (target: ContentTarget): string =>
    `ticket task ${ticketId} ${target} ${target === "report" ? "template" : "set"}`;

  async function patchMeta(field: MetaField, value: MetaValue): Promise<void> {
    if (!ticket || isDeleted) return;
    if ((ticket[field] as MetaValue) === value) return; // no-op select flip
    const seq = claimMetaPatch(metaSeqs, field); // this PATCH's guard token
    metaOverrides = { ...metaOverrides, [field]: value };
    try {
      // The raw merge-patch body IS the CLI patch (null clears optionals).
      // TCK-0137: serialized per ticket, each PATCH carrying the revision
      // current when it is SENT (after the previous one landed), so a
      // quick status-then-theme pair never trips its own revision.
      const result = await enqueueWrite(ticketId, async () => {
        const expected = show.data?.ticket.revision;
        const result = await taskUpdate(
          ticketId,
          JSON.stringify(expected ? { [field]: value, expect_revision: expected } : { [field]: value }),
        );
        rebasePanes(expected, result.ticket.revision);
        if (show.data && show.data.ticket.revision === expected) {
          show.data = { ...show.data, ticket: { ...show.data.ticket, revision: result.ticket.revision } };
        }
        return result;
      });
      knownRevs.add(result.ticket.revision);
      const applied = applyMetaResponse(metaOverrides, metaSeqs, field, seq, result.ticket);
      if (!applied) return; // superseded: the newer PATCH owns the merge
      metaOverrides = applied.overrides;
      if (show.data) show.data = { ...show.data, ticket: applied.ticket };
      // TCK-0116: a status move may fire the parent rule — the family
      // changed (this ticket's parent's children, or its own children's
      // banner), so refresh the payload and toast the hint.
      if (field === "status") {
        if (show.data?.parent || (show.data?.children?.length ?? 0) > 0) {
          invalidate(`/api/tasks/${ticketId}`);
        }
        showHints(result);
      }
    } catch (error) {
      if (!isCurrentMetaPatch(metaSeqs, field, seq)) return;
      metaOverrides = rollbackMetaPatch(metaOverrides, field); // snap back
      if (isStaleWrite(error)) {
        // TCK-0137: changed elsewhere — nothing written; reload the row.
        invalidate(`/api/tasks/${ticketId}`);
        toast(`${ticketId} changed elsewhere — reloaded; set ${field} again`);
      } else if (error instanceof ConflictError) {
        invalidate(`/api/tasks/${ticketId}`);
        toast((error.data.warnings ?? []).join("; ") || "committed — needs attention");
      } else {
        toast((error as Error).message);
      }
    }
  }

  // --- the Questions tab (TCK-0027) ---------------------------------------------------

  const groups = $derived.by(() =>
    groupQuestions([
      ...(qOpen.data?.rows ?? []),
      ...(qAnswered.data?.rows ?? []),
      ...(qResolved.data?.rows ?? []),
    ]),
  );
  const questionsSettled = $derived(
    qOpen.data !== undefined && qAnswered.data !== undefined && qResolved.data !== undefined,
  );

  // Per-question UI state: answered cards collapse to their header until
  // expanded, resolve/reopen/clear errors surfaced inline, and an in-flight
  // lock. TCK-paa6: the decision itself (cards, Decide, the note, answer
  // and clarify boxes) lives in the shared DecisionPanel.
  let expanded = $state<Record<string, boolean>>({});
  let errors = $state<Record<string, string>>({});
  let busy = $state<Record<string, boolean>>({});

  function toggleExpand(qid: string): void {
    expanded[qid] = !expanded[qid];
  }

  /** Authoritative refresh of everything question-shaped for this ticket
   * (the three status lists + the show counts) — the local twin of the
   * feed's question→ticket-family edge. */
  function refreshQuestions(): void {
    invalidate(`/api/tasks/${ticketId}`);
  }

  function noteError(view: QuestionView, error: unknown): void {
    if (error instanceof ConflictError) {
      // 409 ok:true — the mutation COMMITTED with questions.md drift left.
      toast((error.data.warnings ?? []).join("; ") || "committed — needs attention");
      refreshQuestions();
    } else {
      // The house envelope message: the CLI's guard wording verbatim.
      errors[view.id] = (error as Error).message;
    }
  }

  /** TCK-7v8m: one decision-panel write. A ConflictError committed
   * (drift left): toast + refresh, and it counts as landed; any other
   * error rejects to the panel, which shows it under its decide row. */
  async function decisionWrite<T>(view: QuestionView, send: () => Promise<T>): Promise<T | undefined> {
    try {
      const result = await send();
      expanded[view.id] = true; // the new state stays visible across the regroup
      refreshQuestions();
      return result;
    } catch (error) {
      if (!(error instanceof ConflictError)) throw error;
      expanded[view.id] = true;
      noteError(view, error);
      return undefined;
    }
  }

  function questionActions(view: QuestionView): DecisionActions {
    return {
      approve: (n) => decisionWrite(view, () => questionApprove(projectCode, ticketId, view.id, n)),
      unapprove: (n) => decisionWrite(view, () => questionUnapprove(projectCode, ticketId, view.id, n)),
      answer: (text) => decisionWrite(view, () => questionAnswer(projectCode, ticketId, view.id, text)),
      unanswer: () => decisionWrite(view, () => questionUnanswer(projectCode, ticketId, view.id)),
      clarify: (note) => decisionWrite(view, () => questionClarify(projectCode, ticketId, view.id, note)),
      unclarify: () => decisionWrite(view, () => questionUnclarify(projectCode, ticketId, view.id)),
    };
  }

  // --- the decide banner and side column (TCK-srfk) -------------------------------------

  // `?decide=<qid>`: opening pushes one entry (Back closes), moving
  // between questions replaces it. No leave guard — the column holds no
  // editor, so a move never prompts over this page's drafts.
  const decide = createPeek({ param: "decide", guard: false });
  const decidingId = $derived(embedded ? null : decide.id);

  // --- the asset viewer (TCK-97s7) -------------------------------------------------------

  // `?asset=<aid>`: opening pushes one entry (Back closes), ←/→ replace
  // it, closing steps back over it and refocuses the opener. The value is
  // matched against `AssetRow.id` as an opaque string; an unknown one is
  // ignored. Embedded in a peek drawer (the board owns that URL) the open
  // asset is local state. The dialog is a lazy chunk, loaded on first open.
  const assetPeek = createPeek({ param: "asset", guard: false, restoreFocus: true });
  let localAsset = $state<string | null>(null);
  let localOpener: HTMLElement | null = null;
  const openAssetId = $derived(embedded ? localAsset : assetPeek.id);
  const assets = $derived((show.data?.assets ?? []) as AssetRow[]);
  const liveAssets = $derived(assets.filter((row) => !removals.has(projectCode, ticketId, row.id)));
  /** The embeds' rows (TCK-xfx1). */
  const assetRows = $derived.by(steady(() => assetIndex(liveAssets)));
  const openIndex = $derived(openAssetId === null ? -1 : liveAssets.findIndex((row) => row.id === openAssetId));
  /** The panel: the viewer's header acts through it (TCK-sf0w). */
  let assetsPanel = $state<ReturnType<typeof AssetsPanel>>();
  let assetEditorDirty = $state(false);
  let AssetViewerDialog = $state<typeof import("../components/AssetViewerDialog.svelte").default | null>(null);

  /** Open the viewer on `aid` (the panel's rows, the markdown embeds). */
  function openAsset(aid: string): void {
    if (!embedded) {
      assetPeek.show(aid);
      return;
    }
    if (localAsset === null) localOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    localAsset = aid;
  }

  function closeAsset(): void {
    if (!embedded) {
      assetPeek.close();
      return;
    }
    localAsset = null;
    if (localOpener?.isConnected) localOpener.focus({ preventScroll: true });
  }

  $effect(() => {
    if (openAssetId === null || AssetViewerDialog !== null) return;
    void import("../components/AssetViewerDialog.svelte").then(
      (module) => (AssetViewerDialog = module.default),
      () => toast("the asset viewer failed to load — reload the page"),
    );
  });

  /** This ticket's To decide questions (open, not flagged), in the
   * inbox's order: blocking first, then oldest. */
  const toDecideRows = $derived(inboxOrder((qOpen.data?.rows ?? []).filter(toDecide)));
  const allQuestions = $derived([
    ...(qOpen.data?.rows ?? []),
    ...(qAnswered.data?.rows ?? []),
    ...(qResolved.data?.rows ?? []),
  ]);

  // The shown question, held across a refetch that moves it between the
  // status lists (it must not blink out under its own decision).
  let heldView: QuestionView | undefined;
  const decidingView = $derived.by(() => {
    if (decidingId === null) return undefined;
    const found = allQuestions.find((row) => row.id === decidingId);
    if (found) heldView = found;
    return found ?? (heldView?.id === decidingId ? heldView : undefined);
  });
  const deciding = $derived(decidingView !== undefined && !isDeleted);
  /** Embedded from a question's drawer, and the question is this ticket's. */
  const fromQuestionShown = $derived(
    embedded && fromQuestion !== undefined && allQuestions.some((row) => row.id === fromQuestion),
  );
  const decidePanelView = $derived(
    decidingView ? { ...decidingView, ticket: ticketId, ticket_title: ticket?.title } : undefined,
  );

  let advanceTimer: ReturnType<typeof setTimeout> | null = null;

  function cancelAdvance(): void {
    if (advanceTimer !== null) clearTimeout(advanceTimer);
    advanceTimer = null;
  }

  $effect(() => cancelAdvance);

  function openDecide(qid: string): void {
    cancelAdvance();
    decide.show(qid);
  }

  function closeDecide(): void {
    cancelAdvance();
    decide.close();
  }

  /** The banner's button: Decide opens on the first; Deciding ▸ closes. */
  function toggleDecide(): void {
    if (deciding) closeDecide();
    else if (toDecideRows.length > 0) openDecide(toDecideRows[0]!.id);
  }

  const decideNav = $derived.by(() => {
    const ids = toDecideRows.map((row) => row.id);
    const at = decidingId === null ? -1 : ids.indexOf(decidingId);
    const prev = at > 0 ? ids[at - 1]! : null;
    const next = at === -1 ? (ids[0] ?? null) : (ids[at + 1] ?? null);
    return {
      pos: at === -1 ? null : `${at + 1} of ${ids.length}`,
      prev: prev !== null ? () => openDecide(prev) : undefined,
      next: next !== null ? () => openDecide(next) : undefined,
    };
  });

  /** A decision landed: offer undo, then after ADVANCE_MS move to this
   * ticket's next question to decide, or close after the last. */
  function onDecided(record: DecisionRecord): void {
    undo.offer(record);
    refreshQuestions();
    const snapshot = toDecideRows.map((row) => row.id);
    cancelAdvance();
    advanceTimer = setTimeout(() => {
      advanceTimer = null;
      if (decide.id !== record.qid) return; // moved meanwhile
      const live = toDecideRows.map((row) => row.id).filter((qid) => qid !== record.qid);
      const next = advanceTarget(snapshot, record.qid, live);
      if (next !== null) decide.show(next);
      else decide.close();
    }, ADVANCE_MS);
  }

  /** An undo landed: show the restored question in the column again. */
  function restoredDecision({ project, qid }: UndoOffer): void {
    if (embedded || project !== projectCode || !allQuestions.some((row) => row.id === qid)) return;
    openDecide(qid);
  }

  /** The open-questions fact: the side column on the first question to
   * decide; with none (all flagged), the Questions tab. */
  function openQuestionsFact(): void {
    if (!embedded && !isDeleted && toDecideRows.length > 0) openDecide(toDecideRows[0]!.id);
    else switchTab("questions");
  }

  /** TCK-6cbv: clear the free answer (the answer block's Clear). */
  async function clearAnswer(view: QuestionView): Promise<void> {
    if (busy[view.id] || isDeleted) return;
    busy[view.id] = true;
    errors[view.id] = "";
    try {
      await questionUnanswer(projectCode, ticketId, view.id);
      expanded[view.id] = true;
      refreshQuestions();
    } catch (error) {
      noteError(view, error);
    } finally {
      busy[view.id] = false;
    }
  }

  async function forceResolve(view: QuestionView): Promise<void> {
    if (busy[view.id] || isDeleted) return;
    const sure = confirm(`Resolve ${view.id}? agent action — force close (Reopen undoes it)`);
    if (!sure) return;
    busy[view.id] = true;
    errors[view.id] = "";
    try {
      await questionResolve(projectCode, ticketId, view.id);
      refreshQuestions();
    } catch (error) {
      noteError(view, error);
    } finally {
      busy[view.id] = false;
    }
  }

  /** TCK-0106: change a decision of record — resolved → answered (open
   * when no answer text is left), approvals cleared; the card comes back
   * expanded so the new answer/approval is one step away. */
  async function reopenQuestion(view: QuestionView): Promise<void> {
    if (busy[view.id] || isDeleted) return;
    const sure = confirm(
      `Reopen ${view.id} to change its decision? Approvals are cleared; the answer text stays until you overwrite it.`,
    );
    if (!sure) return;
    busy[view.id] = true;
    errors[view.id] = "";
    try {
      await questionReopen(projectCode, ticketId, view.id);
      expanded[view.id] = true;
      refreshQuestions();
    } catch (error) {
      noteError(view, error);
      toast(errors[view.id] || "reopen failed");
    } finally {
      busy[view.id] = false;
    }
  }

  // The focus pulse: once the lists land, the focused question expands and
  // scrolls into view wearing the pulse (kept until navigation — the
  // highlight IS the deep link's payload).
  let focusScrolled = false;
  $effect(() => {
    void (qOpen.data ?? qAnswered.data ?? qResolved.data); // rerun when the lists land
    // TCK-0131: a pre-migration link names the legacy id — follow `was`.
    const qid = resolveFocusQid(focusQid, [
      ...(qOpen.data?.rows ?? []),
      ...(qAnswered.data?.rows ?? []),
      ...(qResolved.data?.rows ?? []),
    ]);
    if (qid !== focusQid) focusQid = qid;
    if (!qid || focusScrolled) return;
    expanded[qid] = true;
    const card = document.querySelector(`[data-qid="${CSS.escape(qid)}"]`);
    if (card) {
      card.scrollIntoView?.({ block: "center" }); // jsdom: not implemented — optional
      focusScrolled = true;
    }
  });

  // --- the sync probe (kept from TCK-0023's shell) ----------------------------------------

  let syncConflict = $state<{ commands: string[]; reason: string } | null>(null);
  let syncState = $state<"idle" | "checking" | "clean" | "warned" | "error">("idle");
  let syncError = $state<string | null>(null);

  async function checkSync(): Promise<void> {
    syncState = "checking";
    syncConflict = null;
    syncError = null;
    try {
      await syncAudit();
      syncState = "clean";
    } catch (error) {
      if (error instanceof ConflictError) {
        syncState = "warned";
        const first = error.conflicts[0];
        syncConflict = {
          commands: error.commands,
          reason: first
            ? `${first.path} — ${first.reason}`
            : (error.data.warnings ?? []).join("; "),
        };
      } else {
        syncState = "error";
        syncError = (error as Error).message;
      }
    }
  }

  // --- the deleted state (TCK-c04z) ------------------------------------------------------

  let restoring = $state(false);

  /** The banner's Restore (and the palette's `cmd-restore`): POST
   * restore, refresh the family + the board lists, toast. A refusal
   * re-reads the ticket first — someone else may have restored it (the
   * banner then just goes); otherwise the server's message toasts. */
  async function restore(): Promise<void> {
    if (restoring || !isDeleted) return;
    restoring = true;
    try {
      const data = await taskRestore(ticketId);
      invalidate(`/api/tasks/${ticketId}`);
      invalidateTaskLists();
      toast(`restored ${ticketId}`);
      showHints(data);
    } catch (error) {
      try {
        const fresh = await taskShow(ticketId);
        show.data = fresh;
        invalidate(`/api/tasks/${ticketId}`);
        if (!fresh.deleted) return;
      } catch {
        // the re-read failed too — the original refusal is the message
      }
      toast((error as Error).message);
    } finally {
      restoring = false;
    }
  }

  // The palette's "Restore this ticket" lands here (one-shot per id).
  $effect(() => {
    if (detailCommands.restoreFor === null) return;
    untrack(() => {
      if (consumeRestore(ticketId)) void restore();
    });
  });

  // A delete arriving mid-session: the title editor closes (its blur
  // would write); a CLEAN edit session drops back to the read view. A
  // dirty pane stays open — its draft is in the crash guard, Save is
  // disabled until a restore.
  $effect(() => {
    if (!isDeleted) return;
    untrack(() => {
      editingTitle = false;
      if (editing && !activePane?.dirty) editing = false;
    });
  });

  /** A CLI twin (the deleted banner, an empty document): click copies it. */
  async function copyCli(text: string): Promise<void> {
    try {
      await copyText(text);
      toast(`copied ${text}`);
    } catch {
      toast(text);
    }
  }

  function refreshLinks(): void {
    invalidate(`/api/tasks/${ticketId}`);
    // TCK-0097: the blocked indicators ride the board's list rows.
    invalidateTaskLists();
  }
</script>

<svelte:window
  onkeydown={onWindowKeydown}
  onpopstate={() => {
    if (embedded) return;
    decide.onPopState();
    assetPeek.onPopState();
  }}
  onbeforeunload={onBeforeUnload}
/>

{#snippet cliTwin(command: string, testid: string)}
  <button type="button" class="cli" title="copy the CLI command" onclick={() => void copyCli(command)}
    ><code data-testid={testid}>{command}</code></button
  >
{/snippet}

<section
  class="detail"
  class:peek={embedded}
  class:narrow={layout.underRem(60)}
  class:stacked={layout.under(900)}
  class:tight={layout.underRem(45, embedded)}
  data-testid="detail" data-deleted={isDeleted ? "" : undefined}>
  {#if show.error && !show.data}
    <p class="error" data-testid="detail-error">{(show.error as Error).message}</p>
  {:else if ticket && show.data}
    {#if isDeleted}
      <!-- TCK-c04z: the deleted banner — the CLI's `render::deleted_banner`
           twin (when + the restore verb), with the one write a tombstone
           offers. -->
      {@const deletedAt = show.data.ticket.deleted_at}
      <div class="deleted" role="status" data-testid="detail-deleted">
        <p class="deleted-text">
          <strong>Deleted</strong>
          {#if deletedAt}<time
              data-testid="detail-deleted-at"
              datetime={deletedAt}
              title={absoluteStamp(deletedAt)}>{ageAgo(deletedAt)}</time
            >{/if} — this ticket is soft-deleted and read-only.
        </p>
        <span class="deleted-actions">
          <button
            type="button"
            class="tk-btn tk-btn-primary"
            data-testid="detail-restore"
            disabled={restoring}
            onclick={() => void restore()}
          >
            {restoring ? "Restoring…" : "Restore"}
          </button>
          {@render cliTwin(`ticket task ${ticketId} restore`, "detail-restore-cli")}
        </span>
      </div>
    {/if}
    <div class="decide-wrap" class:deciding>
    <div class="decide-page">
    <div class="grid">
      <div class="main">
        <header class="head">
          <div class="ident">
            <!-- TCK-0099: the breadcrumb — project (the link back to
                 where the ticket was opened from, TCK-jg75: a plain click
                 routes in-app, modified clicks open natively),
                 the status (plain text: the board has no status filter),
                 and the id. -->
            <nav class="crumbs" aria-label="breadcrumb" data-testid="breadcrumb">
              <a
                href={backHref}
                data-testid="crumb-project"
                onclick={(event) => {
                  if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
                  event.preventDefault();
                  router.go(backHref);
                }}
              >{projectCode}</a>
              <span class="sep" aria-hidden="true">/</span>
              <span data-testid="crumb-status">{ticket.status}</span>
              <span class="sep" aria-hidden="true">/</span>
              <!-- TCK-0076: the id IS the copy affordance (the q-000010
                   ruling) — one click puts the `<ID> — <title>` agent
                   prompt header on the clipboard (q-000009's payload). -->
              <button
                type="button"
                class="id"
                data-testid="copy-id"
                aria-current="page"
                title={`copy ${ticketId} — ${ticket.title}`}
                onclick={() => void copyIdLine()}
              >{ticketId}</button>
            </nav>
            <!-- D1 (TCK-0033): THE status control (the sidebar dupe is
                 gone). Color = the ticket's own status token, so the six
                 semantic colors finally appear outside column order. -->
            <span class="status-pill" style={`--st:${statusColor(ticket.status)}`}>
              <span class="dot" aria-hidden="true"></span>
              {#if isDeleted}
                <span class="status-text" data-testid="header-status">{ticket.status}</span>
              {:else}
                <select
                  data-testid="header-status"
                  aria-label="status"
                  value={ticket.status}
                  onchange={(event) => void patchMeta("status", event.currentTarget.value)}
                >
                  {#if !STATUS_ORDER.includes(ticket.status as (typeof STATUS_ORDER)[number])}
                    <option value={ticket.status}>{ticket.status}</option>
                  {/if}
                  {#each STATUS_ORDER as status (status)}
                    <option value={status}>{status}</option>
                  {/each}
                </select>
              {/if}
            </span>
          </div>
          {#if isDeleted}
            <!-- TCK-c04z: read-only — the title is plain text. -->
            <h1 class="tk-page-title" data-testid="detail-title">{ticket.title}</h1>
          {:else if editingTitle}
            <!-- TCK-0077: the rename editor — Enter saves, Escape
                 cancels, blur saves (the composer's keyboard contract;
                 the window Esc ladder yields to typing targets). -->
            <input
              bind:this={titleInputEl}
              bind:value={titleDraft}
              class="title-input"
              data-testid="title-input"
              aria-label="ticket title"
              onkeydown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void saveTitle();
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  editingTitle = false;
                }
              }}
              onblur={() => void saveTitle()}
            />
          {:else}
            <div class="title-line">
              <h1 class="tk-page-title" data-testid="detail-title">
                <button
                  type="button"
                  class="title-btn"
                  title="click to rename"
                  onclick={() => openTitleEdit()}
                >{ticket.title}</button>
              </h1>
              <!-- TCK-0077: the visible affordance (q-000012 ruling). -->
              <button
                type="button"
                class="title-pencil"
                data-testid="title-edit"
                aria-label={`rename ${ticketId}`}
                title="rename"
                onclick={() => openTitleEdit()}
              >✎</button>
            </div>
          {/if}
          <p class="facts">
            <!-- D3 (TCK-0035): the facts are BUTTONS now — each jumps to
                 its surface instead of being inert prose. TCK-0052: a
                 zero-count chip is noise on a fresh ticket — not rendered
                 (the Board zero-column precedent), never display:none. -->
            {#if openComments > 0}
              <button
                type="button"
                class="fact"
                data-testid="open-comments-count"
                title="list the comments"
                onclick={() => switchTab("comments")}
              >
                {openComments} open comment{openComments === 1 ? "" : "s"}
              </button>
            {/if}
            {#if show.data.open_questions > 0 && !fromQuestionShown}
              <!-- TCK-srfk: in a question's drawer the from-question line
                   below carries the count instead. -->
              <button
                type="button"
                class="fact"
                data-testid="open-questions-count"
                title={!embedded && !isDeleted && toDecideRows.length > 0 ? "decide beside the page" : "answer in the Questions tab"}
                onclick={openQuestionsFact}
              >
                {show.data.open_questions} open question{show.data.open_questions === 1 ? "" : "s"}
              </button>
            {/if}
          </p>
          {#each notesOn(show.data.status_notes, ticket.status, ticket.status_changed_at) as note (note.at + note.text)}
            <!-- TCK-s19b: why it is in this status. -->
            <p class="status-reason" data-testid="status-reason">
              Reason: {note.text}
              {#if note.by}<span class="by">· <ActorLabel actor={note.by} /></span>{/if}
            </p>
          {/each}
        </header>

        {#if fromQuestionShown}
          <!-- TCK-srfk: opened from a question's drawer (mockup 1b). -->
          <p class="decide-banner from" data-testid="detail-from-question">
            <span class="txt"
              ><b>{show.data.open_questions} open question{show.data.open_questions === 1 ? "" : "s"}</b> · you are
              deciding <span class="mono">{fromQuestion}</span></span
            >
          </p>
        {:else if !embedded && !isDeleted && toDecideRows.length > 0}
          {@const first = toDecideRows[0]!}
          <!-- TCK-srfk: the decide banner (mockup 5). -->
          <p class="decide-banner" role="status" data-testid="decide-banner">
            <span class="txt">
              <b data-testid="decide-banner-count"
                >{toDecideRows.length} open question{toDecideRows.length === 1 ? "" : "s"}</b
              >
              ·
              <span data-testid="decide-banner-title"
                ><MarkdownView source={displayQuestion(first).title} inline {assetUrls} assets={assetRows} onOpenAsset={openAsset} {refs} /></span
              >
            </span>
            <button
              type="button"
              class="tk-btn tk-btn-secondary tk-btn-sm"
              data-testid="decide-open"
              aria-pressed={deciding}
              onclick={toggleDecide}>{deciding ? "Deciding ▸" : "Decide"}</button
            >
          </p>
        {/if}

        <div class="tabs" data-testid="editor-tabs">
          {#each allPanes as pane (pane.tab)}
            <button
              type="button"
              data-testid={`tab-${pane.tab}`}
              class:active={tab === pane.tab}
              onclick={() => switchTab(pane.tab)}
            >
              {docTitle(pane.tab)}{#if pane.dirty}<span class="mark dirty" title="unsaved changes">•</span>{/if}{#if pane.stale}<span class="mark stale" title="changed externally">!</span>{/if}
            </button>
          {/each}
          <!-- TCK-0099: every thread on every document, beside Questions. -->
          <button
            type="button"
            data-testid="tab-comments"
            class:active={tab === "comments"}
            onclick={() => switchTab("comments")}
          >
            {openComments > 0 ? `Comments (${openComments})` : "Comments"}
          </button>
          <button
            type="button"
            data-testid="tab-questions"
            class:active={tab === "questions"}
            onclick={() => switchTab("questions")}
          >
            {show.data.open_questions > 0 ? `Questions (${show.data.open_questions})` : "Questions"}
          </button>
        </div>

        {#snippet commentFilterControl()}
          <!-- TCK-0099: the comments filter (was the ambiguous "Show
               removed" checkbox — which only ever revealed this session's
               removed tombstones): cumulative levels, one shared state. -->
          <label class="filter tk-field-label">
            <span class="sr">Comments</span>
            <select
              data-testid="comment-filter"
              aria-label="comments filter"
              value={commentFilter}
              onchange={(event) => (commentFilter = event.currentTarget.value as CommentFilter)}
            >
              {#each COMMENT_FILTERS as option (option.value)}
                <option value={option.value}>{option.label}</option>
              {/each}
            </select>
          </label>
        {/snippet}

        {#if activePane}
          <!-- TCK-0099: the doc pane's ONE toolbar — at the top, sticky
               while a long spec scrolls (it used to sit below the
               document). Edit sessions swap its actions; at ≤45rem the
               edit toolbar drops to the bottom as the sticky Save bar
               (TCK-0078 F8 / TCK-0090), via flex `order`. -->
          <div class="docpane" class:editing>
            <div class="toolbar" class:editing data-testid="doc-toolbar">
              {#if !editing}
                <!-- The pane's ONE Edit (the empty state's duplicate is
                     gone — its copy points here). TCK-c04z: a deleted
                     ticket offers neither Edit nor Copy brief. -->
                {#if !isDeleted}
                  <button
                    type="button"
                    class="tk-btn tk-btn-primary"
                    data-testid="editor-edit"
                    title="edit (e)"
                    onclick={() => void startEditing()}
                  >
                    Edit
                  </button>
                  <!-- TCK-0064: the paste-ready agent briefing — disabled until
                       the query lands (the clipboard gets the exact bytes). -->
                  <button
                    type="button"
                    class="tk-btn tk-btn-secondary"
                    data-testid="copy-brief"
                    disabled={brief?.data === undefined}
                    title="copy the agent briefing for this ticket"
                    onclick={() => void copyBrief()}
                  >
                    Copy brief
                  </button>
                {/if}
                <!-- TCK-0061: the pane's open-thread count jumps to the
                     first thread (read view only — the edit session's
                     preview is locked while dirty, so no chip there). -->
                {#if !paneEmpty && paneThreads > 0}
                  <button
                    type="button"
                    class="chipbtn"
                    data-testid="threads-count"
                    title="{paneThreads} {threadsNoun} on this {activePane.tab} — click to open the first"
                    onclick={() => {
                      if (firstThreadId) docview?.openThreadFor(firstThreadId);
                    }}
                  >
                    {paneThreads} {threadsNoun}
                  </button>
                {/if}
              {:else}
                <button
                  type="button"
                  class="tk-btn tk-btn-primary"
                  data-testid="editor-save"
                  disabled={!activePane.dirty || saving || isDeleted}
                  title={isDeleted ? "deleted — restore it to save (the draft is kept)" : undefined}
                  onclick={() => void save(activePane)}
                >
                  {saving ? "Saving…" : "Save ⌘S"}
                </button>
                <button
                  type="button"
                  class="tk-btn tk-btn-secondary"
                  data-testid="editor-revert"
                  disabled={!activePane.dirty}
                  onclick={() => activePane.revert()}
                >
                  Revert
                </button>
                <button
                  type="button"
                  class="tk-btn tk-btn-secondary"
                  data-testid="editor-done"
                  onclick={() => {
                    if (
                      !activePane.dirty ||
                      confirm("Discard unsaved edits? (kept as a draft in localStorage until then)")
                    ) {
                      if (activePane.dirty) activePane.revert();
                      editing = false;
                    }
                  }}
                >
                  Done
                </button>
                {#if !isDeleted}
                  <AssetPicker surface={surfaces[activePane.tab]} testid="editor-asset" />
                {/if}
                {#if activePane.dirty}<span class="unsaved">unsaved</span>{/if}
              {/if}
              {@render commentFilterControl()}
            </div>

            {#if activePane.stale}
              <div class="external" data-testid="external-change">
                <span>Ticket changed externally — your draft is untouched; reload to see</span>
                <button type="button" class="tk-btn tk-btn-secondary" data-testid="editor-reload" onclick={() => reloadSources(activePane)}>
                  Reload sources
                </button>
              </div>
            {/if}

            {#if !editing}
              <!-- read view (D4): the canonical document, full width -->
              <div class="docview" data-testid="editor-read">
                {#if paneEmpty}
                  <!-- TCK-0052: a fresh ticket's empty pane invites instead of
                       an empty bordered box (the Board/Questions empty-state
                       idiom) — edit right here, or learn the CLI twin with
                       the real id. Whitespace-only counts as empty; a restored
                       draft forces the editor open before this can hide it.
                       TCK-0099: no second Edit button here — the toolbar's
                       Edit (or `e`) is the one CTA, and the copy says so. -->
                  <div class="doc-empty" data-testid="editor-empty">
                    {#if isDeleted}
                      <p class="headline">No {DOC_NAMES[activePane.tab]}.</p>
                    {:else}
                      <p class="headline">No {DOC_NAMES[activePane.tab]} yet — {EMPTY_PROMPTS[activePane.tab]}</p>
                      <p class="dim">Press <kbd>e</kbd> or Edit above to write it.</p>
                      <p class="dim">From the CLI: {@render cliTwin(emptyCli(activePane.tab), "editor-empty-cli")}</p>
                    {/if}
                  </div>
                {:else}
                  <!-- bind:this: the read view's thread chip jumps through
                       the handle's openThreadFor (TCK-0061). -->
                  <CommentableDoc
                    bind:this={docview}
                    id={ticketId}
                    code={projectCode}
                    target={activePane.tab}
                    content={activePane.canonical}
                    comments={show.data.comments}
                    tombstones={removedComments}
                    showRemoved={showRemoved}
                    showResolved={showResolved}
                    locked={false}
                    readonly={isDeleted}
                    {assetUrls}
                    assets={assetRows}
                    onOpenAsset={openAsset}
                    {refs}
                    onToast={toast}
                    onRemoved={noteRemoved}
                  />
                {/if}
              </div>
            {:else}
              <!-- TCK-0099: the source soft-wraps (pre-wrap — tabs and
                   runs of spaces stay literal; long lines no longer cut
                   off). -->
              <div class="split" data-testid="editor-split">
                <textarea
                  bind:this={sourceArea}
                  class="source"
                  data-testid="editor-source"
                  data-tab={activePane.tab}
                  spellcheck="false"
                  placeholder="markdown source"
                  value={activePane.draft}
                  oninput={(event) => activePane.setDraft(event.currentTarget.value)}
                  onkeydown={onSourceKeydown}
                  {@attach acceptFiles(() => (isDeleted || !activePane ? null : surfaces[activePane.tab]))}
                ></textarea>
                <div class="preview" data-testid="editor-preview">
                  <CommentableDoc
                    bind:this={docview}
                    id={ticketId}
                    code={projectCode}
                    target={activePane.tab}
                    content={activePane.canonical}
                    comments={show.data.comments}
                    tombstones={removedComments}
                    showRemoved={showRemoved}
                    showResolved={showResolved}
                    locked={activePane.dirty}
                    readonly={isDeleted}
                    {assetUrls}
                    assets={assetRows}
                    onOpenAsset={openAsset}
                    {refs}
                    onToast={toast}
                    onRemoved={noteRemoved}
                  />
                </div>
              </div>
            {/if}
          </div>
          {#if contents[activePane.tab].error}
            <p class="error">{(contents[activePane.tab].error as Error).message}</p>
          {/if}
        {:else if tab === "comments"}
          <!-- TCK-0099: the Comments tab — every thread, every document.
               A row opens its thread on the anchor (switching tabs); the
               filter's levels decide whether resolved/removed rows list.
               No author column: comments are author-blind (SPEC §4.2). -->
          <section class="comments" data-testid="comments-tab">
            <div class="toolbar">
              <span class="tk-field-label">
                {threadRows.length} {threadRows.length === 1 ? "thread" : "threads"}
              </span>
              {@render commentFilterControl()}
            </div>
            {#if threadRows.length === 0}
              <p class="empty" data-testid="comments-empty">
                {show.data.comments.length > 0 || removedComments.length > 0
                  ? "No comments match the filter."
                  : isDeleted
                    ? "No comments."
                    : "No comments yet — select text in the description, spec or report to comment."}
              </p>
            {:else}
              <ul class="threads">
                {#each threadRows as row (row.id)}
                  <!-- The quoted anchor IS the jump (a button — the body is
                       rendered markdown, which may carry links, so the
                       whole row can't be one). -->
                  <li
                    class="thread-row"
                    class:closed={row.status === "closed"}
                    class:removed={!!row.deleted_at}
                    data-testid="comment-row"
                    data-comment-id={row.id}
                    data-status={row.status}
                  >
                    <p class="thread-meta">
                      <span class="thread-doc">{docTitle(row.target)}</span>
                      <span class="thread-status" data-status={row.status}>{row.status === "closed" ? "resolved" : row.status}</span>
                      {#if row.drifted}<span class="thread-flag">drifted</span>{/if}
                      {#if row.deleted_at}<span class="thread-flag">removed</span>{/if}
                      <span class="thread-age" title={absoluteStamp(row.date)}>{ageAgo(row.date)}</span>
                    </p>
                    <button
                      type="button"
                      class="thread-quote"
                      data-testid="comment-row-open"
                      title="show this thread in the {DOC_NAMES[row.target]}"
                      onclick={() => jumpToComment(row)}
                    >{excerpt(row.src_text)}</button>
                    <div class="thread-body" data-testid="comment-row-text">
                      <MarkdownView source={row.text} {assetUrls} assets={assetRows} onOpenAsset={openAsset} {refs} />
                    </div>
                  </li>
                {/each}
              </ul>
            {/if}
          </section>
        {:else}
          {#snippet questionCard(view: QuestionView, openCard: boolean)}
            {@const isOpen = openCard || expanded[view.id] === true}
            <!-- TCK-y72z: approvals are dated too (the derived `decided`). -->
            {@const decided = decisionDate(view)}
            <article
              class="qcard"
              class:expanded={isOpen}
              class:focus-pulse={focusQid === view.id}
              data-testid="question-card"
              data-qid={view.id}
              data-status={view.status}
              data-focused={focusQid === view.id ? "true" : undefined}
            >
              <header class="qhead">
                {#if !openCard}
                  <button
                    type="button"
                    class="qtoggle"
                    data-testid="question-expand"
                    data-qid={view.id}
                    aria-expanded={isOpen}
                    title={decided ? absoluteStamp(decided) : undefined}
                    onclick={() => toggleExpand(view.id)}
                  >
                    {isOpen ? "▾" : "▸"} {view.id} · {view.status}
                    {#if decided}({ageOf(decided)}){/if} —
                    {isOpen ? "collapse" : "expand"}
                  </button>
                {:else}
                  <span class="qid mono">{view.id}</span>
                  <span class="qstatus" data-status={view.status}>{view.status}</span>
                  <!-- TCK-0054: relative age at a glance, the absolute
                       timestamp riding the tooltip (the house rule). -->
                  <span class="qdate" title={absoluteStamp(view.date)}>{ageOf(view.date)}</span>
                {/if}
                {#if view.clarify}
                  <!-- TCK-6cbv: handed back to the agent for more context. -->
                  <span class="qwaiting" data-testid="question-waiting-marker" title={absoluteStamp(view.clarify.date)}
                    >Waiting on agent</span
                  >
                {/if}
                {#if view.revised}
                  <!-- TCK-0106: the decision changed after it was resolved. -->
                  <span class="qrevised" data-testid="question-revised" title={absoluteStamp(view.revised)}
                    >revised {ageOf(view.revised)}</span
                  >
                {/if}
              </header>

              {#if !isOpen && view.status !== "open"}
                <!-- TCK-y72z: the outcome on the collapsed card. -->
                <QuestionOutcome {view} {assetUrls} assets={assetRows} onOpenAsset={openAsset} {refs} compact />
              {/if}

              {#if isOpen}
                <!-- TCK-paa6: the shared decision panel (question, context,
                     option cards, Decide, the boxes); the answer and
                     resolve blocks stay here. -->
                <DecisionPanel
                  view={{ ...view, ticket: ticketId }}
                  code={projectCode}
                  {assetUrls}
                  assets={assetRows}
                  onOpenAsset={openAsset}
                  {refs}
                  actions={isDeleted ? undefined : questionActions(view)}
                  ticketLine={false}
                  headingLevel={3}
                  disabled={busy[view.id] === true}
                />

                {#if view.answer}
                  <blockquote class="answer" data-testid="question-answer">
                    <strong>Answer</strong> (<span title={absoluteStamp(view.answer.date)}>{ageOf(view.answer.date)}</span>):
                    <AnswerText source={view.answer.text} {assetUrls} assets={assetRows} onOpenAsset={openAsset} {refs} />
                    {#if view.status !== "resolved" && !isDeleted}
                      <!-- TCK-6cbv: clear the free answer. -->
                      <button
                        type="button"
                        class="tk-btn tk-btn-ghost tk-btn-sm"
                        data-testid="question-answer-clear"
                        data-qid={view.id}
                        disabled={busy[view.id] === true}
                        onclick={() => void clearAnswer(view)}
                      >
                        Clear
                      </button>
                    {/if}
                  </blockquote>
                {/if}

                {#if view.status === "answered" && !isDeleted}
                  <div class="resolve">
                    <button
                      type="button"
                      class="tk-btn tk-btn-secondary"
                      data-testid="question-resolve"
                      data-qid={view.id}
                      disabled={busy[view.id] === true}
                      onclick={() => void forceResolve(view)}
                    >
                      Resolve
                    </button>
                    <span class="agent-action">agent action — force close</span>
                  </div>
                {/if}
                <a
                  class="qpage"
                  href={questionPageLink(projectCode, view.id)}
                  data-testid="question-open-page"
                  onclick={(event) => {
                    if (!isPlainClick(event)) return;
                    event.preventDefault();
                    router.go(questionPageLink(projectCode, view.id));
                  }}>Open full page ↗</a
                >
              {/if}

              {#if errors[view.id]}
                <p class="error" data-testid="question-error" data-qid={view.id}>{errors[view.id]}</p>
              {/if}
            </article>
          {/snippet}

          <section class="questions" data-testid="questions-tab">
            <!-- TCK-0099: no "Questions · <id>" heading — the tab names
                 the panel and the header names the ticket (the old line
                 also case-mangled the id). -->
            {#if qOpen.error || qAnswered.error || qResolved.error}
              <p class="error" data-testid="questions-error">
                {((qOpen.error ?? qAnswered.error ?? qResolved.error) as Error).message}
              </p>
            {:else if !questionsSettled}
              <p data-testid="questions-loading">Loading questions…</p>
            {:else if groups.open.length === 0 && groups.answered.length === 0 && groups.resolved.length === 0}
              <p class="empty" data-testid="questions-empty">
                No questions — your agent lands them here with
                <code>ticket task {ticketId} question add</code>.
              </p>
            {:else}
              {#each groups.open as view (view.id)}
                {@render questionCard(view, true)}
              {/each}
              {#each groups.answered as view (view.id)}
                {@render questionCard(view, false)}
              {/each}
              {#if groups.resolved.length > 0}
                <p class="resolved" data-testid="questions-resolved">
                  Resolved:
                  {#each groups.resolved as view (view.id)}
                    <span class="resolved-item">
                      <span class="chip mono" data-testid="resolved-chip" data-qid={view.id}>{view.id}</span>
                      <!-- TCK-0106: the way to change a decision of record. -->
                      {#if !isDeleted}
                        <button
                          type="button"
                          class="chip-action"
                          data-testid="question-reopen"
                          data-qid={view.id}
                          title="Reopen to change the decision"
                          aria-label={`reopen ${view.id}`}
                          disabled={busy[view.id] === true}
                          onclick={() => void reopenQuestion(view)}>Reopen</button
                        >
                      {/if}
                    </span>
                  {/each}
                </p>
              {/if}
            {/if}
          </section>
        {/if}
      </div>

      <aside class="side" data-testid="detail-sidebar">
        <h2 class="tk-section-label">Metadata</h2>
        {#if isDeleted}
          <!-- TCK-c04z: read-only — the values, no controls. -->
          <div class="tk-field-label assignee">
            Theme
            <span class="assignee-name" data-testid="meta-theme">{ticket.theme ?? "— none —"}</span>
          </div>
          <div class="tk-field-label assignee">
            Release
            <span class="assignee-name" data-testid="meta-release">{formatRelease(ticket.release) || "— none —"}</span>
          </div>
        {:else}
          <label class="tk-field-label">
            Theme
            <select
              data-testid="meta-theme"
              value={ticket.theme ?? ""}
              onchange={(event) => void patchMeta("theme", event.currentTarget.value || null)}
            >
              <option value="">— none —</option>
              {#if ticket.theme && !themes.data?.some((row) => row.slug === ticket.theme)}
                <option value={ticket.theme}>{ticket.theme}</option>
              {/if}
              {#each themes.data ?? [] as row (row.slug)}
                <option value={row.slug}>{row.slug}</option>
              {/each}
            </select>
          </label>
          <label class="tk-field-label">
            Release
            <!-- TCK-0054: the wire value is a bare number, humans read "R3" —
                 text input with the shared format/parse twins. Empty clears
                 (every sidebar field resets from the UI); a non-empty value
                 that doesn't parse leaves the release unchanged — and
                 TCK-0083: the field snaps back to the wire value, so the
                 typo never lingers looking saved. -->
            <input
              data-testid="meta-release"
              type="text"
              inputmode="numeric"
              placeholder="— none —"
              value={formatRelease(ticket.release)}
              onchange={(event) => {
                const input = event.currentTarget;
                const text = input.value;
                if (text.trim().length === 0) {
                  void patchMeta("release", null);
                  return;
                }
                const parsed = parseRelease(text);
                if (parsed !== undefined) {
                  void patchMeta("release", parsed);
                } else {
                  input.value = formatRelease(ticket.release);
                }
              }}
            />
          </label>
        {/if}
        {#if ticket.assignee}
          <!-- TCK-0137: who holds it (read-only; claim/unclaim are CLI verbs). -->
          <div class="tk-field-label assignee" data-testid="meta-assignee">
            Assignee
            <span class="assignee-name" title={hold?.title ?? `claimed by ${ticket.assignee}`}><ActorLabel actor={ticket.assignee} /></span>
            {#if hold}
              <!-- TCK-6whs: since when, and its lease. -->
              <span class="hold" class:expired={hold.expired} title={hold.title} data-testid="meta-hold"
                >{hold.expired ? `lease ${hold.text}` : hold.until ? `${hold.text} · lease ${hold.until}` : hold.text}</span
              >
            {/if}
          </div>
        {/if}
        <dl class="dates">
          <!-- D2 (TCK-0035): humans get RELATIVE time at a glance; the
               absolute timestamps ride the tooltip. Machine internals
               (revision/hashes/sync probe) fold into one quiet sync
               disclosure — loud only when a conflict actually exists. -->
          <div>
            <dt>Created</dt>
            <dd title={absoluteStamp(ticket.created_at)}>{ageOf(ticket.created_at)}</dd>
          </div>
          <div>
            <dt>Modified</dt>
            <dd title={absoluteStamp(ticket.modified_at)}>{ageOf(ticket.modified_at)}</dd>
          </div>
        </dl>

        <RelationsPanel
          id={ticketId}
          links={show.data.links}
          theme={ticket.theme}
          chain={chain.data?.chain ?? []}
          code={projectCode}
          onChanged={refreshLinks}
          parent={show.data.parent ?? null}
          children={show.data.children ?? []}
          status={ticket.status}
          onHints={showHints}
          onSetStatus={(next) => void patchMeta("status", next)}
          onNewChild={newChild}
          readonly={isDeleted}
          notReady={show.data.not_ready}
        />

        <!-- TCK-sf0w (TCK-0088): the assets. Mutations invalidate the
             ticket family; the SSE `asset` kind does the same for CLI
             writes. -->
        <AssetsPanel
          id={ticketId}
          code={projectCode}
          {assets}
          onToast={toast}
          readonly={isDeleted}
          onOpen={openAsset}
          bind:editorDirty={assetEditorDirty}
          bind:this={assetsPanel}
        />

        <!-- TCK-0060: the similar-tickets panel — fetched on mount through
             the query cache (keyed /api/tasks/<id>/similar, so the existing
             invalidation sweeps refresh it), gated on a non-empty title
             (the FTS fallback's query IS the title). -->
        <!-- TCK-c04z: not on a tombstone (the route 404s there). -->
        {#if ticket.title.trim().length > 0 && !isDeleted}
          <SimilarPanel
            code={projectCode}
            id={ticketId}
            title={ticket.title}
            links={show.data.links}
            onChanged={refreshLinks}
          />
        {/if}

        <!-- TCK-0099: the machine internals (revision, hashes, the sync
             probe) behind one quiet "Details" disclosure at the sidebar's
             foot — the old `Sync <hash>` summary put a hash in the
             always-visible chrome. -->
        <details class="syncbox" data-testid="sync-details">
          <summary data-testid="sync-summary">Details</summary>
          <dl class="dates hashes">
            <div>
              <dt>Revision</dt>
              <dd class="mono" data-testid="meta-revision" title={ticket.revision}>{ticket.revision.slice(0, 8)}</dd>
            </div>
            <div>
              <dt>Desc hash</dt>
              <dd class="mono" data-testid="meta-desc-hash" title={ticket.desc_hash}>
                {ticket.desc_hash.slice(0, 8)}
              </dd>
            </div>
            <div>
              <dt>Spec hash</dt>
              <dd class="mono" data-testid="meta-spec-hash" title={ticket.spec_hash}>
                {ticket.spec_hash.slice(0, 8)}
              </dd>
            </div>
            {#if ticket.report && ticket.report_hash}
              <div>
                <dt>Report hash</dt>
                <dd class="mono" data-testid="meta-report-hash" title={ticket.report_hash}>
                  {ticket.report_hash.slice(0, 8)}
                </dd>
              </div>
            {/if}
          </dl>
          <section class="sync" data-testid="sync-probe">
            <button type="button" class="tk-btn tk-btn-secondary" onclick={() => void checkSync()} disabled={syncState === "checking"}>
              {syncState === "checking" ? "Checking…" : "Check sync"}
            </button>
            {#if syncState === "clean"}
              <p class="clean">Clean — no conflicts</p>
            {/if}
            {#if syncState === "error"}
              <p class="error">{syncError}</p>
            {/if}
            {#if syncConflict}
              <ConflictCommands commands={syncConflict.commands} reason={syncConflict.reason} />
            {/if}
          </section>
        </details>
      </aside>
    </div>
    </div>
    {#if deciding && decidePanelView}
      <!-- TCK-srfk: the side column — the same panel as the inbox, no
           backdrop; sticky, scrolling on its own. -->
      <aside class="decide-col" data-testid="decide-column" aria-label={`Decide ${decidePanelView.id}`}>
        <DecisionPanel
          view={decidePanelView}
          code={projectCode}
          {assetUrls}
          assets={assetRows}
          onOpenAsset={openAsset}
          {refs}
          actions={questionActions(decidePanelView)}
          ticketLine={false}
          onclose={closeDecide}
          nav={decideNav}
          ondecided={onDecided}
          keys
          layout="panel"
          disabled={busy[decidePanelView.id] === true}
        />
      </aside>
    {/if}
    </div>
  {:else}
    <!-- G5 (TCK-0036): bones while the ticket lands. -->
    <div class="loadinggrid" data-testid="detail-loading" role="status">
      <p class="sr">Loading {ticketId}…</p>
      <div class="main">
        <span class="tk-skel-line" style="width:10rem"></span>
        <span class="tk-skel-line" style="width:42%"></span>
        <div class="tk-skel-card" style="min-height:22rem"></div>
      </div>
    </div>
  {/if}

  <div class="toasts" aria-live="polite">
    {#each toasts as entry (entry.id)}
      <!-- One line on purpose: no template whitespace in the toast's text. -->
      <div class="toast" data-testid="editor-toast"><span class="toast-text">{entry.text}</span>{#each entry.actions as action (action.label)}<button type="button" data-testid={action.testid} onclick={() => { dismissToast(entry.id); action.run(); }}>{action.label}</button>{/each}{#if entry.reason}<ToastReason target={entry.reason} onopen={() => (entry.held = true)} onclose={() => dismissToast(entry.id)} onsaved={(text) => { dismissToast(entry.id); toast(text); }} />{/if}</div>
    {/each}
  </div>
  {#if !embedded}
    <UndoToast onundone={restoredDecision} />
  {/if}
</section>

{#if AssetViewerDialog && openIndex >= 0}
  <AssetViewerDialog
    {ticketId}
    assets={liveAssets}
    bind:index={() => openIndex, (next: number) => {
      const row = liveAssets[next];
      if (row) openAsset(row.id);
    }}
    {assetUrls}
    scheme={colorTheme.applied}
    onClose={closeAsset}
  >
    {#snippet actions(asset)}
      <AssetActions
        {asset}
        {ticketId}
        code={projectCode}
        readonly={isDeleted}
        onAction={(action) => assetsPanel?.act(action, asset)}
      />
    {/snippet}
    {#snippet caption(asset)}
      {#if isDeleted}
        <span class="viewer-caption">{asset.caption ?? ""}</span>
      {:else}
        <AssetCaption {asset} {ticketId} code={projectCode} />
      {/if}
    {/snippet}
  </AssetViewerDialog>
{/if}

<style>
  /* TCK-0111: the peek drawer is narrow whatever the viewport — the
     stacked (≤60rem / ≤45rem) layout, applied by class. */
  .detail.peek .grid,
  .detail.peek .split {
    grid-template-columns: minmax(0, 1fr);
  }
  .detail.peek .side {
    border-left: none;
    max-height: none;
    overflow-y: visible;
    padding-left: 0;
    position: static;
  }
  .grid {
    align-items: start;
    display: grid;
    gap: var(--tk-space-5);
    grid-template-columns: minmax(0, 1fr) 18rem;
  }
  /* TCK-srfk: the side column — the page narrows beside it (nothing
     dimmed); under 900px it stacks below the page. */
  .decide-wrap.deciding {
    align-items: start;
    display: grid;
    gap: var(--tk-space-4);
    grid-template-columns: minmax(0, 1fr) minmax(22rem, 30rem);
  }
  /* The narrowed page stacks its own sidebar when it runs short (the
     ≤60rem rule, by the page's width instead of the viewport's). */
  .deciding > .decide-page {
    container-type: inline-size;
    min-width: 0;
  }
  @container (max-width: 46rem) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
    .side {
      border-left: none;
      max-height: none;
      overflow-y: visible;
      padding-left: 0;
      position: static;
    }
  }
  .decide-col {
    background: var(--tk-bg);
    border-left: 1px solid var(--tk-border);
    box-sizing: border-box;
    max-height: 100vh;
    max-height: 100dvh;
    min-width: 0;
    overflow-y: auto;
    padding: var(--tk-space-3) var(--tk-space-2) var(--tk-space-4) var(--tk-space-4);
    position: sticky;
    top: 0;
  }
  .stacked .decide-wrap.deciding {
    grid-template-columns: minmax(0, 1fr);
  }
  .stacked .decide-col {
    border-left: none;
    border-top: 1px solid var(--tk-border);
    max-height: none;
    overflow-y: visible;
    padding: var(--tk-space-4) 0 0;
    position: static;
  }
  .decide-banner {
    align-items: center;
    background: color-mix(in srgb, var(--tk-status-doing) 10%, var(--tk-surface));
    border: 1px solid color-mix(in srgb, var(--tk-status-doing) 55%, var(--tk-border));
    border-radius: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-3);
    margin: 0 0 var(--tk-space-3);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .decide-banner .txt {
    flex: 1;
    min-width: 12rem;
  }
  .decide-banner b {
    color: var(--tk-status-doing-ink);
  }
  .decide-banner.from {
    border-radius: 6px;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-3);
  }
  .decide-banner .mono {
    font-family: var(--tk-font-mono);
  }
  .narrow .grid {
    grid-template-columns: minmax(0, 1fr);
  }
  /* TCK-0090: DOM order rules the stack — the document (id/title/
     desc) leads, the sidebar (metadata) follows. Supersedes TCK-0078
     F8's metadata-first `order: -1`, which buried the content below
     the fold; the ≤45rem sticky Save bar below is untouched. */
  .head {
    border-bottom: 1px solid var(--tk-border);
    margin-bottom: var(--tk-space-3);
    padding-bottom: var(--tk-space-3);
  }
  .ident {
    align-items: center;
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    margin: 0 0 var(--tk-space-2);
  }
  /* TCK-0099: the breadcrumb — muted mono path, the project segment a
     link (accent on hover), the id the copy button below. */
  .crumbs {
    align-items: baseline;
    display: flex;
    font-family: var(--tk-font-mono);
    gap: var(--tk-space-1);
  }
  .crumbs a {
    color: inherit;
    text-decoration: none;
  }
  .crumbs a:hover,
  .crumbs a:focus-visible {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .crumbs .sep {
    opacity: 0.6;
  }
  .id {
    /* TCK-0076: a real button styled back into the id text's skin —
       mono, muted, tight hit target, accent on hover/focus. (The font
       shorthand first: it would otherwise reset the mono family.) */
    background: none;
    border: none;
    color: inherit;
    cursor: pointer;
    font: inherit;
    font-family: var(--tk-font-mono);
    padding: 0;
    text-align: left;
  }
  .id:hover,
  .id:focus-visible {
    color: var(--tk-accent);
  }
  /* D1 (TCK-0033): the header status control, tinted by the ticket's own
     status token (--st set inline from lib/statusColor). */
  .status-pill {
    display: inline-flex;
    position: relative;
  }
  .status-pill .dot {
    background: var(--st);
    border-radius: 50%;
    height: 8px;
    left: 7px;
    pointer-events: none;
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    width: 8px;
  }
  .status-pill select {
    background-color: color-mix(in srgb, var(--st) 13%, var(--tk-surface));
    border: 1px solid color-mix(in srgb, var(--st) 55%, transparent);
    color: var(--tk-text);
    font-weight: 500;
    padding-left: 20px;
  }
  /* TCK-0101: the ticket title is the page title (.tk-page-title). */
  h1 {
    margin: 0 0 var(--tk-space-2);
  }
  /* TCK-0077: the rename affordances — the title itself is a button
     (same skin-back as .id), the pencil rides beside it, and the editor
     input holds the h1's scale so the swap doesn't jump. */
  .title-line {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-2);
    margin: 0 0 var(--tk-space-2);
  }
  .title-line h1 {
    margin: 0;
  }
  .title-btn {
    background: none;
    border: none;
    color: inherit;
    cursor: pointer;
    font: inherit;
    padding: 0;
    text-align: left;
  }
  .title-btn:hover,
  .title-btn:focus-visible {
    color: var(--tk-accent);
  }
  .title-pencil {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font-size: var(--tk-font-size-sm);
    padding: 0;
  }
  .title-pencil:hover,
  .title-pencil:focus-visible {
    color: var(--tk-text);
  }
  .title-input {
    background: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-xl); /* the h1's scale (TCK-0101) — no jump on swap */
    font-weight: 600;
    margin: 0 0 var(--tk-space-2);
    max-width: 42rem;
    padding: var(--tk-space-1) var(--tk-space-2);
    width: 100%;
  }
  .facts {
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    margin: 0;
  }
  .fact {
    background: none;
    border: none;
    color: inherit;
    cursor: pointer;
    font: inherit;
    padding: 0;
  }
  .fact:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .syncbox summary {
    color: var(--tk-text-muted);
    cursor: pointer;
    font-size: var(--tk-font-size-sm);
  }
  .syncbox summary:hover {
    color: var(--tk-text);
  }
  .syncbox .hashes {
    margin-top: var(--tk-space-2);
  }
  .side details.syncbox {
    border-top: 1px dashed var(--tk-border);
    padding-top: var(--tk-space-3);
  }
  select,
  .side input {
    background-color: var(--tk-surface);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 2px var(--tk-space-2);
  }
  select {
    padding-right: var(--tk-select-pad-end);
  }
  /* TCK-071v: wraps, so that the page never scrolls sideways. */
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    margin-bottom: var(--tk-space-3);
  }
  .tabs button {
    background: none;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: var(--tk-space-1) var(--tk-space-2);
  }
  .tabs button:hover {
    color: var(--tk-text);
  }
  .tabs button.active {
    border-bottom-color: var(--tk-accent);
    color: var(--tk-text);
  }
  /* Five tabs in one row on most phones. */
  .tight .tabs {
    gap: var(--tk-space-1);
  }
  .tight .tabs button {
    padding-inline: var(--tk-space-1);
  }
  .mark.stale {
    color: var(--tk-danger);
    margin-left: var(--tk-space-1);
  }
  .mark.dirty {
    color: var(--tk-status-doing-ink);
    margin-left: var(--tk-space-1);
  }
  /* TCK-c04z: the deleted banner — the external-change banner's danger
     tint, spanning both columns above the grid. */
  .deleted {
    align-items: center;
    background: color-mix(in srgb, var(--tk-danger) 8%, transparent);
    border: 1px solid var(--tk-danger);
    border-radius: var(--tk-radius);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2) var(--tk-space-3);
    justify-content: space-between;
    margin-bottom: var(--tk-space-3);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .deleted-text {
    color: var(--tk-danger);
    margin: 0;
  }
  .deleted-actions {
    align-items: center;
    display: inline-flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
  }
  .cli {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: copy;
    font: inherit;
    padding: 0;
  }
  .cli:hover code,
  .cli:focus-visible code {
    color: var(--tk-accent);
  }
  .status-text {
    background-color: color-mix(in srgb, var(--st) 13%, var(--tk-surface));
    border: 1px solid color-mix(in srgb, var(--st) 55%, transparent);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font-weight: 500;
    padding: 2px var(--tk-space-2) 2px 20px;
  }
  .status-reason {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: var(--tk-space-1) 0 0;
    overflow-wrap: anywhere;
  }
  .external {
    align-items: center;
    background: color-mix(in srgb, var(--tk-danger) 8%, transparent);
    border: 1px solid var(--tk-danger);
    border-radius: var(--tk-radius);
    color: var(--tk-danger);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
    justify-content: space-between;
    margin-bottom: var(--tk-space-3);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .split {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    overflow: hidden;
  }
  .tight .split {
    grid-template-columns: minmax(0, 1fr);
  }
  /* TCK-0078 (F6/F8): the stacked editor gets a sticky action bar —
     Save visible without scrolling — and a shorter source floor so the
     preview is reachable sooner. Full-bleed via the shell's 16px
     padding; the bottom inset keeps the bar off the home indicator.
     TCK-0099: the bar is the doc toolbar in its edit state, reordered
     below the split (flex `order`) and stuck to the bottom instead of
     the top. */
  .tight .source {
    min-height: 16rem;
  }
  .tight .toolbar.editing {
    border-bottom: none;
    border-top: 1px solid var(--tk-border);
    bottom: 0;
    margin: var(--tk-space-2) calc(-1 * var(--tk-space-4)) 0;
    order: 2;
    padding: var(--tk-space-2) var(--tk-space-4) calc(var(--tk-space-2) + env(safe-area-inset-bottom, 0px));
    top: auto;
  }
  .source {
    background: var(--tk-bg);
    border: none;
    border-right: 1px solid var(--tk-border);
    color: var(--tk-text);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    line-height: 1.5;
    min-height: 26rem;
    padding: var(--tk-space-3);
    resize: vertical;
    /* TCK-0099: soft-wrap (was `pre` — long lines ran off the edge). */
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .preview {
    background: var(--tk-surface);
    overflow-y: auto;
    padding: var(--tk-space-3);
    max-height: 40rem;
  }
  /* TCK-0099: the doc pane — toolbar first, then the document; a column
     flex so the ≤45rem edit state can reorder the toolbar below. */
  .docpane {
    display: flex;
    flex-direction: column;
  }
  /* TCK-0099: the doc toolbar — sticky at the top of the viewport while
     a long document scrolls (the page is the scroller; the shell header
     is not sticky), an opaque strip so text never shows through. */
  .toolbar {
    align-items: center;
    background: var(--tk-bg);
    color: var(--tk-text-muted);
    display: flex;
    flex-wrap: wrap;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2) var(--tk-space-3);
    margin-bottom: var(--tk-space-2);
    padding: var(--tk-space-2) 0;
    position: sticky;
    top: 0;
    z-index: 20;
  }
  .filter {
    margin-left: auto;
  }
  /* TCK-0101: the toolbar's actions are .tk-btn variants (tokens.css). */
  /* TCK-0061: the read view's per-pane thread chip — the house chip idiom
     (border + radius + sm font) on a button, hover accent like .fact. */
  .toolbar .chipbtn {
    background: none;
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .toolbar .chipbtn:hover {
    border-color: var(--tk-accent);
    color: var(--tk-accent);
  }
  .docview {
    background: var(--tk-doc);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    padding: var(--tk-space-4);
  }
  /* TCK-0052: the empty pane's invitation — the Board empty-state idiom
     (dashed, muted, centered) fitted inside the read docview. */
  .doc-empty {
    border: 1px dashed var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-5);
    text-align: center;
  }
  .doc-empty .headline {
    color: var(--tk-text);
    font-size: var(--tk-font-size);
    margin: 0;
  }
  .doc-empty .dim {
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .doc-empty code {
    font-family: var(--tk-font-mono);
    overflow-wrap: anywhere;
  }
  .doc-empty kbd {
    border: 1px solid var(--tk-border);
    border-radius: 3px;
    font-family: var(--tk-font-mono);
    padding: 0 0.3em;
  }
  .unsaved {
    color: var(--tk-status-doing-ink);
  }
  /* --- the Comments tab (TCK-0099) --- */
  .comments .empty {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .threads {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .thread-row {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-left: 3px solid var(--tk-comment);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  .thread-row.closed {
    border-left-color: var(--tk-border);
  }
  .thread-row.closed .thread-body,
  .thread-row.removed .thread-body {
    color: var(--tk-text-muted);
  }
  .thread-row.removed .thread-quote {
    text-decoration: line-through;
  }
  .thread-meta {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-2);
    margin: 0;
  }
  .thread-doc {
    color: var(--tk-text);
  }
  .thread-status[data-status="open"] {
    color: var(--tk-status-doing-ink);
  }
  .thread-flag {
    color: var(--tk-danger);
  }
  .thread-age {
    margin-left: auto;
  }
  .thread-quote {
    background: none;
    border: none;
    border-left: 3px solid var(--tk-border);
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0 0 0 var(--tk-space-2);
    text-align: left;
  }
  .thread-quote:hover,
  .thread-quote:focus-visible {
    border-left-color: var(--tk-accent);
    color: var(--tk-accent);
  }
  .thread-body {
    font-size: var(--tk-font-size-sm);
  }
  .thread-body :global(.md-render > :first-child) {
    margin-top: 0;
  }
  .thread-body :global(.md-render > :last-child) {
    margin-bottom: 0;
  }
  /* --- the Questions tab (TCK-0027) --- */
  .questions {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    margin-top: var(--tk-space-2);
  }

  .qcard {
    background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding: var(--tk-space-3);
  }
  .qcard.focus-pulse {
    animation: tk-q-pulse 2.4s ease-out 1;
    border-color: var(--tk-accent);
  }
  @keyframes tk-q-pulse {
    0% {
      background: color-mix(in srgb, var(--tk-accent) 30%, transparent);
    }
    100% {
      background: color-mix(in srgb, var(--tk-surface) 65%, transparent);
    }
  }
  .qhead {
    align-items: baseline;
    color: var(--tk-text-muted);
    display: flex;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-3);
  }
  .qhead .qid {
    color: var(--tk-text);
  }
  .qstatus[data-status="open"] {
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-sm);
  }
  .qstatus[data-status="answered"],
  .qstatus[data-status="resolved"] {
    color: var(--tk-status-done);
    font-size: var(--tk-font-size-sm);
  }
  .qdate {
    font-size: var(--tk-font-size-sm);
    margin-left: auto;
  }
  .qtoggle {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    font-size: var(--tk-font-size-sm);
    padding: 0;
    text-align: left;
  }
  .qtoggle:hover {
    color: var(--tk-text);
  }
  /* TCK-paa6: the decision itself is DecisionPanel's; the card keeps
     the answer, resolve and full-page blocks. */
  .qpage {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-xs);
    text-decoration: none;
  }
  .qpage:hover {
    color: var(--tk-accent);
    text-decoration: underline;
  }
  .answer {
    border-left: 3px solid var(--tk-accent);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    padding-left: var(--tk-space-2);
  }
  .resolve {
    align-items: center;
    display: flex;
    gap: var(--tk-space-2);
  }
  .agent-action {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-style: italic;
  }
  .resolved {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin-right: var(--tk-space-1);
    padding: 0 var(--tk-space-1);
  }
  .resolved-item {
    margin-right: var(--tk-space-2);
    white-space: nowrap;
  }
  .resolved-item .chip {
    margin-right: 0;
  }
  .chip-action {
    background: none;
    border: 0;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    margin-left: var(--tk-space-1);
    padding: 0;
  }
  .chip-action:hover:not(:disabled),
  .chip-action:focus-visible {
    color: var(--tk-text);
    text-decoration: underline;
  }
  .chip-action:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .qwaiting {
    border: 1px solid var(--tk-status-doing);
    border-radius: var(--tk-radius);
    color: var(--tk-status-doing-ink);
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-1);
  }
  .qrevised {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-style: italic;
  }
  .questions .empty {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  /* TCK-0099: sticky on desktop — the sidebar stays in view while a
     long spec scrolls; a sidebar taller than the viewport scrolls itself.
     The stacked layout (≤60rem) keeps it in flow below the document. */
  .side {
    border-left: 1px solid var(--tk-border);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
    max-height: 100vh;
    max-height: 100dvh;
    overflow-y: auto;
    padding-left: var(--tk-space-4);
    position: sticky;
    top: 0;
  }
  .narrow .side {
    border-left: none;
    max-height: none;
    overflow-y: visible;
    padding-left: 0;
    position: static;
  }
  /* TCK-0101: the sidebar heading is .tk-section-label, each field's
     label .tk-field-label (tokens.css); only the stacking is local. */
  .side label {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
  }
  .dates {
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    gap: var(--tk-space-1);
    margin: 0;
  }
  .dates div {
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  .dates dt {
    color: var(--tk-text-muted);
  }
  .dates dd {
    margin: 0;
  }
  .mono {
    font-family: var(--tk-font-mono);
  }
  .sync {
    border-top: 1px dashed var(--tk-border);
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    padding-top: var(--tk-space-3);
  }
  .sync button {
    align-self: flex-start;
  }
  .clean {
    color: var(--tk-status-done);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .assignee {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-1);
  }
  .assignee-name {
    font-weight: 500;
    color: var(--tk-text);
    overflow-wrap: anywhere;
  }
  .hold {
    font-size: var(--tk-font-size-sm);
    font-variant-numeric: tabular-nums;
    font-weight: 400;
  }
  .hold.expired {
    color: var(--tk-status-doing-ink);
  }
  .toasts {
    bottom: calc(var(--tk-space-4) + env(safe-area-inset-bottom, 0px));
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    position: fixed;
    right: calc(var(--tk-space-4) + env(safe-area-inset-right, 0px));
    z-index: 450; /* over the asset viewer and editor: their actions toast */
  }
  .toast {
    background: var(--tk-text);
    border-radius: var(--tk-radius);
    color: var(--tk-bg);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    margin: 0;
    max-width: min(34rem, calc(100vw - 2 * var(--tk-space-4)));
    overflow-wrap: anywhere;
    padding: var(--tk-space-2) var(--tk-space-3);
  }
  /* TCK-0116: action buttons (the parent-hint fix) sit after the text and
     wrap under it on narrow screens. */
  .toast:has(button) {
    align-items: center;
    display: flex;
    flex-wrap: wrap;
    gap: var(--tk-space-2);
    min-width: min(20rem, calc(100vw - 2 * var(--tk-space-4)));
  }
  .viewer-caption {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .toast-text {
    flex: 1 1 14rem;
    white-space: pre-line;
  }
  .toast button {
    background: none;
    border: 1px solid currentcolor;
    border-radius: var(--tk-radius);
    color: inherit;
    cursor: pointer;
    font: inherit;
    padding: 0 var(--tk-space-2);
    white-space: nowrap;
  }
  .error {
    color: var(--tk-danger);
  }
  .loadinggrid .main {
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-3);
  }
  .sr {
    height: 1px;
    margin: 0;
    overflow: hidden;
    position: absolute;
    width: 1px;
  }
</style>
