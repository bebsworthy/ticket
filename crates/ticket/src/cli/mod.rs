//! The clap derive tree mirroring SPEC §6 exactly — the CLI contract frozen
//! by TCK-0001. Help text is agent-facing (agents read `--help` to learn the
//! surface): wording is derived from SPEC §6, review once, then freeze.
//!
//! Verified clap 4.6 patterns (journal Run 1):
//! - `--json` / `--project` declared once on the root with `global = true`
//!   (works before subcommands and on leaf commands).
//! - `task <ID> …` = named subcommands (`new`) + `external_subcommand`
//!   capture and a **two-stage re-parse** ([`try_parse_task_target`]),
//!   because post-ID global flags are swallowed by the capture.
//! - `propagate_version = true`, `disable_help_subcommand = true`
//!   (`ticket help` errors; use `--help`).
//! - Do NOT set `args_conflicts_with_subcommands` (breaks
//!   `ticket --json task …`); keep `wrap_help` disabled (byte-stable help).

use std::ffi::OsStr;

use clap::builder::{StringValueParser, TypedValueParser};
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

/// Global flags threaded through dispatch (spec: `CliContext`).
///
/// Project resolution — `--project`/`TICKET_PROJECT` (this field; the clap
/// env hook already folds the environment into it, so it is the single
/// source) → registry lookup, else walk up from CWD to the nearest
/// `.ticket/` (SPEC §5.3) — lives in `ticket::project::resolution`.
#[derive(Debug, Clone)]
pub struct CliContext {
    /// `--json`: emit the JSON envelope instead of markdown.
    pub json: bool,
    /// `--project <CODE>` / `TICKET_PROJECT` override, if given.
    pub project: Option<String>,
}

impl From<&Cli> for CliContext {
    fn from(cli: &Cli) -> Self {
        Self {
            json: cli.json,
            project: cli.project.clone(),
        }
    }
}

/// Ticket — a deliberately simple task tracker for personal projects,
/// optimized for LLM coding agents.
#[derive(Debug, Parser)]
#[command(
    name = "ticket",
    version,
    about = "Deliberately simple task tracker for personal projects, optimized for LLM coding agents",
    propagate_version = true,
    disable_help_subcommand = true
)]
pub struct Cli {
    /// Output JSON (envelope `{"ok":…,"data":…,"error":…}`) instead of markdown
    #[arg(long, global = true)]
    pub json: bool,

    /// Project shortcode (env: TICKET_PROJECT; default: nearest .ticket/ walking up from CWD)
    #[arg(
        long,
        value_name = "CODE",
        global = true,
        env = "TICKET_PROJECT",
        hide_env_values = true
    )]
    pub project: Option<String>,

    #[command(subcommand)]
    pub command: Commands,
}

impl Cli {
    /// The ticket ids on the command line of a command that writes
    /// (TCK-rzaz): they must be whole. Empty for a command that reads.
    pub fn written_ids(&self) -> Vec<String> {
        match &self.command {
            Commands::Task { command } => match command {
                TaskCommand::New { parent, .. } => parent.iter().cloned().collect(),
                TaskCommand::Other(tokens) => match try_parse_task_target(tokens) {
                    Ok(target) => target.written_ids(),
                    Err(_) => Vec::new(),
                },
            },
            Commands::Sync {
                keep_file, keep_db, ..
            } => [keep_file, keep_db]
                .into_iter()
                .flatten()
                .filter_map(|spec| spec.split_once(':'))
                .map(|(id, _)| id.to_string())
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The ratified command tree (SPEC §6). Variant order = help order.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Initialize a Ticket project: create `.ticket/` (config + database),
    /// create the task directory, register the project (SPEC §8)
    Init {
        /// Project shortcode (`[A-Z][A-Z0-9-]{1,9}`, e.g. PRJ)
        shortcode: String,
        /// Project root directory
        #[arg(long, value_name = "DIR")]
        path: Option<String>,
        /// Task directory relative to the project root (default: docs/tasks)
        #[arg(long, value_name = "DIR")]
        task_dir: Option<String>,
        /// Re-register in the global registry even if already initialized
        #[arg(long)]
        force_register: bool,
        /// Leave out the ticket templates (bug, feature, spike)
        #[arg(long)]
        no_templates: bool,
    },

    /// Serve the local web UI (127.0.0.1 only, no auth — SPEC §7)
    Serve {
        /// Port to bind
        #[arg(long, value_name = "N", default_value_t = 7878)]
        port: u16,
        /// Do not open the browser
        #[arg(long)]
        no_open: bool,
    },

    /// Manage the global project registry (SPEC §5.3)
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },

    /// Create tickets (`task new`) or operate on one by ID (`task <ID> …`)
    ///
    /// Use `task new <title>` to create. `task <ID> <command>` operates on
    /// an existing ticket (bare `task <ID>` shows it). Commands that only
    /// read also take the start of an ID that one ticket has (`k3v`,
    /// `PRJ-k3v`: at least 3 characters, one a letter). Per-ticket commands
    /// (SPEC §6): update · edit · move <status> · claim · heartbeat ·
    /// reclaim · unclaim · delete [--purge] · restore · desc [get|set|append|patch] · spec [get|set|append|patch] ·
    /// report [get|set|append|patch|template] · comment add|list|close|reopen|edit|remove ·
    /// question add|list|answer|approve|unapprove|unanswer|clarify|unclarify|resolve|reopen|edit|template ·
    /// link add|remove · links ·
    /// asset add|list|get|replace|update|versions|remove · brief
    #[command(alias = "t")]
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },

    /// List tickets (default scope: open statuses, not deleted)
    ///
    /// Sorted by board order: the open lanes doing, todo, backlog, idea,
    /// each top to bottom as arranged on the board (board order is the
    /// priority order), then done and canceled, most recently closed
    /// first. `#` is the ticket's position in its column. Reorder with
    /// `ticket order <status> set` or `task <ID> move <status> --top`.
    List {
        /// Filter by status (repeatable, AND across uses): a status name
        /// (idea|backlog|todo|doing|done|canceled) or a group word (open|closed)
        #[arg(long, value_name = "STATUS")]
        status: Vec<String>,
        /// Filter by theme slug (repeatable)
        #[arg(long, value_name = "THEME")]
        theme: Vec<String>,
        /// Filter by target application release
        #[arg(long, value_name = "N")]
        release: Option<u32>,
        /// Only open tickets (idea, backlog, todo, doing) — the default scope
        #[arg(long, conflicts_with = "closed")]
        open: bool,
        /// Only closed tickets (done, canceled)
        #[arg(long)]
        closed: bool,
        /// Include closed AND soft-deleted tickets (disables both defaults)
        #[arg(long)]
        all: bool,
        /// Maximum number of tickets to print (default: 50; 0 = unlimited)
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
        /// Only the direct children of this parent ticket (its ID, or the
        /// start of it)
        #[arg(long, value_name = "ID")]
        parent: Option<String>,
        /// Row order: board (status lanes, then position in the column) or
        /// created (creation order)
        #[arg(long, value_name = "ORDER", default_value = "board", value_parser = sort_values())]
        sort: String,
    },

