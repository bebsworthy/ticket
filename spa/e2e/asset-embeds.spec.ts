// Assets in markdown e2e (TCK-xfx1) against spawned hermetic servers: the
// picker, paste and drop on every editor (desc/spec, comment composer and
// edit, question box, `/q` with the row's own project), the embeds on every
// surface with the viewer behind them, comments over an embedded link, the
// save that would store a placeholder. Phone layout: mobile.spec.ts; the
// unit half: tests/{embeds,textInsert,assetPicker}.test.ts.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { writeKindFiles } from "./assetFiles.ts";
import { trackWrites, useProject, type Project } from "./fixture.ts";
import { questionCard, selectInPreview } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

interface Asset {
  id: string;
  filename: string;
  reference: string;
}

async function assetsOf(p: Project, code: string, ticket: string): Promise<Asset[]> {
  const body = await (await fetch(p.r(`${p.base}/api/projects/${code}/tasks/${ticket}/assets`))).json();
  return body.data.assets;
}

async function assetOf(p: Project, code: string, ticket: string, filename: string): Promise<Asset> {
  const found = (await assetsOf(p, code, ticket)).find((asset) => asset.filename === filename);
  expect(found, filename).toBeTruthy();
  return found!;
}

/** Fire a real paste or drop of `files` on `target`. */
async function dropFiles(
  target: Locator,
  kind: "paste" | "drop",
  files: Array<{ name: string; type: string; body?: string }>,
): Promise<boolean> {
  return target.evaluate(
    (el, { kind, files }) => {
      const data = new DataTransfer();
      for (const { name, type, body } of files) data.items.add(new File([body ?? "bytes of " + name], name, { type }));
      const init = { bubbles: true, cancelable: true };
      const event =
        kind === "paste"
          ? new ClipboardEvent("paste", { ...init, clipboardData: data })
          : new DragEvent("drop", { ...init, dataTransfer: data });
      if (kind === "drop") el.dispatchEvent(new DragEvent("dragover", { ...init, dataTransfer: data }));
      return el.dispatchEvent(event); // false: taken
    },
    { kind, files },
  );
}

/** Put the caret (or a selection) at `needle` in a textarea. */
async function caretAt(area: Locator, needle: string, select = false): Promise<void> {
  await area.evaluate(
    (el, { needle, select }) => {
      const field = el as HTMLTextAreaElement;
      const at = field.value.indexOf(needle);
      if (at < 0) throw new Error(`not in the textarea: ${needle}`);
      field.focus();
      field.setSelectionRange(at, select ? at + needle.length : at);
    },
    { needle, select },
  );
}

const card = (scope: Page | Locator, file: string): Locator =>
  scope.locator(`[data-testid="md-asset-card"][data-asset="${file}"]`);

/** The viewer is at `file`; Esc closes it. */
async function expectViewer(page: Page, file: string): Promise<void> {
  await expect(page.getByTestId("asset-viewer-title")).toHaveText(file);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("asset-viewer")).toHaveCount(0);
}

