//! The markdown output contract (SPEC §6, frozen by TCK-0009): stable
//! section order, always-visible ID, token-lean tables. Agents may parse
//! this output, so it must not churn between releases — every render here
//! is pinned byte-for-byte by the golden files under
//! `crates/ticket/tests/golden/`, generated from the deterministic fixture
//! project in `tests/common/` (fixed timestamps, no clock reads). Changing
//! any golden requires bumping [`MD_FMT_VERSION`] in the same change
//! (enforced by `scripts/check-goldens.sh` from CI and the justfile).
//!
//! Contract decisions frozen here (logged in the TCK-0009 journal):
//! - `show` header: `# <ID> · <Title>      [STATUS]` (six spaces before the
//!   bracket; status uppercased). Absent theme/release render `-` (they are
//!   fixed segments of the meta line, unlike relations, which are omitted
//!   entirely when empty). The TCK-0041 `· priority: <word>` segment is
//!   gone again since TCK-0080 (the field was removed).
//! - Dates in markdown headers are `YYYY-MM-DD` (`modified` adds `HH:MM`);
//!   full ISO timestamps appear in `--json` only. Mutation feedback lines
//!   (`changed:`, tombstone, content summary) keep full precision — they
//!   verify writes, not describe state.
//! - Relations lines carry the target title inline, truncated to
//!   [`INLINE_TITLE_WIDTH`] chars with `…` (the TCK-0007 links-view rule,
//!   now the one contract-wide width). `blocks`/`blocked-by` share one line
//!   (`·`-separated), `related` gets its own; empty relations are omitted
//!   entirely (no `related: -`).
//! - Counts line: question ids appear in parentheses only when the count
//!   is positive; comments always render a bare count (the frozen sketch
//!   shows `open comments: 1` with no id list). The revision is the full
//!   16 hex.
//! - `## Spec summary` body: `<N> lines · hash <8 hex>` (line count of the
//!   canonical spec, 8-char prefix of `spec_hash`); the full body travels
//!   via `ticket task <ID> spec get`. `## Report summary` (TCK-z7vr) is the
//!   same line for the report, rendered ONLY when there is one.
//! - `## Comments on description` / `… on spec` / `… on report` sections
//!   (TCK-0013, SPEC §4.2) render ONLY when the ticket has comments on that target
//!   (comment-free tickets keep the exact pre-TCK-0013 bytes). Open comments
//!   render as a quote line + body; closed collapse to one summary line;
//!   drifted anchors replace the range with `(drifted · @hash)` and drop the
//!   quote — a visible state, never an error.
//! - Question renders (TCK-0015, SPEC §4.3) are additive surfaces, not part
//!   of `task show`: `question list`'s heading/table (suggestion hint
//!   `2 (0 approved)`, bare `0` when none), and the shared updated-object
//!   block `## <qid> · <status>` (checkbox suggestions, `> **Answer**
//!   (<date>): <text>` blockquote) — the same block `questions.md` renders
//!   per open/answered question. A reopened question's heading gains
//!   ` · revised <YYYY-MM-DD HH:MM>` (TCK-0106, additive), an edited one
//!   ` · edited <YYYY-MM-DD HH:MM>` (TCK-sydn, additive).

use crate::comments::{is_drifted, ReanchorReport};
use crate::model::{Asset, Comment, Ticket, TicketStatus};
use crate::query::tree::Line;
use crate::status_notes::{self, StatusNote};
use crate::store::{
    ContentTarget, LinkEntries, ListedTicket, ProjectQuestion, QuestionView, TicketCounts,
};

