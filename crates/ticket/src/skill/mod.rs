//! Local skill install for coding agents (SPEC §8–9, TCK-0012).
//!
//! `ticket skill install` writes the embedded [`SKILL_MD`] into the target
//! agent's skill directory and appends a delimited usage block to the
//! project's `AGENTS.md` and/or `CLAUDE.md`. Everything is idempotent and
//! **content-derived** — no install-state table, no schema change (schema is
//! v1-frozen): a SKILL.md is rewritten only when its bytes differ from the
//! embedded source, and instruction files are managed strictly inside the
//! `<!-- ticket:skill:begin …/end -->` delimiters, with every unrelated byte
//! preserved. Marketplace distribution is postponed (Q-029); this is a local
//! install only.
//!
//! ## Targets table (spec-verbatim; conventions-checked 2026-08-24)
//!
//! | Agent | Skill dir | Instruction file |
//! |---|---|---|
//! | zcode | `~/.agents/skills/ticket/SKILL.md` | `AGENTS.md` (project root) |
//! | claude | `<project>/.claude/skills/ticket/SKILL.md` | `CLAUDE.md` (project root) |
//! | cursor | `<project>/.cursor/skills/ticket/SKILL.md` | `AGENTS.md` |
//!
//! Check evidence: this machine runs zcode with live skills under
//! `~/.agents/skills/<name>/SKILL.md`, and the zcode configuration guide
//! documents `~/.agents/skills/` as a user-scope skill root and
//! `<repo>/AGENTS.md` as the workspace instruction file; Claude Code docs
//! put project skills in `.claude/skills/` with `CLAUDE.md` at the root;
//! Cursor docs put project skills in `.cursor/skills/` and read `AGENTS.md`.
//! A `CLAUDE.md` that imports `AGENTS.md` (or is the same file) leads claude
//! to the block there (TCK-tgeg, `Instructions::default_for`).
//! The table needed no adjustment. It lives in [`Agent::skill_path`] /
//! [`Instructions::files`] precisely so a future convention shift is a
//! one-place fix.
//!
//! ## Interaction (Q-023)
//!
//! Prompts appear only when stdout is a TTY and only for missing decisions;
//! `--yes` accepts every default. Non-TTY runs never prompt: omitted flags
//! fall back to the [`detect_agent`] heuristics (`.claude/` → claude,
//! `.cursor/` → cursor, else zcode) and the report prints the choices it
//! made. Testability follows the `project` module pattern: home, project
//! root, and the prompter are injected below the thin `cmd_*` wrappers.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::envelope::Output;
use crate::error::{ErrorKind, TicketError};

/// The embedded agent-facing skill (single committed source; the sync test
/// pins its command list against the live clap tree — see `tests/engine/skill.rs`).
pub const SKILL_MD: &str = include_str!("SKILL.md");

// --- the managed instruction block ---------------------------------------------

/// Opening delimiter of the managed usage block (spec-verbatim), carrying
/// the block version. Replacement matches a begin marker of **any** version
/// so a version bump swaps the block in place.
pub const BLOCK_BEGIN: &str = "<!-- ticket:skill:begin (v6) -->";
/// Closing delimiter of the managed usage block (spec-verbatim).
pub const BLOCK_END: &str = "<!-- ticket:skill:end -->";
/// Pattern prefix shared by begin markers of every version.
const BLOCK_BEGIN_PREFIX: &str = "<!-- ticket:skill:begin (v";
/// Pattern suffix shared by begin markers of every version.
const BLOCK_BEGIN_SUFFIX: &str = ") -->";

/// The block body between the delimiters (spec-verbatim; only this text and
/// the version marker change when the block is revised).
const BLOCK_INNER: &str = "\
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
People also comment on this project's documents: `ticket doc comment list`.
Your writes are recorded as `agent:<name> for <your human>`: set
`TICKET_AGENT=<name>` if you are not detected or share a checkout.";

/// The full managed block as it appears in an instruction file
/// (delimiter, body, delimiter — ending in exactly one newline).
fn block_text() -> String {
    format!("{BLOCK_BEGIN}\n{BLOCK_INNER}\n{BLOCK_END}\n")
}

/// A located block: byte range `[start, end)` covering the begin-marker line
/// through the end-marker line, **including** the end marker's trailing
/// newline when present.
struct BlockSpan {
    start: usize,
    end: usize,
    /// Line number (1-based) of the begin marker, for error messages.
    line: usize,
}