test.describe("inserting (spawned server, hermetic temp project)", () => {
  const p = useProject("INS", (p) => {
    p.cli(["task", "new", "Insert here"]); // INS-0001
    for (const name of writeKindFiles(p.dir)) p.cli(["task", "INS-0001", "asset", "add", join(p.dir, name)]);
    writeFileSync(join(p.dir, "my notes (2).json"), "{}\n");
    p.cli(["task", "INS-0001", "asset", "add", join(p.dir, "my notes (2).json"), "--caption", "Notes, second cut"]);
    p.cli(["task", "INS-0001", "desc", "set"], { input: "First line\n\nMiddle here\n\nLast line\n" });
    p.cli(["task", "INS-0001", "spec", "set"], { input: "Spec text\n" });
    p.cli(["task", "INS-0001", "question", "add"], {
      input: JSON.stringify({ question: "Which one?", suggestions: [{ text: "Left" }, { text: "Right" }] }),
    });
    p.cli(["task", "new", "Another ticket"]); // INS-0002
  });
  const ticketUrl = (): string => p.r(`${p.base}/INS/t/INS-0001`);
  const source = (page: Page): Locator => page.getByTestId("editor-source");
  const draft = (page: Page): Promise<string> => source(page).inputValue();

  async function edit(page: Page, tab: "desc" | "spec" = "desc"): Promise<Locator> {
    await page.goto(`${ticketUrl()}?edit=1`);
    if (tab === "spec") await page.getByTestId("tab-spec").click();
    await expect(source(page)).toHaveAttribute("data-tab", tab);
    await expect(source(page)).not.toHaveValue("");
    return source(page);
  }

  /** Leave without saving. */
  async function revert(page: Page): Promise<void> {
    await page.getByTestId("editor-revert").click();
    await expect(page.getByTestId("editor-save")).toBeDisabled();
  }

  test("the picker inserts the server's reference: image syntax or a link", async ({ page }) => {
    const area = await edit(page);
    for (const name of ["gradient.png", "logo.svg", "mockup.html", "flow.mmd", "data.json", "my notes (2).json"]) {
      const { id, reference } = await assetOf(p, "INS", "INS-0001", name);
      await caretAt(area, "here");
      await page.getByTestId("editor-asset").click();
      await page.getByTestId(`asset-picker-option-${id}`).click();
      await expect(page.getByTestId("asset-picker")).toHaveCount(0);
      await expect(area).toBeFocused();
      expect(await draft(page)).toBe(`First line\n\nMiddle ${reference}here\n\nLast line\n`);
      expect(await area.evaluate((el) => (el as HTMLTextAreaElement).selectionStart)).toBe(
        "First line\n\nMiddle ".length + reference.length,
      );
      await revert(page);
    }
    expect((await assetOf(p, "INS", "INS-0001", "my notes (2).json")).reference).toBe(
      "[Notes, second cut](assets/my%20notes%20%282%29.json)",
    );
  });

  test("by keyboard: filter, arrows, Enter; a selection is the label; Esc keeps the editor", async ({ page }) => {
    const area = await edit(page);
    await caretAt(area, "Middle", true);
    await page.getByTestId("editor-asset").click();
    const filter = page.getByTestId("asset-picker-filter");
    await expect(filter).toBeFocused();
    await filter.fill("notes");
    const { id } = await assetOf(p, "INS", "INS-0001", "notes.md");
    const option = page.getByTestId(`asset-picker-option-${id}`);
    await expect(page.locator('[data-testid^="asset-picker-option-"]')).toHaveCount(2);
    if ((await option.getAttribute("aria-selected")) === "false") await filter.press("ArrowDown");
    await expect(option).toHaveAttribute("aria-selected", "true");
    await filter.press("Enter");
    expect(await draft(page)).toBe("First line\n\n[Middle](assets/notes.md) here\n\nLast line\n");
    // One undo takes it back, selection and all.
    await page.keyboard.press("ControlOrMeta+z");
    expect(await draft(page)).toBe("First line\n\nMiddle here\n\nLast line\n");
    await expect(page.getByTestId("editor-save")).toBeDisabled(); // the state followed

    await page.getByTestId("editor-asset").click();
    await filter.press("Escape");
    await expect(page.getByTestId("asset-picker")).toHaveCount(0);
    await expect(area).toBeFocused();
    await expect(page.getByTestId("editor-split")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(new URL(ticketUrl()).pathname);
  });

  test("a reference on its own line becomes a paragraph, and embeds in the preview", async ({ page }) => {
    const area = await edit(page);
    await caretAt(area, "\n\nLast line");
    await page.keyboard.press("Enter");
    await page.getByTestId("editor-asset").click();
    await page.getByTestId("asset-picker-filter").fill("data.json");
    await page.getByTestId("asset-picker-filter").press("Enter");
    expect(await draft(page)).toBe("First line\n\nMiddle here\n\n[data.json](assets/data.json)\n\nLast line\n");
    await expect(card(page.getByTestId("editor-preview"), "data.json")).toBeVisible();
    // Tab still writes a tab, at the caret.
    await page.keyboard.press("Tab");
    expect(await draft(page)).toContain("(assets/data.json)\t\n\nLast");
    await revert(page);
  });

  test("paste: a placeholder, then the reference; the panel uploads nothing of its own", async ({ page }) => {
    const area = await edit(page);
    const writes = trackWrites(page);
    let release = (): void => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    await page.route("**/assets?filename=pasted.svg", async (route) => {
      await held;
      await route.continue();
    });
    await caretAt(area, "here");
    const svg = { name: "pasted.svg", type: "image/svg+xml", body: "<svg xmlns='http://www.w3.org/2000/svg'/>" };
    expect(await dropFiles(area, "paste", [svg])).toBe(false);
    expect(await draft(page)).toContain("Middle [uploading pasted.svg…]()here");
    await expect(page.getByTestId("assets-panel")).toContainText("pasted.svg"); // its progress row
    // Typing meanwhile moves the placeholder along.
    await caretAt(area, "First");
    await page.keyboard.type("Typed. ");
    release();
    await expect(area).toHaveValue(/Typed\. First line\n\nMiddle !\[pasted\.svg\]\(assets\/pasted\.svg\)here/);
    expect((await assetOf(p, "INS", "INS-0001", "pasted.svg")).reference).toBe("![pasted.svg](assets/pasted.svg)");
    expect(await area.evaluate((el) => (el as HTMLTextAreaElement).selectionStart)).toBe("Typed. ".length);
    expect(writes()).toEqual([p.r("POST /api/projects/INS/tasks/INS-0001/assets")]);
    await revert(page);
  });

  test("a paste outside an editor attaches without inserting; text pastes as text", async ({ page }) => {
    const area = await edit(page);
    const before = await draft(page);
    await dropFiles(page.locator("body"), "paste", [{ name: "loose.txt", type: "text/plain" }]);
    await expect.poll(async () => (await assetsOf(p, "INS", "INS-0001")).map((row) => row.filename)).toContain("loose.txt");
    expect(await draft(page)).toBe(before);
    const taken = await area.evaluate((el) => {
      const data = new DataTransfer();
      data.setData("text/plain", "words");
      return !el.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    });
    expect(taken).toBe(false);
  });

  test("drop on the spec source: two files of one name each get their own reference", async ({ page }) => {
    const area = await edit(page, "spec");
    const writes = trackWrites(page);
    await caretAt(area, "text");
    expect(await dropFiles(area, "drop", [{ name: "twin.html", type: "text/html", body: "<p>1</p>" }])).toBe(false);
    expect(await dropFiles(area, "drop", [{ name: "twin.html", type: "text/html", body: "<p>2</p>" }])).toBe(false);
    await expect(area).toHaveValue("Spec [twin.html](assets/twin.html)[twin-2.html](assets/twin-2.html)text\n");
    expect(new URL(page.url()).pathname).toBe(new URL(ticketUrl()).pathname); // no navigation
    const post = p.r("POST /api/projects/INS/tasks/INS-0001/assets");
    expect(writes()).toEqual([post, post]);
    await revert(page);
  });

  test("the upload follows its draft to the other tab, and a failed one takes its placeholder along", async ({ page }) => {
    const area = await edit(page);
    let release = (): void => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    await page.route("**/assets?filename=slow.txt", async (route) => {
      await held;
      await route.continue();
    });
    page.on("dialog", (dialog) => void dialog.accept()); // leaving a dirty pane
    await caretAt(area, "here");
    await dropFiles(area, "drop", [{ name: "slow.txt", type: "text/plain" }]);
    await page.getByTestId("tab-spec").click();
    await expect(area).toHaveValue("Spec text\n");
    release();
    await expect.poll(async () => (await assetsOf(p, "INS", "INS-0001")).map((row) => row.filename)).toContain("slow.txt");
    await expect(area).toHaveValue("Spec text\n");
    await page.getByTestId("tab-desc").click();
    await expect(area).toHaveValue(/Middle \[slow\.txt\]\(assets\/slow\.txt\)here/);
    await revert(page);

    await page.route("**/assets?filename=refused.txt", (route) =>
      route.fulfill({
        status: 400,
        contentType: "application/json",
        body: JSON.stringify({ ok: false, error: { code: "invalid", message: "not this one", details: null } }),
      }),
    );
    const before = await draft(page);
    await caretAt(area, "here");
    await dropFiles(area, "drop", [{ name: "refused.txt", type: "text/plain" }]);
    await expect(page.getByTestId("assets-panel")).toContainText("not this one");
    await expect(area).toHaveValue(before);
  });

  test("saving with a placeholder asks first; the ticket's own text does not", async ({ page }) => {
    const area = await edit(page);
    await page.route("**/assets?filename=never.txt", () => undefined); // never answered
    await caretAt(area, "here");
    await dropFiles(area, "drop", [{ name: "never.txt", type: "text/plain" }]);
    const writes = trackWrites(page);
    const asked: string[] = [];
    page.on("dialog", (dialog) => {
      asked.push(dialog.message());
      void dialog.dismiss();
    });
    await page.getByTestId("editor-save").click();
    expect(asked).toEqual([expect.stringContaining("[uploading never.txt…]()")]);
    await expect(page.getByTestId("editor-split")).toBeVisible();
    expect(writes().filter((write) => write.startsWith("PUT"))).toEqual([]);
    await revert(page);
  });

  test("a comment: composer and edit take the picker and a paste", async ({ page }) => {
    const { id, reference } = await assetOf(p, "INS", "INS-0001", "mockup.html");
    await page.goto(ticketUrl());
    await expect(page.getByTestId("editor-read")).toContainText("Last line");
    await selectInPreview(page, "Last");
    await page.getByTestId("comment-action").click();
    const composer = page.getByTestId("comment-composer-text");
    await composer.fill("See ");
    await page.getByTestId("comment-composer-asset").click();
    // Esc closes the picker, not the composer.
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("asset-picker")).toHaveCount(0);
    await expect(composer).toBeFocused();
    await page.getByTestId("comment-composer-asset").click();
    await page.getByTestId(`asset-picker-option-${id}`).click();
    await expect(composer).toHaveValue(`See ${reference}`);
    const writes = trackWrites(page);
    await dropFiles(composer, "paste", [{ name: "from-comment.txt", type: "text/plain" }]);
    await expect(composer).toHaveValue(`See ${reference}[from-comment.txt](assets/from-comment.txt)`);
    expect(writes()).toEqual([p.r("POST /api/projects/INS/tasks/INS-0001/assets")]);
    await page.getByTestId("comment-composer-save").click();
    await expect(page.getByTestId("comment-composer")).toHaveCount(0);

    await page.getByTestId("comment-marker").click();
    await page.getByTestId("thread-edit").click();
    const text = page.getByTestId("thread-edit-text");
    await text.fill("");
    await dropFiles(text, "drop", [{ name: "from-edit.json", type: "application/json", body: "{}" }]);
    await expect(text).toHaveValue("[from-edit.json](assets/from-edit.json)");
    await page.getByTestId("thread-edit-asset").click();
    await page.getByTestId("asset-picker-filter").fill("server.log");
    await expect(page.getByTestId("asset-picker").getByRole("option")).toHaveCount(1);
    await page.getByTestId("asset-picker-filter").press("Enter");
    await expect(text).toHaveValue("[from-edit.json](assets/from-edit.json)[server.log.txt](assets/server.log.txt)");
    await page.getByTestId("thread-edit-save").click();
    await expect(page.getByTestId("thread-text").locator("a.md-asset-chip")).toHaveCount(2);
  });

  test("a question's box, on the ticket and on the question page", async ({ page }) => {
    const [question] = JSON.parse(p.cli(["task", "INS-0001", "question", "list"], { json: true })).data.rows;
    const { id, reference } = await assetOf(p, "INS", "INS-0001", "flow.mmd");
    const box = page.getByTestId("q-box-text");
    for (const url of [
      `${ticketUrl()}?tab=questions&focus=${question.id}`,
      `${p.base}/INS/q/${question.id}`,
    ]) {
      await page.goto(url);
      await page.getByTestId("q-answer-open").click();
      await box.fill("Like ");
      await page.getByTestId("q-box-asset").click();
      await page.getByTestId(`asset-picker-option-${id}`).click();
      await expect(box).toHaveValue(`Like ${reference}`);
      await expect(box).toBeFocused();
      const writes = trackWrites(page);
      await dropFiles(box, "paste", [{ name: "answer.txt", type: "text/plain" }]);
      await expect(box).toHaveValue(/\[answer(-\d)?\.txt\]\(assets\/answer(-\d)?\.txt\)$/);
      expect(writes()).toEqual([p.r("POST /api/projects/INS/tasks/INS-0001/assets")]);
      // Esc in the picker leaves the box open and the page where it is.
      await page.getByTestId("q-box-asset").click();
      await page.keyboard.press("Escape");
      await expect(page.getByTestId("asset-picker")).toHaveCount(0);
      await expect(box).toBeVisible();
      expect(page.url()).toBe(url);
    }
  });

  test("a deleted ticket has no picker and takes no file", async ({ page }) => {
    // A draft outlives the deletion (read-only); it just takes no asset.
    await page.goto(p.r(`${p.base}/INS/t/INS-0002?edit=1`));
    await source(page).fill("Doomed");
    await expect(page.getByTestId("editor-asset")).toBeVisible();
    p.cli(["task", "INS-0002", "delete"]);
    await expect(page.getByTestId("detail-deleted")).toBeVisible();
    await expect(page.getByTestId("editor-asset")).toHaveCount(0);
    const writes = trackWrites(page);
    expect(await dropFiles(source(page), "drop", [{ name: "late.txt", type: "text/plain" }])).toBe(false);
    await dropFiles(source(page), "paste", [{ name: "late.txt", type: "text/plain" }]);
    await expect(source(page)).toHaveValue("Doomed");
    expect(writes()).toEqual([]);
  });
});

