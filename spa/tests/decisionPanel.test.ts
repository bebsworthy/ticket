// TCK-paa6 — DecisionPanel mounted alone over fake actions: no preselect
// and the inactive Decide, badges and hints, the thin notice, the decided
// and clarify phases with Change and Withdraw, the boxes, the phone bar,
// read-only, ticket-id links, keys, and a partial-plan error. The hosts
// (inbox, question page, ticket tab) are covered in their own suites; the
// browser half in e2e/question-page.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import DecisionPanel from "../src/components/DecisionPanel.svelte";
import UndoToast from "../src/components/UndoToast.svelte";
import type { QuestionView } from "../src/api/types.ts";
import type { DecisionActions, DecisionRecord } from "../src/lib/decisionModel.ts";
import { questionDrafts } from "../src/lib/questionDrafts.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { undo } from "../src/lib/undo.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, settled } from "./helpers.ts";

type PanelView = QuestionView & { ticket: string; ticket_title?: string };

function q(partial: Partial<PanelView> = {}): PanelView {
  return {
    id: "q-1",
    date: "2026-08-24T18:00:00Z",
    status: "open",
    question: "Which cache?",
    context: "Why it **matters**, see TCK-k3v9 and `TCK-0002`.",
    suggestions: [
      { text: "LRU", approved: false, detail: "- simple\n- predictable", recommended: true },
      { text: "LFU", approved: false, detail: null, recommended: false },
    ],
    default: null,
    blocking: false,
    multiple: false,
    answer: null,
    clarify: null,
    ticket: "TCK-0001",
    ticket_title: "Cache layer",
    ...partial,
  };
}

function fakeActions(overrides: Partial<DecisionActions> = {}): DecisionActions & Record<string, ReturnType<typeof vi.fn>> {
  return {
    approve: vi.fn(async () => undefined),
    unapprove: vi.fn(async () => undefined),
    answer: vi.fn(async () => undefined),
    unanswer: vi.fn(async () => undefined),
    clarify: vi.fn(async () => undefined),
    unclarify: vi.fn(async () => undefined),
    ...overrides,
  } as never;
}

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const done of cleanup) done();
  cleanup = [];
  for (const key of Object.keys(questionDrafts)) delete questionDrafts[key];
  help.open = false;
  undo.dismiss();
  vi.unstubAllGlobals();
});
beforeEach(() => localStorage.clear());

function mount(props: Partial<Parameters<typeof DecisionPanel>[1]> & { view?: PanelView } = {}): HTMLElement {
  const harness = mountInto(DecisionPanel, { view: q(), code: "TCK", ...props } as never);
  cleanup.push(harness.destroy);
  flushSync();
  return harness.target;
}

const $ = (root: ParentNode, id: string): HTMLElement | null => root.querySelector(`[data-testid="${id}"]`);
const all = (root: ParentNode, id: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
const card = (root: ParentNode, n: number): HTMLElement => root.querySelector(`[data-card="${n}"]`) as HTMLElement;
const decideButton = (root: ParentNode): HTMLButtonElement => $(root, "q-decide") as HTMLButtonElement;
function type(area: HTMLElement, text: string): void {
  (area as HTMLTextAreaElement).value = text;
  area.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}
function press(key: string, init: KeyboardEventInit = {}, on: EventTarget = document.body): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  on.dispatchEvent(event);
  flushSync();
  return event;
}