    /// Read or set the order of one board column (board order is the
    /// priority order)
    ///
    /// `order <status>` prints the column top to bottom. `order <status>
    /// set` reads ticket IDs from stdin, one per line (a leading `-`/`*`
    /// bullet or `N.` is allowed; the rest of a line after the ID is
    /// ignored): the listed tickets move to the top of the column in that
    /// order, and every unlisted ticket keeps its relative order after
    /// them. One transaction; prints the new column. Only open statuses
    /// (idea|backlog|todo|doing) have an order.
    Order {
        /// Open status whose column to read or set (idea|backlog|todo|doing)
        status: String,
        #[command(subcommand)]
        command: Option<OrderCommand>,
    },

    /// Show the next ticket to work on: the first ready ticket of the todo
    /// column (board order; `ready` lists them all)
    ///
    /// Ready means: no open ticket blocks it or one of its ancestors, it
    /// has no open blocking question, and nobody is assigned to it (an
    /// expired lease is nobody). Skipped tickets are reported on stderr with
    /// the reasons, and so are the tickets in doing whose lease expired: they
    /// are not picked, `task <ID> reclaim` takes one. Exits 0
    /// with an empty result when no ticket in the column is ready or
    /// the column is empty. With --claim the pick is claimed for you
    /// (assignee + doing, atomically; needs TICKET_ACTOR or git
    /// user.name): a ticket someone else claims first is skipped for the
    /// next ready one, and only when every one is lost does it exit 1.
    ///
    /// With --stream S the pick is the current ticket of work stream S
    /// (`ticket stream`): its first ticket that is not closed — never a later
    /// one. Exits 0 with an empty result and one explanatory line when the
    /// stream is done, waits on other streams, or its current ticket is
    /// blocked, waiting on a blocking question or assigned to someone else.
    /// With --claim a lost claim exits 1 (no other ticket is tried).
    Next {
        /// Column to pick from (idea|backlog|todo|doing)
        #[arg(long, value_name = "STATUS", default_value = "todo")]
        status: String,
        /// Print the ticket's agent briefing instead of the show view
        #[arg(long)]
        brief: bool,
        /// Claim the pick (as `task <ID> claim` does)
        #[arg(long)]
        claim: bool,
        /// How long the claim holds without a heartbeat (30m, 4h, 2d)
        #[arg(long, value_name = "DUR", requires = "claim")]
        ttl: Option<String>,
        /// Pick the current ticket of this stream instead of a column
        #[arg(long, value_name = "S", conflicts_with = "status")]
        stream: Option<String>,
    },

    /// List the tickets that can start now: the ready tickets of the todo
    /// column, in board order
    ///
    /// Ready means: no open ticket blocks it or one of its ancestors, it
    /// has no open blocking question, and nobody is assigned to it (an
    /// expired lease is nobody) — the rule of `next`, which hands out the
    /// first one. A blocker inside the ancestor's own family does not count
    /// for its descendants. Tickets in doing whose lease expired are named
    /// under the list. --explain
    /// also lists the rest of the column with the reasons (`--json` always
    /// has them). Exits 0 when nothing is ready.
    Ready {
        /// Column to list (idea|backlog|todo|doing)
        #[arg(long, value_name = "STATUS", default_value = "todo")]
        status: String,
        /// Also list the tickets that are not ready, each with why
        #[arg(long)]
        explain: bool,
    },

    /// What changed since a point: a git commit, a date, or your last mark
    ///
    /// Lists the tickets created, closed, moved (from → to, with the
    /// reasons), retitled and deleted since then, the new and the answered
    /// questions, and the new comments; newest first in each group.
    ///
    /// --since takes `last` (the state you last saved with --mark), a UTC
    /// date (2026-11-24, 2026-11-24T09:30:00Z), or a git commit (HEAD~3, a
    /// branch, a tag, a hash). A commit is compared with the mirror files it
    /// holds, so what was written but not committed by then counts as new.
    /// A date goes by timestamps: it cannot show retitled or restored
    /// tickets, and a change dated before it that a later pull brought is
    /// not listed.
    ///
    /// It ends with the documents that have open comments (`ticket doc
    /// comment list`), whatever the point.
    ///
    /// Read-only, except --mark: it saves the state just listed as your
    /// `last`. Marks are kept per actor, in this checkout's database only.
    Changes {
        /// What to compare with: last, a date or a git commit
        #[arg(long, value_name = "POINT", default_value = "last")]
        since: String,
        /// Save the state now listed as your `last`
        #[arg(long)]
        mark: bool,
    },

    /// Comments people leave on the project's documents
    ///
    /// The web UI shows the project's markdown files, and people comment on
    /// them there. The comments are in a log that is committed with the
    /// project (`<task dir>/_docs/comments.jsonl`), not on a ticket.
    Doc {
        #[command(subcommand)]
        command: DocCommand,
    },

    /// Work streams: tickets for several implementers to work in parallel
    ///
    /// One set of streams per project, kept in the database only (not
    /// mirrored, not in git): advisory sequencing that never changes a
    /// ticket, a link or the board order, and can be rewritten at any
    /// time. A stream is a name and an ordered list of tickets (the work
    /// sequence); `after` orders streams (never a `blocks` link) — streams
    /// with no `after` path between them run in parallel. Bare `stream`
    /// prints them with each one's state (done|active|ready|waiting),
    /// progress, current ticket and claimant, then the todo tickets in no
    /// stream — in the format `stream set` reads, so the output
    /// round-trips after edits.
    Stream {
        #[command(subcommand)]
        command: Option<StreamCommand>,
    },