/// Is `line` a begin marker of any version (`<!-- ticket:skill:begin (vN) -->`)?
fn is_begin_line(line: &str) -> bool {
    let Some(digits) = line
        .trim()
        .strip_prefix(BLOCK_BEGIN_PREFIX)
        .and_then(|rest| rest.strip_suffix(BLOCK_BEGIN_SUFFIX))
    else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Find the managed block, if any. Errors on a begin marker without a
/// matching end marker — replacing past an unterminated block could destroy
/// bytes we do not own, so the human fixes that by hand instead.
fn find_block(text: &str) -> Result<Option<BlockSpan>, TicketError> {
    let mut begin: Option<BlockSpan> = None; // start + line of the begin marker
    let mut offset = 0;
    for (idx, line) in text.split_inclusive('\n').enumerate() {
        let line_end = offset + line.len();
        if begin.is_none() {
            if is_begin_line(line) {
                begin = Some(BlockSpan {
                    start: offset,
                    end: line_end,
                    line: idx + 1,
                });
            }
        } else if line.trim() == BLOCK_END {
            if let Some(mut span) = begin {
                span.end = line_end;
                return Ok(Some(span));
            }
        }
        offset = line_end;
    }
    match begin {
        Some(span) => Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "unterminated ticket skill block: begin marker on line {} has no \
                 `{BLOCK_END}` — fix or remove the marker manually and re-run",
                span.line
            ),
        )),
        None => Ok(None),
    }
}

/// What [`apply_block`] did to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockAction {
    /// No block existed; one was appended at EOF (preceded by a blank line).
    Appended,
    /// A block (of any version) existed and was replaced by the current one.
    Replaced,
    /// A current-version block existed; the result is byte-identical.
    Unchanged,
}

/// Install/refresh the managed block in an instruction file's text.
/// Unrelated bytes are preserved verbatim; the returned string is the new
/// file content (callers skip the write on [`BlockAction::Unchanged`]).
pub fn apply_block(text: &str) -> Result<(String, BlockAction), TicketError> {
    let existing = find_block(text)?;
    let block = block_text();
    let new = match &existing {
        Some(span) => format!("{}{}{}", &text[..span.start], block, &text[span.end..]),
        None => {
            let mut out = String::with_capacity(text.len() + block.len() + 2);
            out.push_str(text);
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push('\n'); // the blank line before the block (spec)
            }
            out.push_str(&block);
            out
        }
    };
    let action = if new == text {
        BlockAction::Unchanged
    } else if existing.is_some() {
        BlockAction::Replaced
    } else {
        BlockAction::Appended
    };
    Ok((new, action))
}

/// Strip the managed block (any version) from an instruction file's text.
/// Returns the new content and whether a block was removed. The blank line
/// the append path adds before an EOF block is dropped again, so an
/// install → uninstall round trip restores the original bytes exactly.
pub fn strip_block(text: &str) -> Result<(String, bool), TicketError> {
    let Some(span) = find_block(text)? else {
        return Ok((text.to_string(), false));
    };
    let mut out = format!("{}{}", &text[..span.start], &text[span.end..]);
    if text[span.end..].is_empty() && out.ends_with("\n\n") {
        out.pop();
    }
    Ok((out, true))
}

/// Is the skill installed at this project root? Cheap detection powering the
/// `init` hint (SPEC §8): the instruction block is present in `AGENTS.md` or
/// `CLAUDE.md`. Read failures simply read as "not installed" — a hint must
/// never fail a command.
pub fn skill_installed(root: &Path) -> bool {
    ["AGENTS.md", "CLAUDE.md"]
        .iter()
        .any(|name| has_block(&root.join(name)))
}

/// Does the file hold the block, of any version? `false` when it cannot tell.
fn has_block(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| find_block(&text).ok().flatten())
        .is_some()
}

/// Are the project's `AGENTS.md` and `CLAUDE.md` one file (a symlink)?
fn one_file(root: &Path) -> bool {
    let real = |name: &str| root.join(name).canonicalize().ok();
    real("CLAUDE.md").is_some_and(|claude| real("AGENTS.md") == Some(claude))
}

