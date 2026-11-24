// Ticket references e2e (TCK-ag4w) — a hermetic project (`useProject`):
// the chips of a description, what copy and commenting across one give,
// the page and the drawer, the link menu by mouse, keyboard and touch.
//
// TICKET_SHOTS=<dir> also writes screenshots (light, dark, phone).

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

const shots = process.env.TICKET_SHOTS;
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("ticket references (spawned server, hermetic temp project)", () => {
  let doc = "";
  const p = useProject("REF", () => {
    cli(["task", "new", "Host ticket", "--status", "todo"]); // REF-0001
    cli(["task", "new", "Cache eviction rewrite", "--status", "doing"]); // REF-0002
    cli(["task", "new", "Retry budget", "--status", "done"]); // REF-0003
    cli(["task", "new", "Dropped idea", "--status", "idea"]); // REF-0004
    cli(["task", "new", "Other host", "--status", "todo"]); // REF-0005
    doc = [
      `# Beside ${r("REF-0002")}`,
      "",
      `The queue waits on ${r("REF-0002")} and then uses ${r("REF-0003")}, unlike ${r("REF-0004")}.`,
      "",
      `- this one is ${r("REF-0001")}, unknown is REF-zzzz`,
      `- code \`${r("REF-0002")}\`, a file docs/${r("REF-0002")}.md, a link [${r("REF-0003")}](https://example.invalid/)`,
      "",
      "> quoted text that mentions " + r("REF-0003") + " at its end",
      "",
      "| ticket | why |",
      "| --- | --- |",
      `| ${r("REF-0002")}/${r("REF-0003")} | both |`,
      "",
    ].join("\n");
    cli(["task", r("REF-0001"), "desc", "set"], { input: doc });
    cli(["task", r("REF-0002"), "desc", "set"], { input: `Back to ${r("REF-0001")} and on to ${r("REF-0003")}.\n` });
    cli(["task", r("REF-0005"), "desc", "set"], { input: `Only ${r("REF-0002")} here.\n` });
    cli(["task", r("REF-0004"), "delete"]);
    cli(["task", r("REF-0001"), "question", "add"], {
      input: JSON.stringify({
        question: `Go with ${r("REF-0002")}?`,
        context: `It is like ${r("REF-0003")}.`,
        suggestions: [{ text: `Yes, as in ${r("REF-0003")}`, detail: "now" }, { text: "No", detail: "later" }],
      }),
    });
  });
  const { cli, r } = p;

  const chip = (root: Page | Locator, label: string): Locator => root.locator(`.tref[data-ref="${r(label)}"]`);
  async function openHost(page: Page, label = "REF-0001"): Promise<Locator> {
    await page.goto(`${p.base}/REF/t/${r(label)}`);
    const host = page.locator(".cdoc-host");
    await expect(chip(host, "REF-0002").first()).toBeVisible();
    return host;
  }

  test("chips where ids name tickets, with status and title; one request for a text", async ({ page }) => {
    const asked: string[] = [];
    page.on("request", (request) => {
      if (request.url().includes("/refs?")) asked.push(request.url());
    });
    const host = await openHost(page);
    await expect(host.locator(".tref")).toHaveText(
      ["REF-0002", "REF-0002", "REF-0003", "REF-0004", "REF-0003", "REF-0002", "REF-0003"].map(r),
    );
    await expect(host.locator(`.tref[data-ref="${r("REF-0001")}"]`)).toHaveCount(0);
    // The banner's question may land before the description: its ids then
    // go first. The description's go together.
    const ids = asked.map((url) => new URL(url).searchParams.getAll("id"));
    expect(ids.filter((list) => list.includes("REF-zzzz"))).toHaveLength(1);
    expect(ids.at(-1)).toEqual([...["REF-0001", "REF-0002", "REF-0003", "REF-0004"].map(r), "REF-zzzz"].sort());
    const link = chip(host, "REF-0002").first().locator("a");
    await expect(link).toHaveAttribute("title", `${r("REF-0002")} · Cache eviction rewrite — doing`);
    await expect(link).toHaveAccessibleName(`${r("REF-0002")}: Cache eviction rewrite (doing)`);
    const dead = chip(host, "REF-0004");
    await expect(dead.locator("a")).toHaveCSS("text-decoration-line", "line-through");
    await expect(dead.locator("button")).toHaveCount(0);
    await shot(page, "light");
    await page.emulateMedia({ colorScheme: "dark" });
    await page.evaluate(() => document.documentElement.setAttribute("data-theme", "dark"));
    await shot(page, "dark");
  });

  test("a title and a status change elsewhere reach the chip", async ({ page }) => {
    const host = await openHost(page, "REF-0005");
    cli(["task", r("REF-0002"), "move", "backlog"]);
    const link = chip(host, "REF-0002").locator("a");
    await expect(link).toHaveAttribute("title", /— backlog$/);
    cli(["task", r("REF-0002"), "move", "doing"]);
    await expect(link).toHaveAttribute("title", /— doing$/);
  });

  test("copied text is the text; a comment dragged across an id anchors to the source", async ({ page }) => {
    const host = await openHost(page);
    const line = `The queue waits on ${r("REF-0002")} and then uses ${r("REF-0003")}, unlike ${r("REF-0004")}.`;
    const paragraph = host.locator("p", { hasText: "The queue waits" });
    const copied = await paragraph.evaluate((el) => {
      const selection = document.getSelection()!;
      selection.selectAllChildren(el);
      return selection.toString();
    });
    expect(copied.trim()).toBe(line);
    await page.evaluate(() => document.getSelection()!.removeAllRanges());

    // A real drag from "waits" to "uses", over the first chip, that ends on
    // nothing clickable; then one that ends inside the chip's link.
    const at = (text: string, edge: "start" | "end"): Promise<{ x: number; y: number }> =>
      paragraph.evaluate(
        (el, [text, edge]) => {
          const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
          for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
            const i = node.data.indexOf(text!);
            if (i < 0) continue;
            const range = document.createRange();
            range.setStart(node, i);
            range.setEnd(node, i + text!.length);
            const box = range.getBoundingClientRect();
            return { x: edge === "start" ? box.left + 1 : box.right - 1, y: box.top + box.height / 2 };
          }
          throw new Error(`not rendered: ${text}`);
        },
        [text, edge] as const,
      );
    const drag = async (from: { x: number; y: number }, to: { x: number; y: number }): Promise<void> => {
      await page.mouse.move(from.x, from.y);
      await page.mouse.down();
      await page.mouse.move((from.x + to.x) / 2, from.y, { steps: 4 });
      await page.mouse.move(to.x, to.y, { steps: 4 });
      await page.mouse.up();
    };
    await drag(await at("waits", "start"), await at(r("REF-0002"), "end"));
    await expect(page.getByTestId("comment-action")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(`/REF/t/${r("REF-0001")}`);
    await page.mouse.click(5, 400);
    await drag(await at("waits", "start"), await at("then", "end"));
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill(`Why not ${r("REF-0003")}?`);
    await page.getByTestId("comment-composer-save").click();
    const span = `waits on ${r("REF-0002")} and then`;
    await expect(host.locator("mark")).toHaveCount(3);
    const response = await fetch(`${p.base}/api/projects/REF/tasks/${r("REF-0001")}`);
    const stored = ((await response.json()) as { data: { comments: { src_text: string; drifted: boolean }[] } }).data.comments;
    expect(stored.map((row) => [row.src_text, row.drifted])).toEqual([[span, false]]);
    // The chip still works under the mark; the mark's own words open the
    // thread, whose text has chips too.
    await expect(chip(paragraph, "REF-0002").locator("a mark")).toHaveText(r("REF-0002"));
    await host.locator("mark", { hasText: "waits on" }).click();
    const thread = page.getByTestId("comment-thread");
    await expect(chip(thread, "REF-0003")).toBeVisible();
    await shot(page, "comment-across");
    await page.getByTestId("thread-dismiss").click();
    await chip(paragraph, "REF-0002").locator("a").click();
    await expect(page).toHaveURL(new RegExp(`/REF/t/${r("REF-0002")}$`));
  });

  test("on the page a chip goes to the ticket; in the drawer it swaps it", async ({ page }) => {
    await openHost(page);
    await chip(page.locator(".cdoc-host"), "REF-0003").first().locator("a").click();
    await expect(page).toHaveURL(new RegExp(`/REF/t/${r("REF-0003")}$`));
    await page.goBack();
    await expect(chip(page.locator(".cdoc-host"), "REF-0002").first()).toBeVisible();

    await page.goto(`${p.base}/REF?peek=${r("REF-0001")}`);
    const peek = page.getByTestId("peek");
    await chip(peek.locator(".cdoc-host"), "REF-0002").first().locator("a").click();
    await expect.poll(() => new URL(page.url()).searchParams.get("peek")).toBe(r("REF-0002"));
    expect(new URL(page.url()).pathname).toBe("/REF/board");
    // This ticket's own text: it names the first one, and never itself.
    await expect(chip(peek.locator(".cdoc-host"), "REF-0001")).toBeVisible();
    await shot(page, "peek");
  });

  test("the menu links by kind; what is linked is ticked; a cycle says so", async ({ page }) => {
    const host = await openHost(page, "REF-0005");
    await chip(host, "REF-0002").locator("button").click();
    const menu = page.getByTestId("ref-menu");
    await expect(menu).toContainText("Cache eviction rewrite");
    await expect(menu).toContainText(`Link ${r("REF-0005")} as`);
    await shot(page, "menu");
    await page.getByTestId("ref-menu-blocks").click();
    await expect(page.getByTestId("ref-menu-blocks")).toHaveAttribute("aria-checked", "true");
    await expect(page.getByTestId("relations-panel")).toContainText("Cache eviction rewrite");
    await page.getByTestId("ref-menu-blocked-by").click();
    await expect(page.getByTestId("ref-menu-note")).toContainText("blocks cycle detected");
    await shot(page, "menu-cycle");
    await page.emulateMedia({ colorScheme: "dark" });
    await page.evaluate(() => document.documentElement.setAttribute("data-theme", "dark"));
    await shot(page, "menu-dark");
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
    expect(cli(["task", r("REF-0005"), "links"])).toContain(r("REF-0002"));
    // Opened again, it knows.
    await chip(host, "REF-0002").locator("button").click();
    await expect(page.getByTestId("ref-menu-blocks")).toHaveAttribute("aria-checked", "true");
    await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "false");
    await page.mouse.click(5, 500);
    await expect(menu).toHaveCount(0);
    cli(["task", r("REF-0005"), "link", "remove", "blocks", r("REF-0002")]);
    cli(["task", r("REF-0005"), "link", "remove", "blocked-by", r("REF-0002")]);
  });

  test("keyboard: the chip, its menu, the arrows, Escape and the focus back; the peek stays", async ({ page }) => {
    await page.goto(`${p.base}/REF?peek=${r("REF-0005")}`);
    const peek = page.getByTestId("peek");
    const own = chip(peek.locator(".cdoc-host"), "REF-0002");
    await own.locator("a").focus();
    await page.keyboard.press("Tab");
    await expect(own.locator("button")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ref-menu-related")).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(page.getByTestId("ref-menu-parent")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ref-menu-parent")).toHaveAttribute("aria-checked", "true");
    await expect(page.getByTestId("ref-menu-parent")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("ref-menu")).toHaveCount(0);
    await expect(peek).toBeVisible();
    await expect(own.locator("button")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(peek).toHaveCount(0);
    cli(["task", r("REF-0005"), "link", "remove", "parent", r("REF-0002")]);
  });

  test("questions: the inbox panel and the question page link, by menu too", async ({ page }) => {
    await page.goto(`${p.base}/REF/q`);
    const question = page.getByTestId("inbox-panel").getByTestId("q-question");
    await chip(question, "REF-0002").locator("a").click();
    await expect.poll(() => new URL(page.url()).searchParams.get("peek")).toBe(r("REF-0002"));
    await page.keyboard.press("Escape");
    await chip(question, "REF-0002").locator("button").click();
    await page.getByTestId("ref-menu-related").click();
    await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");
    expect(cli(["task", r("REF-0001"), "links"])).toContain(r("REF-0002"));
    cli(["task", r("REF-0001"), "link", "remove", "related", r("REF-0002")]);
    // A row is one button: its ids stay text.
    await expect(page.getByTestId("inbox-row").locator(".tref")).toHaveCount(0);
    // Every project's inbox: no project in the URL, the question's own is asked.
    await page.goto(`${p.base}/q`);
    const everywhere = page.getByTestId("inbox-panel").getByTestId("q-question");
    await chip(everywhere, "REF-0002").locator("button").click();
    await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "false");
    await page.getByTestId("ref-menu-related").click();
    await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "true");
    cli(["task", r("REF-0001"), "link", "remove", "related", r("REF-0002")]);
  });

  test.describe("phone", () => {
    test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

    test("a tap opens, the button opens a sheet, nothing scrolls sideways", async ({ page }) => {
      const host = await openHost(page);
      await shot(page, "phone");
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
      // The chip keeps the line's height.
      const height = (el: Element): number => el.getBoundingClientRect().height;
      const quote = await host.locator("blockquote p").evaluate(height);
      const plain = await host.locator("li").first().evaluate(height);
      expect(quote).toBeLessThanOrEqual(2 * plain + 4); // two lines, one with a chip
      const more = chip(host, "REF-0003").first().locator("button");
      await more.tap();
      const menu = page.getByTestId("ref-menu");
      await expect(menu).toHaveAttribute("data-sheet", "true");
      await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "false");
      await shot(page, "phone-sheet");
      await page.getByTestId("ref-menu-related").tap();
      await expect(page.getByTestId("ref-menu-related")).toHaveAttribute("aria-checked", "true");
      await page.touchscreen.tap(195, 80);
      await expect(menu).toHaveCount(0);
      expect(new URL(page.url()).pathname).toBe(`/REF/t/${r("REF-0001")}`);
      await chip(host, "REF-0002").first().locator("a").tap();
      await expect(page).toHaveURL(new RegExp(`/REF/t/${r("REF-0002")}$`));
    });
  });
});
