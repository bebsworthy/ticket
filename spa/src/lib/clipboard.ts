// Copying text (TCK-vrm8). `navigator.clipboard` exists in a secure context
// only: not under a host name served over plain http, which is how a phone
// opens `ticket serve` through a tunnel (SPEC §7 "Request boundary").
// `document.execCommand("copy")` still works there, inside a user gesture.

/** Put `text` on the clipboard, or reject; the caller then shows it. */
export async function copyText(text: string): Promise<void> {
  // The DOM types promise it everywhere.
  const clipboard = navigator.clipboard as Clipboard | undefined;
  if (clipboard) await clipboard.writeText(text);
  else if (!copySelected(text)) throw new Error("the browser refused to copy");
}

/** Copy through a selection of our own: no field and no focus move, so a
 * dialog's focus trap has nothing to react to. The `copy` event carries the
 * exact bytes; a browser that fires none copies the selected text. */
function copySelected(text: string): boolean {
  if (typeof document.execCommand !== "function") return false;
  const source = document.createElement("span");
  source.textContent = text;
  source.setAttribute("aria-hidden", "true");
  source.style.cssText = "position: fixed; top: 0; clip-path: inset(50%); white-space: pre; user-select: text";
  source.style.setProperty("-webkit-user-select", "text");
  const onCopy = (event: ClipboardEvent): void => {
    if (!event.clipboardData) return;
    event.clipboardData.setData("text/plain", text);
    event.preventDefault();
    event.stopPropagation();
  };
  const selection = getSelection();
  const before = Array.from({ length: selection?.rangeCount ?? 0 }, (_, i) => selection!.getRangeAt(i).cloneRange());
  document.body.append(source);
  selection?.selectAllChildren(source);
  document.addEventListener("copy", onCopy, { capture: true, once: true });
  try {
    return document.execCommand("copy");
  } finally {
    document.removeEventListener("copy", onCopy, { capture: true });
    source.remove();
    selection?.removeAllRanges();
    for (const range of before) selection?.addRange(range);
  }
}