/// Does the text import the project's `AGENTS.md`, as Claude Code does it
/// (`@AGENTS.md`)? Only a word of its own outside fenced code counts: an
/// import that is missed costs a second block, one that is imagined the only
/// one.
fn imports_agents_md(text: &str) -> bool {
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let line = line.trim();
        let mark = ["```", "~~~"]
            .into_iter()
            .find(|mark| line.starts_with(mark));
        match (fence, mark) {
            (None, Some(_)) => fence = mark,
            (Some(open), Some(mark)) if open == mark => fence = None,
            (Some(_), _) => {}
            (None, None) => {
                if line
                    .split_whitespace()
                    .any(|word| word == "@AGENTS.md" || word == "@./AGENTS.md")
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Does Claude Code get `AGENTS.md` by reading `CLAUDE.md`?
fn claude_reads_agents_md(root: &Path) -> bool {
    one_file(root)
        || std::fs::read_to_string(root.join("CLAUDE.md"))
            .is_ok_and(|text| imports_agents_md(&text))
}

// --- targets ---------------------------------------------------------------------

/// A target agent row of the targets table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// ZCode — user-scope skill dir (`~/.agents/skills/`), `AGENTS.md`.
    Zcode,
    /// Claude Code — project `.claude/skills/`, `CLAUDE.md`.
    Claude,
    /// Cursor — project `.cursor/skills/`, `AGENTS.md`.
    Cursor,
}

impl Agent {
    pub fn as_str(self) -> &'static str {
        match self {
            Agent::Zcode => "zcode",
            Agent::Claude => "claude",
            Agent::Cursor => "cursor",
        }
    }

    /// Every row, in table order (`--agent all`).
    pub const ALL: [Agent; 3] = [Agent::Zcode, Agent::Claude, Agent::Cursor];

    fn parse(s: &str) -> Result<Self, TicketError> {
        match s {
            "zcode" => Ok(Agent::Zcode),
            "claude" => Ok(Agent::Claude),
            "cursor" => Ok(Agent::Cursor),
            other => Err(TicketError::new(
                ErrorKind::Invalid,
                format!("unknown agent {other:?} — expected zcode, claude, cursor or all"),
            )),
        }
    }

    /// Where this agent's `ticket/SKILL.md` lives (zcode: user scope under
    /// `home`; claude/cursor: project scope under `root`).
    pub fn skill_path(self, root: &Path, home: &Path) -> PathBuf {
        match self {
            Agent::Zcode => home.join(".agents").join("skills").join("ticket"),
            Agent::Claude => root.join(".claude").join("skills").join("ticket"),
            Agent::Cursor => root.join(".cursor").join("skills").join("ticket"),
        }
        .join("SKILL.md")
    }
}

/// `--instructions` choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instructions {
    Agents,
    Claude,
    Both,
    None,
}

impl Instructions {
    pub fn as_str(self) -> &'static str {
        match self {
            Instructions::Agents => "agents",
            Instructions::Claude => "claude",
            Instructions::Both => "both",
            Instructions::None => "none",
        }
    }

    fn parse(s: &str) -> Result<Self, TicketError> {
        match s {
            "agents" => Ok(Instructions::Agents),
            "claude" => Ok(Instructions::Claude),
            "both" => Ok(Instructions::Both),
            "none" => Ok(Instructions::None),
            other => Err(TicketError::new(
                ErrorKind::Invalid,
                format!(
                    "unknown instructions target {other:?} — expected agents, claude, both \
                     or none"
                ),
            )),
        }
    }

    /// The choice when `--instructions` is omitted (TCK-tgeg): what each
    /// agent reads, and every file that has the block, so that none stays
    /// old. Claude reads `CLAUDE.md`, which may be a way to `AGENTS.md`.
    fn default_for(agents: &[Agent], root: &Path) -> Instructions {
        let claude_md = root.join("CLAUDE.md");
        let agents_md = root.join("AGENTS.md");
        if one_file(root) {
            // The file itself: a write would replace the link.
            return if agents_md.is_symlink() && !claude_md.is_symlink() {
                Instructions::Claude
            } else {
                Instructions::Agents
            };
        }
        let mut in_claude = has_block(&claude_md);
        let mut in_agents = has_block(&agents_md);
        for agent in agents {
            match agent {
                Agent::Zcode | Agent::Cursor => in_agents = true,
                Agent::Claude if in_claude => {}
                Agent::Claude if claude_reads_agents_md(root) => in_agents = true,
                Agent::Claude => in_claude = true,
            }
        }
        match (in_agents, in_claude) {
            (true, true) => Instructions::Both,
            (true, false) => Instructions::Agents,
            (false, _) => Instructions::Claude,
        }
    }

    /// The instruction files to manage at the project root, in stable order.
    fn files(self, root: &Path) -> Vec<PathBuf> {
        match self {
            Instructions::Agents => vec![root.join("AGENTS.md")],
            Instructions::Claude => vec![root.join("CLAUDE.md")],
            Instructions::Both => vec![root.join("AGENTS.md"), root.join("CLAUDE.md")],
            Instructions::None => Vec::new(),
        }
    }
}

