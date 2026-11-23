// lib/actor.ts and ActorLabel (TCK-rcvp): the recorded text forms and what
// the UI prints for each.

import { mount, unmount } from "svelte";
import { describe, expect, it } from "vitest";
import ActorLabel from "../src/components/ActorLabel.svelte";
import { actorText, parseActor } from "../src/lib/actor.ts";

const label = (actor: string | undefined): HTMLElement => {
  const target = document.createElement("div");
  const component = mount(ActorLabel, { target, props: { actor } });
  const span = target.querySelector('[data-testid="actor"]') as HTMLElement;
  void unmount(component);
  return span;
};

describe("parseActor", () => {
  it.each([
    ["agent:claude for Ada", { kind: "agent", name: "claude", principal: "Ada" }],
    ["agent:claude", { kind: "agent", name: "claude", principal: null }],
    ["agent:claude for Ada (wt-auth)", { kind: "agent", name: "claude", principal: "Ada (wt-auth)" }],
    ["agent:gpt-5.2_x for Ada for Bob", { kind: "agent", name: "gpt-5.2_x", principal: "Ada for Bob" }],
    ["Ada", { kind: "human", name: "Ada", principal: null }],
    ["agent-7", { kind: "human", name: "agent-7", principal: null }],
    // Not the grammar: shown as recorded.
    ["agent:", { kind: "human", name: "agent:", principal: null }],
    ["agent:Claude", { kind: "human", name: "agent:Claude", principal: null }],
    ["agent:claude for ", { kind: "human", name: "agent:claude for ", principal: null }],
    [`agent:${"a".repeat(33)}`, { kind: "human", name: `agent:${"a".repeat(33)}`, principal: null }],
    [undefined, { kind: "unknown", name: "", principal: null }],
    [null, { kind: "unknown", name: "", principal: null }],
    ["", { kind: "unknown", name: "", principal: null }],
  ])("%j", (text, want) => {
    expect(parseActor(text)).toEqual(want);
  });
});

describe("actorText and ActorLabel", () => {
  it.each([
    ["agent:claude for Ada", "agent · claude, on behalf of Ada", "agent · claude"],
    ["agent:claude", "agent · claude", "agent · claude"],
    ["Ada (wt-auth)", "Ada (wt-auth)", "Ada (wt-auth)"],
    [undefined, "", ""],
  ])("%j", (text, full, short) => {
    expect(actorText(text)).toBe(full);
    expect(actorText(text, true)).toBe(short);
    expect(label(text).textContent).toBe(full);
    expect(label(text).dataset.kind).toBe(parseActor(text).kind);
  });
});
