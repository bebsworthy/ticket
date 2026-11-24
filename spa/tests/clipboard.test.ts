// copyText (TCK-vrm8): the clipboard API where there is one, else the
// `copy` command (a host name over plain http has no `navigator.clipboard`).

import { afterEach, describe, expect, it, vi } from "vitest";
import { copyText } from "../src/lib/clipboard.ts";

/** jsdom has no `execCommand`, and no `navigator.clipboard` either. */
function stubCommand(command: ((name: string) => boolean) | undefined): void {
  Object.defineProperty(document, "execCommand", { configurable: true, value: command });
}

/** A `copy` event the way the browser fires one for the command. */
function fireCopy(): { event: Event; data: Map<string, string> } {
  const data = new Map<string, string>();
  const event = new Event("copy", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", {
    value: { setData: (type: string, value: string) => void data.set(type, value) },
  });
  (document.activeElement ?? document.body).dispatchEvent(event);
  return { event, data };
}

afterEach(() => {
  vi.unstubAllGlobals();
  stubCommand(undefined);
  getSelection()?.removeAllRanges();
  document.body.replaceChildren();
});

describe("copyText", () => {
  it("uses the clipboard API where there is one, and passes its refusal on", async () => {
    const writeText = vi.fn().mockResolvedValueOnce(undefined).mockRejectedValueOnce(new Error("denied"));
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    const command = vi.fn(() => true);
    stubCommand(command);
    await copyText("KITE-1");
    expect(writeText).toHaveBeenCalledWith("KITE-1");
    await expect(copyText("KITE-1")).rejects.toThrow("denied");
    expect(command).not.toHaveBeenCalled();
  });

  it("copies the exact text with the copy command, within the gesture", async () => {
    vi.stubGlobal("navigator", {});
    const text = "# Brief\n\n  two  spaces\n\ttab\n";
    let copied: ReturnType<typeof fireCopy> | undefined;
    let selected: string | undefined;
    stubCommand((name) => {
      expect(name).toBe("copy");
      selected = getSelection()?.toString();
      copied = fireCopy();
      return true;
    });
    const done = copyText(text);
    // Before the first await: a browser refuses the command after it.
    expect(copied?.data).toEqual(new Map([["text/plain", text]]));
    expect(copied?.event.defaultPrevented).toBe(true);
    expect(selected).toBe(text);
    await done;
    // Nothing stays behind, and a copy of the user's own is theirs.
    expect(document.body.childElementCount).toBe(0);
    expect(fireCopy().event.defaultPrevented).toBe(false);
  });

  it("leaves the focus and the selection where they were", async () => {
    vi.stubGlobal("navigator", {});
    const paragraph = document.createElement("p");
    paragraph.textContent = "select some of this";
    const field = document.createElement("input");
    document.body.append(paragraph, field);
    field.focus();
    const range = document.createRange();
    range.setStart(paragraph.firstChild!, 7);
    range.setEnd(paragraph.firstChild!, 11);
    getSelection()!.removeAllRanges();
    getSelection()!.addRange(range);
    expect(getSelection()!.toString()).toBe("some");
    const focus = vi.fn();
    document.addEventListener("focusin", focus);
    stubCommand(() => true);
    await copyText("KITE-1");
    expect(getSelection()!.toString()).toBe("some");
    expect(document.activeElement).toBe(field);
    expect(focus).not.toHaveBeenCalled();
    document.removeEventListener("focusin", focus);
  });

  it("rejects when the command is refused, throws or is missing", async () => {
    vi.stubGlobal("navigator", {});
    stubCommand(() => false);
    await expect(copyText("KITE-1")).rejects.toThrow("refused");
    stubCommand(() => {
      throw new Error("blocked");
    });
    await expect(copyText("KITE-1")).rejects.toThrow("blocked");
    expect(document.body.childElementCount).toBe(0);
    stubCommand(undefined);
    await expect(copyText("KITE-1")).rejects.toThrow("refused");
  });
});