describe("DecisionPanel: an open question", () => {
  it("renders cards with nothing selected; Decide is inactive until a pick, then names it", async () => {
    const target = mount({ actions: fakeActions() });
    await settled(() => expect($(target, "q-context")?.querySelector("strong")?.textContent).toBe("matters"));
    expect(all(target, "q-option").map((c) => c.getAttribute("aria-checked"))).toEqual(["false", "false"]);
    expect($(target, "q-options")?.getAttribute("role")).toBe("radiogroup");
    expect(card(target, 1).getAttribute("role")).toBe("radio");
    expect(decideButton(target).disabled).toBe(true);
    expect(decideButton(target).textContent?.trim()).toBe("Choose an option");
    card(target, 2).click();
    flushSync();
    expect(card(target, 2).getAttribute("aria-checked")).toBe("true");
    expect(decideButton(target).disabled).toBe(false);
    expect(decideButton(target).textContent).toContain("Decide: LFU");
    expect($(target, "q-answer-open")?.textContent).toContain("Add a note");
  });

  it("badges, the default hint and the multiple hint", () => {
    let target = mount({ view: q({ default: 2 }), actions: fakeActions() });
    expect($(card(target, 1), "q-badge-recommended")?.textContent).toBe("Recommended");
    expect($(card(target, 2), "q-badge-default")?.textContent).toBe("Default if unanswered");
    expect($(target, "q-default-hint")?.textContent).toBe("If nobody answers, the agent proceeds with option 2.");
    expect(card(target, 1).querySelectorAll('[data-testid="q-option-detail"] li')).toHaveLength(2);
    cleanup.pop()!();
    target = mount({ view: q({ multiple: true }), actions: fakeActions() });
    expect($(target, "q-options")?.getAttribute("role")).toBe("group");
    expect(card(target, 1).getAttribute("role")).toBe("checkbox");
    expect($(target, "q-multi-hint")?.textContent).toBe("No default: the agent waits for you.");
    expect(decideButton(target).textContent?.trim()).toBe("Choose one or more");
    card(target, 1).click();
    card(target, 2).click();
    flushSync();
    expect(decideButton(target).textContent).toContain("Decide: 2 chosen");
  });

  it("decides single choice with one approve and reports the snapshots", async () => {
    const actions = fakeActions();
    const ondecided = vi.fn<(record: DecisionRecord) => void>();
    const target = mount({ actions, ondecided });
    card(target, 1).click();
    flushSync();
    decideButton(target).click();
    await settled(() => expect(ondecided).toHaveBeenCalledTimes(1));
    expect(actions.approve).toHaveBeenCalledWith(1);
    expect(actions.answer).not.toHaveBeenCalled();
    expect(ondecided.mock.calls[0]![0]).toEqual({
      project: "TCK",
      qid: "q-1",
      ticket: "TCK-0001",
      kind: "decide",
      multiple: false,
      before: { approved: [], answer: null },
      after: { approved: [1], answer: null },
      label: "LRU",
    });
  });

  it("multiple choice: one approve per choice, and a note is sent after the approvals", async () => {
    const order: string[] = [];
    const actions = fakeActions({
      approve: vi.fn(async (n: number) => void order.push(`approve ${n}`)),
      answer: vi.fn(async (text: string) => void order.push(`answer ${text}`)),
    });
    const target = mount({
      view: q({
        multiple: true,
        suggestions: [
          { text: "eu", approved: false },
          { text: "us", approved: false },
          { text: "ap", approved: false },
        ],
      }),
      actions,
    });
    card(target, 3).click();
    card(target, 1).click();
    flushSync();
    ($(target, "q-answer-open") as HTMLButtonElement).click();
    await settled(() => expect($(target, "q-box")?.getAttribute("data-box")).toBe("note"));
    expect($(target, "q-box")?.textContent).toContain("Add a note to your choice (optional)");
    type($(target, "q-box-text")!, "both regions");
    decideButton(target).click();
    await settled(() => expect(order).toEqual(["approve 1", "approve 3", "answer both regions"]));
  });

  it("answer in my own words sends answer and clears nothing it does not need to", async () => {
    const actions = fakeActions();
    const ondecided = vi.fn();
    const target = mount({ actions, ondecided });
    ($(target, "q-answer-open") as HTMLButtonElement).click();
    await settled(() => expect($(target, "q-box")?.getAttribute("data-box")).toBe("answer"));
    expect($(target, "q-box")?.textContent).toContain("Answer in your own words: this replaces choosing an option");
    ($(target, "q-box-send") as HTMLButtonElement).click();
    flushSync();
    expect($(target, "q-error")?.textContent).toBe("Write the answer first.");
    expect(actions.answer).not.toHaveBeenCalled();
    type($(target, "q-box-text")!, "my words");
    ($(target, "q-box-send") as HTMLButtonElement).click();
    await settled(() => expect(ondecided).toHaveBeenCalledTimes(1));
    expect(actions.answer).toHaveBeenCalledWith("my words");
    expect(actions.unapprove).not.toHaveBeenCalled();
    expect(ondecided.mock.calls[0]![0]).toMatchObject({ kind: "answer", after: { approved: [], answer: "my words" } });
  });

  it("the thin notice: no context, with Ask for more context opening the clarify box", async () => {
    const actions = fakeActions();
    const target = mount({ view: q({ context: null, question: "Should exports include voided invoices" }), actions });
    expect($(target, "q-thin")?.textContent).toContain("The agent gave no context for this question.");
    ($(target, "q-thin-clarify") as HTMLButtonElement).click();
    await settled(() => expect($(target, "q-box")?.getAttribute("data-box")).toBe("clarify"));
    type($(target, "q-box-text")!, "Which invoices?");
    ($(target, "q-box-send") as HTMLButtonElement).click();
    await settled(() => expect(actions.clarify).toHaveBeenCalledWith("Which invoices?"));
  });

  it("legacy rows: the split and the (recommended) suffix, each with its note", () => {
    const target = mount({
      view: q({
        context: null,
        question: "There is only Classic. Where should it come from? Choose one, and I'll file it.",
        suggestions: [
          { text: "Design one (recommended)", approved: false },
          { text: "Import one", approved: false },
        ],
      }),
      actions: fakeActions(),
    });
    expect($(target, "q-question")?.textContent).toContain("There is only Classic. Where should it come from?");
    expect($(target, "q-context")?.textContent).toContain("Choose one, and I'll file it.");
    expect($(target, "q-split-note")).not.toBeNull();
    expect($(target, "q-thin")).toBeNull();
    expect($(card(target, 1), "q-option-title")?.textContent?.trim()).toBe("Design one");
    expect($(card(target, 1), "q-badge-recommended")).not.toBeNull();
    expect($(target, "q-rec-note")).not.toBeNull();
  });

  it("a failed write shows its error and the panel stays deciding", async () => {
    const actions = fakeActions({ answer: vi.fn(async () => Promise.reject(new Error("refused: resolved"))) });
    const ondecided = vi.fn();
    const target = mount({ actions, ondecided });
    card(target, 1).click();
    ($(target, "q-answer-open") as HTMLButtonElement).click();
    await settled(() => expect($(target, "q-box-text")).not.toBeNull());
    type($(target, "q-box-text")!, "a note");
    decideButton(target).click();
    await settled(() => expect($(target, "q-error")?.textContent).toBe("refused: resolved"));
    expect(actions.approve).toHaveBeenCalledWith(1); // the approval landed first
    expect(ondecided).not.toHaveBeenCalled();
    expect(target.querySelector('[data-testid="decision-panel"]')?.getAttribute("data-phase")).toBe("deciding");
  });
});

