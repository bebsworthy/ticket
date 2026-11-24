// Golden-path journey (TCK-wjqn): ONE user walk against a REAL spawned
// `ticket serve` (hermetic `useProject`, e2e/fixture.ts), every surface
// in sequence instead of in pieces — create from the composer, peek →
// full page, edit + ⌘S, anchor a comment, answer a CLI-asked question,
// drag on the board, ⌘K jump, a CLI move landing live — then the CLI's
// JSON reads every write back. One serial test so the steps share the
// page (no reload between them); the whole walk must fit in 60 s.
//
// Selector-free: getByTestId plus the data-attribute helpers
// (e2e/helpers.ts). No fixed waits: every step's assertion auto-waits.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card, column, dragTo, paletteResult, questionCard, selectInPreview } from "./helpers.ts";

const TITLE = "Journey walker";
const SENTENCE = "The commented sentence lives here.";
const DESCRIPTION = `Journey description.\n\n${SENTENCE}\n`;
const COMMENT = "a comment on the journey";
const ANSWER = "Answered from the browser.";

test.describe("golden-path journey (spawned server, hermetic temp project)", () => {
  test.describe.configure({ mode: "serial", timeout: 60_000 });

  const p = useProject("JRN", () => {
    cli(["task", "new", "Seeded alpha", "--status", "todo", "--theme", "web-ui"]); // JRN-0001
    cli(["task", "new", "Seeded beta", "--status", "idea"]); // JRN-0002
  });
  const { cli, ids, r } = p;

  test("create → peek → edit → comment → answer → drag → ⌘K → live CLI move → CLI read-back", async ({
    page,
    request,
  }) => {
    // 1. The board renders the seed.
    await page.goto(`${p.base}/JRN`);
    await expect(page.getByTestId("board")).toBeVisible();
    await expect(card(column(page, "todo"), r("JRN-0001"))).toBeVisible();
    await expect(card(column(page, "idea"), r("JRN-0002"))).toBeVisible();

    // 2. Create from the composer; the UI-minted id is learned from the API.
    await page.getByTestId("nav-new-ticket").click();
    await expect(page.getByTestId("ticket-composer")).toBeVisible();
    await expect(page.getByTestId("composer-title")).toBeFocused();
    await page.getByTestId("composer-title").fill(TITLE);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ticket-composer")).toHaveCount(0);
    const search = async (): Promise<Array<{ id: string }>> =>
      (await (await request.get(`${p.base}/api/projects/JRN/tasks?q=${encodeURIComponent(TITLE)}`)).json()).data
        .rows;
    await expect.poll(async () => (await search()).length).toBe(1);
    expect(ids.learn((await search())[0]!.id)).toBe("JRN-0003");
    const id = r("JRN-0003");
    const born = card(page, id);
    await expect(born).toBeVisible();

    // 3. Plain click peeks; "Open full page" routes to the detail page.
    await born.getByTestId("card-open").click();
    await expect(page.getByTestId("peek").getByTestId("detail")).toBeVisible();
    await page.getByTestId("peek-full").click();
    await expect(page).toHaveURL(`${p.base}/JRN/t/${id}`);
    await expect(page.getByTestId("peek")).toHaveCount(0);
    await expect(page.getByTestId("detail-title")).toContainText(TITLE);

    // 4. Edit the description, save with ⌘S (Detail's window shortcut):
    // the session closes back to the read view showing the saved text.
    await page.getByTestId("tab-desc").click();
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await expect(page.getByTestId("editor-save")).toBeDisabled(); // clean on open
    await source.fill(DESCRIPTION);
    await expect(page.getByTestId("editor-save")).toBeEnabled();
    await page.keyboard.press("ControlOrMeta+s");
    await expect(page.getByTestId("editor-source")).toHaveCount(0);
    await expect(page.getByTestId("editor-read")).toContainText(SENTENCE);

    // 5. Comment on a range of the saved text; its mark opens the thread.
    await expect(page.getByTestId("commentable-doc").first()).toBeVisible();
    await selectInPreview(page, SENTENCE);
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill(COMMENT);
    await page.getByTestId("comment-composer-save").click();
    const mark = page.getByTestId("comment-mark").first();
    await expect(mark).toContainText(SENTENCE);
    await mark.click();
    await expect(page.getByTestId("comment-thread")).toContainText(COMMENT);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("comment-thread")).toHaveCount(0);

    // 6. A CLI-asked question lands live (SSE); answer it in the UI.
    cli(["task", "JRN-0003", "question", "add"], {
      input: JSON.stringify({ question: "Ship it on Friday?", suggestions: [] }),
    });
    await page.getByTestId("tab-questions").click();
    const question = questionCard(page, r("q-000001"));
    await expect(question).toBeVisible();
    await question.getByTestId("q-answer-open").click();
    await question.getByTestId("q-box-text").fill(ANSWER);
    await question.getByTestId("q-box-send").click();
    await expect(question).toHaveAttribute("data-status", "answered");
    await expect(question.getByTestId("question-answer")).toContainText(ANSWER);

    // 7. Back to the board (in-app nav); drag the new card into doing.
    await page.getByTestId("nav-board").click();
    await expect(page).toHaveURL(`${p.base}/JRN/board`);
    await dragTo(page, card(page, id), column(page, "doing"));
    await expect(card(column(page, "doing"), id)).toBeVisible();

    // 8. ⌘K, search the title, Enter jumps to the ticket.
    await page.keyboard.press("ControlOrMeta+k");
    await expect(page.getByTestId("palette-input")).toBeFocused();
    await page.getByTestId("palette-input").fill(TITLE);
    await expect(paletteResult(page, id).first()).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(`${p.base}/JRN/t/${id}`);
    await expect(page.getByTestId("detail")).toBeVisible();
    await expect(page.getByTestId("header-status")).toHaveValue("doing"); // the drag stuck

    // 9. A CLI move shows up live — no reload.
    cli(["task", "JRN-0003", "move", "done"]);
    await expect(page.getByTestId("header-status")).toHaveValue("done");

    // 10. Read every write back through the CLI's JSON.
    const show = JSON.parse(cli(["task", "JRN-0003"], { json: true })) as {
      data: {
        ticket: { title: string; status: string; description: string };
        comments: Array<{ text: string; src_text: string; from: string; to: string; target: string }>;
      };
    };
    expect(show.data.ticket.title).toBe(TITLE);
    expect(show.data.ticket.status).toBe("done");
    expect(show.data.ticket.description).toBe(DESCRIPTION);
    expect(show.data.comments).toHaveLength(1);
    expect(show.data.comments[0]).toMatchObject({
      target: "desc",
      text: COMMENT,
      src_text: SENTENCE,
      from: "L3-C1",
      to: `L3-C${SENTENCE.length + 1}`,
    });
    const answered = JSON.parse(
      cli(["task", "JRN-0003", "question", "list", "--status", "answered"], { json: true }),
    ) as { data: { rows: Array<{ id: string; answer: { text: string } | null }> } };
    expect(answered.data.rows).toEqual([
      expect.objectContaining({ id: r("q-000001"), answer: expect.objectContaining({ text: ANSWER }) }),
    ]);
  });
});