    /// Full-text search across tickets (FTS5)
    ///
    /// Searchable: title, description, spec, report, comments, questions (open and
    /// closed), asset filenames and captions; deleted tickets never match. The query is FTS5 syntax:
    /// bare words (implicit AND), "exact phrase", OR / AND / NOT operators
    /// (a bare -term is NOT), prefix `foo*`, column filters (`spec:foo`,
    /// `title:bar` — several filters union their sources, and the union
    /// ANDs with --scope). Hyphenated tokens (PRJ-k3v9, kebab-case) and
    /// snake_case match as single tokens; diacritics fold (cafe finds
    /// café). CJK runs are single tokens — match a prefix with 中文* (no
    /// bare-word split). Queries are capped at 32 FTS5 terms — over the
    /// cap exits 1 (narrow the query).
    Search {
        /// Search query (FTS5: "exact phrase", OR, prefix foo*, NOT /
        /// -term, col:term)
        query: String,
        /// Where to search (default: all sources)
        #[arg(
            long,
            value_name = "title|desc|spec|report|comments|questions|assets|all"
        )]
        scope: Option<String>,
    },

    /// The tickets that a query keeps, open and closed, in board order
    /// (SPEC §6 "Query").
    ///
    /// Space is AND, a comma between values is OR, a leading `-` is NOT;
    /// there are no operators and no brackets. A term without a key is a
    /// word to find, as `ticket search` finds it. A value with a space, or
    /// a word with a colon, stands in quotes: assignee:"Boyd E". Keys and
    /// status names in any case.
    #[command(after_help = crate::query::keys::help())]
    Query {
        /// The query, e.g. "is:ready status:todo modified:7d" (- reads stdin)
        #[arg(allow_hyphen_values = true, value_parser = QueryText)]
        query: String,
        /// Nest the matches under their parents (under:X is the root of its
        /// tickets)
        #[arg(long)]
        tree: bool,
        /// Maximum tickets to show (default: 50; 0 = unlimited)
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },

    /// Rank tickets by embedding similarity to <ID> (TCK-0030, SPEC
    /// §6/Q-021): scores every other live ticket against the target's
    /// indexed chunks (max cosine over chunk pairs) and prints the
    /// top-k table with scores and shared-theme/release markers. Needs
    /// the optional `embeddings` feature and a built index
    /// (`ticket index build`). HIDDEN from help in default builds
    /// (Q-021: `similar` plumbing is invisible unless the feature is
    /// on); visible and working under `--features embeddings`.
    #[cfg_attr(not(feature = "embeddings"), command(hide = true))]
    Similar {
        /// Ticket ID (e.g. PRJ-k3v9), or the start of one
        #[arg(value_name = "ID")]
        id: String,
        /// Maximum rows to print (default: 10; 0 = unlimited)
        #[arg(long, value_name = "N")]
        limit: Option<usize>,
    },

    /// Manage the local embedding index (optional `embeddings` feature,
    /// TCK-0029): status, and the incremental builder behind
    /// `ticket similar` (TCK-0030). Compiled in every build so the
    /// command answers with a helpful error, but HIDDEN from help in
    /// default builds (Q-021: `similar` plumbing is invisible unless the
    /// feature is on) — the frozen help bytes never change.
    #[cfg_attr(not(feature = "embeddings"), command(hide = true))]
    Index {
        #[command(subcommand)]
        command: IndexCommand,
    },

    /// Manage the theme registry (SPEC §4.5)
    Theme {
        #[command(subcommand)]
        command: ThemeCommand,
    },

    /// Ticket templates: what `task new --template` starts a ticket from
    ///
    /// A template is a file, `<task dir>/_templates/<name>.md`, committed
    /// with the project: its body is the new ticket's description, and
    /// optional frontmatter (title, status, theme, release) sets fields.
    /// `<name>.spec.md` beside it is the new ticket's spec: headings, HTML
    /// comments and empty list items only, so that a spec nobody has written
    /// counts as none. Add, change and remove them in an editor.
    Template {
        #[command(subcommand)]
        command: TemplateCommand,
    },

    /// Sync the markdown mirror (TCK-0011/0017/0018): hand-edited
    /// ticket.md, spec.md or report.md files whose database side has not moved are
    /// auto-imported, hand-authored directories with no ticket row are
    /// adopted, and what remains is reported — conflicts (both sides
    /// changed, unparsable files, questions.md edits, deleted files),
    /// missing files and extra directories, each conflict with its two
    /// resolution commands. On a TTY (no resolution flags) an
    /// interactive picker offers the diff per conflict. Exit 2 while
    /// conflicts/missing/extra remain; imports, adoptions and
    /// resolutions exit 0.
    Sync {
        /// Include soft-deleted (tombstoned) tickets in the sync
        #[arg(long)]
        all: bool,
        /// Create ONLY missing files/directories (never overwrites a
        /// hand-edited file; conflicts are resolved with --keep-file/
        /// --keep-db, never here)
        #[arg(long)]
        repair: bool,
        /// Rebuild the full-text search index from the database before the
        /// audit (repair hammer for a stale index; a database write, never
        /// blocked by mirror drift)
        #[arg(long)]
        reindex: bool,
        /// Resolve a conflict by keeping the FILE: force-import the hand
        /// edit into the database (unparsable file → error, nothing
        /// applied). PATH = exact relative path, <ID>:<file>
        /// (ticket.md, assets/shot.png), or <ID>:* for every conflicted file
        /// of the ticket
        #[arg(long, value_name = "PATH")]
        keep_file: Option<String>,
        /// Resolve a conflict by keeping the DATABASE: archive the hand
        /// edit to .ticket/lost+found/ and regenerate the canonical file
        /// (same PATH forms; composes with --keep-file)
        #[arg(long, value_name = "PATH")]
        keep_db: Option<String>,
    },

    /// Install the Ticket skill for coding agents (SPEC §9)
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },

    /// Print version information (CLI semver, storage schema, markdown format)
    Version,

    /// The field-level git merge driver for `ticket.md` (TCK-0135):
    /// invoked by git as `merge.ticket.driver`, never by hand. Hidden, so
    /// the root help bytes stay frozen; `main()` handles it before any
    /// project resolution (no store, no envelope, nothing on stdout; exit
    /// 0 clean, 1 conflicts left in OURS).
    #[command(hide = true)]
    MergeFile {
        /// The merge base (git's %O)
        #[arg(value_name = "BASE")]
        base: std::path::PathBuf,
        /// Our version, overwritten with the result (git's %A)
        #[arg(value_name = "OURS")]
        ours: std::path::PathBuf,
        /// Their version (git's %B)
        #[arg(value_name = "THEIRS")]
        theirs: std::path::PathBuf,
        /// Conflict-marker width (git's %L; default 7)
        #[arg(long, value_name = "N")]
        marker_size: Option<usize>,
        /// The file's path in the repository, for messages (git's %P)
        #[arg(long, value_name = "P")]
        path: Option<String>,
    },
}

/// `ticket index …` subcommands (TCK-0029, SPEC §2.1). Both honor
/// `--json` like every command.
#[derive(Debug, Subcommand)]
pub enum IndexCommand {
    /// Show the index status: model (name/revision/present), chunk
    /// counts, stale tickets, dims — read-only, never downloads
    Status,
    /// Build or refresh the embedding index: downloads the pinned model
    /// on first run (~23 MB, sha256-verified), then embeds title/desc/spec
    /// chunks of every live ticket whose revision changed (incremental;
    /// chunks of deleted tickets are removed)
    Build {
        /// Re-embed every live ticket, even up-to-date ones
        #[arg(long)]
        force: bool,
    },
}

/// `ticket project …` subcommands (SPEC §6). Argument shapes are
/// TCK-0003's: `register [DIR]` adopts the project at DIR (default: the
/// current directory), `unregister <SHORTCODE>` drops a registry entry.
#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// List registered projects (markdown table: shortcode, path, #tickets)
    List,
    /// Show the resolved project: config + counts
    Show,
    /// Register the current project (re-register on a fresh machine)
    Register {
        /// Project root directory (default: current directory)
        #[arg(value_name = "DIR")]
        path: Option<String>,
    },
    /// Remove a project from the registry (files on disk untouched)
    Unregister {
        /// Shortcode of the registry entry to remove
        shortcode: String,
    },
    /// List the questions of every registered project (works outside any project)
    Questions {
        /// Only questions in this state (open|answered|resolved)
        #[arg(long, value_name = "open")]
        status: Option<String>,
    },
}

/// `ticket theme …` subcommands (SPEC §6). The TCK-0008 final surface
/// (replacing TCK-0001's explicit placeholders `add <slug> <name>` /
/// `rename <slug> <new-name>` — this ticket owns the change, logged in its
/// journal): `add <name> [--slug] [--description] [--color]`,
/// `rename <slug> [--name] [--description] [--color]`, `delete <slug>`.
#[derive(Debug, Subcommand)]
pub enum ThemeCommand {
    /// List themes (markdown table: slug, name, description, color, #tickets)
    List,
    /// Add a theme; the slug is derived from the name unless --slug is given
    Add {
        /// Human-readable theme name (single line)
        name: String,
        /// Explicit slug (default: derived from the name; [a-z0-9-], max 32)
        #[arg(long, value_name = "SLUG")]
        slug: Option<String>,
        /// Theme description
        #[arg(long, value_name = "TEXT")]
        description: Option<String>,
        /// Theme color #rrggbb (case-insensitive hex; consumed by the web UI)
        #[arg(long, value_name = "COLOR")]
        color: Option<String>,
    },
    /// Change a theme's display fields (name, description, color)
    ///
    /// The slug is the stable identity and never changes: to "rename the
    /// slug", add a new theme and update the tickets referencing the old
    /// one (`ticket task <ID> update` with {"theme": "new-slug"}).
    Rename {
        /// Existing theme slug
        slug: String,
        /// New display name (the slug stays)
        #[arg(long, value_name = "TEXT")]
        name: Option<String>,
        /// New description (empty string clears it)
        #[arg(long, value_name = "TEXT")]
        description: Option<String>,
        /// New color #rrggbb (empty string clears it)
        #[arg(long, value_name = "COLOR")]
        color: Option<String>,
    },
    /// Delete a theme (blocked while tickets reference it)
    ///
    /// Deletion is recoverable only by re-adding the theme with the same
    /// slug (`ticket theme add <name> --slug <slug>`); ticket references
    /// must be gone first (they block the delete).
    Delete {
        /// Theme slug
        slug: String,
    },
}

