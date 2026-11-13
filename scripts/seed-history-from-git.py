#!/usr/bin/env python3
"""Seed `history:` blocks from git (TCK-0118, one-off).

Tickets whose moves predate TCK-0118 have no recorded status history. In a
git-tracked project the mirror's own commits remember it: every commit of a
`<task_dir>/<ID>-<Slug>/ticket.md` carries that moment's `status:` (and,
since TCK-0108, `status_changed:`). This walks `git log --follow` of each
ticket.md lacking a `history:` block (directories move on title change —
--follow tracks the renames), rebuilds the status sequence, and writes it
into the file's frontmatter. `ticket sync` then imports it like any other
hand edit (the history replaces the empty one; the import validates it).

Rules:
- the first committed version contributes its status at `created:`;
- each later version whose status differs adds an entry at its
  `status_changed:` when that stamp moved, else at the commit time (UTC);
- the working tree (uncommitted moves) is the final version;
- the last entry is pinned to the file's current `status:` +
  `status_changed:` (the import requires it — a pre-TCK-0108 file without
  the line uses `closed:` else `modified:`, the v8 backfill rule the
  database applied, else `created:` — TCK-0129 files carry no
  `modified:` line), earlier stamps are clamped so the list never goes
  backwards, and consecutive repeats collapse.
Granularity is per commit: moves between two commits collapse to the
committed state. A ticket git only ever saw in its current status (filed
and closed in one commit, or never moved) is skipped: a one-entry history
says no more than the timeline already shows for an unrecorded ticket,
and would claim a 0 cycle time. Importing a history-only edit keeps the
ticket's `modified` stamp, so each seeded file changes by its `history:`
block only (TCK-0129 removed the `revision:` and `modified:` lines from the
file; older commits still carry them and are read as before).

Usage (from the project root, or pass it):
    scripts/seed-history-from-git.py [ROOT] [--task-dir docs/tasks] [--write]
Without --write it only prints the planned history per ticket (dry run).
Then: `ticket sync` (exit 0 = every seeded file imported).
"""

import argparse
import datetime as dt
import os
import re
import subprocess
import sys

FRONT_KEY = re.compile(r"^([a-z_]+):\s*(.*)$")


def git(root, *args):
    return subprocess.run(
        ["git", "-C", root, *args],
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def frontmatter(text):
    """The `key: value` scalars of a ticket.md frontmatter (lists skipped)."""
    if not text.startswith("---\n"):
        return {}
    end = text.find("\n---\n", 4)
    if end < 0:
        return {}
    fields = {}
    for line in text[4:end].split("\n"):
        match = FRONT_KEY.match(line)
        if match:
            value = match.group(2).strip()
            if len(value) >= 2 and value[0] == value[-1] == "'":
                value = value[1:-1].replace("''", "'")
            fields[match.group(1)] = value
    return fields


def utc(stamp):
    """A git ISO-8601 commit time → the canonical `2026-08-24T18:00:00Z`."""
    moment = dt.datetime.fromisoformat(stamp.replace("Z", "+00:00"))
    return moment.astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def versions(root, rel_path):
    """(commit time, file text) for every commit of the file, oldest first,
    following renames."""
    log = git(
        root,
        "log",
        "--follow",
        "--format=%x00%H%x09%cI",
        "--name-only",
        "--",
        rel_path,
    )
    out = []
    for chunk in log.split("\x00")[1:]:
        lines = [line for line in chunk.split("\n") if line.strip()]
        if len(lines) < 2:
            continue
        sha, when = lines[0].split("\t")
        path_then = lines[-1]
        try:
            text = git(root, "show", f"{sha}:{path_then}")
        except subprocess.CalledProcessError:
            continue  # a deletion commit — nothing to read
        out.append((utc(when), text))
    out.reverse()
    return out


def plan(root, rel_path, current_text):
    current = frontmatter(current_text)
    status = current.get("status")
    # Pre-TCK-0108 files lack `status_changed:`; the database backfilled
    # it from `closed`, else `modified` (v8) — pin to the same moment. A
    # TCK-0129 file has no `modified:`; `created` is the last fallback.
    stamp = (
        current.get("status_changed")
        or current.get("closed")
        or current.get("modified")
        or current.get("created")
    )
    if not status or not stamp:
        return None, "no status / status_changed / modified / created line"
    entries = []  # [status, at]
    last_stamp = None
    history = versions(root, rel_path) + [(None, current_text)]
    for index, (when, text) in enumerate(history):
        fields = frontmatter(text)
        state = fields.get("status")
        if not state:
            continue
        if not entries:
            at = fields.get("created") or when or stamp
            entries.append([state, at])
        elif state != entries[-1][0]:
            moved = fields.get("status_changed")
            at = moved if moved and moved != last_stamp else (when or stamp)
            entries.append([state, at])
        last_stamp = fields.get("status_changed")
    if not entries or entries[-1][0] != status:
        entries.append([status, stamp])
    entries[-1][1] = stamp
    for i in range(len(entries) - 2, -1, -1):  # never backwards
        if entries[i][1] > entries[i + 1][1]:
            entries[i][1] = entries[i + 1][1]
    collapsed = []
    for state, at in entries:
        if collapsed and collapsed[-1][0] == state:
            continue
        collapsed.append([state, at])
    return collapsed, None


def insert_history(text, entries):
    """Insert the block after `status_changed:` (else `closed:` — a
    pre-TCK-0108 file; the regeneration after import lands canonical
    order either way)."""
    block = "history:\n" + "".join(f"- {s}@{a}\n" for s, a in entries)
    lines = text.split("\n")
    for anchor in ("status_changed:", "closed:"):
        for i, line in enumerate(lines):
            if line.startswith(anchor):
                lines.insert(i + 1, block.rstrip("\n"))
                return "\n".join(lines)
    raise ValueError("no status_changed:/closed: line")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("root", nargs="?", default=".")
    parser.add_argument("--task-dir", default="docs/tasks")
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()
    root = os.path.abspath(args.root)
    task_dir = os.path.join(root, args.task_dir)
    # Git paths are case-sensitive; a case-insensitive filesystem (macOS)
    # can keep a directory under an older spelling than git tracks (a
    # retitle that only changed case) — resolve each file to git's spelling.
    tracked = {
        path.lower(): path
        for path in git(root, "ls-files", "--", args.task_dir).splitlines()
    }
    seeded = skipped = 0
    for name in sorted(os.listdir(task_dir)):
        path = os.path.join(task_dir, name, "ticket.md")
        if not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8") as handle:
            text = handle.read()
        if re.search(r"^history:", text.split("\n---\n", 1)[0], re.M):
            skipped += 1
            continue
        rel = os.path.relpath(path, root)
        rel = tracked.get(rel.lower(), rel)
        entries, problem = plan(root, rel, text)
        if problem:
            print(f"skip  {rel}: {problem}", file=sys.stderr)
            skipped += 1
            continue
        if len(entries) < 2:
            print(f"skip  {rel}: git only saw it as {entries[0][0]}", file=sys.stderr)
            skipped += 1
            continue
        tokens = " ".join(f"{s}@{a}" for s, a in entries)
        print(f"{'seed ' if args.write else 'plan '} {name}: {tokens}")
        if args.write:
            with open(path, "w", encoding="utf-8") as handle:
                handle.write(insert_history(text, entries))
        seeded += 1
    verb = "seeded" if args.write else "would seed"
    print(f"{verb} {seeded}, skipped {skipped}", file=sys.stderr)
    if args.write and seeded:
        print("next: ticket sync", file=sys.stderr)


if __name__ == "__main__":
    main()