/// Version of the CLI's markdown output contract (SPEC §6): agents may
/// parse markdown output, so its shape must not churn between releases;
/// bumping this constant signals a breaking change to the contract and must
/// co-occur with re-pinned golden files (`scripts/check-goldens.sh`
/// enforces the pair). `1` since TCK-0009 froze the contract (the constant
/// lived in `consts` with value 0 while the renders were provisional).
/// TCK-0013's `## Comments on …` sections are **additive** — they render
/// only when a ticket has comments, so every comment-free ticket's output
/// is byte-identical to before — and MD_FMT_VERSION deliberately stays `1`
/// (this ticket's spec): the only re-pinned golden (show-full.md) gains
/// sections additively, with this paragraph as the paired marker the
/// governance grep looks for.
/// TCK-0016's `ticket search` output is likewise **additive** — a brand-new
/// surface (search-basic.md, search-empty.md pin it), no existing render
/// changes — and MD_FMT_VERSION stays `1` for the same reason, with this
/// paragraph as the paired marker.
/// TCK-0041's priority is **additive in shape, not in bytes**: the show
/// meta line gains a segment only when priority is set (unprioritized
/// tickets render byte-identically), but the revision hash widened its
/// meta stream (see `hashes.rs`), so the 16-hex `revision:` values inside
/// existing goldens changed and the goldens were re-pinned — a value
/// change behind an unchanged parse shape, so MD_FMT_VERSION stays `1`,
/// with this paragraph as the paired marker.
/// TCK-0064's `ticket task <ID> brief` is a brand-new additive surface —
/// the paste-ready agent briefing, pinned by brief-full.md /
/// brief-minimal.md and touching no existing render — so MD_FMT_VERSION
/// stays `1`, with this paragraph as the paired marker.
/// TCK-0080 **removes a render segment and changes values**: the `·
/// priority: <word>` meta segment is gone (the field was removed from
/// every surface) and the revision hash shrank its meta stream (see
/// `hashes.rs`), so the 16-hex `revision:` values inside existing goldens
/// change again — the contract shape narrows, so MD_FMT_VERSION moves to
/// `2` with the re-pinned goldens.
/// TCK-0086's `## Assets` section is **additive** — it renders only when a
/// ticket has live assets (the comment-section convention), so every
/// asset-free ticket's output stays byte-identical; the new `asset list`
/// surface (asset-list.md) pins separately. Asset adds deliberately do NOT
/// move the revision (see `hashes.rs`: siblings never do), so no existing
/// golden's values shift. MD_FMT_VERSION stays `2`, with this paragraph as
/// the paired marker the governance grep looks for.
/// TCK-0106's ` · revised <date>` question-heading suffix is likewise
/// **additive** — it renders only on a reopened question, so every existing
/// golden stays byte-identical and the new question-revised.md pins it;
/// MD_FMT_VERSION stays `2` (this line is the paired marker).
/// TCK-0108 is the TCK-0041 case again — **values, not shape**: no render
/// changes (q-000030: time-in-status is board + JSON only), but the
/// revision hash gained a `status_changed_at` slot (see `hashes.rs`), so
/// the 16-hex `revision:` values inside existing goldens were re-pinned.
/// MD_FMT_VERSION stays `2`, with this paragraph as the paired marker.
/// TCK-0116 **changes the shape**: the `task <ID> links` view gains two
/// always-present lines (`parent:` / `children:`, `-` when empty), so every
/// links-view render changes — plus additive surfaces (show's family line
/// and the brief's `## Parent` section render only when a ticket has a
/// parent or children) and the list's `Rel` count now includes parent and
/// child edges. MD_FMT_VERSION moves to `3` with the re-pinned goldens.
/// TCK-0118 is the TCK-0108 case again — **values, not shape**: the
/// status history is mirror + JSON only (no markdown output change), but
/// the revision hash gained a `status_history` slot, so the `revision:`
/// values inside existing goldens were re-pinned. MD_FMT_VERSION stays
/// `3`, with this paragraph as the paired marker.
/// TCK-0122 **changes the shape**: the `ticket list` table gains a leading
/// `#` column (the ticket's 1-based position in its board column, `-` for
/// closed and deleted rows) and sorts by board order by default; the new
/// `order` / `next` commands reuse the list and show renders.
/// MD_FMT_VERSION moves to `4` with the re-pinned list goldens.
/// TCK-0128 **changes the shape and the values**: ticket ids become hash
/// ids (`TCK-k3v9` — every fixture id, and with it every revision, moves),
/// and the show view's meta line gains ` · was <legacy id>` on a migrated
/// ticket. MD_FMT_VERSION moves to `5` with every golden re-pinned.
/// TCK-0131 **changes the values and one shape**: comment and question
/// ids become random (`c-7k2m9xq`, `q-7k2m9xq` — the fixture's legacy rows
/// are backfilled to content-derived ids, every id-printing golden moves),
/// lists order by creation stamp instead of id, and `comment add` prints
/// the new id alone on line 1 before the block. MD_FMT_VERSION moves to
/// `6` with the re-pinned goldens.
/// TCK-0132 **adds a line kind** to the `ticket sync` report — `purged:`,
/// one line per ticket another clone purged that this run purged here too
/// ([`sync_purged_line`], pinned by sync-purged.md) — and import lines may
/// carry a ` (cycle: A → B → A)` segment or a bare ` · added`/` · removed`
/// verb (theme files). MD_FMT_VERSION moves to `7` with the new golden.
/// TCK-0137 **adds segments**: the show meta line gains ` · assignee:
/// <name>` on an assigned ticket, a comment block's status line and a
/// question block's heading gain ` · by <actor>` when the actor is known,
/// a question's answer quote gains ` · by <actor>` inside its parenthesis,
/// and `changed:` gains an `assignee:` entry. Records without an actor
/// render the exact earlier bytes; MD_FMT_VERSION moves to `8` with the
/// new goldens (show-assigned.md, show-comments-actor.md,
/// question-block-actor.md).
/// TCK-0138 **adds surfaces**: `ticket plan` (the plan in its `plan set`
/// input format — `## <name> [after …]` headings, a `state:` line per
/// stream, `- <ID> · <status>[ · current][ · assignee: X][ · blocked by
/// …] · <title>` items, struck-through `~~ID~~` soft-deleted items, the
/// `# Unplanned todo` list), `plan ready`, and the `next --stream`
/// `next: nothing — …` lines (rendered in `crate::plan`). No existing
/// render changes; MD_FMT_VERSION moves to `9` with the new goldens
/// (plan-show.md, plan-ready.md, plan-empty.md).
/// TCK-47ms **removes a command**: `ticket migrate ids` leaves the CLI
/// tree. No markdown render changes, but the root help is now pinned
/// (root-help.txt, root-help-embeddings.txt), so the visible command tree
/// is a golden-enforced contract; MD_FMT_VERSION moves to `10` with them.
/// TCK-5akk **pins without changing**: every `--help` page below the root,
/// stage-two `task <ID> …` included, is golden-pinned (help-tree.txt), and
/// the mirror byte pins move under `golden/mirror/` (ticket.md full / empty
/// / tombstone, history.log, the no-questions questions.md), putting the
/// mirror file format under the same governance (SPEC §5.2). No render or
/// help text changes; MD_FMT_VERSION stays `10`, with this paragraph as the
/// paired marker.
/// TCK-97av **adds segments** for the rich question model: a question
/// block's heading gains ` · blocking` / ` · multiple choice`, its context
/// follows the question text, option lines gain ` *(recommended)*` /
/// ` *(default if unanswered)*` and their detail as a list continuation;
/// the `question list` table gains a `**blocking** · ` prefix and ` ·
/// multiple` / ` · default N` hints; the show counts line reads `q-…
/// blocking`. A question without the new fields renders the exact earlier
/// bytes; MD_FMT_VERSION moves to `11` with the new goldens
/// (question-block-rich.md, questions-md-rich.md, question-list-rich.md,
/// show-blocking.md).
/// TCK-vhsa **adds a surface and changes help text**: `question add`
/// reads markdown too, so its help (short line and a new long paragraph)
/// and the `question` page's command line change (help-tree.txt), and its
/// output gains one `image <source> → assets/<file> (<asset>[, already
/// attached])` line per local image between the table and the summary
/// line. An add without images renders the exact earlier bytes;
/// MD_FMT_VERSION moves to `12` with the new golden
/// (question-add-images.md).
/// TCK-sydn **adds a command and a segment**: `question edit <qid>` joins
/// the CLI tree (help-tree.txt: the `question` page and the `task` long
/// help lists), and an edited question's block heading gains
/// ` · edited <YYYY-MM-DD HH:MM>` after ` · revised …`. A never-edited
/// question renders the exact earlier bytes; MD_FMT_VERSION moves to `13`
/// with the new golden (question-edited.md).
/// TCK-6cbv **adds commands and segments**: `question unapprove`,
/// `unanswer`, `clarify` and `unclarify` join the CLI tree and `approve`'s
/// help changes (help-tree.txt: the `question` page and the `task` long
/// help lists); a question flagged for clarification gains ` · clarify` in
/// its block heading (after ` · blocking`) and a closing `> **Clarify**
/// (<YYYY-MM-DD HH:MM> · by <by>): <note>` quote, its `question list` cell
/// a `**clarify** · ` prefix and ` — clarify: <note>`, the show counts
/// line `q-… clarify`, and the brief's footer a `clarify requested` line.
/// An unflagged question renders the exact earlier bytes; MD_FMT_VERSION
/// moves to `14` with the new goldens (question-clarify.md,
/// question-list-clarify.md, show-clarify.md, brief-clarify.md).
/// TCK-1fxx **adds a command and changes help and the brief footer**:
/// `question template` joins the CLI tree and prints the question format
/// (help-tree.txt: the `question` page, the `task` long help lists, and a
/// closing sentence on `question add`'s long help); the brief's `ask:`
/// footer line teaches the markdown form instead of JSONL. MD_FMT_VERSION
/// moves to `15` with the new golden (question-template.md) and the
/// re-pinned brief goldens.
/// TCK-4wqq **changes asset output and help text**: the `## Assets` show
/// line and the `asset add` summary gain the asset's kind before its mime,
/// the `asset list` table a `Kind` column, `asset add`'s reference is a
/// link for non-images (destinations percent-encoded), and `--caption`'s
/// help changes (help-tree.txt). MD_FMT_VERSION moves to `16` with the new
/// golden (asset-list.md) and the re-pinned show-assets.md.
/// TCK-5kha **adds a brief section**: `## Assets` (after `## Spec`) renders
/// only when a ticket has live assets, so every existing brief golden stays
/// byte-identical; MD_FMT_VERSION moves to `17` with the new golden
/// (brief-assets.md).
/// TCK-st5d **adds a command**: `ticket project questions` joins the CLI
/// tree (help-tree.txt: the `project` page and its own) and lists the
/// questions of every registered project, one `## Open questions · <CODE>`
/// section per project with a `| Ticket | ID | Question | Suggestions |`
/// table. No existing render changes; MD_FMT_VERSION moves to `18` with the
/// new golden (project-questions.md).
/// TCK-5yyv **re-keys assets**: `a-000012` becomes a hash id (`a-7k2m9xq`)
/// everywhere an asset id renders, and the `asset get`/`asset remove` help
/// examples follow (help-tree.txt). Same shapes, new ids: MD_FMT_VERSION
/// moves to `19` with the re-pinned asset-list.md, show-assets.md,
/// brief-assets.md and question-add-images.md.
/// TCK-33rh **adds commands**: `asset replace`, `asset update` and `asset
/// versions` join the CLI tree (help-tree.txt: the `asset` page, theirs, and
/// the `task` help lists). No existing render changes; MD_FMT_VERSION moves
/// to `20` with the new goldens (asset-replace.md, asset-update.md,
/// asset-versions.md).
/// TCK-8n07 **adds report lines**: `ticket sync` and the writes that import
/// first print `renamed: <path> → <name>` for an asset file renamed by hand,
/// `kept db:` names the assets it renamed, asset conflicts have new reasons
/// and the report's conflict count is the number of its records.
/// MD_FMT_VERSION moves to `21` with the new golden (sync-assets.md).
/// TCK-sc5p **adds a command and a segment**: `ticket ready` joins the CLI
/// tree (root help, help-tree.txt; `next`'s help changes with it) and prints
/// `# Ready · <status> · N of M` over the `list` table, `--explain` a
/// `# Deferred · N` list of `- <ID> · <reasons> · <title>`; a `plan` item
/// gains ` · waiting on blocking question <qid>` and an inherited blocker
/// reads `B (via P)`. A plan without either renders the exact earlier bytes;
/// MD_FMT_VERSION moves to `22` with the new goldens (ready.md,
/// ready-explain.md, ready-none.md, plan-not-ready.md).
/// TCK-ma7j **flags todo without a spec**: a `plan` item, an unplanned todo
/// line and `plan ready`'s current ticket gain ` · no spec`, `ready` ends
/// its table with a `no spec: <IDs> — …` line, and `task new --status`
/// defaults to backlog (help-tree.txt). Output without such a ticket renders
/// the exact earlier bytes; MD_FMT_VERSION moves to `23` with ready.md,
/// ready-explain.md and the plan goldens, whose fixtures have no specs.
/// TCK-hhx3 **corrects help text**: the `asset` help cites SPEC §4.6
/// (help-tree.txt: the `task <ID>` page and its own). No render changes;
/// MD_FMT_VERSION moves to `24` with the re-pinned golden.
/// TCK-218a **adds `task new --key`** (help-tree.txt). No render changes;
/// MD_FMT_VERSION moves to `25` with the re-pinned golden.
/// TCK-s19b **adds `--reason`** to `move`, `update` and `claim`
/// (help-tree.txt) and a `reason: <text> · <actor>` meta line per note on
/// the ticket's current status. A ticket without one renders the exact
/// earlier bytes; MD_FMT_VERSION moves to `26` with the re-pinned golden and
/// the new show-reason.md.
/// TCK-6whs **adds `heartbeat` and `reclaim`** and `--ttl` to `claim` and
/// `next` (help-tree.txt), a ` · lease until <stamp>` (or `expired`) meta
/// segment, an `expired lease:` line under `ready` and `(lease expired)` in
/// the plan. Without a lease everything renders the exact earlier bytes;
/// MD_FMT_VERSION moves to `27` with the re-pinned golden and the new
/// show-leased.md, show-lease-expired.md, ready-leases.md and
/// plan-leases.md.
/// TCK-sscm **adds `ticket changes`** (root-help.txt,
/// root-help-embeddings.txt, help-tree.txt; rendered in `crate::changes`). No
/// existing render changes; MD_FMT_VERSION moves to `28` with the re-pinned
/// goldens and the new changes.md, changes-date.md, changes-none.md and
/// changes-no-mark.md.
/// TCK-0acv **adds `desc|spec patch`** (help-tree.txt). No render changes;
/// MD_FMT_VERSION moves to `29` with the re-pinned golden.
/// TCK-z7vr **adds `report`** (`get|set|append|patch|template`; help-tree.txt),
/// the `## Report summary` section after the spec summary and the mirror file
/// report.md. A ticket without a report renders the exact earlier bytes;
/// MD_FMT_VERSION moves to `30` with the re-pinned golden and the new
/// show-report.md, report-template.md and mirror/report.md.
/// TCK-5mw7 **adds the comments on a report**: `--target report` in the
/// `comment` help (help-tree.txt), the `## Comments on report` section of
/// `task <ID>`, and `## Open comments on report` in `brief`. Without one
/// everything renders the exact earlier bytes; MD_FMT_VERSION moves to `31`
/// with the re-pinned golden and the new show-report-comments.md and
/// brief-report-comments.md.
/// TCK-3ejs **adds the reports to `brief`**: `## Report` (the ticket's own),
/// `## Reports from linked tickets`, and a `report:` line in the footer, which
/// is in every brief; its help names the report (help-tree.txt).
/// MD_FMT_VERSION moves to `32` with the re-pinned brief goldens and the new
/// brief-reports.md.
/// TCK-071v **counts the report among the documents** of `brief`'s `## Assets`
/// section: its first line, and `linked from … report`. MD_FMT_VERSION moves
/// to `33` with the re-pinned brief-assets.md.
/// TCK-01fd **renames `plan` to `stream`**: the command group, its output
/// headings and messages, "Todo in no stream" for what `unplanned` listed.
/// MD_FMT_VERSION moves to `34` with the re-pinned help-tree.txt and root
/// help, and the plan-*.md goldens as streams-*.md.
/// TCK-2gjd **adds the comments on documents**: the `doc` command
/// (root-help, help-tree.txt), its list (doc-comments.md,
/// doc-comments-closed.md), and the section `changes` ends with when a document
/// has an open comment (changes-doc-comments.md). MD_FMT_VERSION moves to
/// `35`.
/// TCK-xm9z is the TCK-0118 case again — **values, not shape**: new ticket ids
/// are letters only, so the fixture's ticket ids, the question and comment ids
/// derived from them and the `revision:` values inside existing goldens were
/// re-pinned. MD_FMT_VERSION stays `35`, with this paragraph as the paired
/// marker.
/// TCK-rzaz **takes the start of a ticket id in commands that only read**:
/// the help of `task`, `task <ID>`, `list --parent` and `similar` says so
/// (help-tree.txt). No output on stdout changes. MD_FMT_VERSION moves to `36`.
/// TCK-e97g **adds the ticket templates**: the `template` command
/// (root-help, help-tree.txt; rendered in `crate::templates`),
/// `task new --template` and `init --no-templates`, whose output names the
/// template files it wrote. No other output changes. MD_FMT_VERSION moves to
/// `37` with the re-pinned help and the new template-list.md,
/// template-show.md, template-none.md and template-install.md.
/// TCK-yj16 **adds `ticket query`**: the command (root-help, help-tree.txt)
/// and its table, tree, empty answer and error (query.md, query-cut.md,
/// query-tree.md, query-tree-cut.md, query-none.md, query-error.txt). No
/// other output changes. MD_FMT_VERSION moves to `38`.
pub const MD_FMT_VERSION: u32 = 38;

