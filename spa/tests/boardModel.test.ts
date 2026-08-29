// The board column model + optimistic-move state machine (TCK-0024 spec
// "DnD & moves"): grouping/sorting, override application, the success
// merge (server-authoritative rows), and rollback (recompute without the
// override). closed_at is NEVER computed here — the server owns it.

import { describe, expect, it } from "vitest";
import type { Ticket } from "../src/api/types.ts";
import type { MoveSeqs, StatusOverrides } from "../src/lib/boardModel.ts";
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

function ticket(id: string, status: string, num = Number(id.split("-")[1]), title = `ticket ${id}`): Ticket {
  return {
    id,
    num,
    title,
    status,
    theme: null,
    release: null,
    priority: "none",
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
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
    const model = buildBoard(openRows, closedRows, {}, "");
    expect(model.open.map((column) => column.status)).toEqual(OPEN_STATUSES);
    expect(model.open.map((column) => column.tickets.length)).toEqual([1, 0, 1, 1]);
    expect(model.closed.map((column) => column.status)).toEqual(CLOSED_STATUSES);
    expect(model.closedCount).toBe(2);
    expect(model.other).toBeNull();
  });

  it("columns sort by num regardless of fetch order", () => {
    const shuffled = [ticket("TCK-0009", "todo"), ticket("TCK-0007", "todo"), ticket("TCK-0008", "todo")];
    const model = buildBoard(shuffled, [], {}, "");
    const todo = model.open.find((column) => column.status === "todo");
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0007", "TCK-0008", "TCK-0009"]);
  });

  it("unknown statuses fold into the trailing other bucket", () => {
    const model = buildBoard([ticket("TCK-0009", "waiting-for-human")], [], {}, "");
    expect(model.other?.tickets.map((row) => row.id)).toEqual(["TCK-0009"]);
    expect(model.open.every((column) => column.tickets.length === 0)).toBe(true);
  });

  it("an override moves the card without touching the fetched rows", () => {
    const model = buildBoard(openRows, closedRows, { "TCK-0002": "doing" }, "");
    const todo = model.open.find((column) => column.status === "todo");
    const doing = model.open.find((column) => column.status === "doing");
    expect(todo?.tickets.map((row) => row.id)).toEqual([]);
    expect(doing?.tickets.map((row) => row.id)).toEqual(["TCK-0002", "TCK-0003"]); // num order
    // The ORIGINAL row object is untouched (rollback = drop the override).
    expect(openRows[0]?.status).toBe("todo");
    expect(effectiveStatus(openRows[0] as Ticket, { "TCK-0002": "doing" })).toBe("doing");
  });

  it("an override into a closed status counts in the closed group", () => {
    const model = buildBoard(openRows, closedRows, { "TCK-0003": "done" }, "");
    expect(model.closedCount).toBe(3);
    expect(model.open.find((column) => column.status === "doing")?.tickets).toEqual([]);
  });

  it("sub-threshold text filters client-side over titles", () => {
    const rows = [ticket("TCK-0001", "todo", 1, "Smurf village"), ticket("TCK-0002", "todo", 2, "Gargamel")];
    const model = buildBoard(rows, [], {}, "sm");
    expect(model.open.find((column) => column.status === "todo")?.tickets.map((row) => row.id)).toEqual([
      "TCK-0001",
    ]);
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
    expect(merged.closed.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0003"]);
    expect(merged.closed[0]?.closed_at).toBe("2026-08-24T19:00:00Z");
  });

  it("success: reopening routes the row back into the open lists", () => {
    const serverTicket = { ...ticket("TCK-0003", "todo"), closed_at: null };
    const merged = mergeServerTicket(openRows, closedRows, serverTicket);
    expect(merged.closed).toEqual([]);
    expect(merged.open.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003"]);
  });

  it("rollback: dropping the override restores the fetched grouping", () => {
    const overrides = { "TCK-0001": "done" };
    const during = buildBoard(openRows, closedRows, overrides, "");
    expect(during.closedCount).toBe(2);
    const after = buildBoard(openRows, closedRows, {}, "");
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
    const landed = applyMoveResponse(open, closed, overrides, seqs, second, ticket("TCK-0001", "backlog"));
    if (!landed) throw new Error("the current (second) response must merge");
    open = landed.open;
    closed = landed.closed;
    overrides = landed.overrides;
    expect(open.map((row) => row.status)).toEqual(["backlog"]);
    expect(overrides["TCK-0001"]).toBeUndefined();
    expect(effectiveStatus(open[0] as Ticket, overrides)).toBe("backlog");

    // The FIRST response lands LAST — superseded, so it must be dropped:
    // no merge, no override resurrection, no flicker back to doing.
    expect(applyMoveResponse(open, closed, overrides, seqs, first, ticket("TCK-0001", "doing"))).toBeNull();
    expect(open.map((row) => row.status)).toEqual(["backlog"]);
    expect(overrides["TCK-0001"]).toBeUndefined();
    expect(
      buildBoard(open, closed, overrides, "")
        .open.find((column) => column.status === "doing")
        ?.tickets.map((row) => row.id),
    ).toEqual([]);
  });
});

