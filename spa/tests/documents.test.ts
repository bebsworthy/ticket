// The ticket page's three documents (TCK-071v): the Report tab, and what
// every document must do alike — the unsaved and stale marks, the leave
// guard, a save that keeps the other two drafts current, the jump from the
// Comments tab.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Detail from "../src/routes/Detail.svelte";
import { ProjectFeed, type SseEvent } from "../src/events/feed.svelte.ts";
import { DOC_NAMES, DOCUMENTS, docTitle, isDocument } from "../src/lib/documents.ts";
import { draftKey } from "../src/lib/editor.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { CommentView, ContentTarget, Ticket } from "../src/api/types.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, settled, type FakeApi } from "./helpers.ts";

const ID = "EDT-0001";

const TICKET: Ticket = {
  id: ID,
  num: 1,
  title: "Three documents",
  status: "doing",
  theme: null,
  release: null,
  card_rank: null,
  created_at: "2026-08-24T18:00:00Z",
  modified_at: "2026-08-24T18:00:00Z",
  closed_at: null,
  status_changed_at: "2026-08-24T18:00:00Z",
  desc_hash: "aaaa1111aaaa1111",
  spec_hash: "bbbb2222bbbb2222",
  report_hash: "cccc3333cccc3333",
  revision: "r1",
  description: "",
  spec: "",
  report: "",
  deleted_at: null,
};

const contents: Record<ContentTarget, string> = { desc: "", spec: "", report: "" };
let comments: CommentView[] = [];
let deleted = false;
let api: FakeApi;
let target: HTMLElement;
let destroy: (() => void) | null = null;
let feed: ProjectFeed;

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  navigate(`/EDT/t/${ID}`);
  contents.desc = "What was asked.\n";
  contents.spec = "The plan.\n";
  contents.report = "## Result\nIt works.\n";
  comments = [];
  deleted = false;
  feed = new ProjectFeed();
  api = fakeApi({ project: "EDT", tasks: [TICKET] }, (url, init) => {
    const doc = url.pathname.startsWith(`/api/tasks/${ID}/`) ? url.pathname.split("/").at(-1)! : "";
    const ticket = api.tasks[0]!;
    if (isDocument(doc)) {
      if (init?.method !== "PUT") {
        return ok({ target: doc, hash: "0".repeat(16), content: contents[doc], revision: ticket.revision });
      }
      const body = JSON.parse(String(init.body)) as { content: string; expect_revision?: string };
      if (body.expect_revision !== ticket.revision) {
        return envelopeError(409, "conflict", "changed", {
          expected_revision: body.expect_revision,
          current_revision: ticket.revision,
        });
      }
      contents[doc] = body.content;
      const revision = `r${Number(ticket.revision.slice(1)) + 1}`;
      api.tasks[0] = { ...ticket, revision, [`${doc}_hash`]: "dddd4444dddd4444", [doc === "desc" ? "description" : doc]: body.content };
      return ok({
        target: doc,
        op: "set",
        old_lines: 1,
        new_lines: 1,
        old_hash: ticket.desc_hash,
        new_hash: "dddd4444dddd4444",
        old_revision: ticket.revision,
        new_revision: revision,
      });
    }
    if (url.pathname === `/api/tasks/${ID}`) {
      return ok({
        ticket: { ...ticket, deleted_at: deleted ? "2026-08-24T19:00:00Z" : null, description: contents.desc, spec: contents.spec, report: contents.report },
        links: { blocks: [], blocked_by: [], related: [] },
        open_comments: comments.length,
        open_questions: 0,
        open_question_ids: [],
        open_comment_ids: [],
        comments,
        deleted,
      });
    }
    return null;
  });
});

afterEach(() => {
  destroy?.();
  destroy = null;
  vi.unstubAllGlobals();
  localStorage.clear();
});

const at = <T extends HTMLElement = HTMLElement>(testid: string): T | null =>
  target.querySelector<T>(`[data-testid="${testid}"]`);

/** The page at `search`, its documents loaded. */
async function open(search = ""): Promise<void> {
  navigate(`/EDT/t/${ID}${search}`);
  const harness = mountInto(Detail, { code: "EDT", id: ID, feed });
  ({ target, destroy } = harness);
  await settled(() => {
    if (!at("editor-tabs")) throw new Error("not loaded");
    for (const doc of DOCUMENTS) {
      if (!api.calls.some((call) => call.path.endsWith(`/${doc}`))) throw new Error(`${doc} not asked for`);
    }
  });
}