/// Non-TTY agent detection heuristics (spec): an existing `.claude/` →
/// claude, `.cursor/` → cursor, else zcode. Any filesystem shape counts
/// (directory, file, symlink).
pub fn detect_agent(root: &Path) -> Agent {
    if root.join(".claude").exists() {
        Agent::Claude
    } else if root.join(".cursor").exists() {
        Agent::Cursor
    } else {
        Agent::Zcode
    }
}

/// Why [`detect_agent`] picked what it picked (report/summary wording).
fn detection_reason(root: &Path) -> &'static str {
    if root.join(".claude").exists() {
        "detected .claude/"
    } else if root.join(".cursor").exists() {
        "detected .cursor/"
    } else {
        "no .claude/ or .cursor/ — defaulting to zcode"
    }
}

// --- install / uninstall cores -----------------------------------------------------

/// `skill install` flags (raw strings; validated in [`install_with`]).
#[derive(Debug, Clone, Default)]
pub struct InstallOptions {
    /// `--agent zcode|claude|cursor|all`
    pub agent: Option<String>,
    /// `--instructions agents|claude|both|none`
    pub instructions: Option<String>,
    /// `--yes`: accept every default, never prompt.
    pub yes: bool,
}

/// One interactive decision offered on a TTY (rendered by the injected
/// prompter; see [`install_with`]).
pub struct PromptChoice {
    /// What is being decided ("agent" / "instructions").
    pub kind: &'static str,
    /// The question line shown to the human.
    pub question: String,
    /// Valid answers.
    pub options: &'static [&'static str],
    /// The answer used when the line is empty or stdin closes.
    pub default: String,
}

/// Where a resolved decision came from (the "summary of choices").
#[derive(Debug, Clone, Copy)]
enum ChoiceSource {
    Flag,
    Prompt,
    Default,
}

impl ChoiceSource {
    fn as_str(self) -> &'static str {
        match self {
            ChoiceSource::Flag => "flag",
            ChoiceSource::Prompt => "prompt",
            ChoiceSource::Default => "default",
        }
    }
}

/// One written file in the install/uninstall report.
#[derive(Serialize)]
struct FileReport {
    path: PathBuf,
    action: &'static str,
}

/// The `--json` payload of `skill install`.
#[derive(Serialize)]
struct InstallData {
    agent: String,
    instructions: String,
    choices: ChoicesData,
    skill_files: Vec<FileReport>,
    instruction_files: Vec<FileReport>,
}

#[derive(Serialize)]
struct ChoicesData {
    agent: String,
    instructions: String,
    detected: String,
}

/// The `--json` payload of `skill uninstall`.
#[derive(Serialize)]
struct UninstallData {
    instruction_files: Vec<FileReport>,
    /// SKILL.md files found on disk and deliberately left in place
    /// (conservative uninstall — see [`uninstall_with`]).
    skill_files_left: Vec<PathBuf>,
}