describe("DecisionPanel: decided, clarify, read-only", () => {
  const answered = (partial: Partial<PanelView> = {}) =>
    q({
      status: "answered",
      suggestions: [
        { text: "LRU", approved: false },
        { text: "LFU", approved: true },
      ],
      answer: { date: "2026-08-24T19:00:00Z", text: "keep it small" },
      answered_by: "boyd",
      decided: "2026-08-24T19:00:00Z",
      ...partial,
    });

  it("shows Decided with the note and Change; Change re-opens the cards with the current choice and applies only the difference", async () => {
    const actions = fakeActions();
    const ondecided = vi.fn();
    const target = mount({ view: answered(), actions, ondecided });
    const strip = $(target, "q-status-decided")!;
    expect(strip.textContent).toContain("✓ Decided:");
    expect($(strip, "q-decided-choice")?.textContent).toBe("LFU");
    expect($(strip, "q-decided-meta")?.textContent?.replace(/\s+/g, " ")).toContain("by boyd,");
    expect($(strip, "q-decided-meta")?.textContent).toContain("waiting for the agent");
    expect($(strip, "q-decided-note")?.textContent.trim()).toBe("keep it small");
    expect($(target, "q-options")).toBeNull();
    ($(target, "q-change") as HTMLButtonElement).click();
    flushSync();
    expect(card(target, 2).getAttribute("aria-checked")).toBe("true");
    expect($(target, "q-clarify-open")).toBeNull(); // clarify is refused on answered questions
    expect($(target, "q-thin")).toBeNull();
    card(target, 1).click();
    flushSync();
    decideButton(target).click();
    await settled(() => expect(ondecided).toHaveBeenCalledTimes(1));
    expect(actions.approve).toHaveBeenCalledWith(1);
    expect(actions.answer).not.toHaveBeenCalled(); // an empty note keeps the answer
    expect(actions.unanswer).not.toHaveBeenCalled();
    expect(ondecided.mock.calls[0]![0]).toMatchObject({
      before: { approved: [2], answer: "keep it small" },
      after: { approved: [1], answer: "keep it small" },
    });
  });

  it("an own-words answer reads Answered in your words; resolved has no Change", () => {
    let target = mount({ view: answered({ suggestions: [{ text: "LRU", approved: false }], answer: { date: "d", text: "mine" } }), actions: fakeActions() });
    expect($(target, "q-status-decided")?.textContent).toContain("✓ Answered in your words");
    expect($(target, "q-decided-note")?.textContent.trim()).toBe("mine");
    cleanup.pop()!();
    target = mount({ view: answered({ status: "resolved" }), actions: fakeActions() });
    expect($(target, "q-decided-meta")?.textContent).toContain("resolved");
    expect($(target, "q-change")).toBeNull();
  });

  it("TCK-rcvp: the asked, decided, resolved and clarify lines name an agent as one", () => {
    const line = (root: HTMLElement, id: string) => $(root, id)?.textContent?.replace(/\s+/g, " ").trim();
    let target = mount({ view: q({ asked_by: "agent:claude for Ada" }), actions: fakeActions() });
    expect(line(target, "q-asked")).toMatch(/^asked by agent · claude, on behalf of Ada · /);
    cleanup.pop()!();
    target = mount({ view: q(), actions: fakeActions() });
    expect(line(target, "q-asked")).toMatch(/^asked \S/);
    cleanup.pop()!();
    target = mount({
      view: answered({ status: "resolved", answered_by: "agent:auth for Ada", resolved_by: "agent:ui" }),
      actions: fakeActions(),
    });
    expect(line(target, "q-decided-meta")).toMatch(/^· by agent · auth, on behalf of Ada, .+ · resolved by agent · ui$/);
    cleanup.pop()!();
    const clarify = { note: null, by: "agent:claude", date: "2026-08-24T19:00:00Z" };
    target = mount({ view: q({ clarify }), actions: fakeActions() });
    expect(line(target, "q-status-clarify")).toContain("· by agent · claude, ");
  });

  it("clarify shows Asked for more context with the note; Withdraw unclarifies", async () => {
    const actions = fakeActions();
    const target = mount({ view: q({ clarify: { note: "what does it cost?", date: "2026-08-24T19:00:00Z" } }), actions });
    expect($(target, "q-status-clarify")?.textContent).toContain("Asked for more context");
    expect($(target, "q-clarify-note")?.textContent.trim()).toBe("what does it cost?");
    expect($(target, "q-options")).toBeNull();
    ($(target, "q-unclarify") as HTMLButtonElement).click();
    await settled(() => expect(actions.unclarify).toHaveBeenCalledTimes(1));
  });

  it("read-only without actions: no decide row, no boxes, cards cannot be chosen", () => {
    const target = mount({});
    expect($(target, "q-decide-row")).toBeNull();
    card(target, 1).click();
    flushSync();
    expect(card(target, 1).getAttribute("aria-checked")).toBe("false");
    const resolved = mount({ view: answered({ status: "resolved" }) });
    expect(resolved.querySelectorAll("button")).toHaveLength(0);
  });

  it("the edited marker shows when the question changed after this browser saw it", async () => {
    const view = q({ edited: null });
    let target = mount({ view, actions: fakeActions() });
    await settled(() => expect(localStorage.getItem("ticket.questionSeen")).toContain("q-1"));
    expect($(target, "q-edited-marker")).toBeNull();
    cleanup.pop()!();
    target = mount({ view: q({ edited: new Date().toISOString() }), actions: fakeActions() });
    await settled(() => expect($(target, "q-edited-marker")?.textContent).toContain("after you saw it"));
  });
});

