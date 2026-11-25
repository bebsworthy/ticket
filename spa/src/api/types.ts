// Hand-written wire types for the TCK-0020 route table (spec: "v1:
// hand-written, parity test in Rust covers behavior"). One place, kept in
// sync with crates/ticket/src/server/api.rs; optional fields are optional
// because the server omits them, not because they may be null.

// --- envelope ---------------------------------------------------------------------

export interface ErrorBody {
  code: string;
  message: string;
  details: unknown;
}

export interface Envelope<T> {
  ok: boolean;
  data?: T;
  error?: ErrorBody;
}

// --- tasks --------------------------------------------------------------------------

/** A `tickets` row, exactly as `Ticket` serializes (model/mod.rs). */
export interface Ticket {
  id: string;
  /** TCK-0128: the legacy id a migrated ticket carried (`TCK-0042`, the
   * alias that still resolves), null for tickets born with a hash id.
   * Optional — absent on an older server. */
  was?: string | null;
  /** Local insertion sequence (TCK-0128: per clone, never identity —
   * order by `created_at`, then `id`). */
  num: number;
  title: string;
  status: string;
  theme: string | null;
  release: number | null;
  /** Per-column board order key (TCK-0080): lexicographic within the
   * ticket's current open status; null for closed/unordered rows. */
  card_rank: string | null;
  created_at: string;
  modified_at: string;
  closed_at: string | null;
  /** TCK-0108: when the ticket entered its current status — the board
   * card's age counts from here (time in status, not since creation). */
  status_changed_at: string;
  /** TCK-0118: every status entered, oldest first; empty for a legacy
   * ticket whose moves predate the field. */
  status_history?: StatusEntry[];
  desc_hash: string;
  spec_hash: string;
  /** TCK-z7vr. Optional: absent on an older server. */
  report_hash?: string;
  revision: string;
  /** TCK-0137: who holds the ticket (set by `claim`), null when nobody.
   * Optional — absent on an older server. */
  assignee?: string | null;
  /** TCK-6whs: since when it is held. */
  claimed_at?: string;
  /** TCK-6whs: the claim's time limit; `ttl` in seconds. */
  lease?: { ttl: number; expires_at: string };
  description: string;
  spec: string;
  /** TCK-z7vr: the implementation report; empty until one is written. */
  report?: string;
  deleted_at: string | null;
}

/** TCK-0118: one status-history entry — the ticket entered `status` at
 * `at` (canonical UTC); the previous status is the previous entry. */
export interface StatusEntry {
  status: string;
  at: string;
  /** TCK-0137: who made the move, when known. */
  actor?: string;
}

/** TCK-s19b: the reason someone gave for a status change. `status` and
 * `since` name the history entry it is shown on. */
export interface StatusNote {
  status: string;
  since: string;
  text: string;
  at: string;
  by?: string;
}

/** TCK-0119: one `GET /api/history` row (task/history.rs) — the
 * timeline's lean shape (no documents). `recorded: false` = a legacy
 * ticket: `history` is the one synthesized entry (current status since
 * `status_changed_at`). */
export interface HistoryRow {
  id: string;
  num: number;
  title: string;
  status: string;
  theme: string | null;
  release: number | null;
  parent: string | null;
  created_at: string;
  closed_at: string | null;
  status_changed_at: string;
  history: StatusEntry[];
  recorded: boolean;
  /** Absent without any. */
  status_notes?: StatusNote[];
  /** TCK-p3gf: it can start now (SPEC §4.4 *Readiness*). */
  ready?: boolean;
}

export interface HistoryData {
  rows: HistoryRow[];
  total: number;
}

/** TCK-sscm: one status step since the mark. */
export interface ChangeStep {
  status: string;
  at: string;
  by?: string;
  reasons?: string[];
}

export interface ChangedStatus {
  id: string;
  title: string;
  from?: string;
  to: string;
  at: string;
  by?: string;
  steps: ChangeStep[];
}

export interface ChangedQuestion {
  id: string;
  ticket: string;
  title: string;
  question: string;
  status: string;
  answer?: string;
  approved?: string[];
  at: string;
  by?: string;
}

/** TCK-sscm: `GET /api/changes` (src/changes.rs); every group newest first. */
export interface ChangesData {
  since: { at: string };
  /** What `POST /api/changes/seen` names this state by. */
  token: string;
  /** Who the server writes as, when it knows. */
  actor?: string;
  total: number;
  created: { id: string; title: string; status: string; at: string; by?: string }[];
  closed: ChangedStatus[];
  moved: ChangedStatus[];
  retitled: { id: string; from: string; to: string }[];
  deleted: { id: string; title?: string; at?: string; purged: boolean }[];
  restored: { id: string; title: string; status: string }[];
  questions: ChangedQuestion[];
  answered: ChangedQuestion[];
  comments: { id: string; ticket: string; title: string; text: string; at: string; by?: string }[];
}

