//! TCK-0012 tests, core level (everything injected — tempdir project root,
//! tempdir home, scripted prompter; the real home is never touched). The
//! binary-level flows (exit codes, TTY via pty, `init` hint, real-home
//! canary) live in `tests/cli/skill.rs`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use tempfile::{tempdir, TempDir};
use ticket::skill::{
    apply_block, detect_agent, install_with, skill_installed, strip_block, uninstall_with, Agent,
    BlockAction, InstallOptions, PromptChoice, BLOCK_BEGIN, BLOCK_END, SKILL_MD,
};

/// Fresh tempdir pair: (home, project root).
fn cli_sandbox() -> (TempDir, TempDir) {
    (
        tempdir().expect("home tempdir"),
        tempdir().expect("project tempdir"),
    )
}

/// A prompter that fails the test if it is ever called (the non-interactive
/// proof: `tty=false`, `--yes`, and full flags must never prompt).
fn never_prompt() -> impl FnMut(&PromptChoice) -> String {
    |_| -> String {
        panic!("non-interactive path must not prompt");
    }
}

fn opts(agent: Option<&str>, instructions: Option<&str>, yes: bool) -> InstallOptions {
    InstallOptions {
        agent: agent.map(str::to_string),
        instructions: instructions.map(str::to_string),
        yes,
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read file")
}

fn exists(path: &Path) -> bool {
    path.exists()
}

// --- the block engine --------------------------------------------------------------

#[test]
fn append_then_idempotent_reapply_is_byte_identical() {
    let (new, action) = apply_block("existing notes\n").unwrap();
    assert_eq!(action, BlockAction::Appended);
    assert!(new.starts_with("existing notes\n\n"));
    assert!(new.contains(BLOCK_BEGIN));
    assert!(new.ends_with(&format!("{BLOCK_END}\n")));
    // Re-apply on the result: byte-identical, Unchanged.
    let (again, action) = apply_block(&new).unwrap();
    assert_eq!(action, BlockAction::Unchanged);
    assert_eq!(again, new);
}

#[test]
fn append_to_file_without_trailing_newline_adds_one() {
    let (new, action) = apply_block("no newline").unwrap();
    assert_eq!(action, BlockAction::Appended);
    assert!(new.starts_with("no newline\n\n"));
    // Empty instruction file: block becomes the whole file, no leading blank.
    let (empty, action) = apply_block("").unwrap();
    assert_eq!(action, BlockAction::Appended);
    assert!(empty.starts_with(BLOCK_BEGIN));
}

#[test]
fn version_bump_replaces_a_v0_block_and_preserves_surroundings() {
    // Simulate an old block version (the marker matches any version).
    let old = "header line\n\n<!-- ticket:skill:begin (v0) -->\nold contents\ndifferent bytes\n<!-- ticket:skill:end -->\n\nfooter line\n";
    let (new, action) = apply_block(old).unwrap();
    assert_eq!(action, BlockAction::Replaced);
    assert!(new.starts_with("header line\n\n"));
    assert!(new.ends_with("\n\nfooter line\n"));
    assert!(!new.contains("old contents"));
    assert!(!new.contains("(v0)"));
    assert_eq!(new.matches(BLOCK_BEGIN).count(), 1);
    assert_eq!(new.matches(BLOCK_END).count(), 1);
    // And the replacement itself is now idempotent.
    let (again, action) = apply_block(&new).unwrap();
    assert_eq!(action, BlockAction::Unchanged);
    assert_eq!(again, new);
}

#[test]
fn manual_edits_around_the_block_are_byte_preserved() {
    let (home, project) = cli_sandbox();
    install_with(
        project.path(),
        home.path(),
        &opts(None, Some("agents"), true),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let path = project.path().join("AGENTS.md");
    let installed = read(&path);

    // A human edits above and below the block between installs.
    let mut edited = String::from("# Project notes\n\n");
    edited.push_str(&installed);
    edited.push_str("\n## Extra section\nmore human words\n");
    fs::write(&path, &edited).unwrap();

    install_with(
        project.path(),
        home.path(),
        &opts(None, Some("agents"), true),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let after = read(&path);
    assert!(after.starts_with("# Project notes\n\n"));
    assert!(after.ends_with("\n## Extra section\nmore human words\n"));
    // Exactly one block, unchanged bytes inside the managed zone.
    assert_eq!(after.matches(BLOCK_BEGIN).count(), 1);
    assert!(after.contains(&installed));
}

#[test]
fn strip_block_roundtrips_the_original_bytes() {
    for original in ["existing\n", "existing", "", "\n"] {
        let (installed, _) = apply_block(original).unwrap();
        let (restored, stripped) = strip_block(&installed).unwrap();
        assert!(stripped, "original: {original:?}");
        assert!(!restored.contains(BLOCK_BEGIN));
        // The append path's blank line is dropped again: byte round trip
        // (a missing trailing newline is the one normalization install adds).
        if original.ends_with('\n') || original.is_empty() {
            assert_eq!(restored, original);
        } else {
            assert_eq!(restored, format!("{original}\n"));
        }
    }
}

#[test]
fn strip_block_mid_file_preserves_content_before_and_after() {
    let text =
        "before\n\n<!-- ticket:skill:begin (v1) -->\nbody\n<!-- ticket:skill:end -->\nafter\n";
    let (restored, stripped) = strip_block(text).unwrap();
    assert!(stripped);
    assert_eq!(restored, "before\n\nafter\n");
    // No block → untouched text, stripped=false.
    let (same, stripped) = strip_block("plain file\n").unwrap();
    assert!(!stripped);
    assert_eq!(same, "plain file\n");
}

#[test]
fn unterminated_begin_marker_is_rejected_not_guessed() {
    let text = "x\n<!-- ticket:skill:begin (v1) -->\nbody without end\n";
    assert!(apply_block(text).is_err());
    assert!(strip_block(text).is_err());
    // A stray END marker without a begin is just a comment: untouched.
    let (same, stripped) = strip_block("<!-- ticket:skill:end -->\n").unwrap();
    assert!(!stripped);
    assert_eq!(same, "<!-- ticket:skill:end -->\n");
}

#[test]
fn block_text_is_spec_verbatim() {
    // The exact managed block (delimiters + body), pinned byte-for-byte.
    let (text, _) = apply_block("").unwrap();
    let expected = "\
<!-- ticket:skill:begin (v6) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
People also comment on this project's documents: `ticket doc comment list`.
Your writes are recorded as `agent:<name> for <your human>`: set
`TICKET_AGENT=<name>` if you are not detected or share a checkout.
<!-- ticket:skill:end -->
";
    assert_eq!(text, expected);
}

/// The v4 block as installed.
const V4_BLOCK: &str = "\
<!-- ticket:skill:begin (v4) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
When the human agrees a mockup, diagram or other artifact, attach it in
the same turn (`ticket task <ID> asset add <file> --caption …`) and link
it from the spec.
Your writes are recorded as `agent:<name> for <your human>`: set
`TICKET_AGENT=<name>` if you are not detected or share a checkout.
<!-- ticket:skill:end -->
";

/// TCK-tdvj, TCK-2gjd: an installed v4 block is replaced by v6 in place (the
/// agreed-artifact sentence leaves, the agent identity stays, the document
/// comments come); the bytes around it survive exactly.
#[test]
fn v4_block_is_replaced_by_v6_in_place() {
    let before = "# Notes\n\n";
    let after = "\n## Mine\n";
    let (new, action) = apply_block(&format!("{before}{V4_BLOCK}{after}")).unwrap();
    assert_eq!(action, BlockAction::Replaced);
    let (block, _) = apply_block("").unwrap();
    assert_eq!(new, format!("{before}{block}{after}"));
    assert!(new.contains("(v6)"));
    assert!(new.contains("ticket doc comment list"));
    assert!(!new.contains("asset add"));
    assert!(new.contains("TICKET_AGENT"));
}

/// TCK-rcvp: an installed v3 block (no agent identity sentence) is replaced
/// by the current one in place; the bytes around it survive exactly.
#[test]
fn v3_block_is_replaced_by_the_current_block_in_place() {
    let v3 = V4_BLOCK.replace("(v4)", "(v3)").replace(
        "Your writes are recorded as `agent:<name> for <your human>`: set\n\
         `TICKET_AGENT=<name>` if you are not detected or share a checkout.\n",
        "",
    );
    assert!(!v3.contains("TICKET_AGENT"), "{v3}");
    let before = "# Notes\n\n";
    let after = "\n## Mine\n";
    let (new, action) = apply_block(&format!("{before}{v3}{after}")).unwrap();
    assert_eq!(action, BlockAction::Replaced);
    let (block, _) = apply_block("").unwrap();
    assert_eq!(new, format!("{before}{block}{after}"));
    assert!(new.contains("TICKET_AGENT"));
}

/// TCK-rcvp: the skill gives each agent its own name through
/// `TICKET_AGENT`; `TICKET_ACTOR` would read as a human.
#[test]
fn skill_md_names_agents_through_ticket_agent() {
    assert!(SKILL_MD.contains("**Set `TICKET_AGENT` to a name of your own**"));
    assert!(SKILL_MD.contains("Give each implementer its own\n   `TICKET_AGENT`"));
    assert!(!SKILL_MD.contains("set `TICKET_ACTOR`"));
}

/// TCK-5kha: an installed v2 block is replaced by the current one in
/// place; the bytes around it survive exactly.
#[test]
fn v2_block_is_replaced_by_the_current_block_in_place() {
    let v2 = "\
<!-- ticket:skill:begin (v2) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (a markdown heredoc on stdin; `question
template` shows the form). Markdown by default, `--json` if you must parse.
Full help: `ticket --help` and every subcommand.
<!-- ticket:skill:end -->
";
    let before = "# Notes\n\n";
    let after = "\n## Mine\n";
    let (new, action) = apply_block(&format!("{before}{v2}{after}")).unwrap();
    assert_eq!(action, BlockAction::Replaced);
    let (block, _) = apply_block("").unwrap();
    assert_eq!(new, format!("{before}{block}{after}"));
    assert!(!new.contains("(v2)"));
}

/// TCK-5kha: the skill teaches agreed artifacts, between asking the human
/// and parallelizing the backlog.
#[test]
fn skill_md_teaches_agreed_artifacts() {
    let at = |heading: &str| {
        SKILL_MD
            .find(heading)
            .unwrap_or_else(|| panic!("{heading}"))
    };
    let section = at("## Agreed artifacts");
    assert!(at("## Asking the human") < section);
    assert!(section < at("## Parallelize the backlog"));
    assert!(SKILL_MD.contains("attach it to the ticket **in the same turn**"));
}

/// TCK-3ejs: the skill teaches the report, between asking the human and
/// agreed artifacts, and asks for it before `move done`.
#[test]
fn skill_md_teaches_the_report() {
    let at = |text: &str| SKILL_MD.find(text).unwrap_or_else(|| panic!("{text}"));
    let section = at("\n## Reporting the work\n");
    assert!(at("\n## Asking the human\n") < section);
    assert!(section < at("\n## Agreed artifacts\n"));
    assert!(at("Write the report before `move done`") < section);
    assert!(!SKILL_MD.contains("note\nin the spec that the answer may change it"));
}

/// TCK-22s1: the skill's etiquette asks for a ticket's id and title at its
/// first mention in a message.
#[test]
fn skill_md_teaches_id_and_title_at_first_mention() {
    let (_, etiquette) = SKILL_MD.split_once("\n## Workflow etiquette\n").unwrap();
    let (etiquette, _) = etiquette.split_once("\n## ").unwrap();
    let text = etiquette.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains("**Name a ticket by its id and title.**"));
    assert!(text.contains("first mention in the message, as plain text"));
    assert!(text.contains("(PRJ-k3v9 Hash ticket ids), and the id alone after that."));
}

/// TCK-1fxx: an installed v1 block (the JSONL-era text) is replaced by the
/// current block in place; the bytes around it survive exactly.
#[test]
fn v1_block_is_replaced_by_the_current_block_in_place() {
    let v1 = "\
<!-- ticket:skill:begin (v1) -->
## Ticket — task tracker

This project uses `ticket` (CLI). Track work there, not in chat:
`ticket task <ID>` to read · `ticket task new <title>` to create ·
`ticket task <ID> update` (stdin JSON) to change · ask humans via
`ticket task <ID> question add` (JSONL stdin). Markdown by default, `--json` if
you must parse. Full help: `ticket --help` and every subcommand.
<!-- ticket:skill:end -->
";
    let before = "# Project notes\n\nkeep me  \n\n";
    let after = "\n## Mine\n\ntrailing bytes, no newline";
    let (new, action) = apply_block(&format!("{before}{v1}{after}")).unwrap();
    assert_eq!(action, BlockAction::Replaced);
    let (block, _) = apply_block("").unwrap();
    assert_eq!(new, format!("{before}{block}{after}"));
    assert!(new.contains(BLOCK_BEGIN));
    assert!(!new.contains("(v1)"));
    assert!(!new.contains("JSONL stdin"));
}

// --- detection, prompting, defaults ---------------------------------------------------

#[test]
fn non_tty_defaults_follow_the_heuristic_table_without_prompting() {
    // Neither marker → zcode (skill under HOME, AGENTS.md).
    let (home, project) = cli_sandbox();
    let out = install_with(
        project.path(),
        home.path(),
        &opts(None, None, false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(&home.path().join(".agents/skills/ticket/SKILL.md")));
    assert!(exists(&project.path().join("AGENTS.md")));
    assert!(out.markdown.contains("agent: zcode"));
    assert!(out.markdown.contains("no .claude/ or .cursor/"));
    assert!(out.markdown.contains("instructions: agents"));

    // .claude/ → claude (.claude/skills + CLAUDE.md).
    let (home, project) = cli_sandbox();
    fs::create_dir_all(project.path().join(".claude")).unwrap();
    install_with(
        project.path(),
        home.path(),
        &opts(None, None, false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(
        &project.path().join(".claude/skills/ticket/SKILL.md")
    ));
    assert!(exists(&project.path().join("CLAUDE.md")));
    assert!(!exists(&project.path().join("AGENTS.md")));

    // .cursor/ → cursor (.cursor/skills + AGENTS.md).
    let (home, project) = cli_sandbox();
    fs::create_dir_all(project.path().join(".cursor")).unwrap();
    install_with(
        project.path(),
        home.path(),
        &opts(None, None, false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(
        &project.path().join(".cursor/skills/ticket/SKILL.md")
    ));
    assert!(exists(&project.path().join("AGENTS.md")));
    assert!(!exists(&project.path().join("CLAUDE.md")));
}

/// TCK-tgeg: the default is what the agent reads and what has the block.
#[test]
fn the_default_instruction_file_is_the_one_that_serves_the_agent() {
    let old = "<!-- ticket:skill:begin (v5) -->\nold\n<!-- ticket:skill:end -->\n";
    let import = "@AGENTS.md\n";
    // (agent, AGENTS.md, CLAUDE.md, the default); OLD stands for a block.
    let cases: &[(&str, Option<&str>, Option<&str>, &str)] = &[
        ("claude", None, None, "claude"),
        ("claude", Some("# Rules\n"), None, "claude"),
        ("claude", Some("# Rules\n"), Some("# Notes\n"), "claude"),
        // The import leads to the block, there or to come.
        ("claude", Some("OLD"), Some(import), "agents"),
        ("claude", Some("# Rules\n"), Some(import), "agents"),
        ("claude", None, Some("- @./AGENTS.md\n"), "agents"),
        ("claude", None, Some("See @AGENTS.md first\n"), "agents"),
        // A copy in CLAUDE.md is refreshed, none is added beside it.
        (
            "claude",
            Some("# Rules\n"),
            Some("@AGENTS.md\n\nOLD"),
            "claude",
        ),
        ("claude", Some("OLD"), Some("@AGENTS.md\n\nOLD"), "both"),
        // Without an import claude does not see the block in AGENTS.md.
        ("claude", Some("OLD"), None, "both"),
        // No import: fenced, in a word, another file.
        ("claude", None, Some("```\n@AGENTS.md\n```\n"), "claude"),
        (
            "claude",
            None,
            Some("~~~\n```\n~~~\n@AGENTS.md\n"),
            "agents",
        ),
        (
            "claude",
            None,
            Some("me@AGENTS.md `@AGENTS.md`\n"),
            "claude",
        ),
        ("claude", None, Some("@docs/AGENTS.md\n"), "claude"),
        ("cursor", None, None, "agents"),
        ("cursor", None, Some(import), "agents"),
        ("zcode", None, Some("OLD"), "both"),
        ("all", None, None, "both"),
        ("all", Some("OLD"), Some(import), "agents"),
    ];
    for (agent, agents_md, claude_md, want) in cases {
        let case = format!("{agent} {agents_md:?} {claude_md:?}");
        let (home, project) = cli_sandbox();
        for (name, text) in [("AGENTS.md", agents_md), ("CLAUDE.md", claude_md)] {
            if let Some(text) = text {
                fs::write(project.path().join(name), text.replace("OLD", old)).unwrap();
            }
        }
        let files = || {
            ["AGENTS.md", "CLAUDE.md"]
                .map(|name| fs::read_to_string(project.path().join(name)).ok())
        };
        let before = files();
        // What the prompt offers is what a run without one takes.
        let mut offered = String::new();
        let mut prompt = |choice: &PromptChoice| -> String {
            offered = choice.default.clone();
            "none".to_string()
        };
        let asked = opts(Some(agent), None, false);
        install_with(project.path(), home.path(), &asked, true, &mut prompt).unwrap();
        assert_eq!(&offered, want, "{case}");
        assert_eq!(files(), before, "{case}");
        let install = || {
            let never = &mut never_prompt();
            install_with(project.path(), home.path(), &asked, false, never).unwrap()
        };
        assert_eq!(install().data["instructions"], *want, "{case}");
        // The chosen files have the current block, the others have none.
        let chosen = [*want != "claude", *want != "agents"];
        for (text, chosen) in files().iter().zip(chosen) {
            let text = text.as_deref().unwrap_or_default();
            let blocks = text.matches("ticket:skill:begin").count();
            assert_eq!(blocks, usize::from(chosen), "{case}");
            assert_eq!(text.contains(BLOCK_BEGIN), chosen, "{case}");
        }
        let after = files();
        assert_eq!(install().data["instructions"], *want, "{case}: again");
        assert_eq!(files(), after, "{case}: again");
    }
}

#[test]
fn the_default_says_that_claude_md_reads_agents_md_and_a_flag_wins() {
    let (home, project) = cli_sandbox();
    fs::write(project.path().join("CLAUDE.md"), "@AGENTS.md\n").unwrap();
    let install = |instructions| {
        let opts = opts(Some("claude"), instructions, true);
        let never = &mut never_prompt();
        install_with(project.path(), home.path(), &opts, true, never)
            .unwrap()
            .markdown
    };
    let report = install(None);
    assert!(
        report.contains("instructions: agents (default for claude — CLAUDE.md reads AGENTS.md)"),
        "{report}"
    );
    assert_eq!(read(&project.path().join("CLAUDE.md")), "@AGENTS.md\n");
    let report = install(Some("claude"));
    assert!(report.contains("instructions: claude (flag)"), "{report}");
    assert!(read(&project.path().join("CLAUDE.md")).contains(BLOCK_BEGIN));
}

#[cfg(unix)]
#[test]
fn one_instruction_file_under_two_names_is_written_where_it_is() {
    for (file, link, want) in [
        ("AGENTS.md", "CLAUDE.md", "agents"),
        ("CLAUDE.md", "AGENTS.md", "claude"),
    ] {
        for agent in ["claude", "cursor", "all"] {
            let (home, project) = cli_sandbox();
            fs::write(project.path().join(file), "# Rules\n").unwrap();
            std::os::unix::fs::symlink(file, project.path().join(link)).unwrap();
            for action in ["appended", "unchanged"] {
                let opts = opts(Some(agent), None, true);
                let never = &mut never_prompt();
                let out = install_with(project.path(), home.path(), &opts, false, never).unwrap();
                assert_eq!(out.data["instructions"], want, "{agent} {file}");
                assert_eq!(out.data["instruction_files"][0]["action"], action);
                assert!(project.path().join(link).is_symlink(), "{agent} {file}");
            }
            let text = read(&project.path().join(link));
            assert_eq!(text.matches(BLOCK_BEGIN).count(), 1, "{agent} {file}");
        }
    }
}

#[test]
fn detect_agent_directly() {
    let (_, project) = cli_sandbox();
    assert_eq!(detect_agent(project.path()), Agent::Zcode);
    fs::create_dir_all(project.path().join(".cursor")).unwrap();
    assert_eq!(detect_agent(project.path()), Agent::Cursor);
    fs::create_dir_all(project.path().join(".claude")).unwrap();
    assert_eq!(detect_agent(project.path()), Agent::Claude); // .claude wins
}

#[test]
fn tty_prompts_per_missing_decision_and_honors_answers() {
    let (home, project) = cli_sandbox();
    let mut seen: Vec<&'static str> = Vec::new();
    let mut prompt = |choice: &PromptChoice| -> String {
        seen.push(choice.kind);
        match choice.kind {
            // Override the agent; accept the instructions default.
            "agent" => "claude".to_string(),
            _ => choice.default.clone(),
        }
    };
    let out = install_with(
        project.path(),
        home.path(),
        &opts(None, None, false),
        true,
        &mut prompt,
    )
    .unwrap();
    assert_eq!(
        seen,
        vec!["agent", "instructions"],
        "one prompt each, in order"
    );
    assert!(exists(
        &project.path().join(".claude/skills/ticket/SKILL.md")
    ));
    assert!(exists(&project.path().join("CLAUDE.md")));
    // Claude's default instruction pairing was offered and used.
    assert!(out.markdown.contains("instructions: claude (prompt)"));
    assert!(out.markdown.contains("agent: claude (prompt)"));
}

#[test]
fn yes_and_full_flags_suppress_prompts_even_on_a_tty() {
    // --yes: detection defaults, prompting machinery never engaged.
    let (home, project) = cli_sandbox();
    install_with(
        project.path(),
        home.path(),
        &opts(None, None, true),
        true,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(&home.path().join(".agents/skills/ticket/SKILL.md")));

    // Full flags on a TTY: nothing missing, nothing asked.
    let (home, project) = cli_sandbox();
    let out = install_with(
        project.path(),
        home.path(),
        &opts(Some("cursor"), Some("both"), false),
        true,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(
        &project.path().join(".cursor/skills/ticket/SKILL.md")
    ));
    assert!(out.markdown.contains("agent: cursor (flag)"));
}

#[test]
fn invalid_flag_values_are_rejected_before_anything_is_written() {
    let (home, project) = cli_sandbox();
    let err = install_with(
        project.path(),
        home.path(),
        &opts(Some("bogus"), None, false),
        false,
        &mut never_prompt(),
    )
    .unwrap_err();
    assert!(err.message.contains("unknown agent"));
    let err = install_with(
        project.path(),
        home.path(),
        &opts(None, Some("nope"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap_err();
    assert!(err.message.contains("unknown instructions target"));
    assert!(!exists(&project.path().join("AGENTS.md")));
    assert!(!exists(&home.path().join(".agents")));
}

// --- home-directory guard (GATE-1 hardening, mirrors `init` SPEC §8) -------------------

#[test]
fn install_refuses_the_home_directory_as_project_root() {
    // `cd ~; ticket skill install` outside any project: root falls back to
    // CWD = home — managing ~/AGENTS.md there is an accident, not a project.
    let (home, _project) = cli_sandbox();
    let err = install_with(
        home.path(),
        home.path(),
        &opts(None, None, false),
        false,
        &mut never_prompt(),
    )
    .unwrap_err();
    assert_eq!(err.kind, ticket::error::ErrorKind::Invalid);
    assert!(err.message.contains("home directory"));
    assert!(err.message.contains("--instructions none"));
    // Nothing was written anywhere.
    assert!(!exists(&home.path().join("AGENTS.md")));
    assert!(!exists(&home.path().join("CLAUDE.md")));
    assert!(!exists(&home.path().join(".agents")));

    // An explicit instruction flag is refused the same way.
    let err = install_with(
        home.path(),
        home.path(),
        &opts(Some("claude"), Some("both"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap_err();
    assert!(err.message.contains("home directory"));
    assert!(!exists(&home.path().join("CLAUDE.md")));
}

#[test]
fn install_in_home_with_instructions_none_only_writes_the_skill_file() {
    // The escape hatch: `~/.agents/skills/ticket/SKILL.md` is the correct
    // user-scope target for zcode even when invoked from home.
    let (home, _project) = cli_sandbox();
    let out = install_with(
        home.path(),
        home.path(),
        &opts(Some("zcode"), Some("none"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert!(exists(&home.path().join(".agents/skills/ticket/SKILL.md")));
    assert!(!exists(&home.path().join("AGENTS.md")));
    assert!(out.markdown.contains("instructions file: none"));
}

// --- install / uninstall reports -------------------------------------------------------

#[test]
fn double_install_writes_nothing_the_second_time() {
    let (home, project) = cli_sandbox();
    let options = opts(Some("all"), Some("both"), false);
    install_with(
        project.path(),
        home.path(),
        &options,
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let paths = [
        home.path().join(".agents/skills/ticket/SKILL.md"),
        project.path().join(".claude/skills/ticket/SKILL.md"),
        project.path().join(".cursor/skills/ticket/SKILL.md"),
        project.path().join("AGENTS.md"),
        project.path().join("CLAUDE.md"),
    ];
    let snapshot = || -> Vec<Vec<u8>> { paths.iter().map(|p| fs::read(p).unwrap()).collect() };
    let before = snapshot();

    let out = install_with(
        project.path(),
        home.path(),
        &options,
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let after = snapshot();
    assert_eq!(before, after, "byte-identical second run");
    assert!(out.markdown.contains("(unchanged)"));
    assert!(!out.markdown.contains("(created)"));
    assert!(!out.markdown.contains("(appended)"));
    for file in out.data["skill_files"]
        .as_array()
        .unwrap()
        .iter()
        .chain(out.data["instruction_files"].as_array().unwrap())
    {
        assert_eq!(file["action"], "unchanged", "second run changes nothing");
    }
}

#[test]
fn json_install_report_shape() {
    let (home, project) = cli_sandbox();
    let out = install_with(
        project.path(),
        home.path(),
        &opts(Some("all"), Some("both"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let data = &out.data;
    assert_eq!(data["agent"], "all");
    assert_eq!(data["instructions"], "both");
    assert_eq!(data["choices"]["agent"], "flag");
    assert_eq!(data["choices"]["instructions"], "flag");
    assert_eq!(data["choices"]["detected"], "zcode");
    let skills = data["skill_files"].as_array().unwrap();
    assert_eq!(skills.len(), 3, "`all` = every row");
    for file in skills {
        assert_eq!(file["action"], "created");
    }
    let files = data["instruction_files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["action"], "appended");
    // Paths are absolute and land in the right roots.
    assert!(skills[0]["path"].as_str().unwrap().contains(".agents"));
    assert!(skills[1]["path"].as_str().unwrap().contains(".claude"));
    assert!(skills[2]["path"].as_str().unwrap().contains(".cursor"));
    assert!(files[0]["path"].as_str().unwrap().ends_with("AGENTS.md"));
    assert!(files[1]["path"].as_str().unwrap().ends_with("CLAUDE.md"));

    // `none` writes no instruction file at all.
    let out = install_with(
        project.path(),
        home.path(),
        &opts(Some("zcode"), Some("none"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert_eq!(out.data["instructions"], "none");
    assert_eq!(
        out.data["instruction_files"].as_array().map(Vec::len),
        Some(0)
    );
}

#[test]
fn skill_file_written_is_the_embedded_skill() {
    let (home, project) = cli_sandbox();
    install_with(
        project.path(),
        home.path(),
        &opts(None, Some("none"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    assert_eq!(
        fs::read(home.path().join(".agents/skills/ticket/SKILL.md")).unwrap(),
        SKILL_MD.as_bytes(),
        "byte-equal to the committed source"
    );
}

#[test]
fn uninstall_strips_blocks_and_leaves_skill_files() {
    let (home, project) = cli_sandbox();
    install_with(
        project.path(),
        home.path(),
        &opts(Some("all"), Some("both"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();
    let skill = project.path().join(".claude/skills/ticket/SKILL.md");
    fs::write(project.path().join("AGENTS.md"), "human words\n").unwrap(); // user-owned bytes first
    install_with(
        project.path(),
        home.path(),
        &opts(Some("all"), Some("both"), false),
        false,
        &mut never_prompt(),
    )
    .unwrap();

    let out = uninstall_with(project.path(), home.path()).unwrap();
    let agents_md = read(&project.path().join("AGENTS.md"));
    assert!(!agents_md.contains(BLOCK_BEGIN), "block gone");
    assert!(agents_md.contains("human words"), "unrelated bytes kept");
    // CLAUDE.md held only the block → stripped to an empty file (kept).
    assert_eq!(read(&project.path().join("CLAUDE.md")), "");
    // Skill files are deliberately left in place (conservative uninstall).
    assert!(exists(&skill));
    assert!(exists(&home.path().join(".agents/skills/ticket/SKILL.md")));
    assert!(out.markdown.contains("left in place"));
    let left = out.data["skill_files_left"].as_array().unwrap();
    assert_eq!(left.len(), 3);

    // Second uninstall: nothing to do, still exit-Ok, "no-block".
    let out = uninstall_with(project.path(), home.path()).unwrap();
    assert!(out.markdown.contains("(no-block)"));
}

// --- detection helper -----------------------------------------------------------------

#[test]
fn skill_installed_follows_block_presence_in_either_file() {
    let (_, project) = cli_sandbox();
    assert!(!skill_installed(project.path()));
    fs::write(project.path().join("CLAUDE.md"), "unrelated\n").unwrap();
    assert!(!skill_installed(project.path()));
    let (block, _) = apply_block("").unwrap();
    fs::write(project.path().join("CLAUDE.md"), &block).unwrap();
    assert!(skill_installed(project.path()), "CLAUDE.md counts");
    fs::remove_file(project.path().join("CLAUDE.md")).unwrap();
    fs::write(project.path().join("AGENTS.md"), &block).unwrap();
    assert!(skill_installed(project.path()), "AGENTS.md counts");
}

// --- the sync test: SKILL.md command list ⊆ live `ticket --help` tree ------------------

/// The command lines of SKILL.md's `## Commands` fenced block.
fn skill_command_block() -> Vec<String> {
    let (_, section) = SKILL_MD
        .split_once("## Commands")
        .expect("has a Commands section");
    let mut in_fence = false;
    let mut lines = Vec::new();
    for line in section.lines() {
        if !in_fence {
            if line.starts_with("```") {
                in_fence = true;
            }
        } else if line.starts_with("```") {
            break;
        } else if !line.trim().is_empty() {
            lines.push(line.trim().to_string());
        }
    }
    lines
}

#[test]
fn skill_md_command_list_is_in_sync_with_the_live_tree() {
    let block = skill_command_block();
    assert!(!block.is_empty(), "the fenced command block must exist");
    assert!(
        block.len() > 30,
        "the full surface is documented, got {}",
        block.len()
    );

    // The live tree, parsed in-process from the built clap Cli (no shell-out).
    let live: HashSet<String> = ticket::cli::live_command_paths().into_iter().collect();
    // Subset direction (the spec's requirement): every documented command exists.
    for line in &block {
        assert!(line.starts_with("ticket "), "command line: {line:?}");
        assert!(
            live.contains(line),
            "SKILL.md lists a command the CLI no longer has: {line}"
        );
    }
    // Coverage direction (stronger, keeps the skill complete): every live
    // LEAF command (no children) must be documented.
    let leaves: Vec<&String> = live
        .iter()
        .filter(|p| {
            !live
                .iter()
                .any(|q| q != *p && q.starts_with(&format!("{} ", p)))
        })
        .collect();
    for leaf in leaves {
        assert!(
            block.iter().any(|line| line == leaf),
            "live command missing from SKILL.md: {leaf}"
        );
    }
}
