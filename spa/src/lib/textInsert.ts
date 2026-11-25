// Inserting into a markdown textarea (TCK-xfx1): the caret helper every
// surface shares, and attaching the files pasted or dropped on one.
//
// Edits go through `execCommand("insertText")` where the browser has it: it
// is the only way to change a textarea that keeps its native undo stack, and
// it fires `input`, so the surface's own handler sees the new text. The
// fallback (jsdom, or a textarea the human is not in) is `setRangeText`.

import type { Attachment } from "svelte/attachments";
import type { AssetRow } from "../api/types.ts";
import { embedsAsImage, kindOf } from "./assetKind.ts";
import { assetReference, referenceWithLabel } from "./assetRefs.ts";
import { clipboardName, uploadQueue } from "./assetUpload.svelte.ts";

/** One draft and the ticket its files go to. It names the DRAFT, not the
 * textarea: an upload may finish after the human switched tabs. */
export interface InsertSurface {
  /** The ticket's own project (on `/q` not the route's). */
  code: string | null;
  ticket: string;
  /** The draft's text; null once it is closed. */
  read(): string | null;
  write(text: string): void;
  /** The textarea showing this draft now, if any. */
  area(): HTMLTextAreaElement | null;
  /** An upload failed (surfaces without the assets panel say so). */
  onError?(message: string): void;
}

/** The reference the picker inserts: the server's, or the selected text as
 * the label of a link (an image keeps its own). */
export function referenceFor(row: AssetRow, selected: string): string {
  return selected.trim() === "" || embedsAsImage(kindOf(row))
    ? assetReference(row)
    : referenceWithLabel(row, selected.trim());
}

export function selectedText(area: HTMLTextAreaElement): string {
  return area.value.slice(area.selectionStart, area.selectionEnd);
}

/** Replace `area`'s selection with `text`, leaving the caret after it. */
export function insertAtCaret(area: HTMLTextAreaElement, text: string, commit: (value: string) => void): void {
  area.focus({ preventScroll: true });
  replaceRange(area, area.selectionStart, area.selectionEnd, text, commit);
}

/** `insertAtCaret` for an asset reference: one that lands on a line of its
 * own gets the blank lines that make it a paragraph, so it embeds. */
export function insertReference(
  area: HTMLTextAreaElement,
  reference: string,
  commit: (value: string) => void,
): void {
  const { before, after } = padding(area.value, area.selectionStart, area.selectionEnd);
  insertAtCaret(area, before + reference + after, commit);
  if (after !== "") {
    const caret = area.selectionEnd - after.length;
    area.setSelectionRange(caret, caret);
  }
}

/** The blank lines a block at `start..end` needs around it; none when it
 * lands inside a line. */
export function padding(text: string, start: number, end: number): { before: string; after: string } {
  if (!ownLine(text, start, end)) return { before: "", after: "" };
  const above = text.slice(0, start).split("\n").at(-2) ?? "";
  const below = text.slice(end).split("\n")[1] ?? "";
  return { before: above.trim() === "" ? "" : "\n", after: below.trim() === "" ? "" : "\n" };
}

/** Is there nothing but `start..end` on its line? */
function ownLine(text: string, start: number, end: number): boolean {
  const before = text.slice(text.lastIndexOf("\n", start - 1) + 1, start);
  const after = text.slice(end).split("\n", 1)[0] as string;
  return (start === 0 ? "" : before).trim() === "" && after.trim() === "";
}

function replaceRange(
  area: HTMLTextAreaElement,
  start: number,
  end: number,
  text: string,
  commit: (value: string) => void,
): void {
  area.setSelectionRange(start, end);
  const edited =
    typeof document.execCommand === "function" &&
    (text === "" ? document.execCommand("delete") : document.execCommand("insertText", false, text));
  if (!edited) area.setRangeText(text, start, end, "end");
  commit(area.value);
}

// --- files ------------------------------------------------------------------

const PLACEHOLDER = /\[uploading .*?…\]\(\)/g;
// The placeholders of uploads on their way, on every surface: two files of
// one name must each find their own.
const pending = new Set<string>();

function placeholderFor(name: string, texts: string[]): string {
  for (let n = 1; ; n += 1) {
    const candidate = `[uploading ${name}${n === 1 ? "" : ` (${n})`}…]()`;
    if (!pending.has(candidate) && !texts.some((text) => text.includes(candidate))) return candidate;
  }
}

/** Sending `text` would store an upload's placeholder: ask first. One that
 * `saved` already has is the document's own text. */
export function placeholdersConfirmed(text: string, saved = ""): boolean {
  const fresh = (text.match(PLACEHOLDER) ?? []).filter((match) => !saved.includes(match));
  if (fresh.length === 0) return true;
  return confirm(`The text still has ${fresh.join(", ")}: a file that is not attached yet. Save it like this?`);
}

/** The files a paste or a drop carries. */
function filesOf(event: ClipboardEvent | DragEvent): File[] {
  const data = "clipboardData" in event ? event.clipboardData : event.dataTransfer;
  return Array.from(data?.files ?? []);
}