export type ActivityKind =
  | "created"
  | "moved"
  | "question"
  | "answered"
  | "resolved"
  | "comment"
  | "comment-closed"
  | "asset"
  | "doc-comment";

/** One fact of `GET /api/activity` (TCK-9trw). */
export interface ActivityEntry {
  at: string;
  kind: ActivityKind;
  /** Absent on a comment on a document. */
  ticket?: string;
  title?: string;
  /** The ticket is deleted. */
  deleted?: true;
  /** Absent = not recorded. */
  actor?: string;
  /** The question, comment or asset; a document's path. */
  entity?: string;
  /** The comment or asset is gone. */
  removed?: true;
  /** The recorded operation: an asset's add or replace, a document comment's
   * add or close. */
  op?: string;
  text?: string;
  /** A move's reason, an answer, what a comment was closed with. */
  note?: string;
  from?: string;
  to?: string;
}

export interface ActivityData {
  /** Newest first. */
  rows: ActivityEntry[];
  /** The cursor of the next page; null = this is the last. */
  next: string | null;
  /** Who the server writes as, when it knows. */
  actor?: string;
  /** What could not be read. */
  notes?: string[];
}

/** TCK-0097: the board-badge inputs every `GET /api/tasks` row carries
 * beside the ticket fields (task/mod.rs list_row_json) — cards render
 * their badges from the row, never a per-card `task show`. */
export interface BadgeCounts {
  /** Open questions — the card's `NQ` badge. */
  open_questions: number;
  /** Every blocked-by edge. */
  total_blockers: number;
  /** Its own blockers still Open (idea|backlog|todo|doing), tombstones
   * excluded. The card's badge reads `not_ready`, which also knows the
   * inherited ones. */
  open_blockers: number;
}

/** TCK-p3gf: one reason a ticket cannot start (SPEC §4.4 *Readiness*).
 * `via` names the ancestor an inherited blocker sits on. */
export type NotReadyReason =
  | { kind: "blocked"; blocker: string; via?: string | null; title?: string | null }
  | { kind: "question"; question: string; text?: string | null; clarify?: boolean }
  | { kind: "assigned"; assignee: string; expires_at?: string | null };

/** Empty when ready, and for a closed or deleted ticket. Optional: a row
 * merged from a bare PATCH Ticket lacks it. */
export interface Readiness {
  not_ready?: NotReadyReason[];
}

/** TCK-e97g: whether nothing is written in the spec yet (SPEC §4.1), on
 * every `GET /api/tasks` row. Optional as `Readiness`. */
export interface SpecState {
  spec_blank?: boolean;
}

/** One `GET /api/templates` row: what a new ticket can start from. */
export interface Template {
  name: string;
  title: string;
  status: string | null;
  theme: string | null;
  release: number | null;
  description: string;
  spec: string | null;
  /** Why it cannot be used. */
  problem?: string;
}

/** TCK-0116: the parent-ticket fields every `GET /api/tasks` row carries
 * (optional: a row merged from a bare PATCH Ticket lacks them). */
export interface ParentCounts {
  /** The stored parent's id, or null. */
  parent?: string | null;
  /** Live children still open / all live children. */
  children_open?: number;
  children_total?: number;
  /** The §4.4 suggestion; null without live children. */
  suggested_status?: string | null;
}

/** One `GET /api/tasks` row. */
export type TicketRow = Ticket & BadgeCounts & ParentCounts & Readiness & SpecState;

/** `GET /api/tasks` data. */
export interface TaskListData {
  rows: TicketRow[];
  total: number;
  shown: number;
  truncated: boolean;
  limit: number;
}

/** The show payload's links: three PLAIN ID ARRAYS (task/mod.rs
 * links_json — the {id,title} rows are the CLI `links` view only, not a
 * wire shape; titles resolve client-side where needed). */
export interface LinkIds {
  blocks: string[];
  blocked_by: string[];
  related: string[];
  /** TCK-0116: the parent id (null when none) and the live children ids
   * (optional — absent on an older server). */
  parent?: string | null;
  children?: string[];
}

/** TCK-0116: a parent / child entry of the show payload. */
export interface FamilyRef {
  id: string;
  title: string;
  status: string;
}

