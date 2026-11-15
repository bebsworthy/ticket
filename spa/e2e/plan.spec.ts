// Plan view e2e (TCK-0138) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the stale.spec.ts shape): a plan written
// on the CLI renders as waves of stream columns, the nav tab reaches it,
// and a CLI write (a status move, a stream claim) reaches the open view
// through SSE without a reload.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("plan view (spawned server, hermetic temp project)", () => {
  const p = useProject("PLN", () => {
    for (const title of ["Schema", "Store", "Api", "Spa", "Docs", "Left out"]) {
      cli(["task", "new", title, "--status", "todo"]);
    }
    cli(["plan", "set"], {
      input: "## A\n- PLN-0001\n- PLN-0002\n## B after A\n- PLN-0003\n## C after A\n- PLN-0004\n## D after B, C\n- PLN-0005\n",
    });
  });
  const { cli, r } = p;

  test("the nav tab opens the plan: waves, ordered cards, unplanned side list", async ({ page }) => {
    await page.goto(`${p.base}/PLN`);
    await page.getByTestId("nav-plan").click();
    await expect(page).toHaveURL(`${p.base}/PLN/plan`);
    await expect(page.getByTestId("nav-plan")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("plan-wave")).toHaveCount(3);
    const second = page.getByTestId("plan-wave").nth(1);
    await expect(second.getByTestId("plan-stream")).toHaveCount(2);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Ready");
    await expect(a.getByTestId("plan-card")).toHaveCount(2);
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("data-id", r("PLN-0001"));
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("aria-current", "step");
    const d = page.locator('[data-testid="plan-stream"][data-stream="D"]');
    await expect(d.getByTestId("plan-stream-state")).toHaveText("Waiting on A, B, C");
    await expect(page.getByTestId("plan-unplanned-item")).toHaveCount(1);
    await expect(page.getByTestId("plan-unplanned")).toContainText("Left out");
    // A card is a link to the ticket.
    await a.getByTestId("plan-card").first().click();
    await expect(page).toHaveURL(r(`${p.base}/PLN/t/PLN-0001`));
  });

  test("CLI writes reach the open view live (status move, stream claim)", async ({ page }) => {
    await page.goto(`${p.base}/PLN/plan`);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("0/2 done");
    cli(["task", r("PLN-0001"), "move", "done"]);
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("1/2 done", { timeout: 5000 });
    await expect(a.getByTestId("plan-card").nth(1)).toHaveAttribute("aria-current", "step");
    cli(["plan", "claim", "A"], { env: { TICKET_ACTOR: "agent-e2e" } });
    await expect(a.getByTestId("plan-stream-claim")).toContainText("agent-e2e", { timeout: 5000 });
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Active");
    cli(["plan", "clear"]);
    await expect(page.getByTestId("plan-empty")).toBeVisible({ timeout: 5000 });
  });
});
