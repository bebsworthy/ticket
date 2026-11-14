## Goal

Give concurrent writers (several agents in worktrees, or a human in the SPA next to an agent on the CLI) three coordination primitives. Today every write is last-write-wins and authorless (`update_with` doc: "Last-write-wins (SPEC §10)"; SPEC §4.2: "Author-blind by design").
1. **Actor**: who did it, recorded on status-history entries (creation included), comments and question events, then mirrored.
2. **Stale-write check**: an optional `expect_revision` on update and content writes, answered with a Conflict when stale. The SPA always sends it.
3. **Assignee and atomic claim**: an `assignee:` frontmatter field, `task <ID> claim` / `ticket next --claim` (assignee plus `doing` in one guarded UPDATE), and `unclaim` (compare-and-set on the assignee).

## Design

**Actor resolution (`crate::actor`, new).** Use `TICKET_ACTOR` (trimmed) if set, else `git -C <root> config --get user.name`, else none (recorded as null, never an error, except for `claim`/`unclaim`, which need an identity: Invalid, "set TICKET_ACTOR or git config user.name").
- **Decision: a subprocess, not reading the git config files.** `user.name` resolution means system, `$XDG_CONFIG_HOME/git/config`, `~/.gitconfig`, `GIT_CONFIG_GLOBAL`, `include`/`includeIf "gitdir:"` and the repo config, and a hand parser would get includeIf wrong. `worktree.rs` reads files because it runs on **every** call. The actor is needed only on mutation paths, which carry no perf budget (show/list/search/sync are the budgets), and it is cached per root in a `OnceLock<Mutex<HashMap<PathBuf, Option<String>>>>`, so the server pays once per project.
- **Validation:** one line, no control characters, at most 100 chars. An invalid `TICKET_ACTOR` is Invalid (exit 1) on the mutation that needs it.

**Where the actor lands (storage).** `StatusEntry` gains `actor: Option<String>`. Its token stays space-free (the storage column and the mirror both split on whitespace): `status@at` or `status@at@<actor>`, with the actor percent-encoded (`%`, space, `@`, controls). `StatusEntry::parse_token` splits at the second `@`. Entries without an actor keep their exact bytes, so **no existing revision moves**. The creator is `status_history[0].actor`, with no separate field. Comments get `comments.actor`. Questions get `asked_by`, `answered_by` (answer or approve), `resolved_by` and `revised_by` (reopen). TCK-qwtq (a blocker, so already landed) reserves the `by` key on every `discussion.jsonl` event; this ticket fills it, and these columns are the replay fold of `by`. Do not add an `actor` key: TCK-qwtq treats unknown keys as a conflict.

**Assignee.** `Ticket.assignee: Option<String>` with the same validation as the actor. Mirror: the line `assignee: <name>` is its own blank-line-separated group after `rank:` (TCK-1qtv/0133 layout) and is **omitted when null** (the `history:` precedent), so no existing file changes bytes. Import: `RawFrontmatter`/`ParsedTicketMd` gain `assignee`. A changed value, or a removed line, sets or clears it through the import patch. Adoption takes it.
- **Revision:** `hashes::revision` appends `\x1f<assignee>` **only when `Some`**. Unassigned tickets keep byte-identical revisions (the "empty set = identical bytes" rule from the TCK-4kfv asset fold).
- Why it is in the revision: it is mirror-importable (the §4.1 rule: "the metadata stream covers every mirror-importable field"); the import decision (`decide_drifted_file` step 3) compares revisions, so an uncovered field would hide a DB-side claim from drift detection; the SSE watcher's per-ticket revision fingerprint then announces claims for free; and a concurrent claim makes another writer's `expect_revision` stale, as it should.

**Stale-write check.**
- The patch JSON accepts `expect_revision` (a string). It is a precondition, not a field: `PATCH_FIELDS` stays the field list plus `assignee`, and the unknown-key error names it among the accepted keys.
- `update_ticket_tx` already runs inside `BEGIN IMMEDIATE` after `require_ticket`. Right after the deleted check, `old.revision != expected` returns `Conflict` ("<ID> changed since revision <exp> (now <cur>) — re-read and retry") with details `{expected_revision, current_revision}`. Exit 1 on the CLI; on HTTP it is **409 with `ok:false`, code `conflict`**, which is distinct from needs-attention 409 `ok:true`, and the SPA already separates the two (`ApiError` vs `ConflictError` in `api/envelope.ts`).
- Rank-only writes never move the revision, so a concurrent drag is not "stale". That is by design: order is not content.
- **Content writes too:** the SPA editor save (`PUT /api/tasks/{id}/desc|spec`) is the biggest lost-update vector. `ContentBody` gains an optional `expect_revision` (still `deny_unknown_fields`), and `content_with` and `Store::set_ticket_content` take `expect_revision: Option<&str>`, checked inside their existing transaction. The content GET JSON gains `revision` (additive).
- The CLI `desc|spec set` stays as it is: adding a flag would be a CLI-tree change with no requester.