/** `GET /api/tasks/{id}` data. */
export interface TaskShowData extends Readiness {
  ticket: Ticket;
  links: LinkIds;
  open_comments: number;
  open_questions: number;
  open_question_ids: string[];
  open_comment_ids: string[];
  comments: CommentView[];
  /** TCK-0086/0087: the live assets (metadata; bytes via the byte route). */
  assets?: AssetRow[];
  /** TCK-0116: the parent (also when tombstoned) and the live children
   * in `num` order (optional — absent on an older server). */
  parent?: FamilyRef | null;
  children?: FamilyRef[];
  deleted: boolean;
  /** TCK-s19b: absent without any. */
  status_notes?: StatusNote[];
}

/** A ticket's document (`lib/documents.ts`). */
export type ContentTarget = "desc" | "spec" | "report";

/** `GET|PUT /api/tasks/{id}/desc|spec|report` data. */
export interface ContentData {
  target: ContentTarget;
  hash: string;
  content: string;
  /** TCK-0137: the ticket's revision when read — sent back as the save's
   * `expect_revision`. Optional — absent on an older server. */
  revision?: string;
}

/** The re-anchor report riding content writes (TCK-0014; present only
 * when the write examined comments — `considered > 0`). */
export interface ReanchorCounts {
  considered: number;
  reanchored: number;
  fuzzy: number;
  drifted: number;
}

/** `PUT /api/tasks/{id}/desc|spec|report` data (task/mod.rs content_with) — the
 * mutation summary's JSON twin (the SPA formats the same line the CLI
 * prints; `warnings`/`notes` merge in on the drift channel). */
export interface ContentSetData {
  target: ContentTarget;
  op: "set" | "append";
  old_lines: number;
  new_lines: number;
  old_hash: string;
  new_hash: string;
  old_revision: string;
  new_revision: string;
  reanchor?: ReanchorCounts;
  warnings?: string[];
  notes?: string[];
}

// --- comments -------------------------------------------------------------------------

/** A comment, on a ticket or on a project document (SPEC §4.2, §4.8). */
export interface CommentRow {
  id: string;
  date: string;
  from: string;
  to: string;
  src_text: string;
  text: string;
  status: "open" | "closed";
  drifted: boolean;
  deleted_at?: string;
  // Of a document's comment only (TCK-qg4r):
  /** Its document cannot be read. */
  file_missing?: boolean;
  closed_at?: string;
  closed_by?: string;
  /** What it was closed with. */
  note?: string;
}

/** A ticket's comment as `comment_json` renders it. */
export interface CommentView extends CommentRow {
  target: ContentTarget;
  target_revision: string;
}

/** `GET /api/tasks/{id}/comments` data. */
export interface CommentListData {
  rows: CommentView[];
  total: number;
  shown: number;
}

// --- questions --------------------------------------------------------------------------

/** A question view (`question_json`): id/date/status/question/suggestions/answer. */
export interface QuestionView {
  id: string;
  date: string;
  status: "open" | "answered" | "resolved";
  question: string;
  /** TCK-97av: the question's context (markdown, any length) — the
   * question page's Context section (TCK-7v8m). */
  context?: string | null;
  /** TCK-97av: each option's free-markdown `detail` body and the agent's
   * `recommended` mark. */
  suggestions: Array<{ text: string; approved: boolean; detail?: string | null; recommended?: boolean }>;
  /** TCK-97av: the 1-based option taken when nobody answers, or null. */
  default?: number | null;
  /** TCK-97av: the agent is stuck until this is decided. */
  blocking?: boolean;
  answer: { date: string; text: string } | null;
  /** TCK-0106: the last reopen date — the decision changed after it was
   * resolved; null (or absent on an older server) when never reopened. */
  revised?: string | null;
  /** TCK-97av: the human may approve several options (TCK-6cbv: approve
   * adds); otherwise approving another option switches. */
  multiple?: boolean;
  /** TCK-sydn: the last in-place edit date, null until edited. */
  edited?: string | null;
  /** TCK-0137: the actors, each present only when known. */
  asked_by?: string;
  answered_by?: string;
  resolved_by?: string;
  revised_by?: string;
  edited_by?: string;
  /** TCK-y72z: when the standing decision was last changed (the latest
   * answer/approve/unapprove/unanswer) while answered or resolved; null
   * while open, absent on an older server. */
  decided?: string | null;
  /** TCK-6cbv: the standing "need more context" request, or null. */
  clarify?: { note: string | null; by?: string | null; date: string } | null;
  /** TCK-0131: the legacy sequential id (`q-000045`) a migrated question
   * carried — absent for questions created since. */
  was?: string;
}