const DOC = [
  "Before the embeds.",
  "",
  "[the flow](assets/flow.mmd)",
  "",
  "[the logo](assets/logo.svg)",
  "",
  "[the mockup](assets/mockup.html)",
  "",
  "[the data](assets/data.json)",
  "",
  "In a sentence: [a flow](assets/flow.mmd), [a mockup](assets/mockup.html) and [a log](assets/server.log.txt).",
  "",
].join("\n");

test.describe("embeds (spawned server outside any project, two hermetic projects)", () => {
  const id = { question: "", other: "", otherTicket: "" };
  const otherDir = (p: Project): string => join(p.world, "other");
  const p = useProject(
    "EMB",
    (p) => {
      p.cli(["task", "new", "Embed here"]); // EMB-0001
      for (const name of writeKindFiles(p.dir)) p.cli(["task", "EMB-0001", "asset", "add", join(p.dir, name)]);
      p.cli(["task", "EMB-0001", "desc", "set"], { input: DOC });
      p.cli(["task", "EMB-0001", "spec", "set"], { input: DOC });
      const question = {
        question: "Which look, [this one](assets/mockup.html)?",
        context: DOC,
        suggestions: [
          { text: "Like [the flow](assets/flow.mmd)", detail: "[the mockup](assets/mockup.html)" },
          { text: "Neither" },
        ],
      };
      const ask = (cwd: string, ticket: string): string =>
        /\bq-[0-9a-z]+\b/.exec(
          p.cliRaw(["task", ticket, "question", "add"], { cwd, input: JSON.stringify(question) }),
        )![0];
      id.question = ask(p.dir, p.r("EMB-0001"));

      const other = otherDir(p);
      mkdirSync(other, { recursive: true });
      p.cliRaw(["init", "EMX", "--path", other]);
      const created = p.cliRaw(["task", "new", "Other host"], { cwd: other });
      id.otherTicket = /\bEMX-[0-9a-z]+\b/.exec(created)![0];
      for (const name of ["mockup.html", "flow.mmd", "logo.svg", "data.json", "server.log.txt"]) {
        p.cliRaw(["task", id.otherTicket, "asset", "add", join(p.dir, name)], { cwd: other });
      }
      id.other = ask(other, id.otherTicket);
    },
    { serveFrom: (p) => p.world },
  );
  const ticketUrl = (query = ""): string => p.r(`${p.base}/EMB/t/EMB-0001${query}`);

  /** What `DOC` embeds, as `scope` shows it. */
  async function expectEmbeds(scope: Locator): Promise<void> {
    const diagram = scope.getByTestId("md-asset-diagram");
    await expect(diagram).toHaveCount(1);
    await expect.poll(() => diagram.locator("img").evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    const logo = scope.locator("img.md-embed");
    await logo.scrollIntoViewIfNeeded();
    await expect.poll(() => logo.evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(240);
    await expect(card(scope, "mockup.html")).toBeVisible();
    await expect(card(scope, "data.json")).toBeVisible();
    await expect(scope.getByTestId("md-asset-card")).toHaveCount(2);
    await expect(scope.locator("a.md-asset-chip")).toHaveText(["a flow", "a mockup", "a log"]);
    await expect(scope.locator("iframe")).toHaveCount(0);
    await expect(scope.page().getByTestId("md-warnings")).toHaveCount(0);
  }

  test("description, spec and the live preview embed; cards open the viewer at the asset", async ({ page }) => {
    await page.goto(ticketUrl());
    const read = page.getByTestId("editor-read");
    await expectEmbeds(read);
    const mockup = await assetOf(p, "EMB", "EMB-0001", "mockup.html");
    await card(read, "mockup.html").click();
    await expect(page).toHaveURL(new RegExp(`[?&]asset=${mockup.id}`));
    await expectViewer(page, "mockup.html");
    await expect(page).not.toHaveURL(/asset=/);
    await expect(card(read, "mockup.html")).toBeFocused();
    await card(read, "data.json").press("Enter");
    await expectViewer(page, "data.json");
    await read.getByTestId("md-asset-diagram").locator("img").click();
    await expectViewer(page, "flow.mmd");
    await read.locator("img.md-embed").click();
    await expectViewer(page, "logo.svg");
    await expect(page.getByTestId("md-lightbox")).toHaveCount(0);
    // A link keeps its new tab.
    const chip = read.locator("a.md-asset-chip").first();
    await expect(chip).toHaveAttribute("target", "_blank");
    await expect(chip).toHaveAttribute("href", /\/api\/projects\/EMB\/tasks\/EMB-[0-9a-z]+\/assets\/a-/);

    await page.getByTestId("tab-spec").click();
    await expectEmbeds(read);
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await source.fill(`${DOC}\n[the log](assets/server.log.txt)\n`);
    await expect(page.getByTestId("comments-locked")).toBeVisible();
    await expect(card(page.getByTestId("editor-preview"), "server.log.txt")).toBeVisible();
    await expect(page.getByTestId("editor-preview").getByTestId("md-asset-diagram")).toHaveCount(1);
    await page.getByTestId("editor-revert").click();
  });

  test("a comment over an embedded link: create, follow an edit, resolve; its own text embeds", async ({ page }) => {
    await page.goto(ticketUrl());
    const read = page.getByTestId("editor-read").locator(".cdoc-host"); // not the thread over it
    await expectEmbeds(read);
    await selectInPreview(page, "the mockup");
    await page.getByTestId("comment-action").click();
    await expect(page.getByTestId("comment-composer-quote")).toContainText("the mockup");
    await page.getByTestId("comment-composer-text").fill("Use this:\n\n[the data](assets/data.json)");
    await page.getByTestId("comment-composer-save").click();
    const mark = read.locator("mark.cmt-mark");
    await expect(mark).toContainText("the mockup");
    await expectEmbeds(read); // still standing alone

    await page.getByTestId("comment-marker").click();
    const thread = page.getByTestId("comment-thread");
    await card(thread, "data.json").click();
    await expectViewer(page, "data.json");
    await expect(thread).toBeVisible();

    // Re-anchor: the text above it changes.
    p.cli(["task", "EMB-0001", "desc", "set"], { input: `Another line first.\n\n${DOC}` });
    await expect(read).toContainText("Another line first.");
    await expect(mark).toContainText("the mockup");
    await expect(read.locator('[data-testid="comment-marker"]')).toHaveCount(1);
    await expectEmbeds(read);
    await page.getByTestId("thread-close").click();
    await expect(mark).toHaveCount(0);
  });

  test("question context, options and titles, on the ticket and the question page", async ({ page }) => {
    await page.goto(ticketUrl(`?tab=questions&focus=${id.question}`));
    const onTicket = questionCard(page, id.question);
    await expectEmbeds(onTicket.getByTestId("q-context"));
    await card(onTicket.getByTestId("q-option-detail"), "mockup.html").click();
    await expectViewer(page, "mockup.html");

    await page.goto(`${p.base}/EMB/q/${id.question}`);
    await expectEmbeds(page.getByTestId("q-context"));
    // Titles are lines: chips only.
    await expect(page.getByTestId("q-question").locator("a.md-asset-chip")).toHaveText(["this one"]);
    await expect(page.getByTestId("q-option-title").first().locator("a.md-asset-chip")).toHaveText(["the flow"]);
    await expect(page.getByTestId("q-option-title").getByTestId("md-asset-card")).toHaveCount(0);
    // A card in an option opens the viewer and chooses nothing.
    const inOption = card(page.getByTestId("q-option-detail"), "mockup.html");
    await inOption.click();
    // The viewer has the keys: no choice, no walking, no going back.
    await expect(page.getByTestId("asset-viewer-title")).toHaveText("mockup.html");
    await page.keyboard.press("1");
    await page.keyboard.press("a");
    await expectViewer(page, "mockup.html");
    await expect(page).toHaveURL(new RegExp(`/EMB/q/${id.question}$`));
    await expect(page.getByTestId("q-option").first()).not.toHaveAttribute("data-checked", "true");
    await expect(page.getByTestId("q-box")).toHaveCount(0);
    await expect(inOption).toBeFocused();
    await inOption.press("Enter");
    await expectViewer(page, "mockup.html");
    await expect(page.getByTestId("q-option").first()).not.toHaveAttribute("data-checked", "true");
  });

  test("the inbox, and `/q` with the row's own project: embeds, picker and upload", async ({ page }) => {
    await page.goto(`${p.base}/EMB/q?q=${id.question}`);
    await expectEmbeds(page.getByTestId("q-context"));
    await card(page.getByTestId("q-context"), "data.json").click();
    await expectViewer(page, "data.json");

    await page.goto(`${p.base}/q?q=EMX.${id.other}`);
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", id.other);
    const context = page.getByTestId("q-context");
    await expectEmbeds(context);
    await expect(context.locator("img.md-embed")).toHaveAttribute("src", /\/api\/projects\/EMX\//);
    await card(context, "mockup.html").click();
    await expect(page.getByTestId("asset-viewer-open")).toHaveAttribute("href", /\/api\/projects\/EMX\//);
    await page.keyboard.press("j"); // not the list's
    await expectViewer(page, "mockup.html");
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", id.other);

    await page.getByTestId("q-answer-open").click();
    await page.getByTestId("q-box-asset").click();
    // EMX's five, not EMB's nine.
    await expect(page.locator('[data-testid^="asset-picker-option-"]')).toHaveCount(5);
    await page.getByTestId("asset-picker-filter").fill("data");
    await page.getByTestId("asset-picker-filter").press("Enter");
    const box = page.getByTestId("q-box-text");
    await expect(box).toHaveValue("[data.json](assets/data.json)");
    const writes = trackWrites(page);
    await dropFiles(box, "drop", [{ name: "to-emx.txt", type: "text/plain" }]);
    await expect(box).toHaveValue(/\[to-emx\.txt\]\(assets\/to-emx\.txt\)$/);
    expect(writes()).toEqual([`POST /api/projects/EMX/tasks/${id.otherTicket}/assets`]);
    await assetOf(p, "EMX", id.otherTicket, "to-emx.txt");
    expect((await assetsOf(p, "EMB", "EMB-0001")).map((asset) => asset.filename)).not.toContain("to-emx.txt");
  });

  test("TCK-czk2: an answer sent with an inserted asset shows it on the question page, the ticket, the inbox and `/q`", async ({ page }) => {
    const ask = (): string =>
      /\bq-[0-9a-z]+\b/.exec(
        p.cli(["task", "EMB-0001", "question", "add"], {
          input: JSON.stringify({ question: "Which layout?", suggestions: [{ text: "Left" }, { text: "Right" }] }),
        }),
      )![0];
    const answered = ask();
    const noted = ask();
    const flagged = ask();
    const { id: logo } = await assetOf(p, "EMB", "EMB-0001", "logo.svg");
    const box = page.getByTestId("q-box-text");
    const insertLogo = async (): Promise<void> => {
      await page.getByTestId("q-box-asset").click();
      await page.getByTestId(`asset-picker-option-${logo}`).click();
      await expect(box).toHaveValue(/!\[[^\]]*\]\(assets\/logo\.svg\)/);
    };
    /** The logo is drawn, its source is not. */
    const expectLogo = async (scope: Locator): Promise<void> => {
      const img = scope.locator("img.md-asset");
      await expect(img).toHaveCount(1);
      await img.scrollIntoViewIfNeeded();
      await expect.poll(() => img.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(240);
      await expect(scope).not.toContainText("assets/");
    };
    /** …and a click opens the viewer. Once per page load: Bits drops a viewer
     * opened within a few frames of closing the one before. */
    const openLogo = async (scope: Locator): Promise<void> => {
      await expectLogo(scope);
      await scope.locator("img.md-asset").click();
      await expectViewer(page, "logo.svg");
    };

    // Written on the question page: the answer, a note on a choice, a clarify note.
    await page.goto(`${p.base}/EMB/q/${answered}`);
    await page.getByTestId("q-answer-open").click();
    await box.fill("Like this one:\n\n[the mockup](assets/mockup.html)\n\n");
    await insertLogo();
    await page.getByTestId("q-box-send").click();
    await expect(page.getByTestId("undo-toast")).toBeVisible();
    await page.goto(`${p.base}/EMB/q/${noted}`);
    await page.locator('[data-card="1"]').click();
    await page.getByTestId("q-answer-open").click();
    await box.fill("Rather: ");
    await insertLogo();
    await page.getByTestId("q-decide").click();
    await expect(page.getByTestId("undo-toast")).toBeVisible();
    await page.goto(`${p.base}/EMB/q/${flagged}`);
    await page.getByTestId("q-clarify-open").click();
    await box.fill("Compared to ");
    await insertLogo();
    await page.getByTestId("q-box-send").click();
    await expect(page.getByTestId("undo-toast")).toBeVisible();

    // The decided and clarify strips: cards and images.
    await page.goto(`${p.base}/EMB/q/${answered}`);
    const strip = page.getByTestId("q-decided-note");
    await expectLogo(strip);
    await card(strip, "mockup.html").click();
    await expectViewer(page, "mockup.html");
    await page.goto(`${p.base}/EMB/q/${noted}`);
    await openLogo(page.getByTestId("q-decided-note"));
    await page.goto(`${p.base}/EMB/q/${flagged}`);
    await openLogo(page.getByTestId("q-clarify-note"));

    // The ticket: the collapsed outcome keeps to its line; the expanded card
    // has the strip and the answer block.
    await page.goto(ticketUrl("?tab=questions"));
    const onTicket = questionCard(page, answered);
    const outcome = onTicket.getByTestId("q-outcome-answer");
    await expect(outcome.getByTestId("md-asset-card")).toHaveCount(0);
    await expect(outcome.locator("a.md-asset-chip")).toHaveText(["the mockup"]);
    await expectLogo(questionCard(page, noted).getByTestId("q-outcome-note"));
    await openLogo(outcome);
    await page.reload();
    await onTicket.getByTestId("question-expand").click();
    const block = onTicket.getByTestId("question-answer");
    await openLogo(block);
    await expect(card(block, "mockup.html")).toBeVisible();
    await expect(block.getByTestId("question-answer-clear")).toBeVisible();

    // The inbox and `/q`: the rows in the line, the panel in full.
    for (const [url, qid] of [
      [`${p.base}/EMB/q?tab=waiting&q=`, ""],
      [`${p.base}/q?tab=waiting&q=`, "EMB."],
    ]) {
      await page.goto(`${url}${qid}${answered}`);
      const item = (id: string): Locator => page.locator(`[data-testid="inbox-item"][data-qid="${id}"]`);
      await expectLogo(item(answered).getByTestId("q-outcome-answer"));
      await expect(item(answered).getByTestId("md-asset-card")).toHaveCount(0);
      await expectLogo(item(flagged).getByTestId("inbox-clarify-note"));
      await openLogo(item(noted).getByTestId("q-outcome-note"));
      await page.reload();
      await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", answered);
      await expect(card(page.getByTestId("q-decided-note"), "mockup.html")).toBeVisible();
      await openLogo(page.getByTestId("q-decided-note"));
    }
    await expect(page.getByTestId("md-warnings")).toHaveCount(0);
  });

  test("TCK-czk2: a plain answer is laid out as plain text: same lines, same boxes", async ({ page }) => {
    const [plain] = JSON.parse(p.cli(["task", "EMB-0001", "question", "list"], { json: true })).data.rows.slice(-1);
    const text = "Yes, all of it.\nOn its own line, with <id> kept\n\nAnother paragraph, " + "long enough to wrap. ".repeat(12).trim();
    p.cli(["task", "EMB-0001", "question", "answer", plain.id, "--text", text]);
    /** Each line of `el`'s text as [top, right], and a pre-wrap twin's in its place. */
    const boxes = (el: Locator): Promise<[number[][], number[][]]> =>
      el.evaluate((node, text) => {
        const host = node.parentElement as HTMLElement;
        const lines = (of: Element): number[][] => {
          const tops = new Map<number, number>();
          const origin = host.getBoundingClientRect();
          for (const rect of of.getClientRects()) {
            if (rect.width === 0) continue;
            const top = Math.round(rect.top - origin.top);
            tops.set(top, Math.max(tops.get(top) ?? 0, Math.round(rect.right - origin.left)));
          }
          return [...tops].sort((a, b) => a[0] - b[0]);
        };
        const now = lines(node.querySelector(".md-render")!);
        const twin = document.createElement("span");
        twin.style.cssText = "white-space: pre-wrap; overflow-wrap: anywhere";
        twin.textContent = node.classList.contains("quoted") ? `“${text}”` : text;
        node.replaceWith(twin);
        return [now, lines(twin)] as [number[][], number[][]];
      }, text);
    const surfaces: Array<[string, (page: Page) => Promise<Locator>]> = [
      [`${p.base}/EMB/q/${plain.id}`, async (page) => page.getByTestId("q-decided-note").locator("> *")],
      [ticketUrl("?tab=questions"), async (page) => questionCard(page, plain.id).getByTestId("q-outcome-answer")],
      [
        ticketUrl("?tab=questions"),
        async (page) => {
          await questionCard(page, plain.id).getByTestId("question-expand").click();
          return questionCard(page, plain.id).getByTestId("question-answer").locator("> div");
        },
      ],
      [
        `${p.base}/EMB/q?tab=waiting&q=${plain.id}`,
        async (page) => page.locator(`[data-testid="inbox-item"][data-qid="${plain.id}"]`).getByTestId("q-outcome-answer"),
      ],
    ];
    for (const [url, find] of surfaces) {
      await page.goto(url);
      const el = await find(page);
      await expect(el).toContainText("Another paragraph");
      const [now, before] = await boxes(el);
      expect(now.length).toBeGreaterThan(3);
      expect(now.map(([top]) => top)).toEqual(before.map(([top]) => top));
      // Kerning against a drawn quote mark is worth a pixel.
      for (const [i, [, right]] of now.entries()) expect(Math.abs(right! - before[i]![1]!)).toBeLessThanOrEqual(2);
    }
  });

  test("a former name still embeds, under the asset's new name", async ({ page }) => {
    const { id: aid } = await assetOf(p, "EMB", "EMB-0001", "data.json");
    p.cli(["task", "EMB-0001", "asset", "update", aid, "--name", "facts (v2).json"]);
    await page.goto(ticketUrl());
    const embedded = card(page.getByTestId("editor-read"), "data.json");
    await expect(embedded).toHaveAccessibleName(/facts \(v2\)\.json/);
    await embedded.click();
    await expectViewer(page, "facts (v2).json");
  });
});