**Claim / unclaim.** `TicketPatch` gains `assignee: Option<Option<String>>`, `expect_revision: Option<String>` and `expect_assignee: Option<Option<String>>` (the CAS guard). When the guard is set, the final `UPDATE tickets … WHERE id = ?11` gets `AND assignee IS ?14`, and **`execute`'s rows-affected count is the verdict**: 0 means roll back and return Conflict "<ID> is already claimed by <name>" with details `{assignee}`. The single guarded UPDATE is authoritative even though `BEGIN IMMEDIATE` already serializes writers.
- `claim` builds the patch `{status: doing, assignee: actor, expect_assignee: None}`. "Only when unassigned" is strict: a ticket already claimed by the **same** actor also loses, because agents sharing one git `user.name` must not both "win". A closed ticket is Invalid.
- `unclaim` builds `{assignee: null, expect_assignee: actor}`. An unassigned ticket is a no-op (exit 0). Someone else's claim is a Conflict (exit 1). The status is untouched (use `move todo`).
- `next` now skips assigned tickets, with the note `skipped <ID>: assigned to <name>` (same channel as blocked). `next --claim` claims the pick; on a lost claim it tries the next eligible ticket in `next` order and exits 1 only when none is left (decided). TCK-mawc's `next --stream` does not inherit this retry: it never skips ahead inside a stream.
- An actor-stamped status entry rides `update_ticket_tx`, which gains `actor: Option<&str>`. The import path passes `None`, because history comes from the file.

**SPA.**
- `taskUpdate` callers in `Detail.svelte` (`saveTitle`, `patchMeta`) send `expect_revision: show.data.ticket.revision`. Meta patches are **serialized** per ticket through a small promise queue (`lib/writeQueue.ts`), so a quick status-then-theme pair does not trip its own revision.
- `EditorPane` (`lib/editor.svelte.ts`) gains `loadedRevision`, set by `onServerContent(content, revision)` when it adopts content (load, clean refetch, `markSaved`, `revert`). A dirty pane keeps its old `loadedRevision` while `base` moves.
- `save(pane)` sends it. On a stale Conflict the draft is kept, `pane.stale = true`, and a toast says "changed elsewhere — reload sources, or save again to overwrite". A save made while `stale` is the explicit overwrite and sends the current revision.
- `Board.svelte` moves send the row's revision. On a stale result the card snaps back, the lists are invalidated, and a toast appears.
- Assignee shows as a chip on cards and in Detail's meta list, as a read-only display. Editing is through the CLI or `update`.

## Files & functions (verified)

