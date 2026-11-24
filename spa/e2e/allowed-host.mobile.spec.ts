// A phone through a tunnel (TCK-vrm8): the UI under a host name listed in
// `~/.config/ticket/serve.toml`, over plain http, at phone size (the mobile
// project). Such a page is not a secure context, unlike every other spec's
// `http://127.0.0.1`: no `navigator.clipboard`. Chromium resolves the names
// to loopback itself; nothing leaves the machine.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { nextFrames, useProject } from "./fixture.ts";
import { card, column } from "./helpers.ts";

const NAME = "my-mac.example.ts.net";

test.use({ launchOptions: { args: ["--host-resolver-rules=MAP *.example.ts.net 127.0.0.1"] } });
test.describe.configure({ mode: "serial" });

test.describe("a listed host name over plain http", () => {
  const p = useProject("PHN", (p) => {
    const dir = join(p.world, "home", ".config", "ticket");
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "serve.toml"), `allowed_hosts = ["${NAME}"]\n`);
    cli(["task", "new", "Phone fixture one", "--status", "todo"]); // PHN-0001
  });
  const { cli, ids } = p;
  const base = (name = NAME): string => p.base.replace("127.0.0.1", name);

  /** What a paste gives, on a page of its own. */
  async function pasted(page: Page): Promise<string> {
    const scratch = await page.context().newPage();
    await scratch.setContent("<textarea></textarea>");
    const field = scratch.locator("textarea");
    await field.focus();
    await scratch.keyboard.press("ControlOrMeta+v");
    const text = await field.inputValue();
    await scratch.close();
    return text;
  }

  test("the board loads, follows the CLI live, and takes a write", async ({ page }) => {
    const id = ids.id("PHN-0001");
    await page.goto(`${base()}/PHN`);
    await expect(card(page, id)).toBeVisible();
    expect(await page.evaluate(() => [location.hostname, isSecureContext, "clipboard" in navigator])).toEqual([
      NAME,
      false,
      false,
    ]);

    cli(["task", "new", "From the CLI", "--status", "todo"]); // PHN-0002
    await expect(card(page, ids.id("PHN-0002"))).toContainText("From the CLI");

    const kebab = card(page, id).getByTestId("card-menu-button");
    await kebab.scrollIntoViewIfNeeded();
    await nextFrames(page); // the scroll's events fire before the open
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="doing"]').click();
    await expect(card(column(page, "doing"), id)).toBeVisible();
    expect(cli(["task", "PHN-0001"])).toContain("[DOING]");
  });

  test("every copy action reaches the clipboard", async ({ page }) => {
    const id = ids.id("PHN-0001");
    await page.goto(`${base()}/PHN`);
    const kebab = card(page, id).getByTestId("card-menu-button");
    await kebab.scrollIntoViewIfNeeded();
    await nextFrames(page); // the scroll's events fire before the open
    await kebab.click();
    await page.getByTestId("card-menu-copy").click();
    await expect(page.locator(".toast").last()).toContainText(`copied ${id}`);
    expect(await pasted(page)).toBe(id);

    // The brief: fetched first, and several lines.
    await kebab.click();
    await page.getByTestId("card-menu-brief").click();
    await expect(page.locator(".toast").last()).toContainText(`copied the ${id} brief`);
    const brief = await (await fetch(`${p.base}/api/projects/PHN/tasks/${id}/brief`)).json();
    expect(await pasted(page)).toBe(brief.data.brief);

    await page.goto(`${base()}/PHN/t/${id}`);
    await page.getByTestId("copy-id").click();
    await expect(page.locator(".toast").last()).toContainText(`copied ${id} — Phone fixture one`);
    expect(await pasted(page)).toBe(`${id} — Phone fixture one`);

    // From the palette, a dialog with its own focus trap. No toast there.
    await page.getByTestId("nav-menu").click();
    await page.getByTestId("nav-palette").click();
    await page.getByTestId("palette-input").fill("copy link");
    await page.getByText("Copy link to this ticket").click();
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
    expect(await pasted(page)).toBe(`${base()}/PHN/t/${id}`);
  });

  test("another name of the same machine is refused", async ({ page }) => {
    const reply = await page.goto(`${base("other.example.ts.net")}/PHN`);
    expect(reply?.status()).toBe(403);
    expect(await reply?.text()).toContain("serve.toml");
  });
});