function click(testid: string): void {
  at(testid)!.click();
  flushSync();
}

function tabs(): string[] {
  return [...at("editor-tabs")!.querySelectorAll("button")].map((el) => el.textContent!.trim());
}

const puts = (): string[] =>
  api.calls
    .filter((call) => call.method === "PUT")
    .map((call) => {
      const { expect_revision } = JSON.parse(call.body!) as { expect_revision?: string };
      return `${call.path.split("/").at(-1)} on ${expect_revision}`;
    });

it("names the documents", () => {
  expect(DOCUMENTS.map(docTitle)).toEqual(["Description", "Spec", "Report"]);
  expect(DOC_NAMES.desc).toBe("description");
  expect(["desc", "spec", "report", "comments", null].map(isDocument)).toEqual([true, true, true, false, false]);
});

describe("the Report tab", () => {
  it("is between Spec and Comments, and shows the report", async () => {
    await open();
    expect(tabs()).toEqual(["Description", "Spec", "Report", "Comments", "Questions"]);
    click("tab-report");
    await settled(() => expect(at("editor-read")?.textContent).toContain("It works."));
    expect(at("commentable-doc")?.getAttribute("data-target")).toBe("report");
    expect(at("meta-report-hash")?.textContent?.trim()).toBe("cccc3333");
  });

  it("?tab=report opens it; `e` edits it, and ⌘S saves it", async () => {
    await open("?tab=report");
    await settled(() => expect(at("editor-read")?.textContent).toContain("It works."));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "e", bubbles: true, cancelable: true }));
    await settled(() => expect(at("editor-source")?.dataset.tab).toBe("report"));
    const source = at<HTMLTextAreaElement>("editor-source")!;
    expect(source.value).toBe(contents.report);
    source.value = "## Result\nBetter.\n";
    source.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(at("tab-report")?.querySelector(".mark.dirty")).not.toBeNull();
    expect(localStorage.getItem(draftKey(ID, "report"))).toBe("## Result\nBetter.\n");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "s", metaKey: true, bubbles: true, cancelable: true }));
    await settled(() => expect(at("editor-read")?.textContent).toContain("Better."));
    expect(puts()).toEqual(["report on r1"]);
    expect(localStorage.getItem(draftKey(ID, "report"))).toBeNull();
    await settled(() => expect(at("meta-report-hash")?.textContent?.trim()).toBe("dddd4444"));
    expect(at("meta-desc-hash")?.textContent?.trim()).toBe("aaaa1111");
  });

  it("empty: the invitation, its command to copy, no hash", async () => {
    contents.report = "";
    const copied = vi.fn(async () => undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText: copied } });
    await open("?tab=report");
    await settled(() => expect(at("editor-empty")).not.toBeNull());
    expect(at("editor-empty")?.textContent).toContain("No report yet");
    expect(at("editor-empty-cli")?.textContent).toBe(`ticket task ${ID} report template`);
    click("editor-empty-cli");
    await settled(() => expect(at("editor-toast")?.textContent).toContain("copied"));
    expect(copied).toHaveBeenCalledWith(`ticket task ${ID} report template`);
    expect(at("meta-report-hash")).toBeNull();
  });

  it("the description's and the spec's commands stay `set`", async () => {
    contents.desc = "";
    contents.spec = "";
    await open();
    await settled(() => expect(at("editor-empty-cli")?.textContent).toBe(`ticket task ${ID} desc set`));
    expect(at("editor-empty")?.textContent).toContain("No description yet — what does done look like?");
    click("tab-spec");
    await settled(() => expect(at("editor-empty-cli")?.textContent).toBe(`ticket task ${ID} spec set`));
  });

  it("deleted: read-only, without the command", async () => {
    contents.report = "";
    deleted = true;
    await open("?tab=report");
    await settled(() => expect(at("editor-empty")?.textContent?.trim()).toBe("No report."));
    expect(at("editor-edit")).toBeNull();
  });

  it("the Comments tab jumps to a thread on the report", async () => {
    comments = [
      {
        id: "c-000009",
        date: "2026-08-24T18:00:00Z",
        target: "report",
        target_revision: "cccc3333cccc3333",
        from: "L2-C1",
        to: "L2-C3",
        src_text: "It",
        text: "Does it?",
        status: "open",
        drifted: false,
      },
    ];
    await open("?tab=comments");
    await settled(() => expect(at("comment-row")).not.toBeNull());
    expect(at("comment-row")?.textContent).toContain("Report");
    expect(at("comment-row-open")?.title).toBe("show this thread in the report");
    click("comment-row-open");
    await settled(() =>
      expect(document.querySelector('[data-testid="comment-thread"]')?.getAttribute("data-comment-id")).toBe("c-000009"),
    );
    expect(at("tab-report")?.classList.contains("active")).toBe(true);
    expect(at("threads-count")?.textContent?.trim()).toBe("1 thread");
    expect(document.querySelector('[data-testid="thread-meta"]')?.textContent).toContain("report");
    // It is on no other document.
    click("tab-desc");
    expect(at("threads-count")).toBeNull();
    expect(target.querySelector("mark[data-comment-id]")).toBeNull();
  });
});