/// One `ticket sync` report line for a purge propagated from another
/// clone (TCK-0132): `  purged:   <n>  <ID> · purged on <ts> by another
/// clone`, aligned with the report's other line kinds.
pub fn sync_purged_line(index: usize, id: &str, at: &str) -> String {
    format!("  purged:   {index}  {id} · purged on {at} by another clone")
}

/// How many characters of a target's title render inline (show relations,
/// links view) before truncating to `…`. Char-boundary safe; JSON channels
/// always carry full titles (truncation is a markdown-display concern).
const INLINE_TITLE_WIDTH: usize = 40;

/// How many characters of a comment's text appear in the `comment list`
/// table before truncating to `…` (the spec's "first 50 chars"; the
/// 40-char title width above is a different column's rule).
const COMMENT_PREVIEW_WIDTH: usize = 50;

/// How many characters of a question's text appear in the `question add`
/// inserted-table and `question list` table before truncating to `…` (the
/// TCK-0015 spec's "first 60 chars" — a wider column than comments', per
/// that spec's own sketch).
const QUESTION_PREVIEW_WIDTH: usize = 60;

/// Width of the clarify note's preview in the `question list` cell
/// (TCK-6cbv).
const CLARIFY_NOTE_PREVIEW_WIDTH: usize = 40;

/// One `ticket search` result row (TCK-0016): the id, the (display-
/// truncated) title, and the pre-formatted `source: snippet` best-hit cell
/// text (the caller flattens nothing — [`search_output`] does the cell work).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRow {
    pub id: String,
    pub title: String,
    pub best_hit: String,
}

/// Rows `ticket list` prints per run unless `--limit` says otherwise
/// (spec: default 50; `--limit 0` = unlimited).
pub const LIST_DEFAULT_LIMIT: usize = 50;

/// `task show` / every ticket-mutation render (SPEC §6 sketch, frozen
/// order): header · meta · relations · counts+revision · `## Description`
/// (raw markdown) · `## Spec summary` (line count + hash) ·
/// `## Report summary` (TCK-z7vr, only when there is a report) · `## Assets`
/// (TCK-0086, only when the ticket has live assets — the additive-section
/// convention) · `## Comments on description` · `## Comments on spec` ·
/// `## Comments on report` (TCK-0013, TCK-5mw7: each comment section only when `comments` carries one for
/// that target — comment-free tickets render byte-identically to the
/// pre-TCK-0013 contract). `comments` holds the ticket's visible
/// (non-deleted) comments, id-ascending; drift is computed here at read
/// time against the ticket's current hashes. `assets` holds the live
/// assets, id-ascending. `notes` holds the ticket's status notes; the ones
/// on the current entry render under the meta line (TCK-s19b).
pub fn ticket_show(
    ticket: &Ticket,
    links: &LinkEntries,
    counts: &TicketCounts,
    comments: &[Comment],
    assets: &[Asset],
    notes: &[StatusNote],
) -> String {
    let release = ticket
        .release
        .map(|release| release.to_string())
        .unwrap_or_else(|| "-".to_string());
    let mut meta = format!(
        "theme: {} · release: {release} · created {} · modified {}",
        ticket.theme.as_deref().unwrap_or("-"),
        header_date(&ticket.created_at),
        header_datetime(&ticket.modified_at),
    );
    // TCK-0128: a migrated ticket names the legacy id it carried.
    if let Some(was) = &ticket.was {
        meta.push_str(&format!(" · was {was}"));
    }
    // TCK-0137: who holds it.
    if let Some(assignee) = &ticket.assignee {
        meta.push_str(&format!(" · assignee: {assignee}"));
    }
    // TCK-6whs: for how long.
    if let Some(lease) = &ticket.lease {
        meta.push_str(&format!(
            " · lease {} {}",
            if lease.expired() { "expired" } else { "until" },
            header_datetime(&lease.expires_at)
        ));
    }
    // TCK-s19b: why it is in its status, one line per note.
    for note in status_notes::current(ticket, notes) {
        meta.push_str(&format!("\nreason: {}", note.text));
        if let Some(by) = &note.by {
            meta.push_str(&format!(" · {by}"));
        }
    }
    // Relations: `blocks` + `blocked-by` share one `·`-joined line,
    // `related` sits on its own; each part (and the whole block) is omitted
    // entirely when empty — no `related: -` placeholders.
    let mut relation_parts: Vec<String> = Vec::new();
    if !links.blocks.is_empty() {
        relation_parts.push(format!("blocks: {}", inline_list(&links.blocks)));
    }
    if !links.blocked_by.is_empty() {
        relation_parts.push(format!("blocked-by: {}", inline_list(&links.blocked_by)));
    }
    if !relation_parts.is_empty() {
        meta.push_str(&format!("\n{}", relation_parts.join(" · ")));
    }
    if !links.related.is_empty() {
        meta.push_str(&format!("\nrelated: {}", inline_list(&links.related)));
    }
    if let Some(line) = family_line(links) {
        meta.push_str(&format!("\n{line}"));
    }
    let questions = if counts.open_questions > 0 {
        // TCK-97av: a blocking question reads `q-… blocking`; TCK-6cbv: a
        // flagged one `q-… clarify` (`q-… blocking clarify` when both).
        let ids: Vec<String> = counts
            .open_question_ids
            .iter()
            .map(|id| {
                let mut entry = id.clone();
                if counts.open_blocking_question_ids.contains(id) {
                    entry.push_str(" blocking");
                }
                if counts.open_clarify_question_ids.contains(id) {
                    entry.push_str(" clarify");
                }
                entry
            })
            .collect();
        format!("{} ({})", counts.open_questions, ids.join(", "))
    } else {
        counts.open_questions.to_string()
    };
    meta.push_str(&format!(
        "\nopen questions: {questions} · open comments: {} · revision: {}",
        counts.open_comments, ticket.revision
    ));

    let description = if ticket.description.is_empty() {
        "(no description)"
    } else {
        // Raw markdown, canonicalized (exactly one trailing `\n`); the
        // section separator re-adds it, so strip before embedding.
        ticket.description.trim_end_matches('\n')
    };
    let mut blocks = [
        format!(
            "# {} · {}      [{}]",
            ticket.id,
            ticket.title,
            status_tag(&ticket.status)
        ),
        meta,
        format!("## Description\n\n{description}"),
        format!(
            "## Spec summary\n\n{} lines · hash {}",
            canonical_line_count(&ticket.spec),
            prefix(&ticket.spec_hash, 8)
        ),
    ]
    .to_vec();
    if !ticket.report.is_empty() {
        blocks.push(format!(
            "## Report summary\n\n{} lines · hash {}",
            canonical_line_count(&ticket.report),
            prefix(&ticket.report_hash, 8)
        ));
    }
    if !assets.is_empty() {
        blocks.push(assets_section(assets));
    }
    for target in [
        ContentTarget::Desc,
        ContentTarget::Spec,
        ContentTarget::Report,
    ] {
        if let Some(section) = comments_section(target, comments, ticket) {
            blocks.push(section);
        }
    }
    blocks.join("\n\n")
}

/// The `## Assets` section (TCK-0086): one line per live asset, id-
/// ascending — id, filename, kind (TCK-4wqq), mime, human size, sha8 — with the caption on
/// a continuation line when one exists. Omitted entirely when the ticket
/// has no live assets (asset-free tickets render the exact pre-TCK-0086
/// bytes).
pub fn assets_section(assets: &[Asset]) -> String {
    let mut section = String::from("## Assets");
    for asset in assets {
        section.push_str(&format!(
            "\n\n- {} · {} · {} · {} · {} · sha {}",
            asset.id,
            asset.filename,
            asset.kind,
            asset.mime,
            crate::assets::human_size(asset.size),
            prefix(&asset.sha256, 8),
        ));
        if let Some(caption) = &asset.caption {
            section.push_str(&format!("\n  {caption}"));
        }
    }
    section
}

/// The `asset list` table (TCK-0086):
///
/// ```text
/// | ID | File | Kind | Type | Size | Caption |
/// |---|---|---|---|---|---|
/// | a-7k2m9xq | shot.png | image | image/png | 412.3 KiB | Safari overflow |
/// ```
///
/// Captions truncate at the comment preview width (the shared rule);
/// caption-less rows render `-` (the list-table convention — unlike the
/// show section, which drops the line entirely).
pub fn asset_list_table(assets: &[Asset]) -> String {
    let mut table =
        String::from("| ID | File | Kind | Type | Size | Caption |\n|---|---|---|---|---|---|");
    for asset in assets {
        table.push_str(&format!(
            "\n| {} | {} | {} | {} | {} | {} |",
            asset.id,
            cell(&asset.filename),
            asset.kind,
            asset.mime,
            crate::assets::human_size(asset.size),
            asset
                .caption
                .as_deref()
                .map(|caption| cell(&preview_at(caption, COMMENT_PREVIEW_WIDTH)))
                .unwrap_or_else(|| "-".to_string()),
        ));
    }
    table
}