describe("column ordering (TCK-0041)", () => {
  it("priority mode ranks urgent first, none last, ties by num", () => {
    const rows = [
      ticket("TCK-0001", "todo"),
      { ...ticket("TCK-0002", "todo"), priority: "low" },
      { ...ticket("TCK-0003", "todo"), priority: "urgent" },
      { ...ticket("TCK-0004", "todo") },
      { ...ticket("TCK-0005", "todo"), priority: "high" },
    ];
    const model = buildBoard(rows, [], {}, "", "priority");
    const ids = model.open
      .find((column) => column.status === "todo")
      ?.tickets.map((entry) => entry.id);
    expect(ids).toEqual(["TCK-0003", "TCK-0005", "TCK-0002", "TCK-0001", "TCK-0004"]);
  });

  it("created mode (the default) keeps server num order", () => {
    const rows = [
      { ...ticket("TCK-0001", "todo"), priority: "low" },
      { ...ticket("TCK-0002", "todo"), priority: "urgent" },
    ];
    const model = buildBoard(rows, [], {}, "");
    const ids = model.open
      .find((column) => column.status === "todo")
      ?.tickets.map((entry) => entry.id);
    expect(ids).toEqual(["TCK-0001", "TCK-0002"]);
  });

  it("merged rows re-sort under the board's mode", () => {
    const open = [ticket("TCK-0001", "todo"), { ...ticket("TCK-0002", "todo"), priority: "urgent" }];
    const moved = { ...ticket("TCK-0009", "done"), priority: "urgent", status: "todo" };
    const merged = mergeServerTicket(open, [], moved, "priority");
    expect(merged.open.map((entry) => entry.id)).toEqual(["TCK-0002", "TCK-0009", "TCK-0001"]);
  });

  it("unknown priority words sort last without breaking the render", () => {
    const rows = [
      { ...ticket("TCK-0001", "todo"), priority: "urgent" },
      { ...ticket("TCK-0002", "todo"), priority: "someday" },
    ];
    const model = buildBoard(rows, [], {}, "", "priority");
    const ids = model.open
      .find((column) => column.status === "todo")
      ?.tickets.map((entry) => entry.id);
    expect(ids).toEqual(["TCK-0001", "TCK-0002"]);
  });
});