describe("the three documents together", () => {
  // Unsaved drafts of all three, as a reload finds them (the crash guard).
  function draftAll(): void {
    for (const doc of DOCUMENTS) localStorage.setItem(draftKey(ID, doc), `My ${doc}.\n`);
  }

  for (const order of [
    ["desc", "spec", "report"],
    ["spec", "report", "desc"],
    ["report", "desc", "spec"],
  ] as const) {
    it(`a save of ${order[0]} keeps the drafts of ${order[1]} and ${order[2]} current`, async () => {
      draftAll();
      await open();
      for (const [index, doc] of order.entries()) {
        click(`tab-${doc}`);
        router.answer(true); // leaving an unsaved tab
        await settled(() => expect(at("editor-source")?.dataset.tab).toBe(doc));
        await settled(() => expect(at<HTMLButtonElement>("editor-save")?.disabled).toBe(false));
        click("editor-save");
        await settled(() => expect(puts()).toHaveLength(index + 1));
        await settled(() => expect(at("editor-source")).toBeNull());
        expect(at(`tab-${doc}`)?.querySelector(".mark")).toBeNull();
      }
      // Each saved on the revision the one before it wrote: never refused.
      expect(puts()).toEqual([`${order[0]} on r1`, `${order[1]} on r2`, `${order[2]} on r3`]);
      expect(contents).toEqual({ desc: "My desc.\n", spec: "My spec.\n", report: "My report.\n" });
      expect(target.textContent).not.toContain("changed elsewhere");
    });
  }

  for (const doc of DOCUMENTS) {
    it(`${doc}: unsaved it guards leaving; changed elsewhere it is marked and can be reloaded`, async () => {
      localStorage.setItem(draftKey(ID, doc), "Mine.\n");
      let sse: (event: SseEvent) => void = () => undefined;
      const subscribe = feed.subscribe.bind(feed);
      feed.subscribe = (listener) => {
        sse = listener;
        return subscribe(listener);
      };
      await open(doc === "desc" ? "" : `?tab=${doc}`);
      await settled(() => expect(at(`tab-${doc}`)?.querySelector(".mark.dirty")).not.toBeNull());
      const unload = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(unload);
      expect(unload.defaultPrevented).toBe(true);
      router.go("/EDT/board");
      expect(router.leaving?.question).toBe("This ticket has unsaved edits — leave? (kept as a draft)");
      router.answer(false);
      expect(location.pathname).toBe(`/EDT/t/${ID}`);

      sse({ type: "task", kind: "updated", id: ID, rev: "elsewhere" } as SseEvent);
      flushSync();
      for (const other of DOCUMENTS) {
        expect(at(`tab-${other}`)?.querySelector(".mark.stale") !== null, other).toBe(other === doc);
      }
      expect(at("external-change")).not.toBeNull();
      click("editor-reload");
      await settled(() => expect(at<HTMLTextAreaElement>("editor-source")?.value).toBe(contents[doc]));
      expect(at(`tab-${doc}`)?.querySelector(".mark")).toBeNull();
    });
  }
});
