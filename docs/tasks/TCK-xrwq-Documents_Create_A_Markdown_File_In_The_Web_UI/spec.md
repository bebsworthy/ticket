Create a markdown document from the Docs pages, in the working tree. No git command that changes anything, no rename, no delete.

## Core: `docs::create(root, task_dir, path, content)`

One function decides where a document may be made and makes it. In this order; every refusal leaves the disk as it was (no file, no temp file, no folder):

| The path | Answer |
|---|---|
| not plain and relative (empty, absolute, `..`, `.`, empty segment, NUL, `\`), or with a control character | 422 |
| a segment that starts or ends with a space, ends with a dot, or is over 255 bytes; a path over 1024 bytes | 422 |
| not `.md`/`.markdown` (any case), or nothing before it | 422 |
| in the task dir or `.ticket/`, or with a `.git` segment, in any case | 422 |
| the text is over 1 MiB (canonical) | 422 |
| no git, or no git repository | 422 |
| git ignores it, or a folder on the way: `.gitignore`, `.git/info/exclude`, the global excludes file; asked before anything of it is looked at, so an ignored file that is there and one that is not answer alike | 422 |
| a folder on the way is a symlink (wherever it leads: git lists nothing behind one), a file, a repository of its own or a submodule, or is there in another case | 422 |
| it exists: file, folder, symlink (also a dangling one), or another spelling the disk takes for the same | 409 `conflict`, `details {reason: "document_exists", path}` |
| `[docs] exclude` hides it (git's own pathspecs, tried in an empty scratch repository) | 422 |

The 422s are `invalid`, `<path> cannot be created here: <why>`. Leading dots are fine (`.claude/skills/x/SKILL.md`), agent files too (q-j4a3spb on TCK-pk5y).

Then: missing folders, a temp file in the last one, fsync, the folders and the ignore rules asked once more (the folders are the ones the temp file is in), a rename that never replaces (`persist_noclobber`), and a read of it by the path rule of `docs::read`. If git does not list it after all (another Unicode form, a rule that came in between) it is taken away again, and only if it is still the same file. Folders made are removed when nothing was created. Mode: the umask's. Bytes: the canonical text (LF, one final newline, no BOM).

## Wire

`POST …/docs/file` `{path, content}` → what `GET …/docs/file` answers. Same request guard, no project mutex. It was 405.

## UI

- "New document": a + beside the tree's filter, a link in the head of a folder page (its folder filled in), ⌘K. Address `/:code/docs/<folder>?new`.
- Two fields, folder (suggestions: the folders with documents; a missing one is made) and name (`.md` is added when it has no markdown ending), the path that comes out and why it is refused. Below, the document editor: source, preview, Save, Revert, Done, ⌘S.
- Nothing is on disk before the first save. Text and place are kept as a draft per project; leaving asks.
- A refused save says why under the fields and keeps the draft; a taken name can be changed and saved again.
- After the save the document's page replaces the address. What was typed while the save was under way is an unsaved edit of the new document.

## Tests

Engine: the table, what a refusal leaves behind, a failed write, concurrent creates, a swapped parent, list as postcondition, git untouched. Server: route, errors table, guard. SPA: paths, page. e2e: create in a new folder, collision, refusal, draft, phone.

## Docs

SPEC §1, §7 (Documents, "What can be written"), version, CHANGELOG, README, ARCHITECTURE, CONVENTIONS. (The `serve` stderr line already says it: "can read and change … the markdown files".)
