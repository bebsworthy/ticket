// TCK-xfx1: inserting into a markdown textarea — the caret helper (selection
// as label, blank-line padding, caret) and attaching pasted and dropped files
// (placeholders, two files of one name, a moved or closed draft, failure).
// jsdom has no `execCommand`, so these run the `setRangeText` path; the
// native undo stack rides e2e.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AssetKind, AssetRow } from "../src/api/types.ts";
import { resetUploads, uploadQueue, UPLOAD_LIMIT } from "../src/lib/assetUpload.svelte.ts";
import {
  acceptFiles,
  attachFiles,
  insertAtCaret,
  insertReference,
  padding,
  placeholdersConfirmed,
  referenceFor,
  selectedText,
  type InsertSurface,
} from "../src/lib/textInsert.ts";
import { fakeXhr, type FakeXhr } from "./fakeXhr.ts";
import { settled } from "./helpers.ts";

const ID = "ASM-0001";

function row(filename: string, kind: AssetKind, caption: string | null = null): AssetRow {
  const bang = kind === "image" || kind === "svg" ? "!" : "";
  return {
    id: "a-000001",
    ticket: ID,
    filename,
    mime: "application/octet-stream",
    kind,
    size: 3,
    sha256: "ab".repeat(32),
    caption,
    reference: `${bang}[${caption ?? filename}](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: "2026-11-24T10:00:00Z",
    updated_at: "2026-11-24T10:00:00Z",
    deleted_at: null,
  };
}

/** A textarea with `‹›` marking the selection, or `|` the caret. */
function textarea(marked: string): HTMLTextAreaElement {
  const area = document.createElement("textarea");
  document.body.append(area);
  const start = marked.search(/[|‹]/);
  const end = marked.includes("›") ? marked.indexOf("›") - 1 : start;
  area.value = marked.replace(/[|‹›]/g, "");
  area.setSelectionRange(start, end);
  return area;
}

/** The inverse of `textarea` (a caret only). */
function shown(area: HTMLTextAreaElement): string {
  expect(area.selectionStart).toBe(area.selectionEnd);
  return `${area.value.slice(0, area.selectionStart)}|${area.value.slice(area.selectionStart)}`;
}

let sent: FakeXhr[];
let alerts: string[];

beforeEach(() => {
  resetUploads();
  sent = fakeXhr();
  alerts = [];
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("insertAtCaret", () => {
  it("replaces the selection, commits the whole text and leaves the caret after it", () => {
    const area = textarea("one ‹two› three");
    const commits: string[] = [];
    insertAtCaret(area, "2", (text) => commits.push(text));
    expect(shown(area)).toBe("one 2| three");
    expect(commits).toEqual(["one 2 three"]);
    expect(document.activeElement).toBe(area);
  });

  it("goes through execCommand where the browser has one (the native undo stack)", () => {
    const area = textarea("a|b");
    const command = vi.fn((_name: string, _ui: boolean, text: string) => {
      area.setRangeText(text, area.selectionStart, area.selectionEnd, "end");
      return true;
    });
    document.execCommand = command as unknown as typeof document.execCommand;
    try {
      let committed = "";
      insertAtCaret(area, "\t", (text) => (committed = text));
      expect(command).toHaveBeenCalledWith("insertText", false, "\t");
      expect(committed).toBe("a\tb");
    } finally {
      delete (document as Partial<Document>).execCommand;
    }
  });
});

describe("referenceFor", () => {
  it("a selection labels a link, never an image", () => {
    expect(referenceFor(row("notes.md", "markdown", "Notes"), "the [plan]")).toBe("[the \\[plan\\]](assets/notes.md)");
    expect(referenceFor(row("notes.md", "markdown", "Notes"), "")).toBe("[Notes](assets/notes.md)");
    expect(referenceFor(row("shot.png", "image"), "the bug")).toBe("![shot.png](assets/shot.png)");
  });
});

describe("insertReference pads a reference on its own line", () => {
  const ref = "[n](assets/n.md)";
  it.each([
    ["an empty document", "|", `${ref}|`],
    ["between two lines of text", "above\n|\nbelow", `above\n\n${ref}|\n\nbelow`],
    ["already alone", "above\n\n|\n\nbelow", `above\n\n${ref}|\n\nbelow`],
    ["the last line", "above\n|", `above\n\n${ref}|`],
    ["a selected whole line", "above\n‹label›\nbelow", `above\n\n${ref}|\n\nbelow`],
    ["inside a sentence", "see | there", `see ${ref}| there`],
    ["a list item", "- |\n- two", `- ${ref}|\n- two`],
  ])("%s", (_name, before, after) => {
    const area = textarea(before);
    let committed = "";
    insertReference(area, ref, (text) => (committed = text));
    expect(shown(area)).toBe(after);
    expect(committed).toBe(after.replace("|", ""));
  });

  it("a blank line counts as one whatever whitespace it holds", () => {
    expect(padding("above\n  \n", 9, 9)).toEqual({ before: "", after: "" });
    expect(padding("  ", 2, 2)).toEqual({ before: "", after: "" });
  });
});

// --- files ------------------------------------------------------------------

const file = (name: string, type = "image/png"): File => new File(["abc"], name, { type });

function surfaceOf(area: HTMLTextAreaElement, extra: Partial<InsertSurface> = {}): InsertSurface {
  return {
    code: "ASM",
    ticket: ID,
    read: () => area.value,
    write: (text) => {
      if (area.value !== text) area.value = text;
    },
    area: () => area,
    onError: (message) => alerts.push(message),
    ...extra,
  };
}

function fileEvent(type: string, files: File[]): Event {
  const event = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(event, type === "paste" ? "clipboardData" : "dataTransfer", {
    value: { files, types: files.length > 0 ? ["Files"] : ["text/plain"], items: [] },
  });
  return event;
}

const uploaded = (request: FakeXhr, asset: AssetRow): void => {
  request.ok({ asset, path: "", reference: asset.reference });
};

describe("acceptFiles", () => {
  const listen = (area: HTMLTextAreaElement, surface: InsertSurface | null) => acceptFiles(() => surface)(area);

  it("a paste takes the event, shows a placeholder and swaps in the server's reference", async () => {
    const area = textarea("see | there");
    listen(area, surfaceOf(area));
    const outside = vi.fn();
    document.body.addEventListener("paste", outside);
    const event = fileEvent("paste", [file("shot.png")]);
    area.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(outside).not.toHaveBeenCalled(); // the panel never sees it
    expect(shown(area)).toBe("see [uploading shot.png…]()| there");
    expect(sent.map((request) => request.url)).toEqual([
      `/api/projects/ASM/tasks/${ID}/assets?filename=shot.png`,
    ]);
    uploaded(sent[0]!, row("shot-2.png", "image"));
    await settled(() => expect(shown(area)).toBe("see ![shot-2.png](assets/shot-2.png)| there"));
  });

  it("names an unnamed clipboard file; a dropped one keeps its name", () => {
    const area = textarea("|");
    listen(area, surfaceOf(area));
    area.dispatchEvent(fileEvent("paste", [file("image.png")]));
    expect(area.value).toMatch(/^\[uploading pasted-[\d-]{16}\.png…\]\(\)$/);
    area.value = "";
    area.dispatchEvent(fileEvent("drop", [file("image.png")]));
    expect(area.value).toBe("[uploading image.png…]()");
  });

  it("leaves a paste without files alone", () => {
    const area = textarea("|");
    listen(area, surfaceOf(area));
    const event = fileEvent("paste", []);
    area.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(sent).toEqual([]);
  });

  it("a read-only surface uploads nothing, and a drop on it goes nowhere", () => {
    const area = textarea("|");
    listen(area, null);
    const over = fileEvent("dragover", [file("shot.png")]);
    const drop = fileEvent("drop", [file("shot.png")]);
    const outside = vi.fn();
    document.body.addEventListener("drop", outside);
    area.dispatchEvent(over);
    area.dispatchEvent(drop);
    expect([over.defaultPrevented, drop.defaultPrevented]).toEqual([true, true]);
    expect(outside).not.toHaveBeenCalled();
    expect(area.value).toBe("");
    expect(sent).toEqual([]);
  });

  it("marks the textarea while files are over it", () => {
    const area = textarea("|");
    const stop = listen(area, surfaceOf(area));
    area.dispatchEvent(fileEvent("dragover", [file("shot.png")]));
    expect(area.classList.contains("tk-drop-target")).toBe(true);
    area.dispatchEvent(fileEvent("dragleave", []));
    expect(area.classList.contains("tk-drop-target")).toBe(false);
    stop?.();
    area.dispatchEvent(fileEvent("paste", [file("shot.png")]));
    expect(sent).toEqual([]);
  });
});

describe("attachFiles", () => {
  it("two files of one name each replace their own placeholder, around edits", async () => {
    const area = textarea("|");
    const surface = surfaceOf(area);
    attachFiles([file("a.png")], area, surface);
    attachFiles([file("a.png")], area, surface);
    expect(area.value).toContain("[uploading a.png…]()");
    expect(area.value).toContain("[uploading a.png (2)…]()");
    area.value = `typed meanwhile ${area.value} and after`;
    uploaded(sent[0]!, row("a.png", "image"));
    await settled(() => expect(area.value).not.toContain("[uploading a.png…]()"));
    expect(area.value).toContain("[uploading a.png (2)…]()");
    uploaded(sent[1]!, row("a-2.png", "image"));
    await settled(() =>
      expect(area.value).toBe("typed meanwhile ![a.png](assets/a.png)![a-2.png](assets/a-2.png) and after"),
    );
  });

  it("a placeholder deleted by hand is not mistaken for a later file's", async () => {
    const area = textarea("|");
    const surface = surfaceOf(area);
    attachFiles([file("a.png")], area, surface);
    area.value = "";
    attachFiles([file("a.png")], area, surface);
    uploaded(sent[0]!, row("a.png", "image"));
    await settled(() => expect(uploadQueue("ASM", ID).items.length).toBe(1));
    await Promise.resolve();
    expect(area.value).toBe("[uploading a.png (2)…]()");
    uploaded(sent[1]!, row("a-2.png", "image"));
    await settled(() => expect(area.value).toBe("![a-2.png](assets/a-2.png)"));
  });

  it("several files on their own line are paragraphs of their own", () => {
    const area = textarea("|");
    attachFiles([file("a.png"), file("b.html", "text/html")], area, surfaceOf(area));
    expect(area.value).toBe("[uploading a.png…]()\n\n[uploading b.html…]()");
  });

  it("a selection becomes a link's label, and comes back when the upload fails", async () => {
    const area = textarea("see ‹the plan› first");
    const surface = surfaceOf(area);
    attachFiles([file("plan.md", "text/markdown")], area, surface);
    uploaded(sent[0]!, row("plan.md", "markdown"));
    await settled(() => expect(area.value).toBe("see [the plan](assets/plan.md) first"));

    area.setSelectionRange(4, 34);
    expect(selectedText(area)).toBe("[the plan](assets/plan.md) fir");
    attachFiles([file("other.md", "text/markdown")], area, surface);
    sent[1]!.refuse(413, "too_large", "no room");
    await settled(() => expect(area.value).toBe("see [the plan](assets/plan.md) first"));
    expect(alerts).toEqual(["other.md: no room"]);
  });

  it("a file over the limit leaves nothing behind but its row", async () => {
    const area = textarea("a |");
    const huge = file("huge.png");
    Object.defineProperty(huge, "size", { value: UPLOAD_LIMIT + 1 });
    attachFiles([huge], area, surfaceOf(area));
    await settled(() => expect(area.value).toBe("a "));
    expect(sent).toEqual([]);
    expect(uploadQueue("ASM", ID).items.map((item) => item.status)).toEqual(["error"]);
    expect(alerts[0]).toContain("huge.png: Too large");
  });

  it("a cancelled upload takes its placeholder along, silently", async () => {
    const area = textarea("a |");
    attachFiles([file("a.png")], area, surfaceOf(area));
    const queue = uploadQueue("ASM", ID);
    queue.dismiss(queue.items[0]!);
    await settled(() => expect(area.value).toBe("a "));
    expect(alerts).toEqual([]);
  });

  it("follows the draft off screen, and leaves a closed or emptied one alone", async () => {
    const area = textarea("|");
    let draft: string | null = "";
    let visible = true;
    const surface = surfaceOf(area, {
      read: () => draft,
      write: (text) => (draft = text),
      area: () => (visible ? area : null),
    });
    attachFiles([file("a.png")], area, surface);
    visible = false; // the other tab
    area.value = "another document";
    uploaded(sent[0]!, row("a.png", "image"));
    await settled(() => expect(draft).toBe("![a.png](assets/a.png)"));
    expect(area.value).toBe("another document");

    visible = true;
    draft = area.value = "";
    attachFiles([file("b.png")], area, surface);
    draft = null; // closed
    uploaded(sent[1]!, row("b.png", "image"));
    await settled(() => expect(uploadQueue("ASM", ID).items).toEqual([]));
    expect(draft).toBeNull();

    draft = area.value = "";
    attachFiles([file("c.png")], area, surface);
    draft = area.value = "deleted it";
    uploaded(sent[2]!, row("c.png", "image"));
    await settled(() => expect(uploadQueue("ASM", ID).items).toEqual([]));
    expect(draft).toBe("deleted it");
  });

  it("the human's caret stays where it is when the reference lands", async () => {
    const area = textarea("|");
    attachFiles([file("a.png")], area, surfaceOf(area));
    area.value += "\n\nmore text";
    area.focus();
    const caret = area.value.indexOf("text");
    area.setSelectionRange(caret, caret);
    uploaded(sent[0]!, row("a.png", "image"));
    await settled(() => expect(shown(area)).toBe("![a.png](assets/a.png)\n\nmore |text"));
  });

  it("… also when they are elsewhere by then: what they insert next does not replace it (TCK-pksg)", async () => {
    const area = textarea("See |");
    attachFiles([file("a.json")], area, surfaceOf(area)); // the caret is at its end
    document.body.append(document.createElement("input"));
    document.querySelector("input")!.focus();
    uploaded(sent[0]!, row("a.json", "other"));
    await settled(() => expect(shown(area)).toBe("See [a.json](assets/a.json)|"));
  });
});

describe("placeholdersConfirmed", () => {
  it("asks before a placeholder is stored, unless the saved text has it already", () => {
    const ask = vi.fn(() => false);
    vi.stubGlobal("confirm", ask);
    expect(placeholdersConfirmed("plain")).toBe(true);
    expect(ask).not.toHaveBeenCalled();
    expect(placeholdersConfirmed("a [uploading x.png…]()")).toBe(false);
    expect(ask).toHaveBeenCalledWith(expect.stringContaining("[uploading x.png…]()"));
    ask.mockClear();
    expect(placeholdersConfirmed("docs: `[uploading x.png…]()`", "`[uploading x.png…]()`")).toBe(true);
    expect(ask).not.toHaveBeenCalled();
  });
});
