// Drag and drop in the list (TCK-veh6), with real hit testing: a row sorts
// inside its section and changes status across sections, folded, empty,
// closed and theme-grouped ones included; the list scrolls near its edges; a
// drag opens nothing. Every slot of the rules: tests/listDrag.test.ts.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { settle, trackWrites, useProject } from "./fixture.ts";
import { card, column } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await page.screenshot({ path: join(shots, `${name}-${scheme}.png`) });
  }
  await page.emulateMedia({ colorScheme: null });
}

test.describe("list drag (spawned server, hermetic temp project)", () => {
  const p = useProject("LDR", () => {
    cli(["task", "new", "Alpha", "--status", "todo", "--theme", "web-ui"]); // LDR-0001
    cli(["task", "new", "Bravo", "--status", "todo", "--theme", "cli"]); // LDR-0002
    cli(["task", "new", "Charlie", "--status", "todo", "--theme", "web-ui"]); // LDR-0003
    cli(["task", "new", "Delta", "--status", "todo", "--theme", "cli"]); // LDR-0004
    cli(["task", "new", "Echo", "--status", "doing", "--theme", "web-ui"]); // LDR-0005
    cli(["task", "new", "Foxtrot", "--status", "doing", "--theme", "web-ui"]); // LDR-0006
    cli(["task", "new", "Golf", "--status", "done"]); // LDR-0007
  });
  const { cli, r } = p;
  const TODO = ["LDR-0001", "LDR-0002", "LDR-0003", "LDR-0004"];
  const DOING = ["LDR-0005", "LDR-0006"];

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    // Every test starts from the seed's columns.
    for (const [status, ids] of Object.entries({ todo: TODO, doing: DOING, done: ["LDR-0007"] })) {
      for (const id of ids) cli(["task", id, "move", status]);
      if (status !== "done") cli(["order", status, "set"], { input: ids.join("\n") });
    }
  });
  test.afterEach(() => expect(errors).toEqual([]));

  const row = (page: Page, label: string): Locator => card(page.getByTestId("board-list"), r(label));
  const section = (page: Page, status: string): Locator =>
    page.getByTestId("list-group").and(page.locator(`[data-status="${status}"]`));
  const head = (page: Page, status: string): Locator => section(page, status).locator(".lhead");
  const ghost = (page: Page): Locator => page.locator("[data-drag-ghost]");
  const lines = (page: Page): Locator => page.locator(".drop-before, .drop-after");

  /** The ids of `status`, top to bottom, as the CLI tells them. */
  function order(status: string): string[] {
    const { data } = JSON.parse(cli(["order", status, "get"], { json: true })) as { data: { rows: { id: string }[] } };
    return data.rows.map((entry) => entry.id);
  }
  function ticket(label: string): { status: string; theme: string | null; closed_at: string | null } {
    return (
      JSON.parse(cli(["task", label], { json: true })) as {
        data: { ticket: { status: string; theme: string | null; closed_at: string | null } };
      }
    ).data.ticket;
  }
  const real = (labels: string[]): string[] => labels.map(r);
  const shown = (within: Locator): Promise<(string | null)[]> =>
    within.getByTestId("ticket-card").evaluateAll((cards) => cards.map((el) => el.getAttribute("data-id")));

  async function open(page: Page, query = ""): Promise<void> {
    await page.goto(`${p.base}/LDR/list${query}`);
    await expect(row(page, "LDR-0001")).toBeVisible();
    await settle(page);
  }

  /** Where `half` of `target` is. */
  async function spot(target: Locator, half: "top" | "middle" | "bottom"): Promise<[number, number]> {
    const box = (await target.boundingBox())!;
    const dy = half === "top" ? 4 : half === "bottom" ? box.height - 4 : box.height / 2;
    return [box.x + box.width / 2, box.y + dy];
  }

  async function pickUp(page: Page, label: string): Promise<void> {
    const [x, y] = await spot(row(page, label), "middle");
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + 8, y); // past the threshold
    await expect(ghost(page)).toHaveCount(1);
    await expect(row(page, label)).toHaveClass(/dragging/);
  }

  async function over(page: Page, target: Locator, half: "top" | "middle" | "bottom" = "middle"): Promise<void> {
    const [x, y] = await spot(target, half);
    await page.mouse.move(x, y, { steps: 4 });
  }

  /** Release, and wait for the write it makes. */
  async function drop(page: Page): Promise<unknown> {
    const write = page.waitForRequest((request) => request.method() === "PATCH");
    await page.mouse.up();
    const request = await write;
    expect((await request.response())?.ok()).toBe(true);
    await expect(ghost(page)).toHaveCount(0);
    return request.postDataJSON();
  }

  test("sorting inside a section survives a reload; the board and the CLI show the same order", async ({ page }) => {
    await open(page);
    await pickUp(page, "LDR-0004");
    await over(page, row(page, "LDR-0002"), "top");
    await expect(row(page, "LDR-0002")).toHaveClass(/drop-before/);
    await expect(lines(page)).toHaveCount(1);
    await expect(head(page, "todo")).toHaveClass(/drop-target/);
    // The copy is beside the pointer: it hides neither the line nor the header.
    const [, y] = await spot(row(page, "LDR-0002"), "top");
    expect((await ghost(page).boundingBox())!.y).toBeGreaterThan(y);
    await shot(page, "line");
    // The row keeps its slot: nothing moved under the pointer.
    expect(await shown(section(page, "todo"))).toEqual(real(TODO));
    expect(await drop(page)).toEqual({ position: { before: r("LDR-0002") } });

    const sorted = real(["LDR-0001", "LDR-0004", "LDR-0002", "LDR-0003"]);
    await expect.poll(() => shown(section(page, "todo"))).toEqual(sorted);
    await page.reload();
    await expect.poll(() => shown(section(page, "todo"))).toEqual(sorted);
    await page.goto(`${p.base}/LDR/board`);
    await expect.poll(() => shown(column(page, "todo"))).toEqual(sorted);
    expect(order("todo")).toEqual(sorted);
    const listed = JSON.parse(cli(["list", "--status", "todo"], { json: true })) as { data: { rows: { id: string }[] } };
    expect(listed.data.rows.map((entry) => entry.id)).toEqual(sorted);
  });

  test("a drop in its own slot writes nothing and shows no line", async ({ page }) => {
    await open(page);
    const writes = trackWrites(page);
    for (const [target, half] of [
      ["LDR-0002", "top"],
      ["LDR-0002", "bottom"],
      ["LDR-0001", "bottom"],
      ["LDR-0003", "top"],
    ] as const) {
      await pickUp(page, "LDR-0002");
      await over(page, row(page, "LDR-0004"), "bottom");
      await expect(row(page, "LDR-0004")).toHaveClass(/drop-after/);
      await over(page, row(page, target), half);
      await expect(lines(page)).toHaveCount(0);
      await expect(page.locator(".lhead.drop-target")).toHaveCount(0);
      await page.mouse.up();
      await expect(ghost(page)).toHaveCount(0);
    }
    await settle(page);
    expect(writes()).toEqual([]);
    expect(order("todo")).toEqual(real(TODO));
  });

  test("todo to doing between two rows: the status and the place, with Undo", async ({ page }) => {
    await open(page);
    await pickUp(page, "LDR-0002");
    await over(page, row(page, "LDR-0005"), "bottom");
    await expect(row(page, "LDR-0006")).toHaveClass(/drop-before/);
    await expect(head(page, "doing")).toHaveClass(/drop-target/);
    expect(await drop(page)).toMatchObject({ status: "doing", position: { before: r("LDR-0006") } });
    await expect.poll(() => shown(section(page, "doing"))).toEqual(real(["LDR-0005", "LDR-0002", "LDR-0006"]));
    expect(order("doing")).toEqual(real(["LDR-0005", "LDR-0002", "LDR-0006"]));

    const undone = page.waitForResponse((response) => response.request().method() === "PATCH");
    await page.getByTestId("board-toast").filter({ hasText: r("LDR-0002 → doing") }).getByRole("button", { name: "Undo" }).click();
    await undone;
    await expect.poll(() => shown(section(page, "todo"))).toEqual(real(["LDR-0001", "LDR-0003", "LDR-0004", "LDR-0002"]));
  });

  test("a header places at the top; the folded done header closes; an empty section takes a drop", async ({ page }) => {
    await open(page);
    await pickUp(page, "LDR-0004");
    await over(page, head(page, "doing"));
    await expect(row(page, "LDR-0005")).toHaveClass(/drop-before/);
    expect(await drop(page)).toMatchObject({ status: "doing", position: { before: r("LDR-0005") } });
    await expect.poll(() => shown(section(page, "doing"))).toEqual(real(["LDR-0004", "LDR-0005", "LDR-0006"]));

    const fold = section(page, "done").getByTestId("list-group-head");
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await pickUp(page, "LDR-0003");
    await over(page, head(page, "done"));
    await expect(head(page, "done")).toHaveClass(/drop-target/);
    await expect(lines(page)).toHaveCount(0);
    await shot(page, "closed-header");
    expect(await drop(page)).not.toHaveProperty("position");
    await expect(fold).toHaveAttribute("aria-expanded", "false"); // still folded
    await expect(fold).toContainText("2");
    expect(ticket("LDR-0003")).toMatchObject({ status: "done", closed_at: expect.any(String) });

    await pickUp(page, "LDR-0002");
    await over(page, section(page, "backlog").getByTestId("list-empty"));
    await expect(head(page, "backlog")).toHaveClass(/drop-target/);
    await shot(page, "empty-section");
    expect(await drop(page)).not.toHaveProperty("position");
    await expect(section(page, "backlog").locator(r('[data-id="LDR-0002"]'))).toBeVisible();

    // A folded open section: its header appends.
    await section(page, "doing").getByTestId("list-group-head").click();
    await pickUp(page, "LDR-0001");
    await over(page, head(page, "doing"));
    await expect(head(page, "doing")).toHaveClass(/drop-target/);
    expect(await drop(page)).not.toHaveProperty("position");
    expect(order("doing")).toEqual(real(["LDR-0004", "LDR-0005", "LDR-0006", "LDR-0001"]));
  });

  test("closed sections are not sorted: no line, and a drop in the same one writes nothing", async ({ page }) => {
    cli(["task", "LDR-0006", "move", "done"]);
    await open(page);
    await section(page, "done").getByTestId("list-group-head").click();
    await expect(row(page, "LDR-0006")).toBeVisible();
    const writes = trackWrites(page);
    await pickUp(page, "LDR-0006");
    await over(page, row(page, "LDR-0007"), "bottom");
    await expect(lines(page)).toHaveCount(0);
    await expect(page.locator(".lhead.drop-target")).toHaveCount(0);
    await page.mouse.up();
    await settle(page);
    expect(writes()).toEqual([]);

    await pickUp(page, "LDR-0005");
    await over(page, row(page, "LDR-0007"), "bottom");
    await expect(head(page, "done")).toHaveClass(/drop-target/);
    await expect(lines(page)).toHaveCount(0);
    expect(await drop(page)).not.toHaveProperty("position");
    expect(ticket("LDR-0005").status).toBe("done");

    // Out of it again, to a place.
    await pickUp(page, "LDR-0007");
    await over(page, row(page, "LDR-0003"), "top");
    await drop(page);
    expect(order("todo")).toEqual(real(["LDR-0001", "LDR-0002", "LDR-0007", "LDR-0003", "LDR-0004"]));
  });

  test("the last place under a theme filter is right after the last visible row", async ({ page }) => {
    await open(page, "?theme=web-ui");
    await expect(row(page, "LDR-0004")).toHaveCount(0); // hidden, and the column's last
    await pickUp(page, "LDR-0005");
    await over(page, row(page, "LDR-0003"), "bottom");
    await expect(row(page, "LDR-0003")).toHaveClass(/drop-after/);
    await shot(page, "last-place");
    expect(await drop(page)).toMatchObject({ status: "todo", position: { after: r("LDR-0003") } });
    await expect.poll(() => shown(section(page, "todo"))).toEqual(real(["LDR-0001", "LDR-0003", "LDR-0005"]));
    expect(order("todo")).toEqual(real(["LDR-0001", "LDR-0002", "LDR-0003", "LDR-0005", "LDR-0004"]));
  });

  test("grouped by theme: places are the own group's only, the theme never changes", async ({ page }) => {
    await open(page, "?group=theme");
    const todo = section(page, "todo");
    // cli: Bravo, Delta · web-ui: Alpha, Charlie.
    expect(await shown(todo)).toEqual(real(["LDR-0002", "LDR-0004", "LDR-0001", "LDR-0003"]));
    await pickUp(page, "LDR-0001");
    for (const target of [row(page, "LDR-0002"), row(page, "LDR-0004"), todo.locator('.lsub[data-group="cli"]')]) {
      await over(page, target);
      await expect(lines(page)).toHaveCount(0);
      await expect(page.locator(".lhead.drop-target")).toHaveCount(0);
    }
    await over(page, row(page, "LDR-0003"), "bottom");
    await expect(row(page, "LDR-0003")).toHaveClass(/drop-after/);
    await drop(page);
    expect(order("todo")).toEqual(real(["LDR-0002", "LDR-0003", "LDR-0001", "LDR-0004"]));

    // From another status: the group's last row, never the next group's
    // first; another group's row appends.
    await pickUp(page, "LDR-0005");
    await over(page, row(page, "LDR-0004"), "top");
    await expect(lines(page)).toHaveCount(0);
    await expect(head(page, "todo")).toHaveClass(/drop-target/);
    await over(page, row(page, "LDR-0003"), "top");
    await expect(row(page, "LDR-0003")).toHaveClass(/drop-before/);
    await shot(page, "grouped");
    // Its own sub-label is its group's head.
    await over(page, todo.locator('.lsub[data-group="web-ui"]'));
    await expect(row(page, "LDR-0003")).toHaveClass(/drop-before/);
    await over(page, row(page, "LDR-0002"));
    await expect(lines(page)).toHaveCount(0);
    expect(await drop(page)).not.toHaveProperty("position");
    expect(ticket("LDR-0005")).toMatchObject({ status: "todo", theme: "web-ui" });
    expect(order("todo").at(-1)).toBe(r("LDR-0005"));
    await expect.poll(() => shown(todo)).toEqual(real(["LDR-0002", "LDR-0004", "LDR-0003", "LDR-0001", "LDR-0005"]));
  });

  test("near its edge the list scrolls, and the target follows with the pointer at rest", async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 420 });
    await open(page);
    const list = page.getByTestId("board-list");
    const scrolled = (): Promise<number> => list.evaluate((el) => el.scrollTop);
    const most = await list.evaluate((el) => el.scrollHeight - el.clientHeight);
    expect(most).toBeGreaterThan(40);
    await pickUp(page, "LDR-0005");
    const box = (await list.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 12);
    await expect.poll(scrolled).toBe(most);
    await expect(head(page, "canceled")).toHaveClass(/drop-target/);
    // The wheel works too: off the edge, under the resting pointer.
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await expect(head(page, "idea").or(head(page, "backlog")).and(page.locator(".drop-target"))).toHaveCount(1);
    await page.mouse.wheel(0, -most);
    await expect.poll(scrolled).toBe(0);
    await expect(head(page, "todo")).toHaveClass(/drop-target/);
    // Up again, and the drag's end stops it.
    await page.mouse.move(box.x + box.width / 2, box.y + 12);
    await expect.poll(scrolled).toBe(0);
    await page.mouse.move(box.x + box.width / 2, box.y + box.height - 12);
    await expect.poll(scrolled).toBeGreaterThan(0);
    await page.keyboard.press("Escape");
    await expect(ghost(page)).toHaveCount(0);
    const stopped = await scrolled();
    await settle(page);
    expect(await scrolled()).toBe(stopped);
    await page.mouse.up();
  });

  test("a drag opens no peek, changes no URL and selects no text; Escape cancels it", async ({ page }) => {
    await open(page);
    const url = page.url();
    const writes = trackWrites(page);
    // Back onto its own link, and onto another row's: neither opens.
    for (const target of ["LDR-0002", "LDR-0001"]) {
      await pickUp(page, "LDR-0002");
      await over(page, row(page, "LDR-0003"), "bottom");
      await over(page, row(page, target), "bottom");
      await page.mouse.up();
      await expect(ghost(page)).toHaveCount(0);
    }
    await pickUp(page, "LDR-0002");
    await over(page, row(page, "LDR-0006"), "bottom");
    await expect(row(page, "LDR-0006")).toHaveClass(/drop-after/);
    await page.keyboard.press("Escape");
    await expect(ghost(page)).toHaveCount(0);
    await expect(lines(page)).toHaveCount(0);
    await over(page, row(page, "LDR-0002"));
    await page.mouse.up();
    await settle(page);
    expect(writes()).toEqual([]);
    expect(page.url()).toBe(url);
    await expect(page.getByTestId("peek")).toHaveCount(0);
    expect(await page.evaluate(() => String(getSelection()))).toBe("");
    // The next click is a click.
    await row(page, "LDR-0002").getByTestId("card-title").click();
    await expect(page.getByTestId("peek")).toBeVisible();
  });

  test("beside an open peek with unsaved text a drag still works, asks nothing and keeps the peek", async ({ page }) => {
    await open(page, r("?peek=LDR-0001"));
    const peek = page.getByTestId("peek");
    await expect(peek.getByTestId("copy-id")).toHaveText(r("LDR-0001"));
    await peek.getByTestId("editor-edit").click();
    await peek.getByTestId("editor-source").fill("unsaved on purpose\n");
    await expect(page.getByTestId("board")).toHaveClass(/split/);
    const url = page.url();
    await pickUp(page, "LDR-0005");
    // Over the peek: no target.
    await over(page, peek);
    await expect(page.locator(".lhead.drop-target")).toHaveCount(0);
    await over(page, row(page, "LDR-0003"), "top");
    await expect(row(page, "LDR-0003")).toHaveClass(/drop-before/);
    await shot(page, "split");
    await drop(page);
    expect(order("todo")).toEqual(real(["LDR-0001", "LDR-0002", "LDR-0005", "LDR-0003", "LDR-0004"]));
    // The peeked ticket itself.
    await pickUp(page, "LDR-0001");
    await over(page, row(page, "LDR-0002"), "bottom");
    await drop(page);
    await settle(page);
    expect(page.url()).toBe(url);
    await expect(page.getByTestId("leave-dialog")).toHaveCount(0);
    await expect(peek.getByTestId("copy-id")).toHaveText(r("LDR-0001"));
    await expect(peek.getByTestId("editor-source")).toHaveValue("unsaved on purpose\n");
    expect(order("todo")).toEqual(real(["LDR-0002", "LDR-0001", "LDR-0005", "LDR-0003", "LDR-0004"]));
  });

  test("a ticket an agent moves mid-drag is dropped from where it is by then", async ({ page }) => {
    await open(page);
    await pickUp(page, "LDR-0001");
    await over(page, row(page, "LDR-0006"), "bottom");
    await expect(row(page, "LDR-0006")).toHaveClass(/drop-after/);
    cli(["task", "LDR-0001", "move", "doing"]);
    // It is the last row there now, its own slot: the line goes.
    await expect(section(page, "doing").locator(r('[data-id="LDR-0001"]'))).toHaveClass(/dragging/);
    await expect(ghost(page)).toHaveCount(1);
    await over(page, row(page, "LDR-0006"), "bottom");
    await expect(lines(page)).toHaveCount(0);
    await over(page, row(page, "LDR-0005"), "top");
    await expect(row(page, "LDR-0005")).toHaveClass(/drop-before/);
    expect(await drop(page)).toEqual({ position: { before: r("LDR-0005") } });
    expect(order("doing")).toEqual(real(["LDR-0001", "LDR-0005", "LDR-0006"]));
    await expect(page.getByTestId("peek")).toHaveCount(0);
  });
});