/** `GET /api/tasks/{id}/questions` data. */
export interface QuestionListData {
  rows: QuestionView[];
  total: number;
  shown: number;
}

/** An inbox row (`GET /api/questions`): the question view joined with its
 * ticket id + title (the link label) and the ticket's soft-delete state
 * (soft-deleted tickets' questions stay listed — the row carries the
 * chip's flag). */
export interface QuestionInboxRow extends QuestionView {
  ticket: string;
  ticket_title: string;
  ticket_deleted: boolean;
  /** TCK-0100: the owning ticket's status and theme slug (optional on
   * the wire for an older server). */
  ticket_status?: string;
  ticket_theme?: string | null;
  /** TCK-7v8m: the ticket description's first paragraph (≤ 200 chars),
   * null when it has none — the inbox card's ticket line. */
  ticket_excerpt?: string | null;
}

/** `GET /api/projects/<CODE>/questions` data. */
export interface QuestionInboxData {
  rows: QuestionInboxRow[];
  total: number;
  shown: number;
}

/** TCK-st5d: a row of the cross-project inbox — qids repeat across
 * projects, so a row is named by `project` + `id`. */
export interface GlobalInboxRow extends QuestionInboxRow {
  project: string;
}

/** TCK-st5d: one project of the cross-project inbox. The counts are over
 * all of its questions whatever was asked for, and null beside `error`
 * (the project could not be read). */
export interface InboxProject {
  shortcode: string;
  open: number | null;
  doing: number | null;
  to_decide: number | null;
  error: ErrorBody | null;
}

/** `GET /api/questions` data (the global route). */
export interface GlobalInboxData {
  projects: InboxProject[];
  rows: GlobalInboxRow[];
  total: number;
  shown: number;
}

// --- themes --------------------------------------------------------------------------

/** `GET /api/themes` row. */
export interface ThemeRow {
  slug: string;
  name: string;
  description: string | null;
  color: string | null;
  tickets: number | null;
  /** Non-deleted referrers (TCK-0028's manager column); the CLI-pinned
   * `tickets` stays the delete-guard number (tombstones included). */
  usage?: number | null;
}

/** `GET /api/tasks/{id}/chain` data (TCK-0028) — the first-found
 * transitive blocked-by path, direct blocker first; empty when unblocked. */
export interface TaskChainData {
  id: string;
  chain: string[];
}

/** `GET /api/tasks/{id}/brief` data (TCK-0064) — the paste-ready agent
 * briefing; `brief` is the exact markdown the CLI's
 * `ticket task <ID> brief` prints (one Rust core, byte parity). */
export interface TaskBriefData {
  id: string;
  revision: string;
  brief: string;
}

// --- similar ---------------------------------------------------------------------------

/** Why rows are word matches. */
export type SimilarReason =
  | "not_compiled"
  | "model_missing"
  | "index_missing"
  | "ticket_not_indexed"
  | "engine_failed"
  | "busy";

/** A `GET /api/tasks/{id}/similar` row under the embeddings engine
 * (TCK-0060): cosine-ranked, with the CLI's `Shares` cell as one string
 * (`"theme: <slug>, release <n>"`, `"-"` when neither is shared). */
export interface SimilarEmbeddingsRow {
  id: string;
  score: number;
  title: string;
  theme: string | null;
  release: number | null;
  stale: boolean;
  shares: string;
}

/** The same row under the FTS fallback (every default build): a
 * title-word match, deliberately scoreless — the snippet replaces the
 * cosine so the two scales never render together. */
export interface SimilarFtsRow {
  id: string;
  title: string;
  snippet: string;
}

/** `GET /api/tasks/{id}/similar` data (TCK-0060). `stale`/`warnings` ride
 * only embeddings answers whose index drifted (the 409 needs-attention
 * shape carries the same payload with `warnings`). */
export interface SimilarData {
  engine: "fts" | "embeddings";
  /** Why the rows are the fallback's (TCK-1qaa). */
  reason?: SimilarReason | null;
  rows: Array<SimilarEmbeddingsRow | SimilarFtsRow>;
  shown: number;
  total: number;
  stale?: number;
  warnings?: string[];
}

// --- search --------------------------------------------------------------------------

/** `GET /api/search` row. */
export interface SearchRow {
  id: string;
  score: number;
  hits: Array<{ source: string; snippet: string }>;
}

// --- sync ------------------------------------------------------------------------------

