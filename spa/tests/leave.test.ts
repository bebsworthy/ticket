// The leave guard (TCK-hr1p): `router.leave`/`ask`/`answer` and the dialog
// the shell shows for it. The peek's swap and close: tests/peek.test.ts; the
// detail's questions: tests/detail.test.ts; a browser: e2e/leave.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import LeaveDialog from "../src/components/LeaveDialog.svelte";
import { router } from "../src/lib/router.svelte.ts";
import { mountInto, navigate, settled } from "./helpers.ts";

beforeEach(() => {
  vi.stubGlobal("confirm", () => {
    throw new Error("native confirm");
  });
  navigate("/TCK/t/TCK-0001");
});

afterEach(() => {
  router.setLeaveGuard(null);
  vi.unstubAllGlobals();
});

describe("router.leave", () => {
  it("runs at once without a guard, and when the guard has no question", () => {
    const run = vi.fn();
    router.leave(run);
    router.setLeaveGuard(() => null);
    router.leave(run);
    expect(run).toHaveBeenCalledTimes(2);
    expect(router.leaving).toBeNull();
  });

  it("asks before go and goToPicker: nothing moves until Leave", () => {
    const push = vi.spyOn(history, "pushState");
    const then = vi.fn();
    router.setLeaveGuard(() => "leave?");
    router.go("/TCK/themes", then);
    expect(router.leaving?.question).toBe("leave?");
    expect(push).not.toHaveBeenCalled();
    router.answer(false);
    expect(router.leaving).toBeNull();
    expect([location.pathname, push.mock.calls.length, then.mock.calls.length]).toEqual(["/TCK/t/TCK-0001", 0, 0]);

    router.go("/TCK/themes", then);
    router.answer(true);
    expect(router.route).toEqual({ name: "themes", code: "TCK" });
    expect([location.pathname, push.mock.calls.length, then.mock.calls.length]).toEqual(["/TCK/themes", 1, 1]);
    expect(router.leaving).toBeNull();

    router.goToPicker();
    expect(location.pathname).toBe("/TCK/themes");
    router.answer(true);
    expect(location.pathname).toBe("/");
    expect(router.pickerAskedFor()).toBe(true);
    push.mockRestore();
  });

  it("the guard is told where a path leads", () => {
    const guard = vi.fn((_to: string | null) => null);
    router.setLeaveGuard(guard);
    router.go("/TCK/docs/a.md#b");
    router.leave(() => {});
    expect(guard.mock.calls).toEqual([["/TCK/docs/a.md#b"], [null]]);
  });

  it("`then` runs once there when nothing is asked", () => {
    const then = vi.fn(() => expect(router.route).toEqual({ name: "themes", code: "TCK" }));
    router.go("/TCK/themes", then);
    expect(then).toHaveBeenCalledTimes(1);
  });

  it("a second navigation takes the first one's place", () => {
    router.setLeaveGuard(() => "leave?");
    const first = vi.fn();
    router.leave(first);
    router.go("/TCK/streams");
    router.answer(true);
    expect(first).not.toHaveBeenCalled();
    expect(location.pathname).toBe("/TCK/streams");
    router.answer(true); // answered already
    expect(first).not.toHaveBeenCalled();
  });

  it("a move that throws leaves no question open, its `then` not run, and the page where it was", () => {
    const push = vi.spyOn(history, "pushState").mockImplementation(() => {
      throw new Error("refused");
    });
    const then = vi.fn();
    router.setLeaveGuard(() => "leave?");
    router.go("/TCK/themes", then);
    expect(() => router.answer(true)).toThrow("refused");
    expect(router.leaving).toBeNull();
    expect(then).not.toHaveBeenCalled();
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-0001" });
    push.mockRestore();
    router.go("/TCK/themes", then);
    router.answer(true);
    expect(location.pathname).toBe("/TCK/themes");
    expect(then).toHaveBeenCalledTimes(1);
  });

  it("removing the guard drops what it was asking", () => {
    const run = vi.fn();
    router.setLeaveGuard(() => "leave?");
    router.leave(run);
    router.setLeaveGuard(null);
    expect(router.leaving).toBeNull();
    router.answer(true);
    expect(run).not.toHaveBeenCalled();
  });
});

describe("LeaveDialog", () => {
  function open(): { run: ReturnType<typeof vi.fn>; target: HTMLElement; destroy: () => void } {
    const run = vi.fn();
    router.ask("leave?", run);
    return { run, ...mountInto(LeaveDialog, { question: "leave?" }) };
  }
  const part = (target: HTMLElement, name: string) => target.querySelector<HTMLElement>(`[data-testid="leave-${name}"]`)!;

  it("is an alert dialog named by its question, with the focus on Stay", async () => {
    const { target, destroy } = open();
    const dialog = part(target, "dialog");
    expect(dialog.getAttribute("role")).toBe("alertdialog");
    expect(document.getElementById(dialog.getAttribute("aria-labelledby")!)?.textContent).toBe("leave?");
    await settled(() => expect(document.activeElement).toBe(part(target, "stay")));
    destroy();
  });

  it("Stay and Esc keep the page, Leave runs", async () => {
    for (const how of ["stay", "Escape", "leave"]) {
      const { run, target, destroy } = open();
      await settled(() => expect(document.activeElement).toBe(part(target, "stay")));
      if (how === "Escape") {
        part(target, "stay").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      } else part(target, how).click();
      flushSync();
      expect(router.leaving, how).toBeNull();
      expect(run).toHaveBeenCalledTimes(how === "leave" ? 1 : 0);
      destroy();
    }
  });

  it("keeps its keys from the page; Escape arrives there handled", async () => {
    const seen: string[] = [];
    const listen = (event: KeyboardEvent): void => void seen.push(`${event.key}:${event.defaultPrevented}`);
    window.addEventListener("keydown", listen);
    const { target, destroy } = open();
    await settled(() => expect(document.activeElement).toBe(part(target, "stay")));
    for (const key of ["j", "e", "?", "k", " "]) {
      part(target, "stay").dispatchEvent(
        new KeyboardEvent("keydown", { key, metaKey: key === "k", bubbles: true, cancelable: true }),
      );
    }
    expect(seen).toEqual([]);
    part(target, "stay").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    expect(seen).toEqual(["Escape:true"]);
    window.removeEventListener("keydown", listen);
    destroy();
  });
});