/** Attach the files of a paste or a drop to the surface's ticket and insert
 * their references at the caret. */
export function attachAndInsert(
  event: ClipboardEvent | DragEvent,
  area: HTMLTextAreaElement,
  surface: InsertSurface,
): void {
  const files = filesOf(event);
  if (files.length === 0) return;
  event.preventDefault();
  event.stopPropagation();
  attachFiles(files, area, surface, event.type === "paste");
}

/** A placeholder per file at the caret, replaced when its upload is in. One
 * file takes a selected text as its label (`referenceFor`); an upload that
 * fails leaves what its placeholder replaced. */
export function attachFiles(
  files: readonly File[],
  area: HTMLTextAreaElement,
  surface: InsertSurface,
  pasted = false,
): void {
  const names = files.map((file) => (pasted ? clipboardName(file).name : file.name));
  const placeholders: string[] = [];
  for (const name of names) placeholders.push(placeholderFor(name, [area.value, ...placeholders]));
  const selected = files.length === 1 ? selectedText(area) : "";
  const gap = ownLine(area.value, area.selectionStart, area.selectionEnd) ? "\n\n" : " ";
  insertReference(area, placeholders.join(gap), surface.write);
  files.forEach((file, i) => {
    void attach(surface, file, names[i] as string, placeholders[i] as string, selected);
  });
}

async function attach(
  surface: InsertSurface,
  file: File,
  name: string,
  placeholder: string,
  selected: string,
): Promise<void> {
  pending.add(placeholder);
  try {
    const row = await uploadQueue(surface.code, surface.ticket).add(file, { name }).result;
    replaceInDraft(surface, placeholder, referenceFor(row, selected));
  } catch (cause) {
    replaceInDraft(surface, placeholder, selected);
    // A cancelled upload is the human's own doing.
    if (!(cause instanceof DOMException && cause.name === "AbortError")) {
      surface.onError?.(`${name}: ${cause instanceof Error ? cause.message : String(cause)}`);
    }
  } finally {
    pending.delete(placeholder);
  }
}

/** Swap a placeholder wherever it is by now. A draft that closed, or whose
 * placeholder was deleted, is left alone: the asset is attached all the same. */
function replaceInDraft(surface: InsertSurface, placeholder: string, text: string): void {
  const value = surface.read();
  const at = value?.indexOf(placeholder) ?? -1;
  if (value === null || at === -1) return;
  const end = at + placeholder.length;
  const area = surface.area();
  if (area === null || area.value !== value) {
    surface.write(value.slice(0, at) + text + value.slice(end));
    return;
  }
  const { selectionStart, selectionEnd, scrollTop } = area;
  const moved = (offset: number): number =>
    offset <= at ? offset : offset >= end ? offset + text.length - placeholder.length : at + text.length;
  if (document.activeElement === area) {
    replaceRange(area, at, end, text, (next) => surface.write(next));
  } else {
    // Not "preserve": a caret at the placeholder's end would become a
    // selection of the whole reference, which the next insertion replaces.
    area.setRangeText(text, at, end);
    surface.write(area.value);
  }
  area.setSelectionRange(moved(selectionStart), moved(selectionEnd));
  area.scrollTop = scrollTop;
}

/** Make a textarea take pasted and dropped files. `surface` null (a deleted
 * ticket): a dropped file does nothing, and does not navigate the page. */
export function acceptFiles(surface: () => InsertSurface | null): Attachment<HTMLTextAreaElement> {
  return (area) => {
    const carriesFiles = (event: DragEvent): boolean => event.dataTransfer?.types.includes("Files") ?? false;
    const highlight = (on: boolean): void => void area.classList.toggle("tk-drop-target", on);
    const onPaste = (event: ClipboardEvent): void => {
      const target = surface();
      if (target !== null) attachAndInsert(event, area, target);
    };
    const onDragOver = (event: DragEvent): void => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      event.stopPropagation();
      const target = surface();
      if (event.dataTransfer !== null) event.dataTransfer.dropEffect = target === null ? "none" : "copy";
      highlight(target !== null);
    };
    const onDrop = (event: DragEvent): void => {
      highlight(false);
      if (!carriesFiles(event)) return;
      event.preventDefault();
      event.stopPropagation();
      const target = surface();
      if (target !== null) attachAndInsert(event, area, target);
    };
    const onDragLeave = (): void => highlight(false);
    area.addEventListener("paste", onPaste);
    area.addEventListener("dragenter", onDragOver);
    area.addEventListener("dragover", onDragOver);
    area.addEventListener("dragleave", onDragLeave);
    area.addEventListener("drop", onDrop);
    return () => {
      area.removeEventListener("paste", onPaste);
      area.removeEventListener("dragenter", onDragOver);
      area.removeEventListener("dragover", onDragOver);
      area.removeEventListener("dragleave", onDragLeave);
      area.removeEventListener("drop", onDrop);
    };
  };
}
