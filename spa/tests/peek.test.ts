// TCK-srfk — the shared peek drawer: lib/peek.svelte.ts (open pushes one
// history entry, a swap replaces it, close steps back over it, the leave
// guard can veto, popstate re-reads the param, Esc rules, focus return)
// and components/PeekDrawer.svelte (the testid passthrough and the
// "opened from" note). Board and History keep their own e2e specs.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createPeek, withParam } from "../src/lib/peek.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import PeekDrawer from "../src/components/PeekDrawer.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { fakeApi, mountInto, navigate } from "./helpers.ts";

describe("createPeek", () => {
  beforeEach(() => {
    navigate("/TCK/q?q=q-a");
  });

  afterEach(() => {
    router.setLeaveGuard(null);
    vi.restoreAllMocks();
  });

  it("reads its param once, and withParam swaps only that param", () => {
    navigate("/TCK/q?q=q-a&peek=TCK-0001");
    expect(createPeek().id).toBe("TCK-0001");
    expect(createPeek({ param: "decide" }).id).toBeNull();
    expect(withParam("peek", "TCK-0002")).toBe("/TCK/q?q=q-a&peek=TCK-0002");
    expect(withParam("peek", null)).toBe("/TCK/q?q=q-a");
  });

  it("opening pushes one entry, a swap replaces it, close steps back over it", () => {
    const push = vi.spyOn(history, "pushState");
    const replace = vi.spyOn(history, "replaceState");
    const back = vi.spyOn(history, "back").mockImplementation(() => {});
    const peek = createPeek();
    peek.show("TCK-0001");
    expect(peek.id).toBe("TCK-0001");
    expect(push).toHaveBeenCalledTimes(1);
    expect(location.search).toBe("?q=q-a&peek=TCK-0001");
    peek.show("TCK-0001"); // the same id: nothing
    peek.show("TCK-0002");
    expect(push).toHaveBeenCalledTimes(1);
    expect(replace).toHaveBeenCalledTimes(1);
    expect(location.search).toBe("?q=q-a&peek=TCK-0002");
    peek.close();
    expect(peek.id).toBeNull();
    expect(back).toHaveBeenCalledTimes(1);
  });

  it("an open before the close's step back lands pushes after it", () => {
    const back = vi.spyOn(history, "back").mockImplementation(() => {});
    const peek = createPeek();
    peek.show("TCK-0001");
    peek.close();
    const push = vi.spyOn(history, "pushState");
    peek.show("TCK-0002");
    expect(peek.id).toBe("TCK-0002");
    expect(push).not.toHaveBeenCalled();
    // The step back lands on the entry from before the first open.
    history.replaceState(null, "", "/TCK/q?q=q-a");
    peek.onPopState();
    expect(peek.id).toBe("TCK-0002");
    expect(push).toHaveBeenCalledTimes(1);
    expect(location.search).toBe("?q=q-a&peek=TCK-0002");
    peek.close(); // its own push again
    expect(back).toHaveBeenCalledTimes(2);

    // Opened and closed again inside the window: one step back, no push.
    peek.show("TCK-0003");
    peek.close();
    expect(back).toHaveBeenCalledTimes(2);
    history.replaceState(null, "", "/TCK/q?q=q-a");
    peek.onPopState();
    expect(peek.id).toBeNull();
    expect(push).toHaveBeenCalledTimes(1);
  });

  it("a close without its own push replaces (a cold ?peek= load)", () => {
    navigate("/TCK/q?peek=TCK-0001");
    const back = vi.spyOn(history, "back");
    const peek = createPeek();
    peek.close();
    expect(back).not.toHaveBeenCalled();
    expect(location.search).toBe("");
  });

  it("the leave guard asks before a swap and a close; guard: false skips it", () => {
    const back = vi.spyOn(history, "back").mockImplementation(() => {});
    const peek = createPeek();
    peek.show("TCK-0001");
    router.setLeaveGuard(() => "leave?");
    peek.show("TCK-0002");
    expect(peek.id).toBe("TCK-0001");
    expect(router.leaving?.question).toBe("leave?");
    router.answer(false);
    expect([peek.id, location.search]).toEqual(["TCK-0001", "?q=q-a&peek=TCK-0001"]);
    peek.show("TCK-0002");
    router.answer(true); // the swap itself: replaced, not pushed
    expect([peek.id, location.search]).toEqual(["TCK-0002", "?q=q-a&peek=TCK-0002"]);
    peek.close();
    router.answer(false);
    expect(peek.id).toBe("TCK-0002");
    expect(back).not.toHaveBeenCalled();
    peek.close();
    router.answer(true);
    expect(peek.id).toBeNull();
    expect(back).toHaveBeenCalledTimes(1);
    const free = createPeek({ param: "decide", guard: false });
    free.show("q-a");
    free.show("q-b");
    expect(free.id).toBe("q-b");
    expect(router.leaving).toBeNull();
  });

  it("popstate re-reads the param (Back closes, Forward reopens)", () => {
    const peek = createPeek();
    peek.show("TCK-0001");
    history.replaceState(null, "", "/TCK/q?q=q-a");
    peek.onPopState();
    expect(peek.id).toBeNull();
    history.replaceState(null, "", "/TCK/q?q=q-a&peek=TCK-0003");
    peek.onPopState();
    expect(peek.id).toBe("TCK-0003");
  });

  it("Esc closes, but not from a typing target, a handled event, or when closed", () => {
    vi.spyOn(history, "back").mockImplementation(() => {});
    const peek = createPeek();
    const esc = (target: EventTarget = document.body, prevent = false): KeyboardEvent => {
      const event = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
      Object.defineProperty(event, "target", { value: target });
      if (prevent) event.preventDefault();
      return event;
    };
    expect(peek.onEscape(esc())).toBe(false); // closed
    peek.show("TCK-0001");
    const input = document.createElement("input");
    document.body.append(input);
    expect(peek.onEscape(esc(input))).toBe(false);
    expect(peek.onEscape(esc(document.body, true))).toBe(false);
    expect(peek.id).toBe("TCK-0001");
    const event = esc();
    expect(peek.onEscape(event)).toBe(true);
    expect(event.defaultPrevented).toBe(true);
    expect(peek.id).toBeNull();
    input.remove();
  });

  it("restoreFocus hands focus back to the opener on close", () => {
    vi.spyOn(history, "back").mockImplementation(() => {});
    const opener = document.createElement("button");
    const elsewhere = document.createElement("button");
    document.body.append(opener, elsewhere);
    const peek = createPeek({ restoreFocus: true });
    opener.focus();
    peek.show("TCK-0001");
    elsewhere.focus();
    peek.close();
    expect(document.activeElement).toBe(opener);
    opener.remove();
    elsewhere.remove();
  });
});

