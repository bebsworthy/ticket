// Where a row dragged in the list lands (TCK-veh6): one case per row of the
// spec's table, the theme groups, and the edge scroll.

import { describe, expect, it } from "vitest";
import { edgeScroll, listDropTarget, type ListDrop, type ListHit } from "../src/lib/listDrag.ts";
import { buildBoard, type GroupMode } from "../src/lib/boardModel.ts";
import type { Ticket } from "../src/api/types.ts";

function row(id: string, status: string, theme: string | null = null): Ticket {
  return {
    id,
    num: 0,
    title: id,
    status,
    theme,
    release: null,
    card_rank: id.slice(1), // the column order
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

const ROWS = [
  row("a1", "todo", "api"),
  row("b2", "todo", "web"),
  row("a3", "todo", "api"),
  row("b4", "todo", "web"),
  row("d1", "doing", "api"),
  row("d2", "doing", "api"),
];
const CLOSED = [row("z1", "done")];

/** Drop `id` on `hit`, todo · doing · done · canceled and an empty backlog. */
function drop(
  id: string,
  hit: Partial<ListHit> & { status: string },
  { group = "none" as GroupMode, folded = [] as string[] } = {},
): ListDrop | null {
  const model = buildBoard(ROWS, CLOSED, {}, {}, "", group);
  const ticket = [...ROWS, ...CLOSED].find((entry) => entry.id === id)!;
  return listDropTarget(
    { rowId: null, half: "top", zone: hit.rowId ? "row" : "other", ...hit },
    ticket,
    [...model.open, ...model.closed],
    (status) => folded.includes(status),
  );
}

const onto = (status: string, rowId: string, half: "top" | "bottom"): ListHit => ({ status, rowId, half, zone: "row" });
const header = (status: string): ListHit => ({ status, rowId: null, half: "bottom", zone: "header" });

describe("listDropTarget", () => {
  it("the top half of a row: before it", () => {
    expect(drop("d1", onto("todo", "a3", "top"))).toEqual({ status: "todo", place: { before: "a3" } });
    expect(drop("b4", onto("todo", "b2", "top"))).toEqual({ status: "todo", place: { before: "b2" } });
  });

  it("the bottom half: before the next row; the last one: after it", () => {
    expect(drop("d1", onto("todo", "b2", "bottom"))).toEqual({ status: "todo", place: { before: "a3" } });
    expect(drop("d1", onto("todo", "b4", "bottom"))).toEqual({ status: "todo", place: { after: "b4" } });
    expect(drop("a1", onto("todo", "b4", "bottom"))).toEqual({ status: "todo", place: { after: "b4" } });
  });

  it("the next and the first row skip the dragged one", () => {
    // todo is a1 b2 a3 b4: in b2's bottom half, the next row but a3 is b4.
    expect(drop("a3", onto("todo", "b2", "bottom"))).toBeNull();
    expect(drop("a3", onto("todo", "a1", "bottom"))).toEqual({ status: "todo", place: { before: "b2" } });
    expect(drop("b4", onto("todo", "b2", "bottom"))).toEqual({ status: "todo", place: { before: "a3" } });
    expect(drop("b2", header("todo"))).toEqual({ status: "todo", place: { before: "a1" } });
  });

  it("the header of an unfolded section: before its first row", () => {
    expect(drop("d1", header("todo"))).toEqual({ status: "todo", place: { before: "a1" } });
  });

  it("the header of a folded section: append", () => {
    expect(drop("d1", header("todo"), { folded: ["todo"] })).toEqual({ status: "todo", place: null });
  });

  it("an empty section, header or body: append", () => {
    expect(drop("d1", header("backlog"))).toEqual({ status: "backlog", place: null });
    expect(drop("d1", { status: "backlog", zone: "other" })).toEqual({ status: "backlog", place: null });
  });

  it("anywhere in a closed section: close, without a place", () => {
    for (const folded of [[], ["done"]]) {
      expect(drop("d1", header("done"), { folded })).toEqual({ status: "done", place: null });
    }
    expect(drop("d1", onto("done", "z1", "top"))).toEqual({ status: "done", place: null });
    expect(drop("z1", header("canceled"))).toEqual({ status: "canceled", place: null });
  });

  it("the closed section it is already in: nothing", () => {
    expect(drop("z1", header("done"))).toBeNull();
    expect(drop("z1", onto("done", "z1", "bottom"))).toBeNull();
    expect(drop("z1", { status: "done", zone: "other" })).toBeNull();
  });

  it("its own slot, named by itself or by either neighbor: nothing", () => {
    expect(drop("b2", onto("todo", "b2", "top"))).toBeNull();
    expect(drop("b2", onto("todo", "b2", "bottom"))).toBeNull();
    expect(drop("b2", onto("todo", "a1", "bottom"))).toBeNull();
    expect(drop("b2", onto("todo", "a3", "top"))).toBeNull();
    expect(drop("a1", header("todo"))).toBeNull();
    expect(drop("b4", onto("todo", "a3", "bottom"))).toBeNull();
    expect(drop("a1", header("todo"), { folded: ["todo"] })).toBeNull();
  });

  it("a row that has left the section: append, or nothing in its own status", () => {
    expect(drop("d1", onto("todo", "gone", "top"))).toEqual({ status: "todo", place: null });
    expect(drop("d1", onto("doing", "gone", "top"))).toBeNull();
  });

  it("a ticket of an unknown status is placed like any other; that status takes none", () => {
    const model = buildBoard([...ROWS, row("w1", "later")], []);
    const sections = [...model.open, model.other!];
    const ticket = { id: "w1", status: "later", theme: null };
    expect(listDropTarget(onto("todo", "a3", "top"), ticket, sections, () => false)).toEqual({
      status: "todo",
      place: { before: "a3" },
    });
    expect(listDropTarget(header("later"), ticket, sections, () => false)).toBeNull();
  });
});

describe("listDropTarget, grouped by theme", () => {
  const grouped = { group: "theme" as GroupMode };

  it("rows of its own group give a place, and only they do", () => {
    // todo is api: a1 a3 · web: b2 b4.
    expect(drop("a3", onto("todo", "a1", "top"), grouped)).toEqual({ status: "todo", place: { before: "a1" } });
    expect(drop("d1", onto("todo", "a1", "bottom"), grouped)).toEqual({ status: "todo", place: { before: "a3" } });
    // The group's last row, never the next group's first.
    expect(drop("d1", onto("todo", "a3", "bottom"), grouped)).toEqual({ status: "todo", place: { after: "a3" } });
    expect(drop("a1", onto("todo", "a3", "bottom"), grouped)).toEqual({ status: "todo", place: { after: "a3" } });
    expect(drop("a3", onto("todo", "a3", "bottom"), grouped)).toBeNull();
  });

  it("another group's row or sub-label: nothing in the same status, else append", () => {
    expect(drop("a1", onto("todo", "b4", "top"), grouped)).toBeNull();
    expect(drop("a1", { status: "todo", zone: "other" }, grouped)).toBeNull();
    expect(drop("d1", onto("todo", "b4", "top"), grouped)).toEqual({ status: "todo", place: null });
    expect(drop("d1", { status: "todo", zone: "other" }, grouped)).toEqual({ status: "todo", place: null });
  });

  it("a header: before the first row of its own group, or append when it has none", () => {
    expect(drop("b4", header("todo"), grouped)).toEqual({ status: "todo", place: { before: "b2" } });
    expect(drop("b2", header("todo"), grouped)).toBeNull();
    expect(drop("b2", header("doing"), grouped)).toEqual({ status: "doing", place: null });
    expect(drop("b2", onto("doing", "d1", "top"), grouped)).toEqual({ status: "doing", place: null });
  });

  it("a ticket without a theme is of a group too, here an empty one", () => {
    expect(drop("z1", onto("todo", "a1", "top"), grouped)).toEqual({ status: "todo", place: null });
    expect(drop("z1", header("todo"), grouped)).toEqual({ status: "todo", place: null });
  });
});

describe("edgeScroll", () => {
  it("is 0 away from the edges, and grows to its most at the edge and beyond it", () => {
    expect(edgeScroll(300, 100, 500)).toBe(0);
    expect(edgeScroll(140, 100, 500)).toBe(0);
    expect(edgeScroll(460, 100, 500)).toBe(0);
    expect(edgeScroll(139, 100, 500)).toBe(-1);
    expect(edgeScroll(461, 100, 500)).toBe(1);
    expect(edgeScroll(120, 100, 500)).toBe(-8);
    expect(edgeScroll(480, 100, 500)).toBe(8);
    expect(edgeScroll(100, 100, 500)).toBe(-16);
    expect(edgeScroll(500, 100, 500)).toBe(16);
    expect(edgeScroll(20, 100, 500)).toBe(-16);
    expect(edgeScroll(900, 100, 500)).toBe(16);
  });

  it("a short list keeps a middle that does not scroll", () => {
    expect(edgeScroll(130, 100, 160)).toBe(0);
    expect(edgeScroll(110, 100, 160)).toBeLessThan(0);
    expect(edgeScroll(150, 100, 160)).toBeGreaterThan(0);
  });
});
