// The cross-project inbox e2e (TCK-st5d) — `/q` on a SPAWNED `ticket serve`
// started outside any project, over three HERMETIC temp projects: ALP, BET
// (whose copied ticket carries ALP's question id) and BRK, whose folder is
// gone. Answers from `/q` land in the question's own project (checked over
// the API, not the page); so does an undo, from wherever it is pressed; CLI
// writes in either project appear live without moving the selection or a
// half-typed answer; and the ways in. The unit half: tests/allQuestions.test.ts.

import { cpSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, trackWrites, useProject, type Project } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

interface Question {
  id: string;
  ticket: string;
  status: string;
  answer: { text: string } | null;
  suggestions: Array<{ text: string; approved: boolean }>;
}

/** One project's questions, read over the API. */
async function questionsOf(p: Project, code: string): Promise<Question[]> {
  const response = await fetch(`${p.base}/api/projects/${code}/questions?status=open&status=answered&status=resolved`);
  return ((await response.json()) as { data: { rows: Question[] } }).data.rows;
}

/** `status` + the approved options (1-based) + the answer, as the API has it. */
async function outcome(p: Project, code: string, qid: string): Promise<string> {
  const question = (await questionsOf(p, code)).find((row) => row.id === qid);
  if (!question) return "missing";
  const approved = question.suggestions.flatMap((s, i) => (s.approved ? [i + 1] : []));
  return [question.status, approved.join(","), question.answer?.text].filter(Boolean).join(" ");
}

const row = (page: Page, project: string, qid: string) =>
  page.locator(`[data-testid="inbox-row"][data-project="${project}"][data-qid="${qid}"]`);

async function expectCurrent(page: Page, project: string, qid: string): Promise<void> {
  await expect(row(page, project, qid)).toHaveAttribute("aria-current", "true");
  await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", qid);
}

/** The status line of a live global feed: wait for its hello's refetch. */
async function openInbox(page: Page, p: Project, path = "/q"): Promise<void> {
  const refetch = page.waitForResponse(
    (() => {
      let reads = 0; // the first load, then the one the hello asks for
      return (response: { url(): string }) => new URL(response.url()).pathname === "/api/questions" && ++reads === 2;
    })(),
  );
  await page.goto(`${p.base}${path}`);
  await refetch;
  await expect(page.getByTestId("questions-inbox")).toBeVisible();
}