describe("DecisionPanel: layout, links and keys", () => {
  it("phone layout moves Decide into the sticky bar", () => {
    const target = mount({ actions: fakeActions(), layout: "phone", nav: { pos: "1 of 2", next: () => undefined } });
    expect($(target, "q-decide")).toBeNull();
    const bar = $(target, "q-stickybar")!;
    expect($(bar, "q-decide-bar")).not.toBeNull();
    expect(($(bar, "q-nav-prev") as HTMLButtonElement).disabled).toBe(true);
    expect(($(bar, "q-nav-next") as HTMLButtonElement).disabled).toBe(false);
  });

  it("ticket ids of this project become links; a plain click opens, a modifier click is the browser's", async () => {
    fakeApi({ tasks: [{ id: "TCK-k3v9", title: "Cache spike", status: "done", deleted_at: null } as never] });
    const onopenticket = vi.fn();
    const target = mount({ actions: fakeActions(), onopenticket });
    await settled(() => expect($(target, "q-context")?.querySelector("a.tid")).not.toBeNull());
    const links = [...$(target, "q-context")!.querySelectorAll<HTMLAnchorElement>("a.tid")];
    expect(links.map((a) => a.textContent)).toEqual(["TCK-k3v9"]); // the code span stays code
    expect(links[0]!.getAttribute("href")).toBe("/TCK/t/TCK-k3v9");
    const plain = new MouseEvent("click", { bubbles: true, cancelable: true });
    links[0]!.dispatchEvent(plain);
    expect(plain.defaultPrevented).toBe(true);
    expect(onopenticket).toHaveBeenCalledWith("TCK-k3v9", "q-1");
    const modified = new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true });
    let leftToBrowser: boolean | null = null;
    links[0]!.addEventListener(
      "click",
      (event) => {
        leftToBrowser = !event.defaultPrevented;
        event.preventDefault(); // jsdom cannot open a tab
      },
      { once: true },
    );
    links[0]!.dispatchEvent(modified);
    expect(leftToBrowser).toBe(true);
    expect(onopenticket).toHaveBeenCalledTimes(1);
    // The ticket line: a named link to the ticket.
    expect($(target, "q-ticket-id")?.getAttribute("aria-label")).toBe("Open ticket TCK-0001: Cache layer");
  });

  it("keys: digits choose, Enter decides off the cards, a/c open boxes, Esc closes; nothing under help", async () => {
    const actions = fakeActions();
    const target = mount({ actions, keys: true });
    press("3"); // out of range
    expect(all(target, "q-option").some((c) => c.getAttribute("aria-checked") === "true")).toBe(false);
    help.open = true;
    press("2");
    expect(card(target, 2).getAttribute("aria-checked")).toBe("false");
    help.open = false;
    press("2", { metaKey: true });
    expect(card(target, 2).getAttribute("aria-checked")).toBe("false");
    press("2");
    expect(card(target, 2).getAttribute("aria-checked")).toBe("true");
    press("c");
    await settled(() => expect($(target, "q-box")?.getAttribute("data-box")).toBe("clarify"));
    expect(press("1", {}, $(target, "q-box-text")!).defaultPrevented).toBe(false); // typing
    expect(press("Escape", {}, $(target, "q-box-text")!).defaultPrevented).toBe(true);
    expect($(target, "q-box")).toBeNull();
    expect(press("Escape").defaultPrevented).toBe(false); // the host's
    press("a");
    await settled(() => expect($(target, "q-box")?.getAttribute("data-box")).toBe("note"));
    press("Escape");
    // Enter on a card selects it, never decides.
    card(target, 1).focus();
    press("Enter", {}, card(target, 1));
    expect(card(target, 1).getAttribute("aria-checked")).toBe("true");
    expect(actions.approve).not.toHaveBeenCalled();
    // Arrows move and (single choice) select.
    press("ArrowDown", {}, card(target, 1));
    expect(card(target, 2).getAttribute("aria-checked")).toBe("true");
    expect(document.activeElement).toBe(card(target, 2));
    card(target, 2).blur();
    expect(press("Enter").defaultPrevented).toBe(true);
    await settled(() => expect(actions.approve).toHaveBeenCalledWith(2));
  });

  const row = {
    id: "a-1", ticket: "TCK-0001", filename: "data.json", mime: "application/json", kind: "json" as const, size: 3,
    sha256: "ab".repeat(32), caption: null, reference: "[data.json](assets/data.json)", version: 1, former_names: [],
    created_at: "2026-11-24T10:00:00Z", updated_at: "2026-11-24T10:00:00Z", deleted_at: null,
  };

  it("TCK-czk2: the decided note and the clarify note are markdown; their cards open the asset", () => {
    const onOpenAsset = vi.fn();
    const embeds = { assets: new Map([["data.json", row]]), assetUrls: new Map([["data.json", "/data.json"]]), onOpenAsset };
    const text = "Like **this**:\n\n[the data](assets/data.json)";
    const views: Array<[string, PanelView]> = [
      ["q-decided-note", q({ status: "answered", answer: { date: "2026-08-24T19:00:00Z", text } })],
      ["q-clarify-note", q({ clarify: { note: text, date: "2026-08-24T19:00:00Z" } })],
    ];
    for (const [id, view] of views) {
      const note = $(mount({ view, actions: fakeActions(), keys: true, ...embeds }), id)!;
      expect(note.querySelector("strong")?.textContent).toBe("this");
      const asset = $(note, "md-asset-card")!;
      expect(press("Enter", {}, asset).defaultPrevented).toBe(false); // the card's
      asset.click();
      expect(onOpenAsset).toHaveBeenLastCalledWith("a-1");
      cleanup.pop()!();
    }
    expect(onOpenAsset).toHaveBeenCalledTimes(2);
  });

  it("TCK-xfx1: an asset card in an option opens the asset; click, Enter and Space choose nothing", async () => {
    const onOpenAsset = vi.fn();
    const target = mount({
      view: q({ suggestions: [{ text: "LRU", approved: false, detail: "[the data](assets/data.json)", recommended: false }] }),
      actions: fakeActions(),
      keys: true,
      assets: new Map([["data.json", row]]),
      assetUrls: new Map([["data.json", "/data.json"]]),
      onOpenAsset,
    });
    await settled(() => expect($(target, "md-asset-card")).not.toBeNull());
    const asset = $(target, "md-asset-card")!;
    for (const key of ["Enter", " "]) expect(press(key, {}, asset).defaultPrevented).toBe(false); // the button's
    asset.click();
    expect(onOpenAsset).toHaveBeenCalledExactlyOnceWith("a-1");
    flushSync();
    expect(card(target, 1).getAttribute("aria-checked")).toBe("false");
  });

  it("without keys, the window keys are left alone", () => {
    const target = mount({ actions: fakeActions() });
    press("1");
    expect(card(target, 1).getAttribute("aria-checked")).toBe("false");
  });
});

