// Stale-write e2e (TCK-0137) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the board.spec.ts shape): the SPA sends
// the revision it loaded with every write, so a CLI write in between makes
// the save a refused stale write — the toast appears, the draft is kept,
// and a second save is the explicit overwrite.
//
// Covers: the description editor (dirty pane + CLI `desc set` + save) and
// the title rename (open editor + CLI `update` + Enter), plus the
// assignee chip on the board card and in the Detail sidebar; a kept draft
// that comes back after the text changed, and the other ways a save or a
// reload could lose a text (TCK-cjwn).
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe.configure({ mode: "serial" });

test.describe("stale writes (spawned server, hermetic temp project)", () => {
  async function served(id: string): Promise<{ title: string; description: string }> {
    const response = await fetch(`${p.base}/api/projects/STL/tasks/${id}`);
    const body = (await response.json()) as { data: { ticket: { title: string; description: string } } };
    return body.data.ticket;
  }

  const p = useProject("STL", () => {
    cli(["task", "new", "Description target", "--status", "todo"]); // STL-0001
    cli(["task", "new", "Title target", "--status", "todo"]); // STL-0002
    cli(["task", "new", "Claimed card", "--status", "todo"]); // STL-0003
    cli(["task", "new", "Three drafts", "--status", "todo"]); // STL-0004
    cli(["task", "new", "The same text", "--status", "todo"]); // STL-0005
    cli(["task", "new", "Slow and failing", "--status", "todo"]); // STL-0006
    cli(["task", r("STL-0001"), "desc", "set"], { input: "Original body.\n" });
    cli(["task", r("STL-0003"), "claim"], { env: { TICKET_ACTOR: "agent-e2e" } });
  });
  const { cli, cliRaw, r } = p;

  test("a description save onto a ticket changed elsewhere is refused, kept, then overwrites", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/STL/t/STL-0001`));
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toHaveValue("Original body.\n");
    await source.fill("The SPA's text.\n");

    // A CLI write lands in between.
    cli(["task", r("STL-0001"), "desc", "set"], { input: "The CLI's text.\n" });
    await expect.poll(async () => (await served(r("STL-0001"))).description).toBe("The CLI's text.\n");

    await page.getByTestId("editor-save").click();
    const toast = page.getByTestId("editor-toast").filter({ hasText: "changed elsewhere" });
    await expect(toast.first()).toBeVisible({ timeout: 4000 });
    await expect(source).toHaveValue("The SPA's text.\n"); // the draft is kept
    expect((await served(r("STL-0001"))).description).toBe("The CLI's text.\n"); // nothing written

    // Saving again is the explicit overwrite.
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-toast").filter({ hasText: "desc: " }).first()).toBeVisible({
      timeout: 4000,
    });
    await expect.poll(async () => (await served(r("STL-0001"))).description).toBe("The SPA's text.\n");
    const shown = cliRaw(["task", r("STL-0001"), "desc", "get"]);
    expect(shown).toBe("The SPA's text.\n");
  });

  test("a title rename onto a ticket changed elsewhere is refused, kept, then overwrites", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/STL/t/STL-0002`));
    await expect(page.getByTestId("detail-title")).toContainText("Title target");
    await page.getByTestId("title-edit").click();
    const input = page.getByTestId("title-input");
    await input.fill("Renamed in the SPA");

    cli(["task", r("STL-0002"), "update"], { input: JSON.stringify({ release: 9 }) });
    await expect.poll(async () => (await fetch(`${p.base}/api/projects/STL/tasks/${r("STL-0002")}`)).ok).toBe(true);

    await input.press("Enter");
    await expect(
      page.getByTestId("editor-toast").filter({ hasText: "changed elsewhere" }).first(),
    ).toBeVisible({ timeout: 4000 });
    await expect(input).toHaveValue("Renamed in the SPA"); // still editing
    expect((await served(r("STL-0002"))).title).toBe("Title target");

    await input.press("Enter");
    await expect(input).toHaveCount(0, { timeout: 4000 });
    await expect(page.getByTestId("detail-title")).toContainText("Renamed in the SPA");
    await expect.poll(async () => (await served(r("STL-0002"))).title).toBe("Renamed in the SPA");
    expect(cliRaw(["--json", "task", r("STL-0002")])).toContain('"title":"Renamed in the SPA"');
  });

  test("the assignee shows on the card and in the sidebar", async ({ page }) => {
    await page.goto(`${p.base}/STL`);
    const card = page.locator(r('[data-id="STL-0003"]'));
    await expect(card.getByTestId("card-assignee")).toHaveText("agent-e2e");
    await expect(page.locator(r('[data-id="STL-0001"] [data-testid="card-assignee"]'))).toHaveCount(0);
    await page.goto(r(`${p.base}/STL/t/STL-0003`));
    await expect(page.getByTestId("meta-assignee")).toContainText("agent-e2e");
  });

  // --- a kept draft that comes back (TCK-cjwn) ---

  const DOCS = ["desc", "spec", "report"] as const;

  /** The ticket's page on `doc`, its text read. */
  async function open(page: Page, label: string, doc: string): Promise<void> {
    await page.goto(r(`${p.base}/STL/t/${label}?tab=${doc}`));
    await expect(page.getByTestId(`tab-${doc}`)).toHaveClass(/active/);
  }
  async function typeDraft(page: Page, label: string, doc: string, text: string): Promise<void> {
    await open(page, label, doc);
    await page.getByTestId("editor-edit").click();
    await page.getByTestId("editor-source").fill(text);
  }
  /** Gone, without a question that could be answered with Stay. */
  async function leave(page: Page): Promise<void> {
    page.once("dialog", (dialog) => void dialog.accept());
    await page.goto("about:blank");
  }
  async function revision(label: string): Promise<string> {
    const response = await fetch(`${p.base}/api/projects/STL/tasks/${r(label)}`);
    return ((await response.json()) as { data: { ticket: { revision: string } } }).data.ticket.revision;
  }
  const text = (label: string, doc: string): string => cliRaw(["task", r(label), doc, "get"]);
  const notice = (page: Page) => page.getByTestId("external-change");
  async function saves(page: Page, doc: string): Promise<void> {
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-toast").first()).toHaveText(new RegExp(`^${doc}: `));
  }

  for (const doc of DOCS) {
    test(`a ${doc} draft from before the text changed is stale when it comes back`, async ({ page }) => {
      cli(["task", r("STL-0004"), doc, "set"], { input: "Theirs, one.\n" });
      await typeDraft(page, "STL-0004", doc, "Mine.\n");
      await leave(page);
      cli(["task", r("STL-0004"), doc, "set"], { input: "Theirs, two.\n" });

      await open(page, "STL-0004", doc);
      await expect(page.getByTestId("editor-source")).toHaveValue("Mine.\n");
      await expect(notice(page)).toBeVisible();
      await expect(page.getByTestId(`tab-${doc}`).locator(".mark.stale")).toBeVisible();
      expect(text("STL-0004", doc)).toBe("Theirs, two.\n");
      await shot(page, `stale-${doc}`);

      // It was not saved over: typing on and opening it again changes nothing.
      await page.getByTestId("editor-source").fill("Mine, more.\n");
      await leave(page);
      await open(page, "STL-0004", doc);
      await expect(page.getByTestId("editor-source")).toHaveValue("Mine, more.\n");
      await expect(notice(page)).toBeVisible();
      await saves(page, doc);
      await expect(notice(page)).toHaveCount(0);
      expect(text("STL-0004", doc)).toBe("Mine, more.\n");
    });
  }

  test("what is not the text does not make its draft stale; it saves in one go", async ({ page }) => {
    for (const doc of DOCS) cli(["task", r("STL-0005"), doc, "set"], { input: `The ${doc}.\n` });
    await typeDraft(page, "STL-0005", "desc", "Mine.\n");
    await leave(page);
    const before = await revision("STL-0005");
    cli(["task", r("STL-0005"), "move", "doing"]);
    cli(["task", r("STL-0005"), "update"], { input: JSON.stringify({ title: "Renamed", release: 4 }) });
    cli(["task", r("STL-0005"), "claim"], { env: { TICKET_ACTOR: "agent-e2e" } });
    cli(["task", r("STL-0005"), "spec", "set"], { input: "Another spec.\n" });
    cli(["task", r("STL-0005"), "report", "set"], { input: "Another report.\n" });
    expect(await revision("STL-0005")).not.toBe(before);

    await open(page, "STL-0005", "desc");
    await expect(page.getByTestId("editor-source")).toHaveValue("Mine.\n");
    await expect(page.getByTestId("detail-title")).toContainText("Renamed");
    await expect(page.getByTestId("editor-save")).toBeEnabled();
    await expect(notice(page)).toHaveCount(0);
    await saves(page, "desc");
    expect(text("STL-0005", "desc")).toBe("Mine.\n");
  });

  test("a draft from before drafts knew their text is stale", async ({ page }) => {
    await open(page, "STL-0005", "spec");
    await expect(page.getByTestId("editor-read")).toContainText("Another spec.");
    await page.evaluate(
      (key) => localStorage.setItem(key, "Of unknown age.\n"),
      r("ticket.spa.draft.STL-0005.spec"),
    );
    await open(page, "STL-0005", "spec");
    await expect(page.getByTestId("editor-source")).toHaveValue("Of unknown age.\n");
    await expect(notice(page)).toBeVisible();
    await page.getByTestId("editor-reload").click();
    await expect(page.getByTestId("editor-source")).toHaveValue("Another spec.\n");
    await expect(notice(page)).toHaveCount(0);
  });

  test("nothing is saved before the text is there that it would replace", async ({ page }) => {
    cli(["task", r("STL-0006"), "desc", "set"], { input: "Theirs, one.\n" });
    await typeDraft(page, "STL-0006", "desc", "Mine.\n");
    await leave(page);
    cli(["task", r("STL-0006"), "desc", "set"], { input: "Theirs, two.\n" });
    let arrive = (): void => {};
    const held = new Promise<void>((resolve) => (arrive = resolve));
    await page.route(`**/tasks/${r("STL-0006")}/desc`, async (route) => {
      if (route.request().method() === "GET") await held;
      await route.continue();
    });
    await open(page, "STL-0006", "desc");
    const source = page.getByTestId("editor-source");
    await expect(source).toHaveValue("Mine.\n");
    await expect(page.getByTestId("editor-save")).toBeDisabled();
    await page.keyboard.press("ControlOrMeta+s");
    await source.fill("Mine, early.\n");
    arrive();
    await expect(notice(page)).toBeVisible();
    await expect(source).toHaveValue("Mine, early.\n");
    expect(text("STL-0006", "desc")).toBe("Theirs, two.\n");
    await saves(page, "desc");
    expect(text("STL-0006", "desc")).toBe("Mine, early.\n");
  });

  test("what is typed while a save is under way stays, unsaved", async ({ page }) => {
    cli(["task", r("STL-0006"), "desc", "set"], { input: "Before.\n" });
    let arrive = (): void => {};
    const held = new Promise<void>((resolve) => (arrive = resolve));
    await page.route(`**/tasks/${r("STL-0006")}/desc`, async (route) => {
      if (route.request().method() === "PUT") await held;
      await route.continue();
    });
    await typeDraft(page, "STL-0006", "desc", "Sent.\n");
    await page.getByTestId("editor-save").click();
    const source = page.getByTestId("editor-source");
    await source.fill("Sent.\n\nAnd more.\n");
    arrive();
    await expect(page.getByTestId("editor-toast").first()).toHaveText(/^desc: /);
    expect(text("STL-0006", "desc")).toBe("Sent.\n");
    await expect(source).toHaveValue("Sent.\n\nAnd more.\n");
    await expect(page.getByTestId("editor-save")).toBeEnabled();
    await expect(notice(page)).toHaveCount(0);
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-read")).toContainText("And more.");
    expect(text("STL-0006", "desc")).toBe("Sent.\n\nAnd more.\n");
  });

  test("Reload sources keeps the draft when the text cannot be read", async ({ page }) => {
    cli(["task", r("STL-0006"), "desc", "set"], { input: "Before.\n" });
    await typeDraft(page, "STL-0006", "desc", "Mine.\n");
    await page.route(`**/tasks/${r("STL-0006")}/desc`, (route) =>
      route.request().method() === "GET" ? route.abort() : route.continue(),
    );
    cli(["task", r("STL-0006"), "desc", "set"], { input: "Theirs.\n" });
    await expect(notice(page)).toBeVisible();
    const source = page.getByTestId("editor-source");
    await page.getByTestId("editor-reload").click();
    await expect(source).toHaveValue("Mine.\n");
    await expect(page.getByTestId("editor-toast").first()).toHaveText("the text cannot be read — draft kept");
    await expect(notice(page)).toBeVisible();
    await page.unroute(`**/tasks/${r("STL-0006")}/desc`);
    await page.getByTestId("editor-reload").click();
    await expect(source).toHaveValue("Theirs.\n");
  });
});
