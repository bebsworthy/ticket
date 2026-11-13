// The board column model + optimistic-move state machine (TCK-0024 spec
// "DnD & moves"): grouping/sorting, override application, the success
// merge (server-authoritative rows), and rollback (recompute without the
// override). closed_at is NEVER computed here — the server owns it.
// TCK-0080: open columns sort by the ticket's per-status `card_rank`;
// closed columns sort by `closed_at` desc (q-000019); a pending same-
// column drag rides an order override until the real rank merges.

import { describe, expect, it } from "vitest";
import type { Ticket } from "../src/api/types.ts";
import type { MoveSeqs, OrderOverrides, StatusOverrides } from "../src/lib/boardModel.ts";
import {
  CLOSED_STATUSES,
  OPEN_STATUSES,
  applyMoveResponse,
  buildBoard,
  claimMove,
  effectiveStatus,
  isCurrentMove,
  isDragPointer,
  mergeServerTicket,
} from "../src/lib/boardModel.ts";

function ticket(
  id: string,
  status: string,
  num = Number(id.split("-")[1]),
  title = `ticket ${id}`,
): Ticket {
  return {
    id,
    num,
    title,
    status,
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "d",
    spec_hash: "s",
    revision: "r",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

describe("buildBoard", () => {
  const openRows = [ticket("TCK-0002", "todo"), ticket("TCK-0001", "idea"), ticket("TCK-0003", "doing")];
  const closedRows = [ticket("TCK-0005", "canceled"), ticket("TCK-0004", "done")];

  it("always renders the four open columns; closed counts sum done+canceled", () => {
    const model = buildBoard(openRows, closedRows);
    expect(model.open.map((column) => column.status)).toEqual(OPEN_STATUSES);
    expect(model.open.map((column) => column.tickets.length)).toEqual([1, 0, 1, 1]);
    expect(model.closed.map((column) => column.status)).toEqual(CLOSED_STATUSES);
    expect(model.closedCount).toBe(2);
    expect(model.other).toBeNull();
  });

  it("open columns sort by card_rank regardless of fetch order", () => {
    const shuffled = [
      { ...ticket("TCK-0009", "todo"), card_rank: "000000196608" },
      { ...ticket("TCK-0007", "todo"), card_rank: "000000065536" },
      { ...ticket("TCK-0008", "todo"), card_rank: "000000131072" },
    ];
    const model = buildBoard(shuffled, []);
    const todo = model.open.find((column) => column.status === "todo");
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0007", "TCK-0008", "TCK-0009"]);
  });

  it("rank-free rows sort last, ties by num (fail-soft over hand-edited data)", () => {
    const rows = [
      { ...ticket("TCK-0009", "todo"), card_rank: null },
      { ...ticket("TCK-0007", "todo"), card_rank: "000000065536" },
      { ...ticket("TCK-0008", "todo"), card_rank: null },
    ];
    const model = buildBoard(rows, []);
    const todo = model.open.find((column) => column.status === "todo");
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0007", "TCK-0008", "TCK-0009"]);
  });

  it("TCK-0128: ties break by created_at, then id — never by the local num", () => {
    const rows = [
      { ...ticket("TCK-zz01", "todo", 1), card_rank: null, created_at: "2026-08-24T18:00:05Z" },
      { ...ticket("TCK-m2x7", "todo", 9), card_rank: null, created_at: "2026-08-24T18:00:00Z" },
      { ...ticket("TCK-a9b8", "todo", 5), card_rank: null, created_at: "2026-08-24T18:00:00Z" },
    ];
    const todo = buildBoard(rows, []).open.find((column) => column.status === "todo");
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-a9b8", "TCK-m2x7", "TCK-zz01"]);
    const closed = rows.map((row) => ({ ...row, status: "done", closed_at: "2026-08-25T00:00:00Z" }));
    const done = buildBoard([], closed).closed.find((column) => column.status === "done");
    // Same close moment: newest creation first.
    expect(done?.tickets.map((row) => row.id)).toEqual(["TCK-zz01", "TCK-m2x7", "TCK-a9b8"]);
  });

  it("closed columns carry no rank: closed_at desc, most recently closed first (q-000019)", () => {
    const rows = [
      { ...ticket("TCK-0004", "done"), closed_at: "2026-08-24T10:00:00Z" },
      { ...ticket("TCK-0005", "done"), closed_at: "2026-08-24T12:00:00Z" },
      { ...ticket("TCK-0006", "done"), closed_at: "2026-08-24T11:00:00Z" },
    ];
    const model = buildBoard([], rows);
    const done = model.closed.find((column) => column.status === "done");
    expect(done?.tickets.map((row) => row.id)).toEqual(["TCK-0005", "TCK-0006", "TCK-0004"]);
  });

  it("unknown statuses fold into the trailing other bucket", () => {
    const model = buildBoard([ticket("TCK-0009", "waiting-for-human")], []);
    expect(model.other?.tickets.map((row) => row.id)).toEqual(["TCK-0009"]);
    expect(model.open.every((column) => column.tickets.length === 0)).toBe(true);
  });

  it("an override moves the card without touching the fetched rows", () => {
    const model = buildBoard(openRows, closedRows, { "TCK-0002": "doing" });
    const todo = model.open.find((column) => column.status === "todo");
    const doing = model.open.find((column) => column.status === "doing");
    expect(todo?.tickets.map((row) => row.id)).toEqual([]);
    expect(doing?.tickets.map((row) => row.id)).toEqual(["TCK-0002", "TCK-0003"]); // rank/num order
    // The ORIGINAL row object is untouched (rollback = drop the override).
    expect(openRows[0]?.status).toBe("todo");
    expect(effectiveStatus(openRows[0] as Ticket, { "TCK-0002": "doing" })).toBe("doing");
  });

  it("an override into a closed status counts in the closed group", () => {
    const model = buildBoard(openRows, closedRows, { "TCK-0003": "done" });
    expect(model.closedCount).toBe(3);
    expect(model.open.find((column) => column.status === "doing")?.tickets).toEqual([]);
  });

  it("sub-threshold text filters client-side over titles", () => {
    const rows = [ticket("TCK-0001", "todo", 1, "Smurf village"), ticket("TCK-0002", "todo", 2, "Gargamel")];
    const model = buildBoard(rows, [], {}, {}, "sm");
    expect(model.open.find((column) => column.status === "todo")?.tickets.map((row) => row.id)).toEqual([
      "TCK-0001",
    ]);
  });
});

describe("order overrides (TCK-0080 same-column drags)", () => {
  const rows = [
    { ...ticket("TCK-0001", "todo"), card_rank: "000000065536" },
    { ...ticket("TCK-0002", "todo"), card_rank: "000000131072" },
    { ...ticket("TCK-0003", "todo"), card_rank: "000000196608" },
  ];
  const todoOf = (model: ReturnType<typeof buildBoard>) =>
    model.open.find((column) => column.status === "todo");

  it("an override lifts the card and inserts it before its target", () => {
    const todo = todoOf(buildBoard(rows, [], {}, { "TCK-0003": "TCK-0001" }));
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0003", "TCK-0001", "TCK-0002"]);
  });

  it("a null target appends to the column tail", () => {
    const todo = todoOf(buildBoard(rows, [], {}, { "TCK-0001": null }));
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0002", "TCK-0003", "TCK-0001"]);
  });

  it("an override whose target is absent degrades to the tail", () => {
    const todo = todoOf(buildBoard(rows, [], {}, { "TCK-0001": "TCK-9999" }));
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0002", "TCK-0003", "TCK-0001"]);
  });

  it("the override survives the status override of the same card (a positioned move)", () => {
    // Drag TCK-0001 into doing, before TCK-0004 (already there).
    const model = buildBoard(
      [...rows, { ...ticket("TCK-0004", "doing"), card_rank: "000000065536" }],
      [],
      { "TCK-0001": "doing" },
      { "TCK-0001": "TCK-0004" },
    );
    const doing = model.open.find((column) => column.status === "doing");
    expect(doing?.tickets.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0004"]);
  });
});

describe("optimistic move machine", () => {
  const openRows = [ticket("TCK-0001", "todo"), ticket("TCK-0002", "doing")];
  const closedRows = [ticket("TCK-0003", "done")];

  it("success: the PATCH's authoritative ticket lands in its real group", () => {
    // The server moved TCK-0001 to done — closed_at is the SERVER's
    // business; the client just routes the row it got back.
    const serverTicket = { ...ticket("TCK-0001", "done"), closed_at: "2026-08-24T19:00:00Z" };
    const merged = mergeServerTicket(openRows, closedRows, serverTicket);
    expect(merged.open.map((row) => row.id)).toEqual(["TCK-0002"]);
    expect(merged.closed.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0003"]); // null closed_at sorts last // closed_at desc
    expect(merged.closed[0]?.closed_at).toBe("2026-08-24T19:00:00Z");
  });

  it("success: reopening routes the row back into the open lists", () => {
    const serverTicket = { ...ticket("TCK-0003", "todo"), closed_at: null };
    const merged = mergeServerTicket(openRows, closedRows, serverTicket);
    expect(merged.closed).toEqual([]);
    expect(merged.open.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
  });

  it("success: the list row's badge counts survive the merge (TCK-0097)", () => {
    // List rows carry badge counts; the PATCH answers a bare Ticket.
    const rows = openRows.map((row) => ({ ...row, open_questions: 2, total_blockers: 1, open_blockers: 1 }));
    const serverTicket = { ...ticket("TCK-0001", "doing"), title: "renamed" };
    const merged = mergeServerTicket(rows, [], serverTicket);
    const row = merged.open.find((entry) => entry.id === "TCK-0001");
    expect(row?.status).toBe("doing");
    expect(row?.title).toBe("renamed");
    expect(row?.open_questions).toBe(2);
    expect(row?.open_blockers).toBe(1);
  });

  it("rollback: dropping the override restores the fetched grouping", () => {
    const overrides = { "TCK-0001": "done" };
    const during = buildBoard(openRows, closedRows, overrides);
    expect(during.closedCount).toBe(2);
    const after = buildBoard(openRows, closedRows);
    expect(after.closedCount).toBe(1);
    expect(after.open.find((column) => column.status === "todo")?.tickets.map((row) => row.id)).toEqual([
      "TCK-0001",
    ]);
  });
});

describe("reordered PATCH responses (out-of-order guard)", () => {
  it("the second move's response merges first; the stale first response is dropped", () => {
    let open: Ticket[] = [ticket("TCK-0001", "todo")];
    let closed: Ticket[] = [];
    let overrides: StatusOverrides = {};
    let order: OrderOverrides = {};
    const seqs: MoveSeqs = {};

    // Two rapid moves on ONE card: todo -> doing -> backlog. The second
    // dispatch supersedes the first.
    const first = claimMove(seqs, "TCK-0001");
    overrides = { ...overrides, "TCK-0001": "doing" };
    const second = claimMove(seqs, "TCK-0001");
    overrides = { ...overrides, "TCK-0001": "backlog" };
    expect(isCurrentMove(seqs, "TCK-0001", first)).toBe(false);
    expect(isCurrentMove(seqs, "TCK-0001", second)).toBe(true);
    expect(effectiveStatus(open[0] as Ticket, overrides)).toBe("backlog");

    // Arrival reordering: the SECOND response lands first — it is current,
    // so it merges its authoritative row and releases the override.
    const landed = applyMoveResponse(open, closed, overrides, order, seqs, second, ticket("TCK-0001", "backlog"));
    if (!landed) throw new Error("the current (second) response must merge");
    open = landed.open;
    closed = landed.closed;
    overrides = landed.overrides;
    order = landed.order;
    expect(open.map((row) => row.status)).toEqual(["backlog"]);
    expect(overrides["TCK-0001"]).toBeUndefined();
    expect(effectiveStatus(open[0] as Ticket, overrides)).toBe("backlog");

    // The FIRST response lands LAST — superseded, so it must be dropped:
    // no merge, no override resurrection, no flicker back to doing.
    expect(applyMoveResponse(open, closed, overrides, order, seqs, first, ticket("TCK-0001", "doing"))).toBeNull();
    expect(open.map((row) => row.status)).toEqual(["backlog"]);
    expect(overrides["TCK-0001"]).toBeUndefined();
    expect(
      buildBoard(open, closed, overrides, order)
        .open.find((column) => column.status === "doing")
        ?.tickets.map((row) => row.id),
    ).toEqual([]);
  });

  it("a current response releases the card's pending order override with its status override", () => {
    const seqs: MoveSeqs = {};
    const seq = claimMove(seqs, "TCK-0001");
    const landed = applyMoveResponse(
      [ticket("TCK-0001", "todo")],
      [],
      { "TCK-0001": "doing" },
      { "TCK-0001": null },
      seqs,
      seq,
      ticket("TCK-0001", "doing"),
    );
    if (!landed) throw new Error("the current response must merge");
    expect(landed.overrides["TCK-0001"]).toBeUndefined();
    expect(landed.order["TCK-0001"]).toBeUndefined();
  });
});

describe("grouping lens (TCK-0059, theme-only since TCK-0080)", () => {
  // Four todo cards across two themes + an ungrouped one.
  const rows = [
    { ...ticket("TCK-0001", "todo"), theme: "web-ui" },
    { ...ticket("TCK-0002", "todo"), theme: "storage" },
    { ...ticket("TCK-0003", "todo"), theme: "web-ui" },
    { ...ticket("TCK-0004", "todo"), theme: null },
  ];
  const todoOf = (model: ReturnType<typeof buildBoard>) => model.open.find((column) => column.status === "todo");

  it("theme mode partitions alphabetically with the ungrouped tail last", () => {
    const todo = todoOf(buildBoard(rows, [], {}, {}, "", "theme"));
    expect(todo?.groups?.map((group) => group.key)).toEqual(["storage", "web-ui", ""]);
    expect(todo?.groups?.map((group) => group.tickets.map((row) => row.id))).toEqual([
      ["TCK-0002"],
      ["TCK-0001", "TCK-0003"],
      ["TCK-0004"],
    ]);
  });

  it("groups stay per-status: an unthemed card in each column never merges them", () => {
    const model = buildBoard(
      [
        { ...ticket("TCK-0001", "todo"), theme: null },
        { ...ticket("TCK-0002", "doing"), theme: null },
      ],
      [],
      {},
      {},
      "",
      "theme",
    );
    expect(model.open.map((column) => column.groups?.map((group) => group.key))).toEqual([
      [], // idea
      [], // backlog
      [""], // todo: TCK-0001, ungrouped
      [""], // doing: TCK-0002 — a separate section from todo's
    ]);
    expect(model.closed.map((column) => column.groups)).toEqual([[], []]);
  });

  it("the flat list is the concat of the groups (render order); the rank order survives within a group", () => {
    const ranked = [
      { ...ticket("TCK-0001", "todo"), theme: "web-ui", card_rank: "000000131072" },
      { ...ticket("TCK-0002", "todo"), theme: "web-ui", card_rank: "000000065536" },
      { ...ticket("TCK-0003", "todo"), theme: "storage", card_rank: "000000065536" },
      { ...ticket("TCK-0004", "todo"), theme: null, card_rank: "000000065536" },
    ];
    const todo = todoOf(buildBoard(ranked, [], {}, {}, "", "theme"));
    // Group order: storage < web-ui, ungrouped last — but WITHIN web-ui
    // the rank sort survives (TCK-0002's lower rank first).
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0003", "TCK-0002", "TCK-0001", "TCK-0004"]);
    // The pinned invariant: flat === concat(groups).
    expect(todo?.groups?.flatMap((group) => group.tickets.map((row) => row.id))).toEqual(
      todo?.tickets.map((row) => row.id),
    );
  });

  it("an override carries the card — and its theme — into the target column's groups", () => {
    const model = buildBoard(
      [{ ...ticket("TCK-0001", "todo"), theme: "web-ui" }],
      [],
      { "TCK-0001": "doing" },
      {},
      "",
      "theme",
    );
    const doing = model.open.find((column) => column.status === "doing");
    expect(doing?.tickets.map((row) => row.id)).toEqual(["TCK-0001"]);
    expect(doing?.groups?.map((group) => group.key)).toEqual(["web-ui"]);
  });

  it("empty groups never materialize; a cleared column partitions to []", () => {
    const model = buildBoard([{ ...ticket("TCK-0001", "todo"), theme: "web-ui" }], [], {}, {}, "", "theme");
    const todo = todoOf(model);
    expect(todo?.groups?.map((group) => group.key)).toEqual(["web-ui"]); // no "" tail, no other slugs
    expect(model.open.find((column) => column.status === "idea")?.groups).toEqual([]);
  });

  it("group=none keeps groups null and the output identical to the ungrouped model", () => {
    const model = buildBoard(rows, [], {}, {}, "", "none");
    const todo = todoOf(model);
    expect(todo?.groups).toBeNull();
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"]);
    // The trailing parameter defaults to "none": the pre-TCK-0059 call
    // shape produces the exact same model.
    expect(buildBoard(rows, [], {}, {})).toEqual(model);
  });
});

// TCK-0078 (q-000015): the drag is a mouse affordance. Touch/pen pointers
// must never arm it (a finger gesture over a card is a scroll; the kebab
// menu is the touch move path), and an absent pointerType (synthetic
// events, older constructors) stays on the safe side of that line too —
// no drag.
describe("isDragPointer: only mouse pointers arm the card drag (TCK-0078)", () => {
  it("mouse arms; touch, pen, and unknown pointer types do not", () => {
    expect(isDragPointer("mouse")).toBe(true);
    expect(isDragPointer("touch")).toBe(false);
    expect(isDragPointer("pen")).toBe(false);
    expect(isDragPointer("")).toBe(false);
    expect(isDragPointer(undefined as unknown as string)).toBe(false);
  });
});