/** The TCK-0018 byte-pinned resolve commands attached to each conflict. */
export interface ConflictCommands {
  keep_file: string;
  keep_db: string;
}

/** One `data.conflicts[]` record (mirror/import.rs + sync/mod.rs). */
export interface ConflictRecord {
  path: string;
  file_hash: string;
  db_rev: string;
  reason: string;
  commands?: ConflictCommands;
}

/** `GET /api/sync` / `POST /api/sync` data (the audit report). */
export interface SyncData {
  tickets: Array<{
    id: string;
    state: string;
    files: Array<{ path: string; state: string }>;
  }>;
  imports: unknown[];
  adoptions: Array<{ path: string; id: string }>;
  conflicts: ConflictRecord[];
  extra: string[];
  counts: { conflicts: number; missing: number; extra: number; clean: number };
  stray_temp_files: string[];
  resolutions?: { kept_file: string[]; kept_db: unknown[] };
  stale?: number;
  repaired?: string[];
  reindexed?: number;
  warnings?: string[];
}

// --- projects / health -----------------------------------------------------------------

/** `GET /api/projects` row (project list). */
export interface ProjectRow {
  shortcode: string;
  path: string;
  task_dir: string;
  registered_at: string;
  /** Every live ticket, closed ones included. */
  tickets: number | null;
  /** The ones not closed (TCK-590a): the count the UI shows. `null` when the
   * project's database cannot be opened. */
  open_tickets: number | null;
}

/** `GET /api/health` data — global since TCK-nmah: the versions plus
 * `served`, the project `ticket serve` booted in, `null` when it started
 * outside any project (TCK-ej25; informational, the API never defaults to
 * it). Per-project identity and counts are `GET /api/projects/{CODE}`. */
export interface HealthData {
  served: string | null;
  versions: { app: string; md_fmt: number };
}

// --- assets (TCK-0086/0087) ------------------------------------------------------------

/** What kind of thing an asset is (TCK-4wqq), derived server-side from its
 * detected mime — the wire names of the Rust `AssetKind`. */
export type AssetKind =
  | "image"
  | "svg"
  | "html"
  | "markdown"
  | "mermaid"
  | "json"
  | "pdf"
  | "text"
  | "other";

/** `assets` row of the task payload / asset routes (metadata only — bytes
 * live in the mirror file and stream through the byte route). */
export interface AssetRow {
  id: string;
  ticket: string;
  filename: string;
  mime: string;
  /** TCK-4wqq: derived from `mime` by the server; the client never sniffs. */
  kind: AssetKind;
  size: number;
  sha256: string;
  caption: string | null;
  /** TCK-4wqq: the in-document markdown reference (`![…](assets/…)` for
   * images and SVG, `[…](assets/…)` otherwise) — the server is its single
   * source; read it through `lib/assetRefs.ts`. */
  reference: string;
  /** TCK-5yyv: 1, plus one per byte replacement (from the asset log). */
  version: number;
  /** TCK-5yyv: the names before a rename, oldest first. */
  former_names: string[];
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

// --- the work streams (TCK-0138) — `GET /api/streams` (`ticket stream --json`) ---

/** A stream's computed state (never stored). */
export type StreamState = "done" | "active" | "ready" | "waiting";

/** What the shared filters match on (TCK-rxzg). */
export interface TicketFacets {
  id: string;
  title: string;
  theme: string | null;
  release: number | null;
  parent: string | null;
  /** The legacy id the ticket was migrated from. */
  was: string | null;
  /** TCK-p3gf: it can start now (SPEC §4.4 *Readiness*). */
  ready?: boolean;
}

export interface StreamTicket extends TicketFacets {
  status: string;
  /** done, canceled, or soft-deleted — counts as done for the stream. */
  closed: boolean;
  deleted: boolean;
  assignee: string | null;
  /** Open, live tickets blocking this one. */
  blocked_by: string[];
}

export interface WorkStream {
  name: string;
  after: string[];
  state: StreamState;
  /** Streams it comes after (transitively) that are not done. */
  waiting_on: string[];
  /** Topological layer (0 = no `after`). */
  wave: number;
  progress: { done: number; total: number };
  /** The first ticket that is not closed. */
  current: string | null;
  claimed_by: string | null;
  claimed_at: string | null;
  tickets: StreamTicket[];
}

export interface StreamsData {
  streams: WorkStream[];
  /** Stream names per wave, in their order inside a wave. */
  waves: string[][];
  /** Open todo tickets in no stream, board order. */
  no_stream: TicketFacets[];
}
