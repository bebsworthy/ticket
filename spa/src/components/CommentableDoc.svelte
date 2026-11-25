<script lang="ts">
  // CommentableDoc (TCK-0026) — the human comment surface over the ported
  // position-tracking renderer (ADR 0001 §4 sketch). ONE component serves
  // the detail read view and the editor's preview pane: it renders the
  // canonical content, owns selection → anchor (`selectionToAnchor` — the
  // UI range preview is advisory; server validation is the authority and
  // a server-corrected range lands via the post-save refetch), the
  // floating [💬 Comment] action on a non-empty selection, the composer
  // (quoted src_text — TCK-0099: the L3-C1→L6-C270 range rides the quote's
  // tooltip, never visible copy → POST {target,from,to,
  // src_text,text}), and the overlays from lib/commentDoc.ts (highlight
  // marks → thread popover with close/reopen/edit/remove; closed = dimmed
  // + struck marker; drifted = marker without a span — never hidden;
  // soft-removed visible only under the show-removed toggle; TCK-0099:
  // resolved rows only under the filter's resolved level), and the
  // reading-view presence layer (TCK-0061): the cmt-band block band, the
  // open-thread emphasis, and the exported openThreadFor jump the detail
  // read view's thread chip calls.
  //
  // While the editor pane is DIRTY the preview shows draft bytes the
  // server does not hold: anchors would validate against the stored
  // document, so overlays and the comment action are suspended (`locked`)
  // until the pane is saved or reverted — the ADR's "the comment view's
  // doc is read-only" rule applied to the split view.
  //
  // TCK-c04z: `readonly` (a soft-deleted ticket) keeps the overlays and
  // threads readable but offers no write: no selection action, no
  // composer, no thread actions.
  //
  // TCK-qg4r: a `subject` says whose text this is; without one it is the
  // document `target` of the ticket `id`. A project document brings `page`
  // (its links and images resolve), `plain` (its source, when it cannot be
  // rendered) and `revision`: its file changes under the reader, so a span
  // is added to the text it was selected in and to no other. When the text
  // moved, the draft stays and the span must be selected again.
  import { untrack } from "svelte";
  import MarkdownView from "./MarkdownView.svelte";
  import { Popover } from "bits-ui";
  import { renderDocument, type PageHooks } from "../lib/markdown/render.ts";
  import CloseNote from "./CloseNote.svelte";
  import AssetPicker from "./AssetPicker.svelte";
  import { hydrateAssetEmbeds } from "../lib/markdown/embeds.ts";
  import { acceptFiles, placeholdersConfirmed, type InsertSurface } from "../lib/textInsert.ts";
  import { hydrateDiagrams } from "../lib/markdown/mermaid.ts";
  import { lightboxTarget, type LightboxImage } from "../lib/markdown/lightbox.ts";
  import { theme } from "../lib/theme.svelte.ts";
  import Lightbox from "./Lightbox.svelte";
  import { RenderContext } from "../lib/markdown/anchor.ts";
  import { absoluteStamp, ageAgo } from "../lib/questions.ts";
  import { renderSource } from "../lib/markdown/source.ts";
  import { followPageLink } from "../lib/markdown/pageLinks.ts";
  import { steady } from "../lib/steady.ts";
  import { useTicketRefs, type TicketRefs } from "../lib/ticketRefs.svelte.ts";
  import {
    applyOverlays,
    sameSpan,
    visibleComments,
    type AnchorSpan,
  } from "../lib/commentDoc.ts";
  import { textChanged, ticketComments, type CommentSubject } from "../lib/commentSubject.ts";
  import { getActiveProject } from "../api/project.ts";
  import type { AssetRow, CommentRow, ContentTarget } from "../api/types.ts";

  let {
    id = "",
    code = getActiveProject(),
    target = "desc",
    subject: given,
    content = "",
    revision = "",
    page,
    plain = false,
    comments = [],
    tombstones = [],
    showRemoved = false,
    showResolved = true,
    locked = false,
    uncommented = false,
    readonly = false,
    assetUrls,
    assets,
    onOpenAsset,
    refs,
    onToast = (_text: string) => {},
    onRemoved = (_comment: CommentRow) => {},
    onDraft = (_unsaved: boolean) => {},
    onrendered,
  }: {
    /** The ticket id — comment mutations post against it. */
    id?: string;
    /** Its project. */
    code?: string | null;
    /** Which document this instance renders. */
    target?: ContentTarget;
    /** Instead of `id` and `target`: whose text this is. */
    subject?: CommentSubject;
    /** The CANONICAL content to render (what a save lands). */
    content?: string;
    /** What the server knows `content` by; a project document's hash. */
    revision?: string;
    /** A project document: how its links and images resolve. */
    page?: PageHooks;
    /** Show the source, a line at a time. */
    plain?: boolean;
    /** The server's visible comment rows (every document; filtered here). */
    comments?: CommentRow[];
    /** This session's removal tombstones (visible only under the toggle). */
    tombstones?: CommentRow[];
    showRemoved?: boolean;
    /** TCK-0099: the comments filter's resolved level (closed rows). */
    showResolved?: boolean;
    /** Dirty editor pane: suspend overlays + commenting (see header note). */
    locked?: boolean;
    /** Nothing that could have comments yet (TCK-xrwq): no word about them. */
    uncommented?: boolean;
    /** TCK-c04z: a deleted ticket — threads readable, no comment writes. */
    readonly?: boolean;
    /** TCK-0088: filename → byte-route URL for `assets/<name>` image refs. */
    assetUrls?: Map<string, string>;
    /** TCK-xfx1: the rows behind `assetUrls`, for the embeds; a click on one
     * calls `onOpenAsset`. */
    assets?: Map<string, AssetRow>;
    onOpenAsset?: (aid: string) => void;
    /** TCK-ag4w: show ticket references, here and in the threads. */
    refs?: TicketRefs;
    onToast?: (text: string) => void;
    /** A method, so that a caller may say which kind of row it gets. */
    onRemoved?(comment: CommentRow): void;
    /** Whether a comment is being written that would be lost. */
    onDraft?: (unsaved: boolean) => void;
    /** After each render, with its root. */
    onrendered?: (root: HTMLElement) => void;
  } = $props();

  const subject = $derived(given ?? ticketComments(id, target));

  // --- render + overlays ---------------------------------------------------------------

  let host: HTMLElement | undefined = $state();
  let warnings = $state<string[]>([]);
  // The live RenderContext for selection mapping — null while locked — and
  // the revision of the text it is of.
  let ctx: RenderContext | null = null;
  let ctxRevision = "";

  // A dirty pane is the editor preview: an id still being typed is not asked
  // for.
  const ticketRefs = useTicketRefs(
    () => (plain ? undefined : refs),
    () => content,
    () => (locked ? 300 : 0),
  );

  const overlayRows = $derived.by(
    steady(() =>
      locked
        ? []
        : visibleComments(
            comments.filter((row) => subject.owns(row)),
            tombstones.filter((row) => subject.owns(row)),
            showRemoved,
            showResolved,
          ),
    ),
  );

  // Replaces the whole document: it must run for a change only, never for a
  // refetch that brought the same (the reader's selection would be lost).
  $effect(() => {
    const hostEl = host;
    if (!hostEl) return;
    const rows = overlayRows;
    const scheme = theme.applied;
    const result = plain ? renderSource(content, document) : renderDocument(content, document, { assetUrls, page });
    // TCK-ag4w: the chips BEFORE the overlays, so a comment across an id
    // marks the pieces the chip left.
    void ticketRefs.key;
    const leaves = ticketRefs.wrap(result.leaves, hostEl);
    // What a project document hides (an HTML comment) is nothing to select
    // or to mark.
    const shown = page ? leaves.filter((leaf) => !leaf.node.parentElement?.closest(".md-hidden")) : leaves;
    const context = new RenderContext(result.doc, shown);
    hostEl.replaceChildren(result.root);
    warnings = result.warnings;
    // Overlays split text nodes, so selection mapping MUST use the
    // post-overlay context applyOverlays returns (re-registered pieces).
    ctx = locked ? null : applyOverlays(context, document, rows, page ? result.root : undefined);
    // Untracked: another revision of the same text is no new render.
    untrack(() => {
      ctxRevision = revision;
      onrendered?.(result.root);
    });
    // TCK-hg07: mermaid fences hydrate AFTER the overlays, and so do the
    // asset embeds of TCK-xfx1 (the passes add no text nodes, so the leaf
    // map above stays valid). This effect re-runs on every comment change —
    // the diagram cache makes that free. A dirty pane is the editor preview mid-typing: new renders
    // wait 300 ms (each keystroke aborts the previous pass).
    const pass = new AbortController();
    const passOptions = { scheme, signal: pass.signal, delayMs: locked ? 300 : 0 };
    const passes = [hydrateDiagrams(result.root, passOptions)];
    if (assets && assetUrls) {
      passes.push(
        hydrateAssetEmbeds(result.root, {
          ...passOptions,
          assets,
          urls: assetUrls,
          onOpen: (aid) => onOpenAsset?.(aid),
        }),
      );
    }
    void Promise.all(passes).then((extra) => {
      if (!pass.signal.aborted && extra.flat().length > 0) warnings = [...result.warnings, ...extra.flat()];
    });
    return () => {
      pass.abort();
      hostEl.replaceChildren();
      ctx = null;
    };
  });

  // After the render effect: a status or title change repaints in place.
  $effect(() => {
    if (host) ticketRefs.paint(host);
  });

  // Open-thread emphasis (TCK-0061): while a thread's popover is open, its
  // band block lifts to `cmt-band-active` and its own marks/marker lift to
  // `cmt-active` — explicit class toggling (no :has(): jsdom doesn't know
  // it). Declared AFTER the overlay effect so a rebuild (a lifecycle op's
  // invalidate → refetch wipes the classes while the popover stays open)
  // re-runs this after the fresh overlays land.
  $effect(() => {
    const hostEl = host;
    const openId = thread?.id ?? null;
    // Track the overlay inputs so this re-runs after every rebuild.
    void content;
    void comments;
    void tombstones;
    void showRemoved;
    void showResolved;
    void locked;
    void ticketRefs.key;
    if (!hostEl) return;
    for (const el of hostEl.querySelectorAll(".cmt-band-active")) el.classList.remove("cmt-band-active");
    for (const el of hostEl.querySelectorAll(".cmt-active")) el.classList.remove("cmt-active");
    if (!openId) return;
    for (const el of hostEl.querySelectorAll(`[data-comment-id="${CSS.escape(openId)}"]`)) {
      el.classList.add("cmt-active");
      el.closest(".cmt-band")?.classList.add("cmt-band-active");
    }
  });

  // --- selection → floating action -------------------------------------------------------

  /** A span, and the text it was selected in. */
  interface Place {
    span: AnchorSpan;
    doc: string;
    revision: string;
  }

  let action = $state<(Place & { x: number; y: number; top: number }) | null>(null);

  $effect(() => {
    const handler = (): void => {
      const hostEl = host;
      const context = ctx;
      if (!hostEl || !context || locked || readonly || (composer && !outdated) || thread) {
        action = null;
        return;
      }
      const selection = document.getSelection();
      if (!selection || selection.rangeCount === 0) {
        action = null;
        return;
      }
      const range = selection.getRangeAt(0);
      if (range.collapsed || !hostEl.contains(range.commonAncestorContainer)) {
        action = null;
        return;
      }
      let span: AnchorSpan;
      try {
        // TCK-0099: a NEW selection snaps to word boundaries (a drag
        // that starts inside "notes" anchors "notes", never "not").
        span = context.selectionToAnchor(range, { snapWords: true });
      } catch {
        action = null;
        return;
      }
      if (span.src_text.length === 0) {
        action = null;
        return;
      }
      // jsdom's Range has no getBoundingClientRect — degrade to the origin.
      const rect =
        typeof range.getBoundingClientRect === "function"
          ? range.getBoundingClientRect()
          : { left: 0, top: 0, bottom: 0 };
      action = { x: rect.left, y: rect.bottom + 8, top: rect.top, span, doc: context.doc, revision: ctxRevision };
    };
    document.addEventListener("selectionchange", handler);
    return () => document.removeEventListener("selectionchange", handler);
  });

  // A composer opened while the pane was CLEAN must not survive the pane
  // going dirty (F4): the lock's contract has no pre-opened exception, so
  // the draft is cancelled (no POST, no stale span) the moment `locked`
  // flips — the selection handler above only clears on the NEXT
  // selectionchange, which a dirtying keystroke need not produce.
  $effect(() => {
    if (locked || readonly) {
      composer = null;
      action = null;
    }
  });

  // --- the composer -----------------------------------------------------------------------

  let composer = $state<
    | (Place & {
        x: number;
        y: number;
        text: string;
        saving: boolean;
        /** The revision the server no longer has. */
        refused: string | null;
      })
    | null
  >(null);

  // The text moved on since the span was selected, and the span with it.
  const outdated = $derived(
    composer !== null &&
      (composer.refused === revision ||
        (composer.revision !== revision && !sameSpan(composer.doc, content, composer.span))),
  );

  function openComposer(): void {
    if (!action || locked || readonly) return;
    const { span, doc, revision } = action;
    // (x, y) is the pre-clamped anchor point the Popover is placed from —
    // composerY keeps the flip-above-the-selection semantics (TCK-0069).
    const at = { x: clampX(action.x), y: composerY(action) };
    composer = { span, doc, revision, ...at, text: composer?.text ?? "", saving: false, refused: null };
    action = null;
    document.getSelection()?.removeAllRanges();
  }

  async function saveComposer(): Promise<void> {
    if (!composer || composer.saving || locked || readonly || outdated) return;
    const text = composer.text;
    if (text.trim().length === 0) return; // the server refuses empty text; keep composing
    if (!placeholdersConfirmed(text)) return;
    composer.saving = true;
    const sent = revision;
    try {
      const created = await subject.add(composer.span, text, sent);
      // The mismatch hint rides the JSON payload (extraction wins) — surfaced, never silent.
      if (created.warning) onToast(created.warning);
      composer = null;
      subject.changed(); // the refetched row IS the authority (range may be corrected)
    } catch (error) {
      if (textChanged(error)) {
        if (composer) composer.refused = sent;
        subject.changed();
      } else {
        onToast(`comment failed: ${(error as Error).message}`);
      }
      // The composer may have been closed while the request was in flight.
      if (composer) composer.saving = false;
    }
  }

  // TCK-xfx1: where an asset inserted into a comment lands. An upload holds
  // the composer (the thread's edit) it started in: reopened on another
  // selection, it is another draft.
  let composerArea = $state<HTMLTextAreaElement | null>(null);
  function composerSurface(): InsertSurface | null {
    const ticket = subject.ticket;
    if (ticket === null) return null;
    const span = composer?.span;
    const own = (): boolean => composer !== null && composer.span === span;
    return {
      code,
      ticket,
      read: () => (composer !== null && own() ? composer.text : null),
      write: (text) => {
        if (composer !== null && own()) composer.text = text;
      },
      area: () => (own() ? composerArea : null),
    };
  }

  let editArea = $state<HTMLTextAreaElement | null>(null);
  function editSurface(): InsertSurface | null {
    const ticket = subject.ticket;
    if (ticket === null) return null;
    const comment = thread?.id;
    const own = (): boolean => editing && thread?.id === comment;
    return {
      code,
      ticket,
      read: () => (own() ? editText : null),
      write: (text) => {
        if (own()) editText = text;
      },
      area: () => (own() ? editArea : null),
    };
  }

  // --- the thread popover -------------------------------------------------------------------

  let thread = $state<{ id: string; x: number; y: number } | null>(null);
  let editing = $state(false);
  let editText = $state("");
  let busy = $state(false);

  // TCK-c04z: a delete arriving mid-edit drops the thread's edit form too.
  $effect(() => {
    if (readonly) editing = false;
  });

  const pool = $derived([
    ...comments.filter((row) => subject.owns(row)),
    ...tombstones.filter((row) => subject.owns(row)),
  ]);
  const threadRow = $derived.by(() => {
    const open = thread;
    return open ? (pool.find((row) => row.id === open.id) ?? null) : null;
  });

  // A string: a refetch brings the same id in a new row, and a changed prop
  // mounts the panel's focus scope again, which takes the focus from whoever
  // writes in it (TCK-pksg).
  const threadId = $derived(threadRow?.id);

  // A comment being written would be lost with this component.
  const unsaved = $derived(
    (composer !== null && composer.text.trim() !== "") ||
      (editing && threadRow !== null && editText !== threadRow.text),
  );
  $effect(() => onDraft(unsaved));
  $effect(() => () => onDraft(false));

  /** Open a thread at a place of the page that is not in the text. */
  export function openThread(commentId: string, at: { x: number; y: number }): void {
    thread = { id: commentId, x: at.x, y: at.y };
    editing = false;
    action = null;
    composer = null;
  }

  /**
   * Jump-and-open for the reading view's thread chip (TCK-0061): open the
   * named thread's popover AND bring its anchor into view. Works for both
   * renderings — the `mark` and a drifted `sup` carry the same
   * `data-comment-id`. Exported on the component instance (Detail's
   * `bind:this` handle). TCK-0099: reports whether the anchor was found
   * (the Comments tab toasts when a locked pane has no overlays).
   */
  export function openThreadFor(commentId: string): boolean {
    const hostEl = host;
    if (!hostEl) return false;
    const hit = hostEl.querySelector(`[data-comment-id="${CSS.escape(commentId)}"]`);
    if (!hit) return false;
    // jsdom degrade, same shape as the selection action's Range guard.
    const rect =
      typeof hit.getBoundingClientRect === "function"
        ? hit.getBoundingClientRect()
        : { left: 0, bottom: 0 };
    hit.scrollIntoView?.({ block: "center" }); // jsdom: not implemented — optional
    openThread(commentId, { x: rect.left, y: rect.bottom + 8 });
    return true;
  }

  let lightbox = $state<LightboxImage | null>(null);

  function onHostClick(event: MouseEvent): void {
    const image = lightboxTarget(event.target);
    if (image && !(event.target as Element).closest("[data-comment-id]")) {
      lightbox = image;
      return;
    }
    const hit = (event.target as Element | null)?.closest("[data-comment-id]");
    if (page) {
      // A link under a comment is still a link; the comment's own marker is
      // not part of it.
      const marker = hit?.getAttribute("data-testid") === "comment-marker";
      if (marker) event.preventDefault();
      else if (followPageLink(event) || (event.target as Element | null)?.closest("a[href]")) return;
    }
    if (!hit) return;
    const commentId = hit.getAttribute("data-comment-id");
    if (!commentId) return;
    // Overlap reachability (the F2 ruling): a span click lands on the
    // INNERMOST covering mark (closest() from the target), so the marker
    // chips are the DIRECT path to a specific thread — but repeat clicks
    // of the same overlap region CYCLE through its covering stack
    // (innermost → wrap to outermost → …), making every comment in a
    // stack reachable from the shared text itself.
    let next = commentId;
    if (hit.getAttribute("data-testid") !== "comment-marker") {
      const stack: string[] = [];
      let node: Element | null = hit;
      while (node) {
        const id = node.getAttribute("data-comment-id");
        if (id && !stack.includes(id)) stack.unshift(id); // outermost first
        node = node.parentElement?.closest("[data-comment-id]") ?? null;
      }
      const at = thread ? stack.indexOf(thread.id) : -1;
      if (at >= 0 && stack.length > 0) {
        next = (stack[(at + 1) % stack.length] as string) ?? commentId; // same region → cycle
      } // else: fresh click → the innermost mark (commentId) — unchanged
    }
    const rect = hit.getBoundingClientRect();
    openThread(next, { x: rect.left, y: rect.bottom + 8 });
  }

  async function run(op: () => Promise<unknown>): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      await op();
      editing = false;
      subject.changed();
    } catch (error) {
      onToast(`comment op failed: ${(error as Error).message}`);
    } finally {
      busy = false;
    }
  }

  function closeThread(): void {
    if (!threadRow) return;
    void run(() => subject.setStatus(threadRow!.id, "closed"));
  }

  function reopenThread(): void {
    if (!threadRow) return;
    void run(() => subject.setStatus(threadRow!.id, "open"));
  }

  function startEdit(): void {
    if (!threadRow) return;
    editText = threadRow.text;
    editing = true;
  }

  function saveEdit(): void {
    if (!threadRow || editText.trim().length === 0) return;
    if (!placeholdersConfirmed(editText, threadRow.text)) return;
    void run(() => subject.edit(threadRow!.id, editText));
  }

  function removeThread(): void {
    if (!threadRow) return;
    const row = threadRow;
    void run(async () => {
      const removed = await subject.remove(row.id);
      // The DELETE data is the removed row (deleted_at set) — the only
      // removed-comment view the API ever serves, kept as the tombstone.
      if (removed && typeof removed === "object" && removed.id) onRemoved(removed);
    });
  }

  /** Right-clamp for the floating action / panel anchor (TCK-0078 F12):
   * the panel is ~22rem wide, but on a phone the viewport IS the bound —
   * reserve min(22rem + gutters, viewport − gutters) so narrow screens
   * clamp to a near-full-width panel instead of a negative range.
   * Desktop (wide viewports) computes exactly the old 360px reserve. */
  function clampX(x: number): number {
    if (typeof window === "undefined") return x;
    const reserved = Math.min(360, window.innerWidth - 16);
    return Math.max(8, Math.min(x, window.innerWidth - reserved));
  }

  // The floating surfaces are position: fixed — the pane scrolls under
  // them, so a below-fold placement can NEVER be scrolled into reach
  // (F3). `est` is a conservative panel height; the .cdoc-panel CSS
  // max-height caps the real panel too, so Save stays pointer-reachable
  // (and keyboard-reachable — native button/textarea focus) even on
  // viewports shorter than the estimate.
  function clampY(y: number, est: number): number {
    const vh = typeof window !== "undefined" ? window.innerHeight : 800;
    return Math.max(8, Math.min(y, vh - est - 8));
  }

  // TCK-0069: the composer/thread panels are Bits UI Popovers now. The
  // hand-rolled clamping stays in the virtual ANCHOR the popover is
  // placed from (jsdom has no layout, so the deterministic math must not
  // move into the primitive), while bits' own collision handling
  // (flip + shift, 8px padding) backs it up in real browsers where the
  // panel's measured box matters. `strategy: "fixed"` keeps the pane
  // scrolling UNDER the panel (F3). Outside presses are prevented —
  // today's panels close only through their own Cancel/✕/save buttons
  // (an outside click must never eat a draft), while Escape closes via
  // the primitive.
  function panelAnchor(x: number, y: number): { getBoundingClientRect: () => DOMRect } {
    return {
      getBoundingClientRect: () =>
        ({
          x,
          y,
          left: x,
          top: y,
          right: x,
          bottom: y,
          width: 0,
          height: 0,
          toJSON: () => ({}),
        }) as DOMRect,
    };
  }

  // Composer placement: naturally 36px under the (clamped) action, but
  // FLIPPED above the selection when that would overflow the viewport —
  // a below-fold selection must still get an on-screen composer.
  function composerY(at: { y: number; top: number }): number {
    const below = at.y + 36;
    if (below + 360 <= (typeof window !== "undefined" ? window.innerHeight : 800) - 8) return below;
    return clampY(at.top - 360 - 12, 360);
  }
