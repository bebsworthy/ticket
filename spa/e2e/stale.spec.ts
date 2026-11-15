// Stale-write e2e (TCK-0137) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the board.spec.ts shape): the SPA sends
// the revision it loaded with every write, so a CLI write in between makes
// the save a refused stale write — the toast appears, the draft is kept,
// and a second save is the explicit overwrite.
//
// Covers: the description editor (dirty pane + CLI `desc set` + save) and
// the title rename (open editor + CLI `update` + Enter), plus the
// assignee chip on the board card and in the Detail sidebar.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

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
});