- `src/actor.rs` (new); `src/model/mod.rs` (`Ticket.assignee`, `StatusEntry.actor` + `token`/`parse_token`, `Comment`/question views); `src/hashes.rs` (`revision`).
- `src/store/schema.rs`: one migration (next free version after TCK-17w7's): `ALTER TABLE tickets ADD COLUMN assignee TEXT; ALTER TABLE comments ADD COLUMN actor TEXT; ALTER TABLE questions ADD COLUMN asked_by TEXT;` and likewise for `answered_by`, `resolved_by`, `revised_by`. Bump `STORAGE_SCHEMA_VERSION` in `consts.rs`.
- `src/store/tickets.rs`: `TicketPatch`; `update_ticket`/`update_ticket_imported`/`update_ticket_tx` (guard, actor, assignee); the `TICKET_COLUMNS` consts, `require_ticket`, both `INSERT INTO tickets`, `map_ticket`; `create_ticket_tx` (stamps the creation entry's actor); `set_ticket_content` (expect_revision). Also `src/store/mod.rs:261`'s column list, `store/comments.rs::add_comment`, and `store/questions.rs` add/answer/approve/resolve/reopen.
- `src/task/mod.rs`: `parse_patch`, `PATCH_FIELDS`, `update_with`, `content_with` (+ GET `revision`), new `claim_with`/`unclaim_with` + `cmd_*`. `src/task/order.rs::next_with` (skip assigned, `claim`). `src/comments.rs::add_with`, `src/questions.rs` `*_with`.
- `src/cli/mod.rs`: `TaskIdCommand::Claim`, `TaskIdCommand::Unclaim`, `Commands::Next { claim }`, the `Update` doc (drop "Last-write-wins … no optimistic locking"; document `assignee`/`expect_revision`), and the per-ticket command lists in the `Task` and `TaskTarget` docs. `src/main.rs` dispatch. `src/skill/SKILL.md`: claim etiquette and `TICKET_ACTOR` for agents.
- `src/mirror/mod.rs` (`render_ticket_md_with_parent`: the `assignee:` line); `src/mirror/import.rs` (`RawFrontmatter`, `ParsedTicketMd`, `apply_ticket_md`, `adopt_dir`).
- `src/render/mod.rs`: the `ticket_show` header gets `· assignee: <name>` when set; question blocks and comment rows get `· by <actor>` when set; bump `MD_FMT_VERSION`.
- `src/server/api.rs`: `ContentBody`, `content_run`, and the routes `POST /api/tasks/{id}/claim|unclaim` (CLI parity). `task_update` already forwards the raw patch.
- SPA: `api/types.ts` (`Ticket.assignee`, `ContentData.revision`), `api/tasks.ts` (`contentSet(…, expectRevision?)`, `taskClaim`), `lib/editor.svelte.ts`, `lib/writeQueue.ts` (new), `routes/Detail.svelte`, `routes/Board.svelte`, and the card component. Rebuild `dist` with `just spa`.

## Contract changes

- SPEC: §1 non-goals drop "authorship tracking (the model is author-blind)". §4.1 gains `assignee` and states the revision rule. §4.2/§4.3 replace "Author-blind by design" with the actor fields. §5.2 gets the `assignee:` line and the history-token actor suffix. §6 gets `claim`/`unclaim`/`next --claim` and replaces "no optimistic locking". §7 gets the 409 `ok:false` stale shape and the claim routes. §10 replaces "Last-write-wins in v1; … v2 candidate". ARCHITECTURE §5 "Concurrency". CHANGELOG line in the same commit.
- CLI tree/help changes (claim, unclaim, `--claim`, the update help) update `tests/cli_tree.rs` and `cli_exec.rs`'s help-path list. New goldens (`show-assigned.md`, actor variants of `question-list-open.md`/`show-comments.md`) are paired with an `MD_FMT_VERSION` bump in the same diff. Migration and `STORAGE_SCHEMA_VERSION`.

## Test plan

- **Store:** an `expect_revision` match succeeds and a stale one returns Conflict with nothing written, for both update and content; a rank-only change does not stale it; claim on an unassigned ticket, on one held by another actor, on one held by the same actor, and on a closed ticket; the unclaim CAS cases. `tests/hashes.rs` pins that an unassigned ticket's revision is unchanged from the pre-migration vector.
- **Race (real processes):** spawn 8 `ticket task X claim` processes with distinct `TICKET_ACTOR`s against one hermetic project. Exactly one exits 0, the rest exit 1, and the final `assignee` is the winner. Same for `next --claim`.
- **Actor:** a `TICKET_ACTOR` override; the git fallback in a temp repo with a local `user.name` (`HOME` set to a tempdir and `GIT_CONFIG_NOSYSTEM=1`, so the developer's config never leaks); none results in null; an invalid value is rejected.
- **Mirror:** `assignee:` round-trip, omitted when null (an existing file stays byte-stable), hand-edit import, adoption; history tokens with an encoded actor survive parse → render.
- **API (`tests/api.rs`, `parity.rs`):** a stale PATCH returns 409 `ok:false` code `conflict`; a stale content PUT; claim routes match the CLI.
- **Playwright (`e2e/stale.spec.ts`, own hermetic fixture server, the `board.spec.ts` spawn pattern, never the dogfood):** open Detail, edit the description, run `desc set` from the CLI via `execFileSync`, save. The stale toast appears, the draft is kept, the second save overwrites, and the CLI shows the SPA's text. Same flow for the title. Vitest covers `writeQueue` ordering and `EditorPane.loadedRevision`.
- `scripts/e2e-loop.sh` (touches the mirror format).

## Step order

1. Migration, model, `actor.rs`, revision rule (hash vectors first).
2. Store guard plus `expect_revision`, then `claim`/`unclaim` cores, then the race test.
3. CLI (`update` key, claim, unclaim, `next --claim`) with help, tree tests, and SKILL.md.
4. Actor plumbing into history, comments and questions; render additions, goldens and `MD_FMT_VERSION`.
5. Mirror `assignee:` line and the import.
6. API (content `expect_revision`, claim routes), then SPA, Playwright, `just spa`.
7. SPEC, ARCHITECTURE and CHANGELOG.

## Risks

- Agents in worktrees of one repo share `user.name`. The worktree default actor `<user.name> (<worktree dir>)` tells them apart; agents in the main checkout read as the human unless they set `TICKET_ACTOR` (the SKILL.md guidance). The strict claim keeps them from double-claiming either way.
- Assigning a ticket moves its revision, which re-embeds it under `--features embeddings` (rare, accepted) and stales any open SPA editor's revision (by design).
- `git config` subprocess latency on mutation paths (one call per process per root). Revisit if a write-path perf budget is ever added.
- Old binaries reject `assignee:` and actor-suffixed history tokens as parse conflicts. Any format addition has the same effect; TCK-9rzk's driver falls back to the line merge on them.

## Resolved questions (2026-11-13)

Decided by the owner; where the text above says otherwise, these win.

- **Worktree default actor:** inside a linked worktree with no `TICKET_ACTOR`, the actor is `<user.name> (<worktree dir name>)`.
- **`next --claim` race:** on a lost claim it tries the next eligible ticket in `next` order until one succeeds; it exits 1 only when the ready list is exhausted.

## Layout note (2026-11-13)

`assignee:` is its own blank-line-separated group in `ticket.md` (TCK-1qtv layout decision), after `rank:` (TCK-an1q) and still omitted when null. A claim changes both the `status` group and `assignee`. Two clones claiming the same ticket therefore conflict on `assignee:`, which is the intended outcome: a contested claim must not merge silently.
