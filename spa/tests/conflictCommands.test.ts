// ConflictCommands (the acceptance surface): the byte-pinned resolve
// commands from `data.conflicts[].commands` rendered VERBATIM as copyable
// code lines — the seeded strings mirror the real Rust output (incl. the
// two-space `--keep-db  SPEC` quirk), so byte equality here proves the UI
// never re-quotes, re-spaces, or truncates what agents paste into shells.

import { describe, expect, it } from "vitest";
import { mountInto } from "./helpers.ts";
import ConflictCommands from "../src/components/ConflictCommands.svelte";

const SEEDED_COMMANDS = [
  "ticket sync --keep-file /tmp/hermetic-x/docs/tasks/TCK-0001-Sync_purity/spec.md",
  "ticket sync --keep-db  TCK-0001:spec.md", // two spaces — byte-pinned
  "ticket sync --keep-file \"docs/tasks/TCK-0002-Beta/desc.md\"",
  "ticket sync --keep-db  TCK-0002:desc.md",
];

describe("ConflictCommands", () => {
  it("renders each command VERBATIM as a copyable code line", () => {
    const { target, destroy } = mountInto(ConflictCommands, {
      commands: SEEDED_COMMANDS,
    });
    const lines = [
      ...target.querySelectorAll('[data-testid="conflict-command"]'),
    ].map((el) => el.textContent);
    expect(lines).toEqual(SEEDED_COMMANDS);
    // One copy affordance per line.
    expect(target.querySelectorAll("button")).toHaveLength(SEEDED_COMMANDS.length);
    destroy();
  });

  it("renders the reason line when provided", () => {
    const { target, destroy } = mountInto(ConflictCommands, {
      commands: SEEDED_COMMANDS,
      reason: "/tmp/x/spec.md — both sides changed since the last sync point",
    });
    expect(target.querySelector(".reason")?.textContent).toContain("both sides changed");
    destroy();
  });

  it("handles an empty command list (warnings-only 409)", () => {
    const { target, destroy } = mountInto(ConflictCommands, { commands: [] });
    expect(target.querySelectorAll('[data-testid="conflict-command"]')).toHaveLength(0);
    destroy();
  });
});