</script>

<section class="cdoc" data-testid="commentable-doc" data-target={subject.target}>
  {#if warnings.length > 0}
    <p class="md-warnings" data-testid="md-warnings">
      {warnings.length} rendering warning(s): {warnings.join("; ")}
    </p>
  {/if}
  {#if locked && !uncommented}
    <p class="locked" data-testid="comments-locked">
      Save (or revert) to comment — highlights return once the preview matches the stored document
    </p>
  {/if}
  <!-- The host is a SELECTION surface (floating 💬 action on text
       ranges), not an interactive control — keyboard users reach every
       comment through the rendered marks. Pointer-only by design, per
       the spec's read-only document model. -->
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="cdoc-host" data-testid="md-render" bind:this={host} onclick={onHostClick}></div>

  {#if lightbox}
    <Lightbox
      src={lightbox.src}
      alt={lightbox.alt}
      surface={lightbox.diagram}
      testid="md-lightbox"
      onClose={() => (lightbox = null)}
    />
  {/if}

  {#if action && (!composer || outdated) && !thread}
    <!-- TCK-0099: the themed secondary button (it was an inverted
         text-on-bg chip — a light slab in dark mode). -->
    <button
      type="button"
      class="tk-btn tk-btn-secondary cdoc-action"
      data-testid="comment-action"
      style="left:{clampX(action.x)}px; top:{clampY(action.y, 32)}px"
      onclick={openComposer}
    >
      💬 Comment
    </button>
  {/if}

  {#if composer}
    {@const composerAssets = composerSurface()}
    <Popover.Root
      open
      onOpenChange={(next) => {
        if (!next) composer = null;
      }}
    >
      <Popover.Content
        class="cdoc-panel cdoc-composer"
        strategy="fixed"
        align="start"
        collisionPadding={8}
        /* Non-modal on purpose (F4): the source pane stays editable while
           the composer is open — no focus trap. */
        trapFocus={false}
        customAnchor={panelAnchor(composer.x, composer.y)}
        onInteractOutside={(event) => event.preventDefault()}
        data-testid="comment-composer"
        data-target={subject.target}
        role="dialog"
        aria-label="new comment"
      >
        <!-- TCK-0099: the source range is dev-speak — it rides the quote's
             tooltip (and data-range, the anchor-equivalence tests' read)
             instead of a visible `L3-C1→L6-C270` line. -->
        <blockquote
          class="cdoc-quote"
          data-testid="comment-composer-quote"
          data-range="{composer.span.from}→{composer.span.to}"
          title="source {composer.span.from}→{composer.span.to}"
        >
          {#each composer.span.src_text.split("\n") as line, i (i)}
            <span>&gt; {line}</span>
          {/each}
        </blockquote>
        <textarea
          bind:this={composerArea}
          class:alone={!composerAssets}
          data-testid="comment-composer-text"
          placeholder="Comment (markdown)"
          value={composer.text}
          oninput={(event) => {
            composer!.text = event.currentTarget.value;
          }}
          {@attach acceptFiles(() => (readonly ? null : composerSurface()))}
        ></textarea>
        {#if outdated}
          <p class="cdoc-outdated" role="status" data-testid="comment-composer-outdated">
            The document changed here. Select the text again: what you wrote is kept.
          </p>
        {/if}
        <div class="cdoc-row">
          {#if composerAssets}
            <span class="cdoc-asset"><AssetPicker surface={composerAssets} testid="comment-composer-asset" /></span>
          {/if}
          <button type="button" class="tk-btn tk-btn-secondary" data-testid="comment-composer-cancel" onclick={() => (composer = null)}>
            Cancel
          </button>
          <button
            type="button"
            class="tk-btn tk-btn-primary"
            data-testid="comment-composer-save"
            disabled={composer.saving || outdated || composer.text.trim().length === 0}
            onclick={() => void saveComposer()}
          >
            {composer.saving ? "Saving…" : "Save"}
          </button>
        </div>
      </Popover.Content>
    </Popover.Root>
  {/if}

  {#if thread && threadRow}
    <Popover.Root
      open
      onOpenChange={(next) => {
        if (!next) thread = null;
      }}
    >
      <Popover.Content
        class="cdoc-panel cdoc-thread"
        strategy="fixed"
        align="start"
        collisionPadding={8}
        /* Same non-modal contract as the composer (F4). */
        trapFocus={false}
        customAnchor={panelAnchor(clampX(thread.x), clampY(thread.y, 360))}
        onInteractOutside={(event) => event.preventDefault()}
        data-testid="comment-thread"
        data-comment-id={threadId}
        role="dialog"
        aria-label="comment thread"
      >
      <header class="cdoc-head">
        <!-- D5 (TCK-0036): humans read "1h ago · description"; the anchor
             coordinates + absolute stamp ride the tooltip for CLI round-trips
             (TCK-0107: the stamp in the viewer's local zone).
             TCK-0096: ageAgo — past a week the date stands unsuffixed. -->
        <span
          class="cdoc-meta"
          data-testid="thread-meta"
          title="{threadRow.id} · {absoluteStamp(threadRow.date)} · {subject.target} {threadRow.from}→{threadRow.to}"
        >
          {ageAgo(threadRow.date)} · {subject.name}
        </span>
        <button
          type="button"
          class="cdoc-x"
          data-testid="thread-dismiss"
          aria-label="dismiss"
          title="dismiss"
          onclick={() => (thread = null)}
        >
          ✕
        </button>
      </header>
      <p class="cdoc-chips">
        <!-- TCK-0099: the stored `closed` reads as the action that made it.
             No author chip: comments are author-blind (SPEC §4.2). -->
        <span class="chip" data-testid="thread-status" data-status={threadRow.status}
          >{threadRow.status === "closed" ? "resolved" : threadRow.status}</span
        >
        {#if threadRow.drifted}<span class="chip drift" data-testid="thread-drifted">(drifted)</span>{/if}
        {#if threadRow.file_missing}<span class="chip drift" data-testid="thread-file-missing">(file missing)</span>{/if}
        {#if threadRow.deleted_at}<span class="chip gone" data-testid="thread-removed">removed</span>{/if}
      </p>
      <blockquote class="cdoc-quote" data-testid="thread-src">{threadRow.src_text}</blockquote>
      {#if editing && !readonly}
        {@const editAssets = editSurface()}
        <textarea
          bind:this={editArea}
          class:alone={!editAssets}
          data-testid="thread-edit-text"
          value={editText}
          oninput={(event) => {
            editText = event.currentTarget.value;
          }}
          {@attach acceptFiles(() => (readonly ? null : editSurface()))}
        ></textarea>
        <div class="cdoc-row">
          {#if editAssets}
            <span class="cdoc-asset"><AssetPicker surface={editAssets} testid="thread-edit-asset" /></span>
          {/if}
          <button type="button" class="tk-btn tk-btn-secondary" data-testid="thread-edit-cancel" onclick={() => (editing = false)}>
            Cancel
          </button>
          <button
            type="button"
            class="tk-btn tk-btn-primary"
            data-testid="thread-edit-save"
            disabled={busy || editText.trim().length === 0}
            onclick={saveEdit}
          >
            Save
          </button>
        </div>
      {:else}
        <div class="cdoc-thread-text" data-testid="thread-text">
          <MarkdownView source={threadRow.text} {assetUrls} {assets} {onOpenAsset} {refs} />
        </div>
        {#if threadRow.note}
          <CloseNote row={threadRow} />
        {/if}
        {#if !threadRow.deleted_at && !readonly}
          <div class="cdoc-row">
            {#if threadRow.status === "open"}
              <!-- TCK-0099: "Resolve" (the ✕ in the header only dismisses
                   the popover); the testid keeps the CLI verb. -->
              <button type="button" class="tk-btn tk-btn-secondary" data-testid="thread-close" disabled={busy} onclick={closeThread}>
                Resolve
              </button>
            {:else}
              <button type="button" class="tk-btn tk-btn-secondary" data-testid="thread-reopen" disabled={busy} onclick={reopenThread}>
                Reopen
              </button>
            {/if}
            <button type="button" class="tk-btn tk-btn-secondary" data-testid="thread-edit" disabled={busy} onclick={startEdit}>
              Edit
            </button>
            <button type="button" class="tk-btn tk-btn-danger" data-testid="thread-remove" disabled={busy} onclick={removeThread}>
              Remove
            </button>
          </div>
        {/if}
      {/if}
      </Popover.Content>
    </Popover.Root>
  {/if}
</section>

<style>
  .cdoc {
    display: block;
    position: relative;
  }
  .cdoc-host :global(.md-render) {
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  /* TCK-qg4r: a document's source, for one too dense to render. */
  .cdoc-host :global(.md-source) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    line-height: 1.5;
    overflow-wrap: anywhere;
    tab-size: 4;
    white-space: pre-wrap;
  }
  .cdoc-host :global(.md-source > div) {
    min-height: 1.5em;
  }
  .cdoc-host :global(.md-render pre) {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    padding: var(--tk-space-3);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
    overflow-x: auto;
  }
  .cdoc-host :global(.md-render code) {
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  .cdoc-host :global(.md-render table) {
    border-collapse: collapse;
    margin: var(--tk-space-3) 0;
  }
  .cdoc-host :global(.md-render th),
  .cdoc-host :global(.md-render td) {
    border: 1px solid var(--tk-border);
    padding: var(--tk-space-1) var(--tk-space-2);
    text-align: left;
  }
  .cdoc-host :global(.md-render blockquote) {
    border-left: 3px solid var(--tk-border);
    margin: var(--tk-space-3) 0;
    padding-left: var(--tk-space-3);
    color: var(--tk-text-muted);
  }
  .cdoc-host :global(.md-render .raw-html),
  .cdoc-host :global(.md-render .raw-inline) {
    color: var(--tk-text-muted);
  }
  .cdoc-host :global(.md-render .unsafe-link) {
    color: var(--tk-danger);
    text-decoration: line-through;
  }
  /* Overlays (imperatively created — global selectors on .cdoc-host). */
  /* D6 (TCK-0036): open threads read as a soft amber band — visible at a
     glance among body text, quiet next to real selection highlights.
     TCK-0061: the amber is the --tk-comment alias now (one-line retheme). */
  .cdoc-host :global(mark.cmt-mark) {
    background: color-mix(in srgb, var(--tk-comment) 24%, transparent);
    border-bottom: 1px solid color-mix(in srgb, var(--tk-comment) 55%, transparent);
    border-radius: 2px;
    color: inherit;
    cursor: pointer;
    padding: 0 1px;
  }
  /* TCK-0061: the reading-view presence layer — a soft persistent band on
     every block hosting an anchored comment (drifted/removed never band;
     suspended while locked). Inset shadow: zero layout shift, unlike a
     border-left which would reflow every line box. */
  .cdoc-host :global(.cmt-band) {
    box-shadow: inset 3px 0 0 color-mix(in srgb, var(--tk-comment) 45%, transparent);
  }
  .cdoc-host :global(.cmt-band-active) {
    box-shadow: inset 3px 0 0 var(--tk-comment);
  }
  /* The open thread's own elements lift while its popover is up. */
  .cdoc-host :global(mark.cmt-mark.cmt-active) {
    background: color-mix(in srgb, var(--tk-comment) 45%, transparent);
  }
  .cdoc-host :global(.cmt-marker.cmt-active) {
    opacity: 1;
  }
  .cdoc-host :global(mark.cmt-mark.closed) {
    background: color-mix(in srgb, var(--tk-text-muted) 14%, transparent);
    border-bottom-color: transparent;
    color: var(--tk-text-muted);
  }
  .cdoc-host :global(mark.cmt-mark.removed) {
    background: color-mix(in srgb, var(--tk-danger) 10%, transparent);
    color: var(--tk-text-muted);
    text-decoration: line-through;
  }
  /* TCK-0061: the ~10px bubble keeps its visual size but grows a ~24px
     pointer target via an ::after hit area (padding+negative-margin would
     shift the line boxes). user-select stays off — selections pass under. */
  /* TCK-0099: the emoji's painted glyph overhangs its advance at this
     size (the marker sat flush against — and over — the next glyph), so
     the bubble gets an inline-block box of its own with breathing room on
     BOTH sides; line-height 1 keeps the superscript from growing the line
     box. */
  .cdoc-host :global(.cmt-marker) {
    cursor: pointer;
    display: inline-block;
    font-size: 0.72em;
    line-height: 1;
    margin: 0 0.3em 0 0.15em;
    position: relative;
    user-select: none;
  }
  .cdoc-host :global(.cmt-marker)::after {
    content: "";
    inset: -8px;
    position: absolute;
  }
  .cdoc-host :global(.cmt-marker.closed) {
    opacity: 0.6;
    text-decoration: line-through;
  }
  .cdoc-host :global(.cmt-marker.drifted) {
    opacity: 0.75;
  }
  .cdoc-host :global(.cmt-marker.removed) {
    opacity: 0.5;
    text-decoration: line-through;
  }
  .md-warnings {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
  }
  .locked {
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    font-style: italic;
  }
  /* TCK-0099: skin from .tk-btn-secondary (themed); only the floating
     layer is local — raised surface + the popover shadow. */
  .cdoc-action {
    background: var(--tk-surface-raised);
    box-shadow: var(--tk-shadow-pop);
    position: fixed;
    z-index: 161; /* over a composer whose text is selected again */
  }
  /* TCK-0069: the panel div itself is rendered by bits-ui (the class prop
     arrives verbatim — no Svelte scope hash), so its rules are reached
     through :global from the local .cdoc anchor; everything INSIDE the
     panel is still this component's template. */
  .cdoc :global(.cdoc-panel) {
    background: var(--tk-surface-raised, var(--tk-surface));
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    box-shadow: var(--tk-shadow-pop, 0 4px 18px rgb(0 0 0 / 25%));
    display: flex;
    flex-direction: column;
    gap: var(--tk-space-2);
    /* Fixed panels must fit the viewport (F3): a panel taller than the
       viewport scrolls internally instead of pushing its Save/actions
       below the fold where no scroll can reach them. dvh (TCK-0078 F6):
       mobile toolbars make vh lie. */
    max-height: calc(100vh - 16px);
    max-height: calc(100dvh - 16px);
    /* TCK-0078 (F12): on a phone the viewport is the width bound — the
       panel may use nearly all of it instead of overflowing. */
    max-width: min(22rem, calc(100vw - 16px));
    overflow-y: auto;
    padding: var(--tk-space-3);
    /* TCK-0069: the panel must stay IN FLOW inside bits' floating
       wrapper — a position:fixed child collapses the wrapper's measured
       size to zero and the placement math with it. The wrapper itself is
       the fixed layer (strategy="fixed"), so the pane still scrolls UNDER
       the panel (F3). */
    width: max-content;
    z-index: 160;
  }
  .cdoc-quote {
    border-left: 3px solid var(--tk-border);
    color: var(--tk-text-muted);
    display: flex;
    flex-direction: column;
    font-size: var(--tk-font-size-sm);
    margin: 0;
    max-height: 7rem;
    overflow-y: auto;
    padding-left: var(--tk-space-2);
    white-space: pre-wrap;
  }
  .cdoc :global(.cdoc-panel textarea) {
    background: var(--tk-bg);
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text);
    font: inherit;
    font-size: var(--tk-font-size-sm);
    min-height: 5rem;
    padding: var(--tk-space-2);
    resize: vertical;
  }
  /* As wide as the asset button beside Save makes it. */
  .cdoc textarea.alone {
    min-width: 16rem;
  }
  .cdoc-outdated {
    color: var(--tk-danger);
    font-size: var(--tk-font-size-sm);
    margin: 0;
  }
  .cdoc-row {
    display: flex;
    gap: var(--tk-space-2);
    justify-content: flex-end;
  }
  .cdoc-asset {
    margin-right: auto;
  }
  /* TCK-0101: the row's buttons are .tk-btn variants (tokens.css). */
  .cdoc-head {
    align-items: baseline;
    display: flex;
    gap: var(--tk-space-2);
    justify-content: space-between;
  }
  .cdoc-meta {
    color: var(--tk-text-muted);
    font-family: var(--tk-font-mono);
    font-size: var(--tk-font-size-sm);
  }
  .cdoc-x {
    background: none;
    border: none;
    color: var(--tk-text-muted);
    cursor: pointer;
    font: inherit;
    padding: 0;
  }
  .cdoc-chips {
    display: flex;
    gap: var(--tk-space-2);
    margin: 0;
  }
  .chip {
    border: 1px solid var(--tk-border);
    border-radius: var(--tk-radius);
    color: var(--tk-text-muted);
    font-size: var(--tk-font-size-sm);
    padding: 0 var(--tk-space-2);
  }
  .chip.drift {
    border-color: var(--tk-danger);
    color: var(--tk-danger);
  }
  .chip.gone {
    border-color: var(--tk-danger);
    color: var(--tk-danger);
    text-decoration: line-through;
  }
  .cdoc-thread-text {
    font-size: var(--tk-font-size-sm);
  }
</style>