describe("PeekDrawer", () => {
  let teardown = (): void => {};

  beforeEach(() => {
    resetQueries();
    navigate("/TCK/q");
    fakeApi();
  });

  afterEach(() => {
    teardown();
    teardown = () => {};
    vi.unstubAllGlobals();
  });

  it("passes its testid to the bar, links the full page, and closes through onclose", () => {
    const onclose = vi.fn();
    const harness = mountInto(PeekDrawer, {
      code: "TCK",
      id: "TCK-0001",
      feed: new ProjectFeed(),
      onclose,
      onopenticket: () => {},
      testid: "history-peek",
    });
    teardown = harness.destroy;
    const drawer = document.querySelector('[data-testid="history-peek"]')!;
    expect(drawer.getAttribute("aria-label")).toBe("Peek TCK-0001");
    expect(drawer.querySelector('[data-testid="history-peek-full"]')?.getAttribute("href")).toBe("/TCK/t/TCK-0001");
    expect(drawer.querySelector('[data-testid="history-peek-from"]')).toBeNull();
    (drawer.querySelector('[data-testid="history-peek-close"]') as HTMLButtonElement).click();
    flushSync();
    expect(onclose).toHaveBeenCalledTimes(1);
    expect(drawer.querySelector('[data-testid="detail"]')).not.toBeNull();
  });

  it("from a question: the bar leads with Ticket · opened from <qid>", () => {
    const harness = mountInto(PeekDrawer, {
      code: "TCK",
      id: "TCK-0001",
      feed: new ProjectFeed(),
      onclose: () => {},
      onopenticket: () => {},
      from: "q-abc",
    });
    teardown = harness.destroy;
    expect(document.querySelector('[data-testid="peek-from"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "Ticket · opened from q-abc",
    );
  });
});