/// The install core (everything injected: project `root`, `home`, TTY flag,
/// prompter). The prompter is called at most once per missing decision and
/// only when `tty && !opts.yes`; non-interactive callers pass a closure that
/// panics, which doubles as the "never prompts" test proof.
pub fn install_with(
    root: &Path,
    home: &Path,
    opts: &InstallOptions,
    tty: bool,
    prompt: &mut dyn FnMut(&PromptChoice) -> String,
) -> Result<Output, TicketError> {
    let flag_agents = match opts.agent.as_deref() {
        Some(spec) => Some((spec.to_string(), parse_agent_flag(spec)?)),
        None => None,
    };
    let flag_instructions = match opts.instructions.as_deref() {
        Some(spec) => Some(Instructions::parse(spec)?),
        None => None,
    };

    let detected = detect_agent(root);
    let can_prompt = tty && !opts.yes;

    // Decision 1: agent(s). Flag > prompt > detection default.
    let (agents, agent_spec, agent_source) = match flag_agents {
        Some((spec, agents)) => (agents, spec, ChoiceSource::Flag),
        None => {
            let spec = if can_prompt {
                let answer = prompt(&PromptChoice {
                    kind: "agent",
                    question: "Install the Ticket skill for which agent?".to_string(),
                    options: &["zcode", "claude", "cursor", "all"],
                    default: detected.as_str().to_string(),
                });
                validate_prompted(&answer, &["zcode", "claude", "cursor", "all"], "agent")?
            } else {
                detected.as_str().to_string()
            };
            let agents = parse_agent_flag(&spec)?;
            let source = if can_prompt {
                ChoiceSource::Prompt
            } else {
                ChoiceSource::Default
            };
            (agents, spec, source)
        }
    };

    // Decision 2: instruction files. Flag > prompt > default.
    let default_instructions = Instructions::default_for(&agents, root);
    let (instructions, instr_source) = match flag_instructions {
        Some(instructions) => (instructions, ChoiceSource::Flag),
        None => {
            let instructions = if can_prompt {
                let answer = prompt(&PromptChoice {
                    kind: "instructions",
                    question: "Append the usage block to which instruction file?".to_string(),
                    options: &["agents", "claude", "both", "none"],
                    default: default_instructions.as_str().to_string(),
                });
                Instructions::parse(&validate_prompted(
                    &answer,
                    &["agents", "claude", "both", "none"],
                    "instructions",
                )?)?
            } else {
                default_instructions
            };
            let source = if can_prompt {
                ChoiceSource::Prompt
            } else {
                ChoiceSource::Default
            };
            (instructions, source)
        }
    };

    // Home-directory guard (GATE-1 hardening, mirrors `init`'s SPEC §8 rule):
    // when the project root resolves to $HOME — `cd ~; ticket skill install`
    // outside any project — the instruction files would land at the home
    // root (`~/AGENTS.md`, `~/CLAUDE.md`), which is an accident, not a
    // project. The comparison canonicalizes the home side so symlinked
    // prefixes (`/tmp` → `/private/tmp` on macOS) cannot hide the match;
    // the rendered paths keep using the raw `home`. `--instructions none`
    // stays allowed: the zcode skill file under `~/.agents/skills/` is the
    // correct user-scope target even when invoked from home.
    let home_real = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    if instructions != Instructions::None && (root == home || root == home_real) {
        return Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "refusing to manage instruction files in the home directory {} — run \
                 `ticket skill install` inside the project directory, or pass \
                 --instructions none to install only the skill file",
                home.display()
            ),
        ));
    }

    let via_agents_md = instructions == Instructions::Agents
        && agents.contains(&Agent::Claude)
        && claude_reads_agents_md(root);

    // Write the SKILL.md for every selected agent row.
    let mut skill_files = Vec::new();
    for agent in &agents {
        let path = agent.skill_path(root, home);
        let action = write_skill_file(&path)?;
        skill_files.push(FileReport { path, action });
    }

    // Manage the instruction block in each selected file.
    let mut instruction_files = Vec::new();
    for path in instructions.files(root) {
        let action = write_instruction_block(&path)?;
        instruction_files.push(FileReport { path, action });
    }

    let data = InstallData {
        agent: agent_spec,
        instructions: instructions.as_str().to_string(),
        choices: ChoicesData {
            agent: agent_source.as_str().to_string(),
            instructions: instr_source.as_str().to_string(),
            detected: detected.as_str().to_string(),
        },
        skill_files,
        instruction_files,
    };

    let agent_detail = match agent_source {
        ChoiceSource::Flag => "flag".to_string(),
        ChoiceSource::Prompt => "prompt".to_string(),
        ChoiceSource::Default => format!("default — {}", detection_reason(root)),
    };
    let instr_detail = match instr_source {
        ChoiceSource::Flag => "flag".to_string(),
        ChoiceSource::Prompt => "prompt".to_string(),
        ChoiceSource::Default if via_agents_md => {
            format!("default for {} — CLAUDE.md reads AGENTS.md", data.agent)
        }
        ChoiceSource::Default => format!("default for {}", data.agent),
    };
    let mut markdown = format!(
        "ticket skill installed (agent: {}, instructions: {})\nagent: {} ({agent_detail})\n\
         instructions: {} ({instr_detail})",
        data.agent, data.instructions, data.agent, data.instructions
    );
    for file in &data.skill_files {
        markdown.push_str(&format!(
            "\nskill file: {} ({})",
            file.path.display(),
            file.action
        ));
    }
    if data.instruction_files.is_empty() {
        markdown.push_str("\ninstructions file: none");
    }
    for file in &data.instruction_files {
        markdown.push_str(&format!(
            "\ninstructions file: {} ({})",
            file.path.display(),
            file.action
        ));
    }
    Ok(Output::new(
        markdown,
        serde_json::to_value(&data).unwrap_or(Value::Null),
    ))
}