/// `ticket template …` subcommands (SPEC §6; TCK-e97g).
#[derive(Debug, Subcommand)]
pub enum TemplateCommand {
    /// List the templates (markdown table; a broken one says why)
    List,
    /// Show one template: what it sets, its description and its spec
    Show {
        /// Template name
        name: String,
    },
    /// Write the built-in templates (bug, feature, spike) whose files do not
    /// exist; a file that is there is never changed
    Install,
}

/// `ticket skill …` subcommands (SPEC §6; TCK-0012).
#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Install the skill and usage instructions (idempotent, local only).
    /// Prompts only on a TTY and only for missing decisions; non-TTY runs
    /// use detection defaults and print the choices they made.
    Install {
        /// Target agent (default: detected — .claude/ → claude, .cursor/ →
        /// cursor, else zcode)
        #[arg(long, value_name = "zcode|claude|cursor|all")]
        agent: Option<String>,
        /// Where to append the usage block (default: the agent's pairing —
        /// zcode/cursor → AGENTS.md, claude → CLAUDE.md, all → both)
        #[arg(long, value_name = "agents|claude|both|none")]
        instructions: Option<String>,
        /// Accept all defaults; never prompt (non-interactive runs)
        #[arg(long)]
        yes: bool,
    },
    /// Remove the managed usage block from AGENTS.md / CLAUDE.md (skill
    /// files are left in place; the report lists them)
    Uninstall,
}

/// Stage one of `ticket task …`: the named `new` subcommand plus the
/// `external_subcommand` capture that grabs `["<ID>", …]` for the
/// two-stage re-parse (see [`try_parse_task_target`]).
#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// Create a new ticket; prints the new ID
    New {
        /// Ticket title (one line)
        title: String,
        /// Initial status (default: backlog)
        #[arg(long, value_name = "S")]
        status: Option<String>,
        /// Theme slug
        #[arg(long, value_name = "T")]
        theme: Option<String>,
        /// Target application release
        #[arg(long, value_name = "N")]
        release: Option<u32>,
        /// Parent ticket ID (the new ticket becomes its child)
        #[arg(long, value_name = "ID")]
        parent: Option<String>,
        /// Idempotency key: if a ticket was created with it, print that one instead
        #[arg(long, value_name = "K")]
        key: Option<String>,
        /// Start from this template (`ticket template list`): its
        /// description and spec, and its status, theme and release unless
        /// given here
        #[arg(long, value_name = "NAME")]
        template: Option<String>,
    },

    /// `ticket task <ID> …` — operate on an existing ticket
    #[command(external_subcommand)]
    Other(Vec<String>),
}

// Stage-two parser for `ticket task <ID> …` (implementation note, kept out
// of the clap-visible doc comment below so `--help` states the user-facing
// contract only): re-parses the tokens captured by `TaskCommand::Other` —
// the ID as a positional, the per-ticket subcommand tree, and copies of the
// root global flags. Post-ID flags (`task PRJ-0001 question add --json
// --project PRJ`) are swallowed by the external capture and only resurface
// here (journal Run 1, verified).
//
// Usage-line wiring (TCK-0001 finding 3): `bin_name = "ticket task <ID>"`
// carries the ID into every nested usage line — clap derives depth-3 usage
// (`ticket task <ID> desc get`) from the depth-2 `bin_name`, which would
// otherwise drop the ID. `subcommand_negates_reqs` stops clap re-appending
// the required `<ID>` to depth-2 usage names (the bin_name already carries
// it; without this, depth-2 would read `ticket task <ID> <ID> update`), and
// `override_usage` pins the top-level line, which would otherwise double
// the `<ID>` too. No effect on parsing: `bin_name` only feeds help/usage
// strings, and stage two always receives the ID (stage one's external
// capture requires at least one token).
/// Operate on an existing ticket by ID (`ticket task <ID> …`)
///
/// Bare `task <ID>` shows the ticket. Commands that only read also take the
/// start of an ID that one ticket has (`k3v`, `PRJ-k3v`: at least 3
/// characters, one a letter); commands that write need all of it.
/// Per-ticket commands (SPEC §6):
/// update · edit · move <status> · claim · heartbeat · reclaim · unclaim ·
/// delete [--purge] · restore · desc [get|set|append|patch] · spec [get|set|append|patch] ·
/// report [get|set|append|patch|template] · comment add|list|close|reopen|edit|remove ·
/// question add|list|answer|approve|unapprove|unanswer|clarify|unclarify|resolve|reopen|edit|template ·
/// link add|remove · links ·
/// asset add|list|get|replace|update|versions|remove · brief
#[derive(Debug, Parser)]
#[command(
    name = "task",
    bin_name = "ticket task <ID>",
    override_usage = "ticket task [OPTIONS] <ID> [COMMAND]",
    subcommand_negates_reqs = true,
    disable_help_subcommand = true
)]
pub struct TaskTarget {
    /// Ticket ID (e.g. PRJ-k3v9); bare `task <ID>` shows the ticket
    pub id: String,

    #[command(subcommand)]
    pub command: Option<TaskIdCommand>,

    // Copies of the root global flags (post-ID flags are swallowed by the
    // stage-one external capture — see the struct-level comment above).
    // Help text matches the root declarations word for word.
    /// Output JSON (envelope `{"ok":…,"data":…,"error":…}`) instead of markdown
    #[arg(long, global = true)]
    pub json: bool,

    /// Project shortcode (env: TICKET_PROJECT; default: nearest .ticket/ walking up from CWD)
    #[arg(
        long,
        value_name = "CODE",
        global = true,
        env = "TICKET_PROJECT",
        hide_env_values = true
    )]
    pub project: Option<String>,
}

impl TaskTarget {
    /// [`Cli::written_ids`] of a per-ticket command.
    fn written_ids(&self) -> Vec<String> {
        match &self.command {
            None => Vec::new(),
            Some(command) if command.only_reads() => Vec::new(),
            Some(TaskIdCommand::Link {
                command: LinkCommand::Add { other_id, .. } | LinkCommand::Remove { other_id, .. },
            }) => vec![self.id.clone(), other_id.clone()],
            Some(_) => vec![self.id.clone()],
        }
    }
}