describe("UndoToast", () => {
  const offer = (qid: string, project = "TCK") => ({
    project,
    qid,
    ticket: "TCK-0001",
    multiple: false,
    before: { approved: [], answer: null },
    after: { approved: [2], answer: null },
    label: "LFU",
    kind: "decide" as const,
  });
  beforeEach(() => navigate("/TCK/q")); // the API calls are project-scoped

  it("names the decision and runs the inverse plan through the API", async () => {
    const api = fakeApi({}, (url, init) =>
      /\/questions\/q-1\/approve$/.test(url.pathname) && init?.method === "DELETE" ? ok({ id: "q-1" }) : null,
    );
    const onundone = vi.fn();
    const harness = mountInto(UndoToast, { onundone });
    cleanup.push(harness.destroy);
    undo.offer(offer("q-1"));
    flushSync();
    expect($(harness.target, "undo-toast")?.getAttribute("role")).toBe("status");
    expect($(harness.target, "undo-message")?.textContent).toBe("Decided “LFU” on TCK-0001");
    ($(harness.target, "undo-run") as HTMLButtonElement).click();
    await settled(() => expect(onundone).toHaveBeenCalledWith(offer("q-1")));
    const call = api.calls.find((c) => c.method === "DELETE")!;
    expect(call.path).toBe("/api/tasks/TCK-0001/questions/q-1/approve");
    expect($(harness.target, "undo-toast")).toBeNull();
  });

  it("a refused undo shows the server's message; an offer expires after 8 s", async () => {
    fakeApi({}, () => envelopeError(422, "invalid", "question q-1 is resolved"));
    const harness = mountInto(UndoToast, {});
    cleanup.push(harness.destroy);
    undo.offer(offer("q-1"));
    flushSync();
    ($(harness.target, "undo-run") as HTMLButtonElement).click();
    await settled(() => expect($(harness.target, "undo-error")?.textContent).toBe("question q-1 is resolved"));
    vi.useFakeTimers();
    try {
      undo.offer(offer("q-2"));
      flushSync();
      expect($(harness.target, "undo-toast")).not.toBeNull();
      vi.advanceTimersByTime(7999);
      flushSync();
      expect($(harness.target, "undo-toast")).not.toBeNull();
      vi.advanceTimersByTime(1);
      flushSync();
      expect($(harness.target, "undo-toast")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