/// The `asset versions` table (TCK-33rh), newest first:
///
/// ```text
/// | Version | SHA | Size | At | By | Name |
/// |---|---|---|---|---|---|
/// | 2 | 0c1d2e3f | 12.3 KiB | 2026-11-23T10:00:00Z | Ana | shot.png |
/// ```
pub fn asset_versions_table(versions: &[crate::asset_log::Version]) -> String {
    let mut table =
        String::from("| Version | SHA | Size | At | By | Name |\n|---|---|---|---|---|---|");
    for version in versions.iter().rev() {
        table.push_str(&format!(
            "\n| {} | {} | {} | {} | {} | {} |",
            version.n,
            crate::hashes::sha8(&version.sha256),
            crate::assets::human_size(version.size),
            version.at,
            version
                .by
                .as_deref()
                .map(cell)
                .unwrap_or_else(|| "-".to_string()),
            cell(&version.name),
        ));
    }
    table
}

/// The `## Comments on <description|spec|report>` section for one target, or `None`
/// when the ticket has no visible comments there (the section is omitted
/// entirely, like empty relations). Open comments render in id order — one
/// [`comment_block`] each — followed, when closed comments exist, by the
/// collapsed summary line `closed comments on <target>: N (ids)`.
pub fn comments_section(
    target: ContentTarget,
    comments: &[Comment],
    ticket: &Ticket,
) -> Option<String> {
    let doc_name = target.doc_name();
    let on_target = |comment: &Comment| comment.target == target.as_str();
    let open: Vec<&Comment> = comments
        .iter()
        .filter(|c| on_target(c) && c.status == "open")
        .collect();
    let closed: Vec<&Comment> = comments
        .iter()
        .filter(|c| on_target(c) && c.status == "closed")
        .collect();
    if open.is_empty() && closed.is_empty() {
        return None;
    }
    let mut section = format!("## Comments on {doc_name}");
    for comment in open {
        section.push_str("\n\n");
        section.push_str(&comment_block(comment, ticket));
    }
    if !closed.is_empty() {
        let ids = closed
            .iter()
            .map(|comment| comment.id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        section.push_str(&format!(
            "\n\nclosed comments on {doc_name}: {} ({})",
            closed.len(),
            ids
        ));
    }
    Some(section)
}

/// One rendered comment — the partial `task show`'s section and `comment
/// add`'s output share (frozen by this ticket's spec):
///
/// ```text
/// > "The cat jumps on the table"  (L3-C1 → L6-C270 · @9c11 · drifted=false)
///
/// This contradicts the constraint in PRJ-0007.  · open · 2026-08-24 12:00
/// ```
///
/// A drifted anchor replaces the whole parenthetical with `(drifted · @…)`
/// and drops the quote line (SPEC §4.2: visible state, never an error).
/// The date is the header `YYYY-MM-DD HH:MM` form; the `@…` is the 4-hex
/// prefix of the pinned `target_revision` (which rev the anchor was made
/// against — the stale one, when drifted).
pub fn comment_block(comment: &Comment, ticket: &Ticket) -> String {
    let drifted = is_drifted(comment, ticket);
    let anchor_line = if drifted {
        format!("(drifted · @{})", prefix(&comment.target_revision, 4))
    } else {
        format!(
            "> \"{}\"  ({} → {} · @{} · drifted=false)",
            comment.src_text,
            comment.from_lc,
            comment.to_lc,
            prefix(&comment.target_revision, 4)
        )
    };
    format!(
        "{}\n\n{}  · {} · {}{}",
        anchor_line,
        comment.text,
        comment.status,
        header_datetime(&comment.date),
        by_segment(comment.actor.as_deref())
    )
}

/// TCK-0137: ` · by <actor>` when the actor is known, else nothing (the
/// pre-TCK-0137 bytes).
pub(crate) fn by_segment(actor: Option<&str>) -> String {
    actor
        .map(|actor| format!(" · by {actor}"))
        .unwrap_or_default()
}

/// The `comment list` table (compact form, this ticket's spec):
///
/// ```text
/// | ID | Target | Range | Status | Text |
/// |---|---|---|---|---|
/// | c-000001 | desc | L1-C1 → L2-C1 | open | say 40 chars here, not 30 |
/// ```
///
/// Range is the stored (pinned) anchor — drift is a show-section state;
/// removed rows (visible under `--all`) render like any other row.
/// The text preview takes the first [`COMMENT_PREVIEW_WIDTH`] chars
/// (newline-flattened so a row stays one line), `…` when cut.
pub fn comment_list_table(comments: &[Comment]) -> String {
    let mut table = String::from("| ID | Target | Range | Status | Text |\n|---|---|---|---|---|");
    for comment in comments {
        table.push_str(&format!(
            "\n| {} | {} | {} → {} | {} | {} |",
            comment.id,
            comment.target,
            comment.from_lc,
            comment.to_lc,
            comment.status,
            cell(&preview(&comment.text))
        ));
    }
    table
}

/// `doc comment list` (TCK-2gjd, SPEC §6): the comments by document, each
/// whole — an agent acts on them without another command. `rows` are in
/// order; `path` is the document asked for.
pub fn doc_comment_list(
    rows: &[crate::doc_comments::Located],
    path: Option<&str>,
    status: crate::doc_comments::Status,
) -> String {
    use crate::doc_comments::{Place, Status};
    let kind = match status {
        Status::Open => "open ",
        Status::Closed => "closed ",
        Status::All => "",
    };
    if rows.is_empty() {
        return format!("no {kind}comments on {}", path.unwrap_or("documents"));
    }
    let title = format!("{kind}comments on documents");
    let mut out = format!(
        "# {}{} · {}",
        title[..1].to_uppercase(),
        &title[1..],
        rows.len()
    );
    for rows in rows.chunk_by(|a, b| a.comment.path == b.comment.path) {
        out.push_str(&format!("\n\n## {}", rows[0].comment.path));
        if rows[0].place == Place::FileMissing {
            out.push_str(" · file missing");
        }
        for row in rows {
            let comment = &row.comment;
            let (from, to) = row.span();
            let state = match (&comment.deleted_at, &comment.closed) {
                (Some(_), _) => "removed",
                (None, Some(_)) => "closed",
                (None, None) => "open",
            };
            let drifted = match row.place {
                Place::Drifted => " · drifted",
                Place::At(..) | Place::FileMissing => "",
            };
            out.push_str(&format!(
                "\n\n### {} · {from} → {to} · {state}{drifted} · {}{}\n",
                comment.id,
                header_datetime(&comment.date),
                by_segment(comment.actor.as_deref())
            ));
            for line in comment.src.trim_end_matches('\n').split('\n') {
                out.push_str(format!("\n> {line}").trim_end());
            }
            out.push_str(&format!("\n\n{}", comment.text));
            if let Some(closed) = &comment.closed {
                out.push_str(&format!(
                    "\n\nclosed {}{}",
                    header_datetime(&closed.at),
                    by_segment(closed.by.as_deref())
                ));
                if let Some(note) = &closed.note {
                    out.push_str(&format!(" · {note}"));
                }
            }
        }
    }
    out
}

/// First [`COMMENT_PREVIEW_WIDTH`] chars of a comment text (see
/// [`preview_at`] for the flattening/truncation rules).
fn preview(text: &str) -> String {
    preview_at(text, COMMENT_PREVIEW_WIDTH)
}

/// First `width` chars of a text, newlines and tabs flattened to single
/// spaces (one table row stays one line), `…` appended when the text was
/// cut. Shared by the comment and question table columns.
pub(crate) fn preview_at(text: &str, width: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    if flat.chars().count() <= width {
        return flat;
    }
    let cut: String = flat.chars().take(width).collect();
    format!("{cut}…")
}

/// The `question add` inserted-questions table (TCK-0015 spec): the same
/// two columns as `question list`'s id/question pair —
///
/// ```text
/// | ID | Question |
/// |---|---|
/// | q-000045 | You want A or B? |
/// ```
pub fn question_inserted_table(questions: &[QuestionView]) -> String {
    let mut table = String::from("| ID | Question |\n|---|---|");
    for view in questions {
        table.push_str(&format!(
            "\n| {} | {} |",
            view.question.id,
            cell(&preview_at(&view.question.question, QUESTION_PREVIEW_WIDTH))
        ));
    }
    table
}

/// The `question list` heading line: `## Open questions · TCK-0042` — the
/// status word capitalized, the id always visible (the frozen sketch's
/// exact bytes for `open`).
pub fn question_list_heading(id: &str, status: &str) -> String {
    let word = match status {
        "open" => "Open",
        "answered" => "Answered",
        "resolved" => "Resolved",
        other => other,
    };
    format!("## {word} questions · {id}")
}

/// The `question list` table (TCK-0015 spec, the agent's checklist):
///
/// ```text
/// | ID | Question | Suggestions |
/// |---|---|---|
/// | q-000045 | You want A or B? | 2 (0 approved) |
/// ```
///
/// The Suggestions hint is `N (M approved)`; a suggestion-less question
/// renders a bare `0`. TCK-97av: a blocking question's Question cell starts
/// `**blocking** · `, and the hint gains ` · multiple` and ` · default N`.
/// TCK-6cbv: a flagged question's cell gains `**clarify** · ` (after the
/// blocking prefix) and, with a note, ` — clarify: <note>` (truncated)
/// after the question preview.
pub fn question_list_table(questions: &[QuestionView]) -> String {
    let mut table = String::from("| ID | Question | Suggestions |\n|---|---|---|");
    for view in questions {
        table.push_str(&format!("\n| {}", question_list_cells(view)));
    }
    table
}

/// The `project questions` table (TCK-st5d): [`question_list_table`] with a
/// leading `Ticket` column — the list spans tickets, and answering needs
/// the ticket id:
///
/// ```text
/// | Ticket | ID | Question | Suggestions |
/// |---|---|---|---|
/// | TCK-m2x7 | q-7k2m9xq | You want A or B? | 2 (0 approved) |
/// ```
pub fn project_question_table(rows: &[ProjectQuestion]) -> String {
    let mut table = String::from("| Ticket | ID | Question | Suggestions |\n|---|---|---|---|");
    for row in rows {
        table.push_str(&format!(
            "\n| {} | {}",
            row.view.question.ticket,
            question_list_cells(&row.view)
        ));
    }
    table
}

/// The `ID | Question | Suggestions |` cells of one listed question.
fn question_list_cells(view: &QuestionView) -> String {
    let hint = match view.suggestions.len() {
        0 => "0".to_string(),
        total => format!(
            "{total} ({} approved)",
            view.suggestions
                .iter()
                .filter(|suggestion| suggestion.approved)
                .count()
        ),
    };
    // TCK-97av: the blocking prefix, then (TCK-6cbv) the clarify
    // marker; and the multiple / default hints.
    let mut prefix = String::new();
    if view.question.blocking {
        prefix.push_str("**blocking** · ");
    }
    if view.question.clarify_at.is_some() {
        prefix.push_str("**clarify** · ");
    }
    // TCK-6cbv: the clarify note, truncated, after the question.
    let note = view
        .question
        .clarify_note
        .as_deref()
        .filter(|_| view.question.clarify_at.is_some())
        .map(|note| {
            format!(
                " — clarify: {}",
                cell(&preview_at(note, CLARIFY_NOTE_PREVIEW_WIDTH))
            )
        })
        .unwrap_or_default();
    let mut hint = hint;
    if view.question.multiple {
        hint.push_str(" · multiple");
    }
    if let Some(default) = view.question.default_option {
        hint.push_str(&format!(" · default {default}"));
    }
    format!(
        "{} | {prefix}{}{note} | {} |",
        view.question.id,
        cell(&preview_at(&view.question.question, QUESTION_PREVIEW_WIDTH)),
        hint
    )
}

/// One rendered question — the updated-object block the mutation commands
/// print and the per-question section of `questions.md` share (TCK-0015
/// spec's sketch, byte-exact):
///
/// ```text
/// ## q-000045 · answered
///
/// You want A or B?
///
/// - [x] Every write — simpler, always consistent
/// - [ ] Debounced 500ms
///
/// > **Answer** (2026-08-24 14:10): Every write. Consistency beats performance here.
/// ```
///
/// Suggestions render as markdown checkboxes by their `approved` flag; the
/// answer blockquote appears only when an answer exists (its date is the
/// `YYYY-MM-DD HH:MM` header form; a multi-line answer keeps every line
/// inside the quote). A reopened question (TCK-0106) carries
/// ` · revised <YYYY-MM-DD HH:MM>` after the status in the heading — the
/// decision changed after it was resolved; never-reopened questions keep
/// the exact pre-TCK-0106 bytes. TCK-97av (additive): the heading gains
/// ` · blocking` and ` · multiple choice` after the status, the context
/// follows the question text after a blank line, an option line gains
/// ` *(recommended)*` / ` *(default if unanswered)*` (both:
/// ` *(recommended · default if unanswered)*`), and an option's detail
/// continues its list item. TCK-sydn (additive): an edited question's
/// heading gains ` · edited <YYYY-MM-DD HH:MM>` after ` · revised …` and
/// before ` · by …`. TCK-6cbv (additive): a flagged question's heading
/// gains ` · clarify` right after ` · blocking`, and the block ends with
/// `> **Clarify** (<YYYY-MM-DD HH:MM> · by <by>): <note>` (`: <note>`
/// omitted when none; a multi-line note quoted line by line). The
/// `questions.md` renderer emits this
/// block per open/answered question and collapses resolved ones to an id
/// list.
pub fn question_block(view: &QuestionView) -> String {
    let question = &view.question;
    let mut body = question.question.clone();
    if let Some(context) = &question.context {
        body.push_str("\n\n");
        body.push_str(context);
    }
    if !view.suggestions.is_empty() {
        // TCK-97av: an option with detail continues its list item (a blank
        // line, then the detail indented two spaces), and the items are
        // then separated by blank lines.
        let detailed = view.suggestions.iter().any(|s| s.detail.is_some());
        body.push_str("\n\n");
        body.push_str(
            &view
                .suggestions
                .iter()
                .map(|suggestion| {
                    let number = suggestion.idx + 1;
                    let marker = match (
                        question.recommended_option == Some(number),
                        question.default_option == Some(number),
                    ) {
                        (true, true) => " *(recommended · default if unanswered)*",
                        (true, false) => " *(recommended)*",
                        (false, true) => " *(default if unanswered)*",
                        (false, false) => "",
                    };
                    let mut item = format!(
                        "- [{}] {}{marker}",
                        if suggestion.approved { 'x' } else { ' ' },
                        suggestion.text
                    );
                    if let Some(detail) = &suggestion.detail {
                        item.push_str("\n\n");
                        item.push_str(&indent_continuation(detail));
                    }
                    item
                })
                .collect::<Vec<_>>()
                .join(if detailed { "\n\n" } else { "\n" }),
        );
    }
    if let Some(text) = &question.answer_text {
        let date = question.answer_date.as_deref().unwrap_or_default();
        let mut lines = text.split('\n');
        let mut quote = format!(
            "> **Answer** ({}{}): {}",
            header_datetime(date),
            by_segment(question.answered_by.as_deref()),
            lines.next().unwrap_or_default()
        );
        for line in lines {
            quote.push_str(&format!("\n> {line}"));
        }
        body.push_str("\n\n");
        body.push_str(&quote);
    }
    // TCK-6cbv: the standing clarify request, quoted like the answer.
    if let Some(date) = &question.clarify_at {
        let mut quote = format!(
            "> **Clarify** ({}{})",
            header_datetime(date),
            by_segment(question.clarify_by.as_deref()),
        );
        if let Some(note) = &question.clarify_note {
            let mut lines = note.split('\n');
            quote.push_str(&format!(": {}", lines.next().unwrap_or_default()));
            for line in lines {
                quote.push_str(&format!("\n> {line}"));
            }
        }
        body.push_str("\n\n");
        body.push_str(&quote);
    }
    let revised = question
        .revised_at
        .as_deref()
        .map(|date| format!(" · revised {}", header_datetime(date)))
        .unwrap_or_default();
    let edited = question
        .edited_at
        .as_deref()
        .map(|date| format!(" · edited {}", header_datetime(date)))
        .unwrap_or_default();
    let blocking = if question.blocking {
        " · blocking"
    } else {
        ""
    };
    let multiple = if question.multiple {
        " · multiple choice"
    } else {
        ""
    };
    let clarify = if question.clarify_at.is_some() {
        " · clarify"
    } else {
        ""
    };
    format!(
        "## {} · {}{blocking}{clarify}{multiple}{revised}{edited}{}\n\n{body}",
        question.id,
        question.status,
        by_segment(question.asked_by.as_deref())
    )
}

/// A markdown list-item continuation: every non-blank line indented two
/// spaces, blank lines left empty.
fn indent_continuation(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("  {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `ticket search` output (TCK-0016 spec's sketch, frozen):
///
/// ```text
/// search "zorglub smurf" · 3 matches (limit 10)
///
/// | ID | Title | Best hit |
/// |---|---|---|
/// | TCK-0042 | Implement the smurf… | desc: …the «zorglub» needs a «smurf» because… |
/// ```
///
/// `total` counts every matching ticket (the limit may hide some — the
/// header's `(limit M)` says so); an empty result renders the header plus
/// the house `_None._` line. Titles truncate at [`INLINE_TITLE_WIDTH`] with
/// `…`; snippets arrive from FTS5's `snippet()` with `«»` markers and `…`
/// ellipses already in them — newlines/tabs flatten to single spaces so a
/// row stays one line, pipes escape per the table rule.
pub fn search_output(query: &str, total: usize, limit: usize, rows: &[SearchRow]) -> String {
    let plural = if total == 1 { "match" } else { "matches" };
    let mut out = format!("search \"{query}\" · {total} {plural} (limit {limit})");
    if rows.is_empty() {
        out.push_str("\n\n_None._");
        return out;
    }
    out.push_str("\n\n| ID | Title | Best hit |\n|---|---|---|");
    for row in rows {
        let flat: String = row
            .best_hit
            .chars()
            .map(|ch| match ch {
                '\n' | '\r' | '\t' => ' ',
                other => other,
            })
            .collect();
        out.push_str(&format!(
            "\n| {} | {} | {} |",
            row.id,
            cell(&inline_title(&row.title)),
            cell(&flat)
        ));
    }
    out
}

/// The `ticket list` table (frozen shape):
///
/// ```text
/// | # | ID | Status | Title | Theme | Rel |
/// |---|---|---|---|---|---|
/// | 1 | TCK-0001 | todo | Rust workspace and CLI scaffold | core | 1 |
/// …(50 of 137 — use --limit/--status to narrow)
/// ```
///
/// `#` (TCK-0122) is the 1-based position in the ticket's board column —
/// counted over the whole column, whatever the filters — and `-` for
/// closed and soft-deleted rows, which have no column order.
/// Status is the stored (lowercase) spelling; theme renders `-` when absent;
/// `Rel` is the ticket's total link count (blocks + blocked-by + related).
/// The hint line appears only when fewer rows were shown than matched.
/// Soft-deleted rows (visible under `--all`) render like any other row —
/// the six columns are the contract; no extra marker.
pub fn list_table(rows: &[ListedTicket], total: usize) -> String {
    ticket_table(rows, total, "--limit/--status")
}

/// [`list_table`] for `ticket query`.
pub fn query_table(rows: &[ListedTicket], total: usize) -> String {
    ticket_table(rows, total, "--limit or another term")
}

/// A line of `ticket query --tree` is indented by at most this many levels.
const TREE_INDENT_LEVELS: usize = 32;

/// `ticket query --tree`: a list item per line, two spaces a level.
pub fn query_tree(lines: &[Line], rows: &[ListedTicket], total: usize) -> String {
    let mut items: Vec<String> = lines
        .iter()
        .zip(rows)
        .map(|(line, row)| {
            format!(
                "{}- {} · {} [{}]",
                "  ".repeat(line.depth.min(TREE_INDENT_LEVELS)),
                row.ticket.id,
                inline_title(&row.ticket.title),
                row.ticket.status
            )
        })
        .collect();
    let shown = lines.iter().filter(|line| line.matched).count();
    items.extend(cut_hint(shown, total, "--limit or another term"));
    items.join("\n")
}

/// The line that says rows were cut, and what `narrows`.
fn cut_hint(shown: usize, total: usize, narrows: &str) -> Option<String> {
    (shown < total).then(|| format!("…({shown} of {total} — use {narrows} to narrow)"))
}

fn ticket_table(rows: &[ListedTicket], total: usize, narrows: &str) -> String {
    let mut table =
        String::from("| # | ID | Status | Title | Theme | Rel |\n|---|---|---|---|---|---|");
    for row in rows {
        let position = row
            .board_position
            .map_or_else(|| "-".to_string(), |pos| pos.to_string());
        table.push_str(&format!(
            "\n| {} | {} | {} | {} | {} | {} |",
            position,
            row.ticket.id,
            row.ticket.status,
            cell(&row.ticket.title),
            row.ticket.theme.as_deref().unwrap_or("-"),
            row.links
        ));
    }
    if let Some(hint) = cut_hint(rows.len(), total, narrows) {
        table.push('\n');
        table.push_str(&hint);
    }
    table
}

/// The bare `field: old -> new` entry per mutated field (TCK-0004 spec:
/// agents verify without re-reading). Field order is fixed: title, status,
/// theme, release, assignee, lease, closed, deleted, description (metadata first,
/// content last). `None` renders as `(none)`; description renders as char
/// counts. The TCK-0041 priority entry is gone (TCK-0080 removed the
/// field); the board-order position deliberately renders no `changed:`
/// line — it is workflow state, not ticket content.
pub fn changed_entries(old: &Ticket, new: &Ticket) -> Vec<String> {
    fn optional(value: &Option<String>) -> &str {
        value.as_deref().unwrap_or("(none)")
    }
    let mut entries = Vec::new();
    if old.title != new.title {
        entries.push(format!("title: {} -> {}", old.title, new.title));
    }
    if old.status != new.status {
        entries.push(format!("status: {} -> {}", old.status, new.status));
    }
    if old.theme != new.theme {
        entries.push(format!(
            "theme: {} -> {}",
            optional(&old.theme),
            optional(&new.theme)
        ));
    }
    if old.release != new.release {
        let release = |value: Option<i64>| match value {
            Some(release) => release.to_string(),
            None => "(none)".to_string(),
        };
        entries.push(format!(
            "release: {} -> {}",
            release(old.release),
            release(new.release)
        ));
    }
    if old.assignee != new.assignee {
        entries.push(format!(
            "assignee: {} -> {}",
            optional(&old.assignee),
            optional(&new.assignee)
        ));
    }
    let until = |ticket: &Ticket| ticket.lease.as_ref().map(|lease| lease.expires_at.clone());
    if old.lease != new.lease {
        entries.push(format!(
            "lease: {} -> {}",
            optional(&until(old)),
            optional(&until(new))
        ));
    }
    if old.closed_at != new.closed_at {
        entries.push(format!(
            "closed: {} -> {}",
            optional(&old.closed_at),
            optional(&new.closed_at)
        ));
    }
    if old.deleted_at != new.deleted_at {
        entries.push(format!(
            "deleted: {} -> {}",
            optional(&old.deleted_at),
            optional(&new.deleted_at)
        ));
    }
    if old.description != new.description {
        entries.push(format!(
            "description: {} -> {} chars",
            old.description.chars().count(),
            new.description.chars().count()
        ));
    }
    entries
}

/// The markdown form of [`changed_entries`]: one `changed: field: old -> new`
/// line per entry (empty string when nothing changed).
pub fn changed_markdown(entries: &[String]) -> String {
    entries
        .iter()
        .map(|entry| format!("changed: {entry}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The soft-delete tombstone summary: id, title, dates (TCK-0004 spec).
pub fn tombstone(ticket: &Ticket) -> String {
    format!(
        "deleted {} · {}\ncreated: {} · modified: {} · deleted: {}",
        ticket.id,
        ticket.title,
        ticket.created_at,
        ticket.modified_at,
        ticket.deleted_at.as_deref().unwrap_or("(none)")
    )
}

/// The one-line content-write summary (TCK-0006 spec, format frozen):
///
/// ```text
/// spec: 12 → 31 lines · hash 4f2a→9c11 · rev 77bd0231→e0f5aa42
/// ```
///
/// Line counts are of the old/new canonical documents (their `\n` count —
/// canonical docs end in exactly one); the document hash prefixes are the
/// first 4 hex chars, the revision prefixes the first 8. Note the asymmetry:
/// the line counts use a spaced unicode `→`, the hash/rev pairs an unspaced
/// one — both deliberate parts of the frozen format (TCK-0004's `changed:`
/// lines keep their ASCII `->`; different outputs, both frozen). Content
/// commands print this line ONLY (no full ticket render) — the TCK-0006
/// spec's carve-out from the "mutations print the updated entity" rule.
///
/// **TCK-0014 extension:** when the write re-anchored comments (the report
/// examined at least one — zero-comment and no-op writes keep the exact
/// TCK-0006 bytes above), the line gains one final segment:
///
/// ```text
/// … · rev 77bd0231→e0f5aa42 · comments: 3 re-anchored (1 fuzzy), 1 drifted
/// ```
pub fn content_summary(
    target: ContentTarget,
    old: &Ticket,
    new: &Ticket,
    reanchor: &ReanchorReport,
) -> String {
    let mut line = format!(
        "{}: {} → {} lines · hash {}→{} · rev {}→{}",
        target.as_str(),
        canonical_line_count(target.document(old)),
        canonical_line_count(target.document(new)),
        prefix(target.hash(old), 4),
        prefix(target.hash(new), 4),
        prefix(&old.revision, 8),
        prefix(&new.revision, 8),
    );
    if reanchor.considered > 0 {
        line.push_str(&format!(
            " · comments: {} re-anchored ({} fuzzy), {} drifted",
            reanchor.reanchored(),
            reanchor.fuzzy,
            reanchor.drifted
        ));
    }
    line
}

/// Line count of a canonical document: its `\n` characters (a canonical
/// doc is either empty — 0 lines — or ends in exactly one `\n`). Shared by
/// the summary line, the spec-summary section, and the JSON payload of
/// content writes.
pub fn canonical_line_count(doc: &str) -> usize {
    doc.bytes().filter(|byte| *byte == b'\n').count()
}

/// First `n` chars of a hash prefix (hashes are 16-char ASCII hex; the
/// bounded take only guards synthetic/test values).
fn prefix(hash: &str, n: usize) -> &str {
    &hash[..hash.len().min(n)]
}

/// The DELETED banner shown above a deleted ticket's render (`show` works
/// on tombstones, with the banner). TCK-0004 semantics (banner + restore
/// hint), re-pinned: markdown headers carry the date only (`YYYY-MM-DD`).
pub fn deleted_banner(ticket: &Ticket) -> String {
    format!(
        "**[DELETED]** {} — soft-deleted; `ticket task {} restore` recovers it",
        header_date(ticket.deleted_at.as_deref().unwrap_or_default()),
        ticket.id
    )
}

/// `[DOING]`-style status tag helper (uppercase, hyphens become spaces).
pub fn status_tag(status: &str) -> String {
    TicketStatus::parse(status)
        .map(|s| s.as_str().to_uppercase().replace('-', " "))
        .unwrap_or_else(|| status.to_uppercase())
}

/// The `task <ID> links` view (TCK-0007 spec, shape spec-exact):
///
/// ```text
/// # TCK-0010 · links
///
/// blocks:      TCK-0011 (Drift detection…), TCK-0017 (Mirror auto-import)
/// blocked-by:  TCK-0005 (Document hashes…)
/// related:     TCK-0017 (Mirror auto-import)
/// ```
///
/// Titles sit inline (agents don't re-fetch); labels align at column 14.
/// Empty lists render `-` (this view's convention — unlike `show`, which
/// omits empty relations entirely). Titles longer than
/// [`INLINE_TITLE_WIDTH`] chars are cut at a char boundary, right-trimmed,
/// and end in `…`.
pub fn links_view(id: &str, entries: &LinkEntries) -> String {
    let line = |label: &str, list: &[crate::store::LinkEntry]| {
        let label = format!("{label:<12} ");
        if list.is_empty() {
            return format!("{label}-");
        }
        let items = list
            .iter()
            .map(|entry| format!("{} ({})", entry.id, inline_title(&entry.title)))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{label}{items}")
    };
    let parent = match &entries.parent {
        Some(parent) => format!(
            "{:<12} {} ({}) [{}]",
            "parent:",
            parent.id,
            inline_title(&parent.title),
            parent.status
        ),
        None => format!("{:<12} -", "parent:"),
    };
    let children = if entries.children.is_empty() {
        format!("{:<12} -", "children:")
    } else {
        let (done, total) = entries.children_done();
        format!(
            "{:<12} {} ({done}/{total} done)",
            "children:",
            entries
                .children
                .iter()
                .map(|child| format!(
                    "{} ({}) [{}]",
                    child.id,
                    inline_title(&child.title),
                    child.status
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!(
        "# {id} · links\n\n{}\n{}\n{}\n{parent}\n{children}",
        line("blocks:", &entries.blocks),
        line("blocked-by:", &entries.blocked_by),
        line("related:", &entries.related),
    )
}

/// TCK-0116: the show/brief family line — `parent: P (Title…)` and
/// `children: C1, C2 (k/n done)` joined by ` · `, each part omitted when
/// empty (the relations convention); `None` when both are. The children
/// part is ids-only (a feature can have many slices); `k/n` counts the
/// closed (done/canceled) live children.
fn family_line(links: &LinkEntries) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(parent) = &links.parent {
        parts.push(format!(
            "parent: {} ({})",
            parent.id,
            inline_title(&parent.title)
        ));
    }
    if !links.children.is_empty() {
        let (done, total) = links.children_done();
        parts.push(format!(
            "children: {} ({done}/{total} done)",
            links
                .children
                .iter()
                .map(|child| child.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// TCK-0116: how many characters of the parent's description and spec a
/// child's brief carries before cutting to `… (truncated)`.
pub const BRIEF_PARENT_CAP: usize = 4000;

/// TCK-3ejs: how many characters of linked tickets' reports a brief carries
/// in all (each is cut at [`BRIEF_PARENT_CAP`] first).
pub const BRIEF_REPORTS_CAP: usize = 12_000;

/// The brief's parent context (TCK-0116): the parent ticket (live only)
/// and its OTHER live children, `num` order.
#[derive(Debug, Clone)]
pub struct BriefParent {
    pub ticket: Ticket,
    pub siblings: Vec<crate::store::ChildEntry>,
}

/// The `task <ID> brief` agent briefing (TCK-0064) — one paste-ready
/// markdown prompt compiling the ticket's context, then the fixed
/// report-back footer. PURE function: every input is injected (the store
/// calls live in [`crate::brief`]), and nothing here reads the clock, the
/// environment, or an absolute path — the golden rule (the fixture pins
/// `brief-full.md` / `brief-minimal.md` byte-for-byte).
///
/// Layout (frozen at implement; golden-governed like every render):
///
/// ```text
/// # Brief · TCK-0006 — Markdown output contract and list
///
/// theme: cli · release: 1 · status: todo · created 2026-08-21 · modified 2026-08-22 09:15
/// revision: <16 hex> · mirror: docs/tasks/TCK-0006-Markdown_Output_Contract_And_List/
///
/// ## Description
/// …(raw markdown; `(no description)` inline when empty)
/// ## Spec                    — only when the spec is non-empty
/// ## Report                  — TCK-3ejs, only when there is a report
/// ## Open questions          — one `question_block` per open question, verbatim
/// ## Answered questions      — verbatim blocks (the `> **Answer**` quote rides inside)
/// resolved questions: q-000004   — one collapsed id line, only when any exist
/// ## Parent                  — TCK-0116, only for a child of a live parent:
///                              id · title · status, capped description/spec,
///                              sibling children with status
/// ## Reports from linked tickets — TCK-3ejs, blockers then children that
///                              have a report: its Result and Decisions, capped
/// ## Links                   — `blocks:`/`blocked-by:`/`related:` inline lines
///                              (+ TCK-0116's `parent: … · children: …` line),
///                              empty kinds omitted, section omitted when all are
/// ## Open comments           — one `comment_block` per open comment, verbatim
/// ## Open comments on report — TCK-5mw7, the same for those on the report
/// ## Reporting back          — the fixed footer (wording frozen here)
/// ```
///
/// The header is deliberately distinct from show's `# <ID> · <title>
/// [STATUS]` so a pasted brief can never be mistaken for a `task show`
/// render; status joins the meta line instead (the list-table's stored
/// lowercase word). Every optional `##` section is omitted entirely when
/// empty (the show/comments additive convention); `mirror_dir` is the
/// project-relative task dir + the `<ID>-<slug>` directory name (what
/// regeneration would create), always rendered with a trailing `/`.
// Every input is injected (the PURE-render rule above), so the argument
// list grows with the brief's sections (TCK-0116 added the parent).
#[allow(clippy::too_many_arguments)]
pub fn task_brief(
    ticket: &Ticket,
    links: &LinkEntries,
    open: &[QuestionView],
    answered: &[QuestionView],
    resolved: &[String],
    open_comments: &[Comment],
    assets: &[Asset],
    mirror_dir: &str,
    parent: Option<&BriefParent>,
    reports: &[crate::store::LinkedReport],
) -> String {
    let release = ticket
        .release
        .map(|release| release.to_string())
        .unwrap_or_else(|| "-".to_string());
    let meta = format!(
        "theme: {} · release: {release} · created {} · modified {}",
        ticket.theme.as_deref().unwrap_or("-"),
        header_date(&ticket.created_at),
        header_datetime(&ticket.modified_at),
    );
    let mut blocks = vec![
        format!("# Brief · {} — {}", ticket.id, ticket.title),
        format!(
            "{meta}\nrevision: {} · mirror: {mirror_dir}/",
            ticket.revision
        ),
        format!(
            "## Description\n\n{}",
            if ticket.description.is_empty() {
                "(no description)".to_string()
            } else {
                // Canonical docs end in exactly one `\n`; the block join
                // re-adds the separator.
                ticket.description.trim_end_matches('\n').to_string()
            }
        ),
    ];
    if !ticket.spec.is_empty() {
        blocks.push(format!("## Spec\n\n{}", ticket.spec.trim_end_matches('\n')));
    }
    if !ticket.report.is_empty() {
        blocks.push(format!(
            "## Report\n\n{}",
            ticket.report.trim_end_matches('\n')
        ));
    }
    if !assets.is_empty() {
        blocks.push(brief_assets_section(ticket, assets, mirror_dir));
    }
    if !open.is_empty() {
        blocks.push(question_section("## Open questions", open));
    }
    if !answered.is_empty() {
        blocks.push(question_section("## Answered questions", answered));
    }
    if !resolved.is_empty() {
        blocks.push(format!("resolved questions: {}", resolved.join(", ")));
    }
    let mut link_lines: Vec<String> = Vec::new();
    if !links.blocks.is_empty() {
        link_lines.push(format!("blocks: {}", inline_list(&links.blocks)));
    }
    if !links.blocked_by.is_empty() {
        link_lines.push(format!("blocked-by: {}", inline_list(&links.blocked_by)));
    }
    if !links.related.is_empty() {
        link_lines.push(format!("related: {}", inline_list(&links.related)));
    }
    if let Some(line) = family_line(links) {
        link_lines.push(line);
    }
    if let Some(parent) = parent {
        blocks.push(brief_parent_section(parent));
    }
    if !reports.is_empty() {
        blocks.push(brief_reports_section(reports));
    }
    if !link_lines.is_empty() {
        blocks.push(format!("## Links\n\n{}", link_lines.join("\n")));
    }
    let (on_report, on_text): (Vec<&Comment>, Vec<&Comment>) = open_comments
        .iter()
        .partition(|comment| comment.target == ContentTarget::Report.as_str());
    for (heading, comments) in [
        ("## Open comments", on_text),
        ("## Open comments on report", on_report),
    ] {
        if !comments.is_empty() {
            let body = comments
                .iter()
                .map(|comment| comment_block(comment, ticket))
                .collect::<Vec<_>>()
                .join("\n\n");
            blocks.push(format!("{heading}\n\n{body}"));
        }
    }
    // TCK-6cbv: a clarify request is the agent's to answer — by editing.
    let clarify = if open.iter().any(|view| view.question.clarify_at.is_some()) {
        "\n- clarify requested: edit the question (`question edit <qid>`, same format as add) — the edit clears the flag"
    } else {
        ""
    };
    blocks.push(format!(
        "## Reporting back\n\n\
         - start: `ticket task {} move doing`\n\
         - ask: `ticket task {} question add` (markdown on stdin — `question template` shows the form); `question resolve <qid>` after acting on an answer{clarify}\n\
         - record: `ticket task {} spec append` for plan notes\n\
         - report: `ticket task {} report set` (`report template` shows the form): result, decisions, left out, checked\n\
         - finish: `ticket task {} move done`",
        ticket.id, ticket.id, ticket.id, ticket.id, ticket.id
    ));
    blocks.join("\n\n")
}

/// The `question template` body (TCK-1fxx): the markdown `question add`
/// format with every front-matter key commented, a context paragraph and
/// two options. It must parse warning-free (a test pipes it into `add`).
pub const QUESTION_TEMPLATE_BODY: &str = "\
---
default: 1      # optional: the option you take if nobody answers
blocking: true  # optional: you will not proceed on this point without an answer
multiple: false # optional: true when the human may approve several options
---
# One-line question, ending in \"?\"

Why you ask, what you found (file:line, numbers, links), what is at stake.
A ```mermaid block or an image (./shot.png uploads) when it explains faster.

## First option (recommended)
What choosing it means: effect, cost, risk, what changes for the user.
Prose, a list or a table, whichever explains it.

## Second option
…
";

/// The `question template` output (TCK-1fxx): the ready-to-paste quoted
/// heredoc `ticket task <ID> question add <<'EOF'` … `EOF` around
/// [`QUESTION_TEMPLATE_BODY`], ending in a newline (emitted raw).
pub fn question_template(id: &str) -> String {
    format!("ticket task {id} question add <<'EOF'\n{QUESTION_TEMPLATE_BODY}EOF\n")
}

/// The `report template` body (TCK-z7vr): the sections the web UI reads a
/// report by. Byte for byte the format agreed on TCK-1re7.
pub const REPORT_TEMPLATE_BODY: &str = "\
## Result
What changed, in a few lines.

## Decisions
### Old layouts stay readable
Chose X over Y because Z. Undo cost: low. Source: my call

## Left out

## Checked
What ran, and what was not covered.
";

/// The `report template` output (TCK-z7vr): the ready-to-paste quoted
/// heredoc `ticket task <ID> report set <<'EOF'` … `EOF` around
/// [`REPORT_TEMPLATE_BODY`], ending in a newline (emitted raw).
pub fn report_template(id: &str) -> String {
    format!("ticket task {id} report set <<'EOF'\n{REPORT_TEMPLATE_BODY}EOF\n")
}

/// The brief's `## Assets` section (TCK-5kha): where the files live, then
/// one row per live asset in the caller's order (newest first) — id,
/// filename, kind, size and a `linked from description|spec|report` marker when
/// the document references it by its name or a former one that still
/// resolves to it ([`crate::assets::doc_references_asset`]), the caption on a continuation line as in the show view's section.
fn brief_assets_section(ticket: &Ticket, assets: &[Asset], mirror_dir: &str) -> String {
    let mut section = format!(
        "## Assets\n\nFiles in {mirror_dir}/{}/ — `linked` marks the ones the description, spec or report references.\n",
        crate::assets::ASSET_DIR
    );
    for asset in assets {
        let documents = [
            ("description", &ticket.description),
            ("spec", &ticket.spec),
            ("report", &ticket.report),
        ];
        let linked_from: Vec<&str> = documents
            .into_iter()
            .filter(|(_, doc)| {
                std::iter::once(&asset.filename)
                    .chain(&asset.former_names)
                    .any(|name| crate::assets::doc_references_asset(doc, name))
            })
            .map(|(label, _)| label)
            .collect();
        section.push_str(&format!(
            "\n- {} · {} · {} · {}",
            asset.id,
            asset.filename,
            asset.kind,
            crate::assets::human_size(asset.size),
        ));
        if !linked_from.is_empty() {
            section.push_str(&format!(" · linked from {}", linked_from.join(", ")));
        }
        if let Some(caption) = &asset.caption {
            section.push_str(&format!("\n  {caption}"));
        }
    }
    section
}

/// The brief's `## Parent` section (TCK-0116): `<ID> · <title> · status:
/// <status>`, the parent's description and spec (each capped at
/// [`BRIEF_PARENT_CAP`] chars with a `… (truncated)` marker; an empty one
/// is omitted), then the sibling children with their statuses.
fn brief_parent_section(parent: &BriefParent) -> String {
    let ticket = &parent.ticket;
    let mut section = format!(
        "## Parent\n\n{} · {} · status: {}",
        ticket.id, ticket.title, ticket.status
    );
    for (label, body) in [("Description", &ticket.description), ("Spec", &ticket.spec)] {
        if body.is_empty() {
            continue;
        }
        section.push_str(&format!(
            "\n\n### Parent {}\n\n{}",
            label.to_lowercase(),
            capped(body.trim_end_matches('\n'), BRIEF_PARENT_CAP)
        ));
    }
    if !parent.siblings.is_empty() {
        let lines = parent
            .siblings
            .iter()
            .map(|child| {
                format!(
                    "- {} · {} · {}",
                    child.id,
                    inline_title(&child.title),
                    child.status
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        section.push_str(&format!("\n\n### Sibling children\n\n{lines}"));
    }
    section
}

/// The brief's `## Reports from linked tickets` section (TCK-3ejs): `### <ID>
/// · <title> · <status>` and the text per ticket, each cut at
/// [`BRIEF_PARENT_CAP`] chars. From the ticket that takes the sum of those
/// past [`BRIEF_REPORTS_CAP`] on, only the command that prints the report.
fn brief_reports_section(reports: &[crate::store::LinkedReport]) -> String {
    let mut section = "## Reports from linked tickets".to_string();
    let mut used = 0;
    for linked in reports {
        let id = &linked.id;
        let text = linked.report.trim_end();
        used += text.chars().count().min(BRIEF_PARENT_CAP);
        if used > BRIEF_REPORTS_CAP {
            section.push_str(&format!("\n\n- {id}: ticket task {id} report get"));
        } else {
            section.push_str(&format!(
                "\n\n### {id} · {} · {}\n\n{}",
                linked.title,
                linked.status,
                capped(text, BRIEF_PARENT_CAP)
            ));
        }
    }
    section
}

/// `text` cut at `cap` chars (char boundary) with a `… (truncated)` line.
fn capped(text: &str, cap: usize) -> String {
    if text.chars().count() <= cap {
        return text.to_string();
    }
    let cut: String = text.chars().take(cap).collect();
    format!("{}\n\n… (truncated)", cut.trim_end())
}

/// One brief questions section: the heading, then one [`question_block`]
/// per view (verbatim bytes — suggestions render as checkboxes, an answer
/// rides inside as the `> **Answer**` quote).
fn question_section(heading: &str, views: &[QuestionView]) -> String {
    let body = views
        .iter()
        .map(question_block)
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("{heading}\n\n{body}")
}

// --- shared partials ------------------------------------------------------------

/// `ID (Title…)` items joined by `, ` — the inline form of one relation
/// list (titles truncated at [`INLINE_TITLE_WIDTH`]).
fn inline_list(list: &[crate::store::LinkEntry]) -> String {
    list.iter()
        .map(|entry| format!("{} ({})", entry.id, inline_title(&entry.title)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One inline title, truncated at [`INLINE_TITLE_WIDTH`] chars (char
/// boundary, trailing whitespace trimmed before the ellipsis — titles are
/// single-line by validation, so no other normalization is needed).
/// Inline title truncation at [`INLINE_TITLE_WIDTH`] with `…` (search
/// rows and the `similar` header/title cells, TCK-0030).
pub fn inline_title(title: &str) -> String {
    if title.chars().count() <= INLINE_TITLE_WIDTH {
        return title.to_string();
    }
    let cut: String = title.chars().take(INLINE_TITLE_WIDTH).collect();
    format!("{}…", cut.trim_end())
}

/// `YYYY-MM-DD` from a canonical `%Y-%m-%dT%H:%M:%SZ` timestamp (markdown
/// headers; full ISO only in `--json`).
fn header_date(timestamp: &str) -> &str {
    &timestamp[..timestamp.len().min(10)]
}

/// `YYYY-MM-DD HH:MM` from a canonical timestamp (the `modified` segment).
/// Shorter (synthetic) values fall back to the date-only form.
pub(crate) fn header_datetime(timestamp: &str) -> String {
    if timestamp.len() >= 16 {
        format!("{} {}", header_date(timestamp), &timestamp[11..16])
    } else {
        header_date(timestamp).to_string()
    }
}

/// One markdown table cell: pipes are escaped so a `|` inside a title
/// cannot split the column (the theme-table rule).
/// Escape a table cell value (pipes; used by every table renderer,
/// `similar` included — TCK-0030).
pub fn cell(value: &str) -> String {
    value.replace('|', "\\|")
}

/// TCK-7v8m: a ticket description's one-paragraph excerpt (the questions
/// inbox card's `ticket_excerpt`): the first paragraph that is not a
/// heading, fenced code, a table, an image or an HTML comment. List
/// markers are stripped (items joined with ` · `), whitespace is flattened,
/// and the text is cut at `max` chars (char-safe, trailing `…`). `None`
/// when nothing qualifies. A derived field — not part of any markdown
/// golden; the full text stays on `task show`.
pub fn description_excerpt(desc: &str, max: usize) -> Option<String> {
    let mut para: Vec<&str> = Vec::new();
    let mut skip = false;
    let mut fence: Option<char> = None;
    let mut in_comment = false;
    for raw in desc.lines() {
        let line = raw.trim();
        if let Some(marker) = fence {
            if fence_marker(line) == Some(marker) {
                fence = None;
            }
            continue;
        }
        if in_comment {
            in_comment = !line.contains("-->");
            continue;
        }
        let opens_fence = fence_marker(line);
        let comment = line.starts_with("<!--");
        if line.is_empty() || opens_fence.is_some() || comment || is_atx_heading(line) {
            if let Some(text) = excerpt_paragraph(&para, skip, max) {
                return Some(text);
            }
            para.clear();
            skip = false;
            fence = opens_fence;
            in_comment = comment && !line.contains("-->");
            continue;
        }
        if para.is_empty() && (line.starts_with('|') || line.starts_with("![")) {
            skip = true;
        }
        para.push(line);
    }
    excerpt_paragraph(&para, skip, max)
}

/// The fence character (`` ` `` or `~`) a line opens/closes with, if any.
fn fence_marker(line: &str) -> Option<char> {
    ["```", "~~~"]
        .iter()
        .find(|marker| line.starts_with(**marker))
        .and_then(|marker| marker.chars().next())
}

/// An ATX heading line: 1–6 `#` then a space or the end of the line.
fn is_atx_heading(line: &str) -> bool {
    let hashes = line.chars().take_while(|ch| *ch == '#').count();
    (1..=6).contains(&hashes)
        && line[hashes..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace)
}

/// A list item's text without its marker (`-`, `*`, `+`, `1.`, `1)`, and a
/// task box), or `None` for a plain line.
fn strip_list_marker(line: &str) -> Option<&str> {
    let rest = if let Some(rest) = ["- ", "* ", "+ "]
        .iter()
        .find_map(|marker| line.strip_prefix(*marker))
    {
        rest
    } else {
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        line[digits..]
            .strip_prefix(". ")
            .or_else(|| line[digits..].strip_prefix(") "))?
    };
    let rest = rest.trim_start();
    Some(
        ["[ ] ", "[x] ", "[X] "]
            .iter()
            .find_map(|boxed| rest.strip_prefix(*boxed))
            .unwrap_or(rest),
    )
}

/// One collected paragraph as excerpt text (see [`description_excerpt`]).
fn excerpt_paragraph(lines: &[&str], skip: bool, max: usize) -> Option<String> {
    if skip {
        return None;
    }
    let mut items: Vec<String> = Vec::new();
    for line in lines {
        let line = line.strip_prefix('>').map_or(*line, str::trim_start);
        match (strip_list_marker(line), items.last_mut()) {
            (None, Some(last)) => {
                last.push(' ');
                last.push_str(line);
            }
            (Some(item), _) => items.push(item.to_string()),
            (None, None) => items.push(line.to_string()),
        }
    }
    let flat = items
        .iter()
        .map(|item| item.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    if flat.is_empty() {
        return None;
    }
    if flat.chars().count() <= max {
        return Some(flat);
    }
    let cut: String = flat.chars().take(max).collect();
    Some(format!("{}…", cut.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::description_excerpt;

    #[test]
    fn excerpt_skips_headings_fences_tables_images_and_comments() {
        let desc = "# Title\n\n<!-- a\nnote -->\n\n```rust\nlet x = 1;\n```\n\n| a | b |\n|---|---|\n\n![shot](assets/a.png)\n\n## Problem\nThe inbox  shows\nonly the question.\n\nSecond paragraph.";
        assert_eq!(
            description_excerpt(desc, 200).as_deref(),
            Some("The inbox shows only the question.")
        );
    }

    #[test]
    fn excerpt_joins_list_items() {
        let desc = "- first item\n- [x] second\n  continued\n1. third";
        assert_eq!(
            description_excerpt(desc, 200).as_deref(),
            Some("first item · second continued · third")
        );
    }

    #[test]
    fn excerpt_is_none_when_nothing_qualifies() {
        assert_eq!(description_excerpt("", 200), None);
        assert_eq!(description_excerpt("   \n\n", 200), None);
        assert_eq!(
            description_excerpt("## Only a heading\n```\ncode\n```", 200),
            None
        );
    }

    #[test]
    fn excerpt_cuts_on_char_boundaries() {
        let desc = "é".repeat(10);
        assert_eq!(description_excerpt(&desc, 4).as_deref(), Some("éééé…"));
        assert_eq!(description_excerpt("ab  cd", 3).as_deref(), Some("ab…"));
        assert_eq!(description_excerpt("abc", 3).as_deref(), Some("abc"));
    }
}