impl TaskIdCommand {
    /// Whether the command only reads, and so takes the start of the
    /// ticket's id (TCK-rzaz, SPEC §6 "Part of an id"). No wildcard: a new
    /// command has to say.
    pub fn only_reads(&self) -> bool {
        match self {
            TaskIdCommand::Update { .. }
            | TaskIdCommand::Edit
            | TaskIdCommand::Move { .. }
            | TaskIdCommand::Delete { .. }
            | TaskIdCommand::Restore
            | TaskIdCommand::Claim { .. }
            | TaskIdCommand::Heartbeat { .. }
            | TaskIdCommand::Reclaim { .. }
            | TaskIdCommand::Unclaim
            | TaskIdCommand::Link { .. } => false,
            TaskIdCommand::Links | TaskIdCommand::Brief => true,
            TaskIdCommand::Desc { command } => match command {
                None | Some(DescCommand::Get) => true,
                Some(
                    DescCommand::Set { .. }
                    | DescCommand::Append { .. }
                    | DescCommand::Patch { .. },
                ) => false,
            },
            TaskIdCommand::Spec { command } => match command {
                None | Some(SpecCommand::Get) => true,
                Some(
                    SpecCommand::Set { .. }
                    | SpecCommand::Append { .. }
                    | SpecCommand::Patch { .. },
                ) => false,
            },
            TaskIdCommand::Report { command } => match command {
                None | Some(ReportCommand::Get | ReportCommand::Template) => true,
                Some(
                    ReportCommand::Set { .. }
                    | ReportCommand::Append { .. }
                    | ReportCommand::Patch { .. },
                ) => false,
            },
            TaskIdCommand::Comment { command } => match command {
                CommentCommand::List { .. } => true,
                CommentCommand::Add { .. }
                | CommentCommand::Close { .. }
                | CommentCommand::Reopen { .. }
                | CommentCommand::Edit { .. }
                | CommentCommand::Remove { .. } => false,
            },
            TaskIdCommand::Question { command } => match command {
                QuestionCommand::List { .. } | QuestionCommand::Template => true,
                QuestionCommand::Add
                | QuestionCommand::Answer { .. }
                | QuestionCommand::Approve { .. }
                | QuestionCommand::Unapprove { .. }
                | QuestionCommand::Unanswer { .. }
                | QuestionCommand::Clarify { .. }
                | QuestionCommand::Unclarify { .. }
                | QuestionCommand::Resolve { .. }
                | QuestionCommand::Reopen { .. }
                | QuestionCommand::Edit { .. } => false,
            },
            TaskIdCommand::Asset { command } => match command {
                AssetCommand::List | AssetCommand::Get { .. } | AssetCommand::Versions { .. } => {
                    true
                }
                AssetCommand::Add { .. }
                | AssetCommand::Replace { .. }
                | AssetCommand::Update { .. }
                | AssetCommand::Remove { .. } => false,
            },
        }
    }
}

