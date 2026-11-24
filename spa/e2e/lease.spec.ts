// Claim leases e2e (TCK-6whs) — a claim, a heartbeat and a reclaim made by
// the CLI show on an open board and detail page, and a lease ages into an
// expired one while the page stays open.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("claim leases (spawned server, hermetic temp project)", () => {
  const alice = { env: { TICKET_ACTOR: "agent:auth for Ada" } };
  const bob = { env: { TICKET_ACTOR: "agent:a-rather-long-agent-name-here for Ada" } };

  const p = useProject("LSE", () => {
    cli(["task", "new", "Leased work", "--status", "todo"]); // LSE-0001
    cli(["task", "new", "Contested work", "--status", "todo"]); // LSE-0002
    cli(["task", r("LSE-0002"), "claim", "--ttl", "1s"], alice);
  });
  const { cli, r } = p;
  const clock = /^\d\d:\d\d$/;

  test("a claim, its heartbeat and its age show on an open board", async ({ page }) => {
    await page.clock.install();
    await page.goto(`${p.base}/LSE`);
    const card = page.locator(r('[data-id="LSE-0001"]'));
    await expect(card).toBeVisible();
    cli(["task", r("LSE-0001"), "claim", "--ttl", "2h"], alice);
    await expect(card.getByTestId("card-assignee")).toHaveText("agent · auth");
    await expect(card.getByTestId("card-hold")).toHaveText(/^since \d\d:\d\d$/);
    const until = async (): Promise<string> => (await card.getByTestId("card-until").textContent()) ?? "";
    const first = await until();
    expect(first.replace("until ", "")).toMatch(clock);
    // A heartbeat moves the end and nothing else of the ticket.
    cli(["task", r("LSE-0001"), "heartbeat", "--ttl", "5h"], alice);
    await expect.poll(until).not.toBe(first);
    // Nobody writes anything; the claim runs out on screen.
    await page.clock.fastForward("07:00:00");
    await expect(card.getByTestId("card-hold")).toHaveText(/^expired [12]h ago$/);
    await expect(card.getByTestId("card-until")).toHaveCount(0);
  });

  test("an expired claim shows on the detail page until it is reclaimed", async ({ page }) => {
    const shown = JSON.parse(cli(["task", r("LSE-0002")], { json: true }));
    const ends = Date.parse(shown.data.ticket.lease.expires_at);
    await expect.poll(() => Date.now() > ends).toBe(true);
    await page.goto(r(`${p.base}/LSE/t/LSE-0002`));
    await expect(page.getByTestId("meta-hold")).toContainText("lease expired");
    cli(["task", r("LSE-0002"), "reclaim", "--ttl", "4h"], bob);
    await expect(page.getByTestId("meta-assignee")).toContainText("a-rather-long-agent-name-here");
    await expect(page.getByTestId("meta-hold")).toHaveText(/^since \d\d:\d\d · lease until \d\d:\d\d$/);
  });

  for (const [what, size] of [
    ["desktop", { width: 1280, height: 800 }],
    ["phone", { width: 390, height: 800 }],
  ] as const) {
    test(`a long name yields to the time on the card (${what})`, async ({ page }) => {
      await page.setViewportSize(size);
      await page.goto(`${p.base}/LSE`);
      const card = page.locator(r('[data-id="LSE-0002"]'));
      await card.scrollIntoViewIfNeeded();
      const badge = card.locator(".badge.assignee");
      const [cardBox, badgeBox, holdBox] = await Promise.all([
        card.boundingBox(),
        badge.boundingBox(),
        card.getByTestId("card-hold").boundingBox(),
      ]);
      expect(badgeBox!.x + badgeBox!.width).toBeLessThanOrEqual(cardBox!.x + cardBox!.width);
      expect(holdBox!.x + holdBox!.width).toBeLessThanOrEqual(badgeBox!.x + badgeBox!.width);
      expect(badgeBox!.height).toBeLessThan(28); // one line
    });
  }
});
