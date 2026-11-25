// Where a new project document goes (TCK-xrwq): the path that a folder and a
// name make, and why it cannot be one. The server decides (`docs::create`),
// and refuses more than can be known here; this says early what it would.

import { isMarkdownPath, nameOf } from "./docLinks.ts";

/** The path of `name` in `folder`, from the project root. A name without a
 * markdown ending gets one. `folders`: those that are there, which keep their
 * spelling; what is new is in the Unicode form git lists. */
export function newDocPath(folder: string, name: string, folders: ReadonlySet<string>): string {
  const at = folder.trim().replace(/^\/+|\/+$/g, "");
  const own = name.trim().normalize("NFC");
  if (own === "") return "";
  const file = isMarkdownPath(own) ? own : `${own}.md`;
  if (at === "") return file;
  return `${folders.has(at) ? at : at.normalize("NFC")}/${file}`;
}

/** The folders of `path` that are not there yet, outermost first. */
export function newFolders(path: string, folders: ReadonlySet<string>): string[] {
  const found: string[] = [];
  for (let end = path.indexOf("/"); end !== -1; end = path.indexOf("/", end + 1)) {
    const at = path.slice(0, end);
    if (!folders.has(at)) found.push(at);
  }
  return found;
}

const bytes = (text: string): number => new TextEncoder().encode(text).length;

/** Why no document can be created at `path`, as far as it shows here; null
 * when nothing speaks against it. */
export function newDocRefusal(
  path: string,
  { documents, taskDir }: { documents: ReadonlySet<string>; taskDir: string },
): string | null {
  const names = path.split("/");
  if (names.some((name) => name === "" || name === "." || name === "..") || path.includes("\\")) {
    return "That is not a path inside the project.";
  }
  if (/[\u0000-\u001f\u007f-\u009f]/.test(path)) return "There is a control character in it.";
  if (bytes(path) > 1024 || names.some((name) => bytes(name) > 255)) return "It is too long.";
  if (names.some((name) => name.trim() !== name)) return "A name in it starts or ends with a space.";
  if (names.some((name) => name.endsWith("."))) return "A name in it ends with a dot.";
  if (/^\.(?:md|markdown)$/i.test(nameOf(path))) return "It has no name before its ending.";
  const lower = path.toLowerCase();
  const tasks = taskDir.toLowerCase();
  if (
    lower.startsWith(".ticket/") ||
    names.some((name) => name.toLowerCase() === ".git") ||
    (tasks !== "" && lower.startsWith(`${tasks}/`))
  ) {
    return "The tickets' folder, .ticket and .git have no documents.";
  }
  return documents.has(path) ? "There is a document with that name." : null;
}