test.describe("cross-project inbox (server with no boot project, three projects)", () => {
  /** The qid ALP and BET share, and the other ids. */
  const id = { shared: "", alpOwn: "", alpTicket: "", betTicket: "" };
  const betDir = () => join(p.world, "bet");

  function ask(project: "ALP" | "BET", ticket: string, question: string): string {
    const out = p.cliRaw(["task", ticket, "question", "add"], {
      input: JSON.stringify({ question, context: `About ${question}`, suggestions: [{ text: "Left" }, { text: "Right" }] }),
      ...(project === "BET" ? { cwd: betDir() } : {}),
    });
    return /\bq-[0-9a-z]+\b/.exec(out)![0];
  }

  const p = useProject("ALP", (p) => {
    mkdirSync(betDir(), { recursive: true });
    p.cli(["init", "BET", "--path", betDir()]);
    p.cli(["task", "new", "Alpha host", "--status", "doing"]); // ALP-0001
    id.alpTicket = p.r("ALP-0001");
    id.shared = ask("ALP", id.alpTicket, "Which way for both?");

    // BET adopts a copy of that ticket, its question log included: the same
    // qid in two projects, as migrated projects have.
    const tasks = join(p.dir, "docs", "tasks");
    const from = readdirSync(tasks).find((name) => name.startsWith(id.alpTicket))!;
    id.betTicket = id.alpTicket.replace("ALP-", "BET-");
    const to = join(betDir(), "docs", "tasks", `${id.betTicket}-Beta_host`);
    cpSync(join(tasks, from), to, { recursive: true });
    const ticket = readFileSync(join(to, "ticket.md"), "utf8");
    writeFileSync(
      join(to, "ticket.md"),
      ticket.replaceAll("ALP-", "BET-").replace("Alpha host", "Beta host"),
    );
    p.cliRaw(["sync"], { cwd: betDir() });

    id.alpOwn = ask("ALP", id.alpTicket, "Only in alpha?");

    const gone = join(p.world, "gone");
    mkdirSync(gone, { recursive: true });
    p.cliRaw(["init", "BRK", "--path", gone]);
    rmSync(gone, { recursive: true, force: true });
  }, { serveFrom: (p) => p.world });

  test("lists every project's questions; a project that cannot be read is one line", async ({ page }) => {
    await page.goto(`${p.base}/q`);
    await expect(page.getByTestId("questions-inbox")).toHaveAttribute("data-scope", "all");
    await expect(page.getByTestId("inbox-row")).toHaveCount(3);
    await expect(row(page, "ALP", id.shared)).toBeVisible();
    await expect(row(page, "BET", id.shared)).toBeVisible();
    await expect(page.getByTestId("inbox-group")).toHaveText([/ALP ·.*Alpha host/, /BET ·.*Beta host/]);
    const broken = page.getByTestId("inbox-project-error");
    await expect(broken).toHaveCount(1);
    await expect(broken.locator("summary")).toHaveText("BRK could not be read");
    await expect(broken.locator("p")).toBeHidden();
    await broken.locator("summary").click();
    await expect(broken.locator("p")).toBeVisible();
    // The shell has no project here.
    await expect(page.getByTestId("project-switcher")).toHaveValue("q");
    await expect(page.getByTestId("nav-board")).toHaveCount(0);
  });

  test("one global feed on /q and no project feed; it closes on leaving", async ({ page }) => {
    const streams: string[] = [];
    const closed: string[] = [];
    page.on("request", (request) => {
      const path = new URL(request.url()).pathname;
      if (path.endsWith("/events")) streams.push(path);
    });
    page.on("requestfailed", (request) => closed.push(new URL(request.url()).pathname));
    await openInbox(page, p);
    expect(streams).toEqual(["/api/events"]);
    await page.getByTestId("project-switcher").selectOption("BET");
    await expect(page.getByTestId("board")).toBeVisible();
    await expect.poll(() => closed).toContain("/api/events");
    expect(streams).toEqual(["/api/events", "/api/projects/BET/events"]);
  });

  test("the same qid in two projects: each answer lands in its own", async ({ page }) => {
    const writes = trackWrites(page);
    await openInbox(page, p, `/q?q=BET.${id.shared}`);
    await expectCurrent(page, "BET", id.shared);
    await page.locator('[data-testid="q-option"][data-idx="1"]').click();
    await page.getByTestId("q-decide").click();
    await expect(row(page, "BET", id.shared)).toHaveAttribute("data-done", "true");
    expect(await outcome(p, "BET", id.shared)).toBe("answered 2");
    expect(await outcome(p, "ALP", id.shared)).toBe("open");
    await expect(row(page, "ALP", id.shared)).not.toHaveAttribute("data-done", "true");

    // Then ALP's, in the reader's own words, by keyboard.
    await row(page, "ALP", id.shared).click();
    await expectCurrent(page, "ALP", id.shared);
    await page.keyboard.press("a");
    await expect(page.getByTestId("q-box-text")).toBeFocused();
    await page.keyboard.type("Neither");
    await page.keyboard.press("ControlOrMeta+Enter");
    await expect(row(page, "ALP", id.shared)).toHaveAttribute("data-done", "true");
    expect(await outcome(p, "ALP", id.shared)).toBe("answered Neither");
    expect(await outcome(p, "BET", id.shared)).toBe("answered 2");
    expect(writes()).toEqual([
      `POST /api/projects/BET/tasks/${id.betTicket}/questions/${id.shared}/approve`,
      `POST /api/projects/ALP/tasks/${id.alpTicket}/questions/${id.shared}/answer`,
    ]);
    // Both wait on the agent now; one is left to decide.
    await expect(page.getByTestId("inbox-tab-decide")).toHaveText(/To decide\s+1/);
    await expect(page.getByTestId("inbox-tab-waiting")).toHaveText(/Waiting on agent\s+2/);
    // The agent's side of the loop sees its own project's answer.
    const answered = p.cliRaw(["task", id.betTicket, "question", "list", "--status", "answered"], { cwd: betDir() });
    expect(answered).toContain("1 approved");
  });

  test("undo writes to the decision's project: on /q, and after going to another project", async ({ page }) => {
    const alp = ask("ALP", id.alpTicket, "Undo here?");
    const bet = ask("BET", id.betTicket, "Undo elsewhere?");
    await openInbox(page, p, `/q?q=ALP.${alp}`);
    await expectCurrent(page, "ALP", alp);
    await page.locator('[data-testid="q-option"][data-idx="0"]').click();
    await page.getByTestId("q-decide").click();
    await expect(page.getByTestId("undo-toast")).toHaveAttribute("data-project", "ALP");
    expect(await outcome(p, "ALP", alp)).toBe("answered 1");
    await page.getByTestId("undo-run").click();
    await expectCurrent(page, "ALP", alp);
    await expect(page.getByTestId("undo-toast")).toHaveCount(0);
    expect(await outcome(p, "ALP", alp)).toBe("open");

    // Decided on /q in BET, undone from ALP's inbox.
    await row(page, "BET", bet).click();
    await expectCurrent(page, "BET", bet);
    await page.locator('[data-testid="q-option"][data-idx="0"]').click();
    await page.getByTestId("q-decide").click();
    await expect(page.getByTestId("undo-toast")).toHaveAttribute("data-project", "BET");
    expect(await outcome(p, "BET", bet)).toBe("answered 1");
    await page.getByTestId("inbox-group-link").first().click(); // into ALP
    await expect(page).toHaveURL(new RegExp(`/ALP/t/${id.alpTicket}`));
    await page.getByTestId("nav-questions").click();
    await expect(page.getByTestId("questions-inbox")).toHaveAttribute("data-scope", "ALP");
    const writes = trackWrites(page);
    await page.getByTestId("undo-run").click();
    await expect(page.getByTestId("undo-toast")).toHaveCount(0);
    expect(await outcome(p, "BET", bet)).toBe("open");
    expect(writes()).toEqual([`DELETE /api/projects/BET/tasks/${id.betTicket}/questions/${bet}/approve`]);
    expect(new URL(page.url()).pathname).toBe("/ALP/q");
    for (const [code, qid] of [["ALP", alp], ["BET", bet]] as const) {
      const ticket = code === "ALP" ? id.alpTicket : id.betTicket;
      p.cliRaw(["task", ticket, "question", "answer", qid, "--text", "done"], code === "BET" ? { cwd: betDir() } : {});
    }
  });

  test("CLI writes in either project appear live; selection and a half-typed answer stay", async ({ page }) => {
    await openInbox(page, p, `/q?q=ALP.${id.alpOwn}`);
    await expectCurrent(page, "ALP", id.alpOwn);
    await page.keyboard.press("a");
    await page.keyboard.type("half-ty");

    const fromBet = ask("BET", id.betTicket, "Live from beta?");
    await expect(row(page, "BET", fromBet)).toBeVisible();
    await expectCurrent(page, "ALP", id.alpOwn);
    await expect(page.getByTestId("q-box-text")).toBeFocused();
    const fromAlp = ask("ALP", id.alpTicket, "Live from alpha?");
    await expect(row(page, "ALP", fromAlp)).toBeVisible();
    await page.keyboard.type("ped");
    await expect(page.getByTestId("q-box-text")).toHaveValue("half-typed");
    await expectCurrent(page, "ALP", id.alpOwn);

    // Answered elsewhere: the rows leave, the selection does not move.
    p.cliRaw(["task", id.betTicket, "question", "answer", fromBet, "--text", "x"], { cwd: betDir() });
    await expect(row(page, "BET", fromBet)).toHaveCount(0);
    p.cliRaw(["task", id.alpTicket, "question", "answer", fromAlp, "--text", "x"]);
    await expect(row(page, "ALP", fromAlp)).toHaveCount(0);
    await expectCurrent(page, "ALP", id.alpOwn);
    await expect(page.getByTestId("q-box-text")).toHaveValue("half-typed");

    // A new project with a question arrives too.
    const late = join(p.world, "late");
    mkdirSync(late, { recursive: true });
    p.cliRaw(["init", "LTE", "--path", late]);
    const ticket = /LTE-[0-9a-z]+/.exec(p.cliRaw(["task", "new", "Late host"], { cwd: late }))![0];
    p.cliRaw(["task", ticket, "question", "add"], { cwd: late, input: '{"question":"Late?"}' });
    await expect(page.locator('[data-testid="inbox-row"][data-project="LTE"]')).toBeVisible();
    // ... and one whose folder goes becomes a line, its rows as last read.
    renameSync(late, `${late}-moved`);
    const now = ask("ALP", id.alpTicket, "Anything else?"); // an event to refetch on
    await expect(row(page, "ALP", now)).toBeVisible();
    await expect(page.locator('[data-testid="inbox-project-error"][data-project="LTE"]')).toBeVisible();
    await expect(page.locator('[data-testid="inbox-row"][data-project="LTE"]')).toBeVisible();
    await expect(page.getByTestId("q-box-text")).toHaveValue("half-typed");
    renameSync(`${late}-moved`, late);
    p.cliRaw(["task", ticket, "question", "answer", (await questionsOf(p, "LTE"))[0]!.id, "--text", "x"], { cwd: late });
    p.cliRaw(["task", id.alpTicket, "question", "answer", now, "--text", "x"]);
  });

  test("the stream comes back after a server restart and catches up", async ({ page }) => {
    await openInbox(page, p);
    const stream = page.waitForResponse((response) => new URL(response.url()).pathname === "/api/events");
    await p.restart();
    await stream;
    const back = ask("BET", id.betTicket, "After the restart?");
    await expect(row(page, "BET", back)).toBeVisible();
    await expect(page.getByTestId("feed-paused")).toHaveCount(0);
  });

  test("the project chips filter, and the URL keeps it", async ({ page }) => {
    await openInbox(page, p);
    const chip = (code: string) => page.locator(`[data-testid="inbox-project-chip"][data-project="${code}"]`);
    await expect(chip("all")).toHaveAttribute("aria-pressed", "true");
    await chip("BET").click();
    await expect(page).toHaveURL(/\/q\?project=BET$/);
    await expect(page.locator('[data-testid="inbox-row"][data-project="ALP"]')).toHaveCount(0);
    await page.reload();
    await expect(chip("BET")).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator('[data-testid="inbox-row"][data-project="BET"]')).toHaveCount(1);
    await expect(page.locator('[data-testid="inbox-row"][data-project="ALP"]')).toHaveCount(0);
    await chip("all").click(); // the selection stays, so the URL now names it
    await expect(page).toHaveURL(/\/q\?q=BET\.q-\w+$/);
    await expect(page.locator('[data-testid="inbox-row"][data-project="ALP"]')).toHaveCount(1);
  });

  test("j / k walk across projects and o opens the row's ticket", async ({ page }) => {
    await openInbox(page, p);
    const rows = page.getByTestId("inbox-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("j");
    await expect(rows.nth(1)).toHaveAttribute("aria-current", "true");
    const project = (await rows.nth(1).getAttribute("data-project"))!;
    expect(project).not.toBe(await rows.nth(0).getAttribute("data-project"));
    await page.keyboard.press("k");
    await expect(rows.nth(0)).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("j");
    await page.keyboard.press("o");
    await expect(page).toHaveURL(new RegExp(`/${project}/t/${project}-`));
    await expect(page.getByTestId("project-switcher")).toHaveValue(project);
    await page.goBack();
    await expect(page.getByTestId("questions-inbox")).toHaveAttribute("data-scope", "all");
  });

  test("the ways in: the picker's line, the switcher, the palette", async ({ page }) => {
    await page.goto(`${p.base}/`);
    const line = page.getByTestId("root-all-questions");
    await expect(line).toHaveText("2 to decide across all projects");
    await line.click();
    await expect(page).toHaveURL(/\/q$/);
    await expect(page.getByTestId("inbox-row")).toHaveCount(2);

    await page.getByTestId("project-switcher").selectOption("ALP");
    await expect(page.getByTestId("board")).toBeVisible();
    await page.getByTestId("project-switcher").selectOption({ label: "All questions" });
    await expect(page).toHaveURL(/\/q$/);
    await expect(page.getByTestId("inbox-row")).toHaveCount(2);

    await page.goto(`${p.base}/BET`);
    await expect(page.getByTestId("board")).toBeVisible();
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByTestId("palette-input").fill("all questions");
    await page.getByTestId("palette-command").filter({ hasText: "All questions" }).click();
    await expect(page).toHaveURL(/\/q$/);
    await expect(page.getByTestId("inbox-row")).toHaveCount(2);

    // Unknown paths below it stay 404s; a project's own inbox is its own.
    await page.goto(`${p.base}/q/${id.shared}`);
    await expect(page.getByTestId("notfound")).toBeVisible();
    await page.goto(`${p.base}/ALP/q`);
    await expect(page.getByTestId("questions-inbox")).toHaveAttribute("data-scope", "ALP");
    await expect(page.getByTestId("inbox-project-chip")).toHaveCount(0);
  });

  test("phone width: the list alone, no sideways scroll; a row opens its project's question page", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${p.base}/q`);
    await expect(page.getByTestId("inbox-row")).toHaveCount(2);
    await expect(page.getByTestId("decision-panel")).toHaveCount(0);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    const bet = page.locator('[data-testid="inbox-row"][data-project="BET"]');
    const qid = (await bet.getAttribute("data-qid"))!;
    await bet.click();
    await expect(page).toHaveURL(new RegExp(`/BET/q/${qid}`));
    await page.locator('[data-testid="q-option"][data-idx="0"]').click();
    await page.getByTestId("q-decide-bar").click();
    await expect(page.getByTestId("undo-toast")).toHaveAttribute("data-project", "BET");
    await settle(page);
    expect(await outcome(p, "BET", qid)).toBe("answered 1");
    await page.goto(`${p.base}/q`);
    await expect(page.getByTestId("inbox-row")).toHaveCount(1);
  });

  test("nothing to decide anywhere the server could read; the picker's line goes", async ({ page }) => {
    p.cliRaw(["task", id.alpTicket, "question", "answer", id.alpOwn, "--text", "x"]);
    await page.goto(`${p.base}/q`);
    await expect(page.getByTestId("nothing-to-decide")).toContainText(
      "Nothing to decide in the projects that could be read",
    );
    await page.goto(`${p.base}/`);
    await expect(page.getByTestId("project-card").first()).toBeVisible();
    await settle(page);
    await expect(page.getByTestId("root-all-questions")).toHaveCount(0);
  });
});
