// lib/readiness (TCK-p3gf): the server's reasons in words.
import { describe, expect, it } from "vitest";
import type { NotReadyReason } from "../src/api/types.ts";
import { blockedText, blockersOf, blockingQuestionsOf, questionsText, waitingOn } from "../src/lib/readiness.ts";

const asked = (question: string, clarify = false, text: string | null = null): NotReadyReason => ({
  kind: "question",
  question,
  clarify,
  text,
});

describe("readiness reasons", () => {
  it("names the blockers, and where an inherited one sits", () => {
    const not_ready: NotReadyReason[] = [
      { kind: "blocked", blocker: "TCK-1", via: null, title: "One" },
      { kind: "blocked", blocker: "TCK-2", via: "TCK-9", title: null },
      asked("q-a"),
    ];
    expect(blockedText(blockersOf({ not_ready }))).toBe("blocked by TCK-1 · One; TCK-2 (via TCK-9)");
    expect(blockedText(blockersOf({}))).toBeNull();
    expect(blockedText(blockersOf({ not_ready: [asked("q-a")] }))).toBeNull();
  });

  it("waits on the agent only when every question was handed back", () => {
    const on = (...not_ready: NotReadyReason[]) => waitingOn(blockingQuestionsOf({ not_ready }));
    expect(on()).toBeNull();
    expect(on({ kind: "assigned", assignee: "a" })).toBeNull();
    expect(on(asked("q-a"))).toBe("you");
    expect(on(asked("q-a", true))).toBe("agent");
    expect(on(asked("q-a", true), asked("q-b"))).toBe("you");
  });

  it("lists the questions one to a line", () => {
    const questions = blockingQuestionsOf({ not_ready: [asked("q-a", false, "Why?"), asked("q-b")] });
    expect(questionsText(questions)).toBe("q-a · Why?\nq-b");
  });
});