/// `--agent` value → the row set (`all` = every row).
fn parse_agent_flag(spec: &str) -> Result<Vec<Agent>, TicketError> {
    if spec == "all" {
        Ok(Agent::ALL.to_vec())
    } else {
        Ok(vec![Agent::parse(spec)?])
    }
}

/// A prompted answer must be one of the options (the interactive prompter
/// already loops; this guards injected/test prompters).
fn validate_prompted(answer: &str, options: &[&str], what: &str) -> Result<String, TicketError> {
    if options.contains(&answer) {
        Ok(answer.to_string())
    } else {
        Err(TicketError::new(
            ErrorKind::Invalid,
            format!(
                "invalid {what} answer {answer:?} — expected one of {}",
                options.join("|")
            ),
        ))
    }
}

/// Write the embedded SKILL.md, replacing an existing copy only when its
/// bytes differ (content-derived idempotency: a double install writes
/// nothing the second time).
fn write_skill_file(path: &Path) -> Result<&'static str, TicketError> {
    match std::fs::read(path) {
        Ok(existing) if existing == SKILL_MD.as_bytes() => Ok("unchanged"),
        Ok(_) => {
            write_file_atomic(path, SKILL_MD.as_bytes())?;
            Ok("replaced")
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            write_file_atomic(path, SKILL_MD.as_bytes())?;
            Ok("created")
        }
        Err(err) => Err(TicketError::new(
            ErrorKind::Io,
            format!("cannot read {}: {err}", path.display()),
        )),
    }
}

/// Apply the managed block to one instruction file (absent file = empty
/// text, so the file is created holding just the block).
fn write_instruction_block(path: &Path) -> Result<&'static str, TicketError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => {
            return Err(TicketError::new(
                ErrorKind::Io,
                format!("cannot read {}: {err}", path.display()),
            ))
        }
    };
    let (new, action) = apply_block(&text)?;
    if action != BlockAction::Unchanged {
        write_file_atomic(path, new.as_bytes())?;
    }
    Ok(match action {
        BlockAction::Appended => "appended",
        BlockAction::Replaced => "replaced",
        BlockAction::Unchanged => "unchanged",
    })
}

/// The uninstall core: strips the managed block from the project-root
/// instruction files. **Skill directories are left in place** (conservative
/// choice, logged in the journal: deleting agent-visible files outside the
/// block-managed zone is destructive, and a leftover SKILL.md is harmless);
/// the report lists the ones found so a human can remove them by hand.
pub fn uninstall_with(root: &Path, home: &Path) -> Result<Output, TicketError> {
    let mut instruction_files = Vec::new();
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let path = root.join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let (new, stripped) = strip_block(&text)?;
                let action = if stripped {
                    write_file_atomic(&path, new.as_bytes())?;
                    "stripped"
                } else {
                    "no-block"
                };
                instruction_files.push(FileReport { path, action });
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                instruction_files.push(FileReport {
                    path,
                    action: "absent",
                });
            }
            Err(err) => {
                return Err(TicketError::new(
                    ErrorKind::Io,
                    format!("cannot read {}: {err}", path.display()),
                ))
            }
        }
    }

    let skill_files_left: Vec<PathBuf> = Agent::ALL
        .iter()
        .map(|agent| agent.skill_path(root, home))
        .filter(|path| path.exists())
        .collect();

    let data = UninstallData {
        skill_files_left: skill_files_left.clone(),
        instruction_files,
    };
    let mut markdown = String::from("ticket skill uninstalled (instruction blocks stripped)");
    for file in &data.instruction_files {
        markdown.push_str(&format!(
            "\ninstructions file: {} ({})",
            file.path.display(),
            file.action
        ));
    }
    if skill_files_left.is_empty() {
        markdown.push_str("\nskill files: none found");
    } else {
        markdown.push_str(
            "\nskill files left in place (this command never deletes them; remove \
             manually if desired):",
        );
        for path in &skill_files_left {
            markdown.push_str(&format!("\n  {}", path.display()));
        }
    }
    Ok(Output::new(
        markdown,
        serde_json::to_value(&data).unwrap_or(Value::Null),
    ))
}