describe("grouping lens (TCK-0059)", () => {
  // Four todo cards across three themes/releases + an ungrouped one.
  const rows = [
    { ...ticket("TCK-0001", "todo"), theme: "web-ui", release: 3 },
    { ...ticket("TCK-0002", "todo"), theme: "storage", release: null },
    { ...ticket("TCK-0003", "todo"), theme: "web-ui", release: 1 },
    { ...ticket("TCK-0004", "todo"), theme: null, release: 2 },
  ];
  const todoOf = (model: ReturnType<typeof buildBoard>) => model.open.find((column) => column.status === "todo");

  it("theme mode partitions alphabetically with the ungrouped tail last", () => {
    const todo = todoOf(buildBoard(rows, [], {}, "", "created", "theme"));
    expect(todo?.groups?.map((group) => group.key)).toEqual(["storage", "web-ui", ""]);
    expect(todo?.groups?.map((group) => group.tickets.map((row) => row.id))).toEqual([
      ["TCK-0002"],
      ["TCK-0001", "TCK-0003"],
      ["TCK-0004"],
    ]);
  });

  it("release mode partitions descending with the no-release tail last", () => {
    const todo = todoOf(buildBoard(rows, [], {}, "", "created", "release"));
    expect(todo?.groups?.map((group) => group.key)).toEqual(["3", "2", "1", ""]);
    expect(todo?.groups?.map((group) => group.tickets.map((row) => row.id))).toEqual([
      ["TCK-0001"],
      ["TCK-0004"],
      ["TCK-0003"],
      ["TCK-0002"],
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
      "",
      "created",
      "theme",
    );
    expect(model.open.map((column) => column.groups?.map((group) => group.key))).toEqual([
      [], // idea
      [], // backlog
      [""], // todo: TCK-0001, ungrouped
      [""], // doing: TCK-0002, ungrouped — a separate section from todo's
    ]);
    expect(model.closed.map((column) => column.groups)).toEqual([[], []]);
  });

  it("the flat list is the concat of the groups (render order); the sort survives within a group", () => {
    const priorityRows = [
      { ...ticket("TCK-0001", "todo"), theme: "web-ui" },
      { ...ticket("TCK-0002", "todo"), theme: "web-ui", priority: "urgent" },
      { ...ticket("TCK-0003", "todo"), theme: "storage" },
      { ...ticket("TCK-0004", "todo"), theme: null },
    ];
    const todo = todoOf(buildBoard(priorityRows, [], {}, "", "priority", "theme"));
    // Group order: storage < web-ui, ungrouped last — but WITHIN web-ui
    // the priority sort survives (urgent TCK-0002 first).
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0003", "TCK-0002", "TCK-0001", "TCK-0004"]);
    // The pinned invariant: flat === concat(groups).
    expect(todo?.groups?.flatMap((group) => group.tickets.map((row) => row.id))).toEqual(
      todo?.tickets.map((row) => row.id),
    );
  });

  it("an override carries the card — and its theme — into the target column's groups", () => {
    const model = buildBoard(
      [{ ...ticket("TCK-0001", "todo"), theme: "web-ui", release: 3 }],
      [],
      { "TCK-0001": "doing" },
      "",
      "created",
      "theme",
    );
    const doing = model.open.find((column) => column.status === "doing");
    expect(doing?.tickets.map((row) => row.id)).toEqual(["TCK-0001"]);
    expect(doing?.groups?.map((group) => group.key)).toEqual(["web-ui"]);
    const releaseDoing = buildBoard(
      [{ ...ticket("TCK-0001", "todo"), theme: "web-ui", release: 3 }],
      [],
      { "TCK-0001": "doing" },
      "",
      "created",
      "release",
    ).open.find((column) => column.status === "doing");
    expect(releaseDoing?.groups?.map((group) => group.key)).toEqual(["3"]);
  });

  it("empty groups never materialize; a cleared column partitions to []", () => {
    const model = buildBoard([{ ...ticket("TCK-0001", "todo"), theme: "web-ui" }], [], {}, "", "created", "theme");
    const todo = todoOf(model);
    expect(todo?.groups?.map((group) => group.key)).toEqual(["web-ui"]); // no "" tail, no other slugs
    expect(model.open.find((column) => column.status === "idea")?.groups).toEqual([]);
  });

  it("group=none keeps groups null and the output identical to the ungrouped model", () => {
    const model = buildBoard(rows, [], {}, "", "created", "none");
    const todo = todoOf(model);
    expect(todo?.groups).toBeNull();
    expect(todo?.tickets.map((row) => row.id)).toEqual(["TCK-0001", "TCK-0002", "TCK-0003", "TCK-0004"]);
    // The trailing parameter defaults to "none": the pre-TCK-0059 call
    // shape produces the exact same model.
    expect(buildBoard(rows, [], {}, "")).toEqual(model);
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