/// Per-ticket commands (`ticket task <ID> …`, SPEC §6).
#[derive(Debug, Subcommand)]
pub enum TaskIdCommand {
    /// Merge a JSON patch from stdin into the ticket (fields: title, status,
    /// theme, release, position, assignee)
    ///
    /// Example: `{"status":"doing"}`. `null` clears theme, release and
    /// assignee. `position` places the ticket in its board column: "top",
    /// "bottom", or {"after"|"before": "<ID>"}. The description and spec
    /// are not fields — use `desc set` / `spec set`. Add
    /// `"expect_revision": "<revision>"` (from `--json` output) to refuse
    /// the write when the ticket changed since you read it (exit 1,
    /// conflict); without it the last write wins.
    Update {
        /// Why the status changes: a note on the change (one line; needs
        /// "status" in the patch)
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Open the description in $EDITOR (humans; needs a TTY — scripts use
    /// `desc set`)
    Edit,
    /// Set the status (convenience for `update {"status": …}`); the ticket
    /// lands at the bottom of the target column unless --top is given
    Move {
        /// New status (idea|backlog|todo|doing|done|canceled); the current
        /// status with --top/--bottom reorders within the column
        status: String,
        /// Place the ticket at the top of the column (open statuses only)
        #[arg(long, conflicts_with = "bottom")]
        top: bool,
        /// Place the ticket at the bottom of the column (open statuses only)
        #[arg(long)]
        bottom: bool,
        /// Why: a note on the status change (one line); with the current
        /// status, on the latest change
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Soft-delete the ticket (hidden from list; `restore` recovers it)
    Delete {
        /// Hard-delete the ticket and its dependents (typed confirmation)
        #[arg(long)]
        purge: bool,
        /// Skip the typed confirmation for scripts (use together with --purge)
        #[arg(long, requires = "purge")]
        yes_purge: bool,
    },
    /// Restore a soft-deleted ticket (clears the tombstone)
    Restore,
    /// Claim the ticket: assign it to you and move it to doing, atomically
    ///
    /// You are TICKET_ACTOR, else git config user.name (one is required).
    /// Only an unassigned ticket can be claimed — a ticket anyone holds,
    /// you included, exits 1 (conflict) naming the holder; a closed ticket
    /// exits 1. With --ttl the claim is a lease: past it, unless you
    /// heartbeat, anyone can reclaim the ticket. Without it an agent's claim
    /// takes claim_ttl of .ticket/config.toml, if set, and a human's never
    /// expires. A lease ends when the ticket leaves doing. Leases are not in
    /// git: other clones see the assignee only.
    Claim {
        /// Why: a note on the status change (one line)
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
        /// How long the claim holds without a heartbeat (30m, 4h, 2d)
        #[arg(long, value_name = "DUR")]
        ttl: Option<String>,
    },
    /// Renew the lease on your claim: it runs its full time from now
    ///
    /// Writes no file and changes nothing else of the ticket. Only the
    /// holder can: someone else's ticket exits 1 (conflict). A lease that
    /// expired is renewed too, unless somebody reclaimed the ticket. A claim
    /// without a lease gets one with --ttl, and exits 1 without.
    Heartbeat {
        /// Run this long from now on (default: as long as it did)
        #[arg(long, value_name = "DUR")]
        ttl: Option<String>,
    },
    /// Take over a ticket whose lease expired: assign it to you
    ///
    /// One of several reclaimers wins. A lease that still runs, a claim
    /// without one and an unassigned ticket exit 1 (conflict). Look at what
    /// the last holder left before you go on. An agent's new lease runs
    /// --ttl, else claim_ttl, else as long as the old one; a human's claim
    /// has none without --ttl.
    Reclaim {
        /// How long the claim holds without a heartbeat (30m, 4h, 2d)
        #[arg(long, value_name = "DUR")]
        ttl: Option<String>,
    },
    /// Release your claim (clears the assignee; the status is unchanged)
    ///
    /// An unassigned ticket is a no-op; a ticket someone else holds exits 1
    /// (conflict). Use `move todo` to put the ticket back in the queue.
    Unclaim,

    /// Description markdown (`get` is the default)
    Desc {
        #[command(subcommand)]
        command: Option<DescCommand>,
    },
    /// Technical spec markdown (`get` is the default)
    Spec {
        #[command(subcommand)]
        command: Option<SpecCommand>,
    },
    /// Implementation report markdown (`get` is the default): the result and
    /// the decisions made on the way
    Report {
        #[command(subcommand)]
        command: Option<ReportCommand>,
    },

    /// Anchored comments on the description, spec or report (SPEC §4.2)
    Comment {
        #[command(subcommand)]
        command: CommentCommand,
    },
    /// Agent↔human question loop (SPEC §4.3)
    Question {
        #[command(subcommand)]
        command: QuestionCommand,
    },
    /// Links to other tickets (SPEC §4.4)
    Link {
        #[command(subcommand)]
        command: LinkCommand,
    },
    /// Media files attached to the ticket (SPEC §4.6)
    Asset {
        #[command(subcommand)]
        command: AssetCommand,
    },
    /// List all links of the ticket
    Links,
    /// Print the paste-ready agent briefing: meta, description, spec,
    /// report, questions (open + answered), links, reports of blockers and
    /// children, open comments, and the report-back footer as one markdown
    /// prompt (TCK-0064)
    Brief,
}

/// `ticket order <status> …` subcommands (TCK-0122).
#[derive(Debug, Subcommand)]
pub enum OrderCommand {
    /// Print the column top to bottom (default)
    Get,
    /// Reorder the column from stdin (ticket IDs, one per line, top first)
    Set,
}

/// `ticket stream …` subcommands (TCK-0138).
#[derive(Debug, Subcommand)]
pub enum StreamCommand {
    /// Replace all the streams from stdin (markdown)
    ///
    /// One `## <name>` heading per stream (`[A-Za-z0-9_-]+`), optionally
    /// `## <name> after <name>[, <name>…]`, then its tickets in work
    /// order, one `- <ID>` per line (anything after the ID is ignored).
    /// Other lines are ignored; a `# ` heading ends a stream. Refused
    /// (exit 1, nothing changed): an unknown or deleted ticket, an idea
    /// ticket, a ticket in two streams, an unknown `after` stream, a cycle,
    /// a duplicate name, no stream at all (use `stream clear`). Warned,
    /// saved: a closed ticket (counts as done), a ticket blocked by one in
    /// a later or parallel stream, todo tickets in no stream. Claims of
    /// streams whose names survive are kept.
    Set,
    /// List the streams ready to start: every stream they come after is
    /// done and nobody works on them yet
    Ready,
    /// Claim a stream: record you (TICKET_ACTOR, else git config
    /// user.name) as its owner
    ///
    /// Strict: a stream someone holds — you included — exits 1 (conflict)
    /// naming the holder. Independent of ticket claims: `next --stream S
    /// --claim` claims each ticket.
    Claim {
        /// Stream name
        #[arg(value_name = "STREAM")]
        stream: String,
    },
    /// Release your claim on a stream (no-op when unclaimed; exit 1 when
    /// someone else holds it)
    Release {
        /// Stream name
        #[arg(value_name = "STREAM")]
        stream: String,
    },
    /// Delete the streams (claims included)
    Clear,
}

/// How `patch` reads its input, below the options of every document's
/// `patch --help` (TCK-0acv).
const PATCH_HELP: &str = "\
Send the blocks as a quoted heredoc (`<<'EOF'`):

<<<<<<< SEARCH
text as it is now
=======
new text
>>>>>>> REPLACE

SEARCH must match exactly one place in the document, byte for byte; it may be
part of a line. Add the text around it when it matches several. An empty
REPLACE deletes (whole lines go with their line break); an empty SEARCH is an
error. Several blocks apply in order, all or none: exit 1 names the block that
does not match, and nothing is written. When the text itself has a marker
line, lengthen all three markers of the block (`<<<<<<<< SEARCH`, `========`,
`>>>>>>>> REPLACE`).

A unified diff of one file works too: line numbers are ignored, and each hunk
must match exactly one run of whole lines.";

/// `ticket task <ID> desc …` subcommands (TCK-0006). `append` is the
/// ticket-level refinement of SPEC §6's tree (which lists it for `spec`
/// only) — description and spec are the same kind of body, both grow.
#[derive(Debug, Subcommand)]
pub enum DescCommand {
    /// Print the raw description markdown (default)
    Get,
    /// Replace the description from stdin (prints the one-line summary)
    Set {
        /// Store the empty document without the empty-input guard
        #[arg(long)]
        allow_empty: bool,
    },
    /// Append to the description from stdin (one blank line between blocks)
    Append {
        /// Allow empty input (appending nothing is then a no-op)
        #[arg(long)]
        allow_empty: bool,
    },
    /// Change part of the description: search/replace blocks from stdin
    #[command(after_long_help = PATCH_HELP)]
    Patch {
        /// Allow the patch to leave the document empty
        #[arg(long)]
        allow_empty: bool,
    },
}

/// `ticket task <ID> spec …` subcommands (TCK-0006, SPEC §6).
#[derive(Debug, Subcommand)]
pub enum SpecCommand {
    /// Print the raw spec markdown (default)
    Get,
    /// Replace the spec from stdin (prints the one-line summary)
    Set {
        /// Store the empty document without the empty-input guard
        #[arg(long)]
        allow_empty: bool,
    },
    /// Append to the spec from stdin (one blank line between blocks)
    Append {
        /// Allow empty input (appending nothing is then a no-op)
        #[arg(long)]
        allow_empty: bool,
    },
    /// Change part of the spec: search/replace blocks from stdin
    #[command(after_long_help = PATCH_HELP)]
    Patch {
        /// Allow the patch to leave the document empty
        #[arg(long)]
        allow_empty: bool,
    },
}

/// `ticket task <ID> report …` subcommands (TCK-z7vr, SPEC §6).
#[derive(Debug, Subcommand)]
pub enum ReportCommand {
    /// Print the raw report markdown (default)
    Get,
    /// Replace the report from stdin (prints the one-line summary)
    Set {
        /// Store the empty document without the empty-input guard
        #[arg(long)]
        allow_empty: bool,
    },
    /// Append to the report from stdin (one blank line between blocks)
    Append {
        /// Allow empty input (appending nothing is then a no-op)
        #[arg(long)]
        allow_empty: bool,
    },
    /// Change part of the report: search/replace blocks from stdin
    #[command(after_long_help = PATCH_HELP)]
    Patch {
        /// Allow the patch to leave the document empty
        #[arg(long)]
        allow_empty: bool,
    },
    /// Print the report format as a ready-to-paste `report set` heredoc
    Template,
}

/// `ticket task <ID> comment …` subcommands (SPEC §4.2; TCK-0013's spec
/// reconciles SPEC §6's sketch: the comment text arrives on **stdin** — no
/// `--stdin-text` flag — with an optional `--src-text` cross-check that
/// warns and loses to extraction on mismatch; `--from` AND `--to` are both
/// required, per this spec's own example).
#[derive(Debug, Subcommand)]
pub enum CommentCommand {
    /// Add an anchored comment (comment text arrives on stdin)
    Add {
        /// Document the comment anchors to
        #[arg(long, value_name = "desc|spec|report")]
        target: String,
        /// Span start, 1-based line-char position (chars, not bytes)
        #[arg(long, value_name = "L3-C1")]
        from: String,
        /// Span end, 1-based line-char position (required; chars, not bytes)
        #[arg(long, value_name = "L6-C270")]
        to: String,
        /// Expected anchor text (cross-check only: a mismatch warns and the
        /// text extracted from the document wins)
        #[arg(long, value_name = "TEXT")]
        src_text: Option<String>,
    },
    /// List comments (id, target, range, status, text preview)
    List {
        /// Only comments on this document
        #[arg(long, value_name = "desc|spec|report")]
        target: Option<String>,
        /// Only comments in this state (all = open and closed; the default)
        #[arg(long, value_name = "open|closed|all")]
        status: Option<String>,
        /// Include removed (soft-deleted) comments
        #[arg(long)]
        all: bool,
    },
    /// Close a comment
    Close {
        /// Comment ID (e.g. c-000123)
        cid: String,
    },
    /// Reopen a closed comment
    Reopen {
        /// Comment ID
        cid: String,
    },
    /// Edit a comment (new text from stdin, or --text)
    Edit {
        /// Comment ID
        cid: String,
        /// The new text (default: read it from stdin)
        #[arg(long, value_name = "TEXT")]
        text: Option<String>,
    },
    /// Remove a comment (soft delete; hidden unless `comment list --all`)
    Remove {
        /// Comment ID
        cid: String,
    },
}

/// `ticket doc …` subcommands (SPEC §4.8).
#[derive(Debug, Subcommand)]
pub enum DocCommand {
    /// Read and close the comments on documents
    Comment {
        #[command(subcommand)]
        command: DocCommentCommand,
    },
}

/// `ticket doc comment …` subcommands (SPEC §4.8).
#[derive(Debug, Subcommand)]
pub enum DocCommentCommand {
    /// List the open comments, by document
    ///
    /// Each one with its position, the text it is on and what it says. The
    /// position is where that text is now, in the files of the checkout you
    /// are in: `drifted` when the document no longer has it, `file missing`
    /// when the document is gone (both show where it was). Read-only.
    List {
        /// Only this document (a path relative to the project root)
        path: Option<String>,
        /// Only comments in this state (all = open and closed)
        #[arg(long, value_name = "open|closed|all", default_value = "open")]
        status: String,
        /// Include removed comments
        #[arg(long)]
        all: bool,
    },
    /// Close a comment
    Close {
        /// Comment ID
        cid: String,
        /// What was done, in one line; shown on the closed comment
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
    },
    /// Reopen a closed comment
    Reopen {
        /// Comment ID
        cid: String,
    },
}

/// `ticket task <ID> question …` subcommands (SPEC §4.3).
#[derive(Debug, Subcommand)]
pub enum QuestionCommand {
    /// Add questions from stdin (markdown, or JSONL)
    ///
    /// Send markdown as a quoted heredoc (`<<'EOF'`): `# <question>` starts
    /// a question (one line), the text until the first `## ` is its
    /// context, each `## <title>` is an option and the text below it is the
    /// option's detail (free markdown; `###` and deeper are content, and so
    /// is everything inside a ``` or ~~~ fence). A trailing ` (recommended)`
    /// on a `## ` line marks the recommended option (`\(recommended)` keeps
    /// the text). Optional front matter (`---` lines) sets `default: N`,
    /// `blocking: true` and `multiple: true`, for a call with one `# `;
    /// several `# ` add several questions. Local images (`![alt](./x.png)`)
    /// in context and detail upload as ticket assets, relative to the
    /// current directory. Input whose first character is `{` is JSONL, one
    /// question object per line. Errors name the line (exit 1, nothing
    /// written); a question without context warns. `question template`
    /// prints the skeleton.
    Add,
    /// List questions
    List {
        /// Only questions in this state (open|answered|resolved)
        #[arg(long, value_name = "open")]
        status: Option<String>,
    },
    /// Answer a question with free-form text
    Answer {
        /// Question ID (e.g. q-000045)
        qid: String,
        /// The answer text
        #[arg(long, value_name = "TEXT")]
        text: String,
    },
    /// Approve suggestion N (replaces the earlier approval; adds to it on a multiple-choice question; marks the question answered)
    Approve {
        /// Question ID
        qid: String,
        /// Index of the suggestion to approve (1-based)
        #[arg(long, value_name = "N")]
        suggestion: usize,
    },
    /// Withdraw approval N, or every approval; the question is open again when nothing remains
    Unapprove {
        /// Question ID
        qid: String,
        /// Index of the approval to withdraw (1-based; default: every approval)
        #[arg(value_name = "N")]
        suggestion: Option<usize>,
    },
    /// Clear the free answer; the question is open again when nothing remains
    Unanswer {
        /// Question ID
        qid: String,
    },
    /// Ask the agent for more context on an open question (it stays open; an edit clears the flag)
    Clarify {
        /// Question ID
        qid: String,
        /// What is missing (optional)
        #[arg(long, value_name = "TEXT")]
        note: Option<String>,
    },
    /// Withdraw a clarify request
    Unclarify {
        /// Question ID
        qid: String,
    },
    /// Mark a question resolved (agent confirms it acted on the answer)
    Resolve {
        /// Question ID
        qid: String,
    },
    /// Reopen a resolved question to change its decision (clears approvals)
    Reopen {
        /// Question ID
        qid: String,
    },
    /// Edit an unresolved question in place (whole question from stdin, the add format; changed options clear approvals)
    Edit {
        /// Question ID
        qid: String,
    },
    /// Print the question format as a ready-to-paste `question add` heredoc for this ticket
    Template,
}

/// `ticket task <ID> link …` subcommands (SPEC §4.4).
#[derive(Debug, Subcommand)]
pub enum LinkCommand {
    /// Add a link to another ticket
    Add {
        /// Link kind (parent: OTHER-ID becomes this ticket's parent, replacing any current one)
        #[arg(value_name = "blocks|blocked-by|related|parent")]
        kind: String,
        /// The other ticket's ID (e.g. PRJ-k3v9)
        #[arg(value_name = "OTHER-ID")]
        other_id: String,
    },
    /// Remove a link to another ticket
    Remove {
        /// Link kind (parent: OTHER-ID is this ticket's parent)
        #[arg(value_name = "blocks|blocked-by|related|parent")]
        kind: String,
        /// The other ticket's ID
        #[arg(value_name = "OTHER-ID")]
        other_id: String,
    },
}

/// `ticket task <ID> asset …` subcommands (SPEC §4.6, TCK-0086). The bytes
/// live in the mirror file (`<task_dir>/<ID>-<slug>/assets/<name>`,
/// committed to git); the tracker indexes them.
#[derive(Debug, Subcommand)]
pub enum AssetCommand {
    /// Attach a file to the ticket (bytes land in the ticket's assets/
    /// mirror directory; `-` reads them from stdin)
    Add {
        /// File to attach (or `-` to read the bytes from stdin)
        #[arg(value_name = "PATH")]
        path: String,
        /// Stored filename (default: the source basename; sanitized)
        #[arg(long, value_name = "FILE")]
        name: Option<String>,
        /// Alt/caption text (searchable; the reference's label)
        #[arg(long, value_name = "TEXT")]
        caption: Option<String>,
    },
    /// List the ticket's assets
    List,
    /// Copy an asset's bytes to a file (binary never prints to a terminal)
    Get {
        /// Asset ID (e.g. a-7k2m9xq)
        #[arg(value_name = "ASSET")]
        asset: String,
        /// Destination file for the bytes
        #[arg(long, short = 'o', value_name = "FILE")]
        out: Option<String>,
    },
    /// Replace an asset's bytes: a new version under the same id and name
    /// (the old bytes are copied to .ticket/lost+found/; `-` reads stdin)
    Replace {
        /// Asset ID (e.g. a-7k2m9xq)
        #[arg(value_name = "ASSET")]
        asset: String,
        /// File with the new bytes (or `-` to read them from stdin)
        #[arg(value_name = "PATH")]
        path: String,
        /// Refuse unless the current bytes' sha256 starts with this
        #[arg(long, value_name = "SHA")]
        if_sha: Option<String>,
    },
    /// Rename an asset or change its caption (references to an old name
    /// keep resolving)
    Update {
        /// Asset ID (e.g. a-7k2m9xq)
        #[arg(value_name = "ASSET")]
        asset: String,
        /// New filename (sanitized; a name already in use is refused)
        #[arg(long, value_name = "FILE")]
        name: Option<String>,
        /// New caption ('' clears it)
        #[arg(long, value_name = "TEXT")]
        caption: Option<String>,
    },
    /// List an asset's versions, newest first
    Versions {
        /// Asset ID (e.g. a-7k2m9xq)
        #[arg(value_name = "ASSET")]
        asset: String,
    },
    /// Remove an asset (soft delete; the mirror file is deleted — git
    /// history keeps the bytes)
    Remove {
        /// Asset ID (e.g. a-7k2m9xq)
        #[arg(value_name = "ASSET")]
        asset: String,
    },
}

/// Two-stage parse: re-parse the tokens captured by [`TaskCommand::Other`].
///
/// On failure it ends the process exactly like a stage-one parse failure
/// (see [`exit_on_parse_error`]): `--help` prints and exits 0, a usage
/// error exits 1.
pub fn parse_task_target(tokens: &[String]) -> TaskTarget {
    try_parse_task_target(tokens).unwrap_or_else(|err| {
        let mut cmd = TaskTarget::command();
        exit_on_parse_error(&err.format(&mut cmd))
    })
}

/// End the process on a clap parse failure — both stages share it
/// (TCK-pcmt, SPEC §6 exit codes).
///
/// - `--help` / `--version` (clap prints to stdout): clap's own output and
///   exit 0, unchanged.
/// - Every other failure is a usage error and exits **1** (never clap's 2,
///   which SPEC §6 reserves for needs-attention). Markdown mode prints
///   clap's rendered text to stderr as before; with `--json` anywhere in
///   argv (scanned raw — parsing failed, so the flag never landed) the
///   `usage` error envelope goes to stdout and stderr stays empty.
pub fn exit_on_parse_error(err: &clap::Error) -> ! {
    if !err.use_stderr() {
        err.exit();
    }
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if argv_requests_json(&args) {
        crate::envelope::emit_error(&usage_error(err), true);
    } else {
        // Write errors are ignored like every emit path (EPIPE never
        // turns into a panic exit).
        let _ = err.print();
    }
    std::process::exit(1)
}

/// Does the raw argv (without the program name) carry `--json`? Anywhere
/// counts — before or after a subcommand, after a stage-two `task <ID>` —
/// up to a `--` separator, past which tokens are positional values.
pub fn argv_requests_json<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> bool {
    args.iter()
        .map(AsRef::as_ref)
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "--json")
}

/// The [`TicketError`](crate::error::TicketError) for a clap usage error:
/// kind `usage`; `message` is clap's headline without its `error: ` prefix
/// (or clap's kind description when the rendering is a help page, as for
/// a missing subcommand); `details` carries `clap_kind` (clap's
/// `ErrorKind`, kebab-cased — e.g. `unknown-argument`,
/// `argument-conflict`) and `text`, clap's full rendering without colour.
pub fn usage_error(err: &clap::Error) -> crate::error::TicketError {
    let text = err.render().to_string();
    let headline = text
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("error: "))
        .map(str::to_string);
    let message = headline.unwrap_or_else(|| {
        err.kind()
            .as_str()
            .unwrap_or("a required subcommand or argument is missing")
            .to_string()
    });
    crate::error::TicketError::new(crate::error::ErrorKind::Usage, message).with_details(
        serde_json::json!({
            "clap_kind": kebab_case(&format!("{:?}", err.kind())),
            "text": text,
        }),
    )
}

/// `ArgumentConflict` → `argument-conflict`.
fn kebab_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Fallible twin of [`parse_task_target`] (used by tests).
pub fn try_parse_task_target(tokens: &[String]) -> Result<TaskTarget, clap::Error> {
    let cmd = TaskTarget::command();
    let argv = std::iter::once("ticket task".to_string()).chain(tokens.iter().cloned());
    let matches = cmd.try_get_matches_from(argv)?;
    TaskTarget::from_arg_matches(&matches)
}

/// Every command path in the live CLI tree, in-process from the built clap
/// tree (nothing shells out): `"ticket"`, then every subcommand node spelled
/// from the root, with the two-stage `task <ID> …` surface inserted under
/// `"ticket task <ID>"` (the external capture keeps no named children at
/// stage one; stage two owns them). The TCK-0012 sync test pins the embedded
/// SKILL.md's command list against this — the clap tree is the single
/// source, the test enforces the sync. Git plumbing ([`GIT_PLUMBING`]) is
/// left out: no agent or human ever invokes it.
pub fn live_command_paths() -> Vec<String> {
    let mut out = vec!["ticket".to_string()];
    walk_subcommands(&Cli::command(), "ticket", &mut out);
    out
}

/// Hidden top-level commands only git runs (TCK-0135: the `ticket.md`
/// merge driver) — not part of the agent-facing command list.
pub const GIT_PLUMBING: [&str; 1] = ["merge-file"];

/// Recurse one level of `cmd`'s subcommands under `prefix`.
fn walk_subcommands(cmd: &clap::Command, prefix: &str, out: &mut Vec<String>) {
    for sub in cmd.get_subcommands() {
        if prefix == "ticket" && GIT_PLUMBING.contains(&sub.get_name()) {
            continue;
        }
        let path = format!("{} {}", prefix, sub.get_name());
        out.push(path.clone());
        walk_subcommands(sub, &path, out);
    }
    // The `task` command's second half is invisible to `get_subcommands()`
    // (clap keeps the external capture out of the named tree — probed in
    // TCK-0012): the `<ID>` + per-ticket commands live in the stage-two
    // [`TaskTarget`] parser, so splice them in here. This mirrors dispatch:
    // `ticket task <ID> update` reaches the same tree via
    // [`parse_task_target`].
    if prefix == "ticket task" {
        let path = "ticket task <ID>".to_string();
        out.push(path.clone());
        walk_subcommands(&TaskTarget::command(), &path, out);
    }
}

/// `list --sort` values (TCK-0128): `board` | `created`, plus the hidden
/// pre-TCK-0128 spelling `num` (an alias of `created`).
fn sort_values() -> clap::builder::PossibleValuesParser {
    use clap::builder::PossibleValue;
    clap::builder::PossibleValuesParser::new([
        PossibleValue::new("board"),
        PossibleValue::new("created"),
        PossibleValue::new("num").hide(true),
    ])
}

/// Install the tracing subscriber: logs to stderr, silent unless `RUST_LOG`
/// is set (`EnvFilter::from_default_env()` enables nothing by default —
/// journal Run 1). Call first in `main`.
pub fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .try_init();
}

/// The text of `ticket query`: a term may start with `-`, but `--x` is a
/// flag that does not exist, as elsewhere.
#[derive(Debug, Clone)]
struct QueryText;

impl TypedValueParser for QueryText {
    type Value = String;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        arg: Option<&clap::Arg>,
        value: &OsStr,
    ) -> Result<String, clap::Error> {
        let text = StringValueParser::new().parse_ref(cmd, arg, value)?;
        if !text.starts_with("--") {
            return Ok(text);
        }
        let mut err = clap::Error::new(ErrorKind::UnknownArgument).with_cmd(cmd);
        let flag = text.split_whitespace().next().unwrap_or_default();
        err.insert(
            ContextKind::InvalidArg,
            ContextValue::String(flag.to_string()),
        );
        Err(err)
    }
}