/// Atomic write (temp file in the target directory + rename, 0644 — same
/// discipline as the mirror writer, SPEC §5.2): readers observe old-or-new
/// bytes, never a partial file.
fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), TicketError> {
    use tempfile::Builder as TempFileBuilder;
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(directory).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot create {}: {err}", directory.display()),
        )
    })?;
    let mut builder = TempFileBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o644));
    }
    let mut temp = builder.tempfile_in(directory).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot create a temp file for {}: {err}", path.display()),
        )
    })?;
    temp.write_all(bytes).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot write the temp file for {}: {err}", path.display()),
        )
    })?;
    temp.persist(path).map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot move the temp file onto {}: {err}", path.display()),
        )
    })?;
    Ok(())
}

// --- environment wrappers ----------------------------------------------------------

/// `ticket skill install` — resolves home + project root, detects the TTY,
/// and wires the real (stdin/stderr) prompter around [`install_with`].
pub fn cmd_install(opts: &InstallOptions) -> Result<Output, TicketError> {
    let home = crate::project::home_dir()?;
    let root = project_root(&current_dir()?)?;
    let tty = crate::tty::stdout_is_tty();
    install_with(&root, &home, opts, tty, &mut real_prompt)
}

/// `ticket skill uninstall` (see [`uninstall_with`]).
pub fn cmd_uninstall() -> Result<Output, TicketError> {
    let home = crate::project::home_dir()?;
    let root = project_root(&current_dir()?)?;
    uninstall_with(&root, &home)
}

fn current_dir() -> Result<PathBuf, TicketError> {
    std::env::current_dir().map_err(|err| {
        TicketError::new(
            ErrorKind::Io,
            format!("cannot determine the current directory: {err}"),
        )
    })
}

/// The project root for instruction files: the nearest `.ticket/config.toml`
/// walking up from `start` (the same marker project resolution uses), else
/// `start` itself — `skill install` also works outside a ticket project; the
/// block simply points agents at the CLI.
fn project_root(start: &Path) -> Result<PathBuf, TicketError> {
    let canonical = start.canonicalize().map_err(|err| {
        TicketError::new(
            ErrorKind::Invalid,
            format!(
                "cannot resolve the working directory {}: {err}",
                start.display()
            ),
        )
    })?;
    for dir in canonical.ancestors() {
        if dir.join(".ticket").join("config.toml").is_file() {
            return Ok(dir.to_path_buf());
        }
    }
    Ok(canonical)
}

/// The interactive prompter (TTY only — [`install_with`] gates the calls).
/// The question goes to **stderr** so stdout stays parseable; the answer is
/// read from stdin. An empty line or closed stdin accepts the default; an
/// invalid answer re-asks (three strikes fall back to the default rather
/// than failing the install — a prompt is advice, not a gate).
fn real_prompt(choice: &PromptChoice) -> String {
    for _ in 0..3 {
        let stderr = std::io::stderr();
        let mut lock = stderr.lock();
        let _ = writeln!(
            lock,
            "{} [{}] (default: {}):",
            choice.question,
            choice.options.join("|"),
            choice.default
        );
        let _ = lock.flush();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) => return choice.default.clone(), // EOF → default
            Ok(_) => {
                let answer = line.trim();
                if answer.is_empty() {
                    return choice.default.clone();
                }
                if choice.options.contains(&answer) {
                    return answer.to_string();
                }
                let _ = writeln!(
                    lock,
                    "invalid answer {answer:?} — expected one of {}",
                    choice.options.join("|")
                );
            }
            Err(_) => return choice.default.clone(),
        }
    }
    choice.default.clone()
}
