// Comments on project documents in the web UI (TCK-qg4r) over real files, the
// CLI and git: the whole life of a comment, a close from the CLI appearing
// live, a document that changes under a draft, drifted comments and those of a
// missing file, a log that cannot be read. The phone: doc-comments.mobile.
// spec.ts; the states over jsdom: tests/docComments.test.ts.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots, light and dark.

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";
import { answerLeave, selectInDocument, selectInPreview } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await settle(page);
    await page.screenshot({ path: join(shots, `${name}-${scheme}.png`) });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

interface Row {
  id: string;
  path: string;
  from: string;
  to: string;
  src_text: string;
  text: string;
  status: string;
  drifted: boolean;
  file_missing: boolean;
  note?: string;
}

test.describe.configure({ mode: "serial" });

test.describe("comments on project documents", () => {
  const p = useProject("DCM", (project) => {
    seedDocs(project);
    write(project, "docs/plan.md", plan());
    write(project, "docs/old.md", "# Old\n\nThe old words.\n");
    write(project, "docs/wide.md", `# Wide\n\n${"| a | b |\n".repeat(3000)}`);
  });

  function plan(extra = ""): string {
    return [
      "---\nname: plan\n---",
      "# The plan",
      ...(extra ? [extra] : []),
      "First we measure the thing. See [the guide](guide.md) for how.",
      "Then we <!-- not shown --> cut it.",
      "## After",
      "| step | who |\n|---|---|\n| sand | me<br>you |",
      "A closing line.[^1]",
      "[^1]: With a note.\n",
    ].join("\n\n");
  }

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
  });
  test.afterEach(() => expect(errors).toEqual([]));

  test.use({ viewport: { width: 1280, height: 800 } });

  const rows = (path: string): Row[] =>
    (JSON.parse(p.cli(["doc", "comment", "list", "--status", "all", path, "--json"])) as { data: { rows: Row[] } }).data.rows;
  const doc = (page: Page) => page.getByTestId("docs-document");
  const mark = (page: Page, text: string) => doc(page).locator("mark.cmt-mark").filter({ hasText: text });
  const treeRow = (page: Page, path: string) => page.getByTestId("docs-tree").locator(`[data-path="${path}"]`);
  const thread = (page: Page) => page.getByTestId("comment-thread");
  const composer = (page: Page) => page.getByTestId("comment-composer");
  const open = async (page: Page, path: string): Promise<void> => {
    await page.goto(`${p.base}/DCM/docs/${path}`);
    await expect(doc(page).locator("h1")).toBeVisible();
  };
  const compose = async (page: Page, words: string, text: string): Promise<void> => {
    await selectInDocument(page, words);
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill(text);
  };
  const add = async (page: Page, words: string, text: string): Promise<void> => {
    await compose(page, words, text);
    await page.getByTestId("comment-composer-save").click();
    await expect(composer(page)).toHaveCount(0);
  };

  test("add, read, edit, resolve, reopen, remove", async ({ page }) => {
    await open(page, "docs/plan.md");
    await expect(page.getByTestId("docs-comments")).toHaveCount(0);
    await compose(page, "measure the thing", "Twice?");
    await expect(page.getByTestId("comment-composer-asset")).toHaveCount(0);
    await shot(page, "composer");
    await page.getByTestId("comment-composer-save").click();
    await expect(mark(page, "measure the thing")).toBeVisible();
    const [row] = rows("docs/plan.md");
    expect(row).toMatchObject({ src_text: "measure the thing", text: "Twice?", status: "open", drifted: false });
    await expect(page.getByTestId("threads-count")).toHaveText("1 thread");
    await expect(treeRow(page, "docs/plan.md").getByTestId("docs-count-open")).toHaveText("1");
    await mark(page, "measure the thing").click();
    await expect(thread(page).getByTestId("thread-text")).toHaveText("Twice?");
    await shot(page, "thread");
    await thread(page).getByTestId("thread-edit").click();
    await thread(page).getByTestId("thread-edit-text").fill("Three times?");
    await thread(page).getByTestId("thread-edit-save").click();
    await expect(thread(page).getByTestId("thread-text")).toHaveText("Three times?");
    await thread(page).getByTestId("thread-close").click();
    await expect(thread(page).getByTestId("thread-reopen")).toBeVisible();
    expect(rows("docs/plan.md")[0]).toMatchObject({ status: "closed", text: "Three times?" });
    await thread(page).getByTestId("thread-reopen").click();
    await expect(thread(page).getByTestId("thread-close")).toBeVisible();
    await thread(page).getByTestId("thread-remove").click();
    await expect(mark(page, "measure the thing")).toHaveCount(0);
    expect(rows("docs/plan.md")).toEqual([]);
    await page.getByTestId("comment-filter").selectOption("all");
    await expect(doc(page).locator("mark.removed").first()).toBeVisible();
    await expect(treeRow(page, "docs/plan.md").getByTestId("docs-count-open")).toHaveCount(0);
  });

  test("the spans are those of the source, around what is not shown", async ({ page }) => {
    await open(page, "docs/plan.md");
    const selectAcross = async (from: string, to: string): Promise<void> => {
      await page.evaluate(([from, to]) => {
        const host = document.querySelector('[data-testid="docs-document"] .cdoc-host')!;
        const find = (needle: string): [Text, number] => {
          const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
          while (walker.nextNode()) {
            const node = walker.currentNode as Text;
            if (node.data.includes(needle)) return [node, node.data.indexOf(needle)];
          }
          throw new Error(needle);
        };
        const range = document.createRange();
        const [start, at] = find(from);
        const [end, upTo] = find(to);
        range.setStart(start, at);
        range.setEnd(end, upTo + to.length);
        getSelection()!.removeAllRanges();
        getSelection()!.addRange(range);
      }, [from, to] as const);
      await page.getByTestId("comment-action").click();
      await page.getByTestId("comment-composer-text").fill("here");
      await page.getByTestId("comment-composer-save").click();
      await expect(composer(page)).toHaveCount(0);
    };
    await selectAcross("name", "plan");
    await selectAcross("Then", "cut");
    await selectAcross("sand", "you");
    await selectAcross("closing", "line");
    await selectAcross("With", "note");
    expect(rows("docs/plan.md").map((row) => row.src_text)).toEqual([
      "name: plan",
      "Then we <!-- not shown --> cut",
      "sand | me<br>you",
      "closing line",
      "With a note",
    ]);
    expect(rows("docs/plan.md").every((row) => !row.drifted)).toBe(true);
    // A link under a comment is still one; the comment's marker opens it.
    await add(page, "the guide", "Which one?");
    await doc(page).getByTestId("comment-marker").nth(1).click();
    await expect(thread(page)).toBeVisible();
    await thread(page).getByTestId("thread-dismiss").click();
    await mark(page, "the guide").click();
    await expect(doc(page).locator("h1")).toHaveText("The guide");
  });

  test("a close from the CLI shows live, with its note; a draft elsewhere stays", async ({ page }) => {
    await open(page, "docs/plan.md");
    const [row] = rows("docs/plan.md").filter((each) => each.src_text === "closing line");
    await expect(mark(page, "closing line")).toBeVisible();
    await mark(page, "closing line").click();
    await expect(thread(page).getByTestId("thread-status")).toHaveText("open");
    p.cli(["doc", "comment", "close", row!.id, "--note", "Reworded in the next draft."]);
    await expect(thread(page).getByTestId("thread-status")).toHaveText("resolved");
    await expect(thread(page).getByTestId("comment-note")).toHaveText("Note Reworded in the next draft.");
    await page.getByTestId("comment-filter").selectOption("resolved");
    await shot(page, "closed-note");
    await thread(page).getByTestId("thread-dismiss").click();
    await compose(page, "The plan", "half a thought");
    p.cli(["doc", "comment", "reopen", row!.id]);
    await expect(doc(page).locator("mark.cmt-mark:not(.closed)").filter({ hasText: "closing line" })).toBeVisible();
    await expect(page.getByTestId("comment-composer-text")).toHaveValue("half a thought");
    await page.getByTestId("comment-composer-cancel").click();
  });

  test("the refresh loses neither the selection nor a draft; leaving asks", async ({ page }) => {
    await open(page, "docs/plan.md");
    await selectInDocument(page, "First we");
    await expect(page.getByTestId("comment-action")).toBeVisible();
    const refreshed = () => page.waitForResponse((response) => new URL(response.url()).pathname.endsWith("/DCM/docs"));
    await refreshed();
    await settle(page);
    expect(await page.evaluate(() => String(getSelection()))).toBe("First we");
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill("not yet");
    await refreshed();
    await treeRow(page, "README.md").click();
    await answerLeave(page, "stay", "This comment is not saved — leave and lose it?");
    await expect(page.getByTestId("comment-composer-text")).toHaveValue("not yet");
    await treeRow(page, "README.md").click();
    await answerLeave(page, "leave");
    await expect(doc(page).locator("h1")).toHaveText("The project");
  });

  test("a document that changed above the selection: refused, selected again, saved", async ({ page }) => {
    await open(page, "docs/plan.md");
    await compose(page, "measure", "How?");
    // Quicker than the page's refresh, or at least before it was shown.
    write(p, "docs/plan.md", plan("A new paragraph about how to measure."));
    const refused = page.waitForResponse((response) => response.request().method() === "POST");
    const stale = page.getByTestId("comment-composer-outdated");
    if (!(await stale.isVisible())) {
      await page.getByTestId("comment-composer-save").click();
      expect((await refused).status()).toBe(409);
    }
    await expect(stale).toBeVisible();
    await expect(doc(page)).toContainText("A new paragraph");
    await expect(stale).toBeVisible();
    await expect(page.getByTestId("comment-composer-save")).toBeDisabled();
    await expect(page.getByTestId("comment-composer-text")).toHaveValue("How?");
    expect(rows("docs/plan.md").some((row) => row.text === "How?")).toBe(false);
    await shot(page, "outdated");
    await selectInDocument(page, "measure the thing");
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-save").click();
    await expect(composer(page)).toHaveCount(0);
    expect(rows("docs/plan.md").find((row) => row.text === "How?")).toMatchObject({
      src_text: "measure the thing",
      drifted: false,
    });
  });

  test("a change below the selection does not ask", async ({ page }) => {
    await open(page, "docs/plan.md");
    await compose(page, "First we", "Who?");
    write(p, "docs/plan.md", `${plan("A new paragraph about how to measure.")}\nAn end.\n`);
    await expect(doc(page)).toContainText("An end.", { timeout: 10_000 });
    await expect(page.getByTestId("comment-composer-outdated")).toHaveCount(0);
    await page.getByTestId("comment-composer-save").click();
    await expect(composer(page)).toHaveCount(0);
    expect(rows("docs/plan.md").some((row) => row.text === "Who?" && row.src_text === "First we")).toBe(true);
  });

  test("drifted: a marker stays, and the thread says so", async ({ page }) => {
    write(p, "docs/plan.md", plan().replace("A closing line.", "Something else entirely."));
    await open(page, "docs/plan.md");
    const row = rows("docs/plan.md").find((each) => each.src_text === "closing line")!;
    expect(row.drifted).toBe(true);
    const marker = doc(page).locator(`[data-comment-id="${row.id}"]`);
    await expect(marker).toBeVisible();
    await marker.click();
    await expect(thread(page).getByTestId("thread-drifted")).toBeVisible();
    await expect(thread(page).getByTestId("thread-src")).toHaveText("closing line");
    await shot(page, "drifted");
  });

  test("a missing file: listed under the tree, its comments read and resolved", async ({ page }) => {
    await open(page, "docs/old.md");
    await add(page, "old words", "Still true?");
    await open(page, "README.md");
    rmSync(join(p.dir, "docs/old.md"));
    const other = page.getByTestId("docs-others").locator('[data-path="docs/old.md"]');
    await expect(other).toContainText("missing", { timeout: 10_000 });
    await other.click();
    await expect(page.getByTestId("docs-missing")).toBeVisible();
    await expect(page.getByTestId("comment-row")).toContainText("file missing");
    await page.getByTestId("comment-row-open").click();
    await expect(thread(page).getByTestId("thread-file-missing")).toBeVisible();
    await shot(page, "missing");
    await thread(page).getByTestId("thread-close").click();
    await expect(thread(page).getByTestId("thread-reopen")).toBeVisible();
    await expect(page.getByTestId("docs-others")).toHaveCount(0);
    expect(rows("docs/old.md")[0]).toMatchObject({ status: "closed", file_missing: true });
    await thread(page).getByTestId("thread-dismiss").click();
    // It comes back, and its comment with it.
    write(p, "docs/old.md", "# Old\n\nThe old words.\n");
    await expect(doc(page).locator("h1")).toHaveText("Old", { timeout: 10_000 });
    await page.getByTestId("comment-filter").selectOption("resolved");
    await expect(doc(page).locator("mark.closed").first()).toBeVisible();
  });

  test("a table too large to render: its source takes comments", async ({ page }) => {
    await page.goto(`${p.base}/DCM/docs/docs/wide.md`);
    await expect(page.getByTestId("docs-file-bar")).toContainText("Too many table cells");
    await add(page, "Wide", "Split it?");
    expect(rows("docs/wide.md")[0]).toMatchObject({ from: "L1-C3", to: "L1-C7", src_text: "Wide" });
    await expect(mark(page, "Wide")).toBeVisible();
    await shot(page, "source");
  });

  test("a folder's README takes comments, and the tree's folders count", async ({ page }) => {
    await page.goto(`${p.base}/DCM/docs`);
    await add(page, "The project", "A better name?");
    await expect(mark(page, "The project")).toBeVisible();
    expect(rows("README.md")).toHaveLength(1);
    const folder = treeRow(page, "docs").and(page.locator("[aria-expanded]"));
    const count = folder.getByTestId("docs-count-open");
    await expect(count).toHaveText(String(rows("docs/plan.md").filter((row) => row.status === "open").length + 1));
    await shot(page, "tree");
    await folder.click();
    await expect(count).toHaveCount(0);
  });

  test("a log that cannot be read: the document, why, and back", async ({ page }) => {
    const log = join(p.dir, "docs/tasks/_docs/comments.jsonl");
    const good = readFileSync(log, "utf8");
    await open(page, "docs/plan.md");
    await expect(page.getByTestId("threads-count")).toBeVisible();
    writeFileSync(log, `${good}not an event\n`);
    const notice = page.getByTestId("docs-comments-error");
    await expect(notice).toContainText("comments.jsonl");
    await expect(doc(page).locator("h1")).toHaveText("The plan");
    await expect(doc(page).locator("mark.cmt-mark")).toHaveCount(0);
    await selectInDocument(page, "First we");
    await expect(page.getByTestId("comment-action")).toHaveCount(0);
    await shot(page, "unreadable");
    writeFileSync(log, good);
    await expect(notice).toHaveCount(0);
    await expect(mark(page, "First we").first()).toBeVisible();
  });

  test("a ticket's comments are as they were", async ({ page }) => {
    const id = p.r("DCM-0001");
    p.cli(["task", id, "desc", "set"], { input: "# Words\n\nA [link](docs/plan.md) here.\n" });
    await page.goto(`${p.base}/DCM/t/${id}`);
    await selectInPreview(page, "here");
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill("ok");
    await expect(page.getByTestId("comment-composer-asset")).toBeVisible();
    await page.getByTestId("comment-composer-save").click();
    await expect(page.locator(".cdoc-host mark.cmt-mark")).toHaveText(/here/);
    await shot(page, "ticket");
    await page.getByTestId("tab-comments").click();
    await expect(page.getByTestId("comment-row")).toHaveCount(1);
    await shot(page, "ticket-comments");
  });
});
