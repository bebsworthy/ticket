//! SPEC §6 contract test: every command and flag in the ratified command
//! tree parses (in-process, no binaries spawned). Parse failures here mean
//! the CLI surface drifted from the spec.

use clap::Parser;
use ticket::cli::{
    try_parse_task_target, AssetCommand, Cli, Commands, CommentCommand, DescCommand, DocCommand,
    DocCommentCommand, LinkCommand, OrderCommand, ProjectCommand, QuestionCommand, ReportCommand,
    SkillCommand, SpecCommand, StreamCommand, TaskCommand, TaskIdCommand, TaskTarget,
    TemplateCommand, ThemeCommand,
};

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(std::iter::once("ticket").chain(args.iter().copied()))
        .expect("SPEC §6 command must parse")
}

fn owned(tokens: &[&str]) -> Vec<String> {
    tokens.iter().map(|s| s.to_string()).collect()
}

/// Stage-two parse of captured `task <ID> …` tokens.
fn parse_task(tokens: &[&str]) -> TaskTarget {
    try_parse_task_target(&owned(tokens)).expect("stage-two `task <ID> …` must parse")
}

#[test]
fn init_parses_with_all_flags() {
    let cli = parse(&[
        "init",
        "PRJ",
        "--path",
        "/tmp/proj",
        "--task-dir",
        "docs/tasks",
        "--force-register",
        "--no-templates",
    ]);
    let Commands::Init {
        shortcode,
        path,
        task_dir,
        force_register,
        no_templates,
    } = &cli.command
    else {
        panic!("expected init");
    };
    assert_eq!(shortcode, "PRJ");
    assert_eq!(path.as_deref(), Some("/tmp/proj"));
    assert_eq!(task_dir.as_deref(), Some("docs/tasks"));
    assert!(force_register);
    assert!(no_templates);
}

#[test]
fn doc_comment_verbs_parse() {
    let verb = |args: &[&str]| {
        let args = [&["doc", "comment"], args].concat();
        match parse(&args).command {
            Commands::Doc {
                command: DocCommand::Comment { command },
            } => command,
            other => panic!("expected doc comment, got {other:?}"),
        }
    };
    assert!(matches!(
        verb(&["list"]),
        DocCommentCommand::List { path: None, status, all: false } if status == "open"
    ));
    assert!(matches!(
        verb(&["list", "docs/a.md", "--status", "all", "--all"]),
        DocCommentCommand::List { path: Some(path), status, all: true }
            if path == "docs/a.md" && status == "all"
    ));
    assert!(matches!(
        verb(&["close", "c-7k2m9xq", "--note", "Done"]),
        DocCommentCommand::Close { cid, note: Some(note) }
            if cid == "c-7k2m9xq" && note == "Done"
    ));
    assert!(matches!(
        verb(&["reopen", "c-7k2m9xq"]),
        DocCommentCommand::Reopen { cid } if cid == "c-7k2m9xq"
    ));
}

#[test]
fn serve_parses_with_all_flags() {
    let cli = parse(&["serve", "--port", "7879", "--no-open"]);
    let Commands::Serve { port, no_open } = &cli.command else {
        panic!("expected serve");
    };
    assert_eq!(*port, 7879);
    assert!(no_open);
    // Default port from SPEC §7.
    assert!(matches!(
        parse(&["serve"]).command,
        Commands::Serve { port: 7878, .. }
    ));
}

#[test]
fn project_subcommands_parse() {
    assert!(matches!(
        parse(&["project", "list"]).command,
        Commands::Project {
            command: ProjectCommand::List
        }
    ));
    assert!(matches!(
        parse(&["project", "show"]).command,
        Commands::Project {
            command: ProjectCommand::Show
        }
    ));
    // `register` takes an optional DIR (default: current directory).
    assert!(matches!(
        parse(&["project", "register"]).command,
        Commands::Project {
            command: ProjectCommand::Register { path: None }
        }
    ));
    let cli = parse(&["project", "register", "/tmp/proj"]);
    let Commands::Project {
        command: ProjectCommand::Register { path },
    } = &cli.command
    else {
        panic!("expected project register");
    };
    assert_eq!(path.as_deref(), Some("/tmp/proj"));
    // `unregister` takes the shortcode (TCK-0003 spec: `project unregister <TCK>`).
    let cli = parse(&["project", "unregister", "TCK"]);
    let Commands::Project {
        command: ProjectCommand::Unregister { shortcode },
    } = &cli.command
    else {
        panic!("expected project unregister");
    };
    assert_eq!(shortcode, "TCK");
    // TCK-st5d: the cross-project questions list.
    assert!(matches!(
        parse(&["project", "questions"]).command,
        Commands::Project {
            command: ProjectCommand::Questions { status: None }
        }
    ));
    let cli = parse(&["project", "questions", "--status", "answered"]);
    let Commands::Project {
        command: ProjectCommand::Questions { status },
    } = &cli.command
    else {
        panic!("expected project questions");
    };
    assert_eq!(status.as_deref(), Some("answered"));
}

#[test]
fn task_new_parses_with_all_flags() {
    let cli = parse(&[
        "task",
        "new",
        "Implement the smurf",
        "--status",
        "backlog",
        "--theme",
        "ux",
        "--release",
        "2",
        "--parent",
        "PRJ-0001",
        "--key",
        "run-7",
        "--template",
        "bug",
    ]);
    let Commands::Task {
        command:
            TaskCommand::New {
                title,
                status,
                theme,
                release,
                parent,
                key,
                template,
            },
    } = &cli.command
    else {
        panic!("expected task new");
    };
    assert_eq!(title, "Implement the smurf");
    assert_eq!(status.as_deref(), Some("backlog"));
    assert_eq!(theme.as_deref(), Some("ux"));
    assert_eq!(*release, Some(2));
    assert_eq!(parent.as_deref(), Some("PRJ-0001"));
    assert_eq!(key.as_deref(), Some("run-7"));
    assert_eq!(template.as_deref(), Some("bug"));
}

#[test]
fn task_alias_t_works() {
    // SPEC §3: the task command has a `t` alias.
    assert!(matches!(
        parse(&["t", "new", "Title"]).command,
        Commands::Task {
            command: TaskCommand::New { .. }
        }
    ));
}

#[test]
fn bare_task_id_parses_as_show() {
    let cli = parse(&["task", "PRJ-0042"]);
    let Commands::Task {
        command: TaskCommand::Other(tokens),
    } = &cli.command
    else {
        panic!("expected external capture");
    };
    let target = parse_task(&tokens.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(target.id, "PRJ-0042");
    assert!(target.command.is_none()); // bare `task <ID>` = show (SPEC §6)
}

#[test]
fn task_id_crud_commands_parse() {
    for tokens in [
        vec!["PRJ-0001", "update"],
        vec!["PRJ-0001", "edit"],
        vec!["PRJ-0001", "move", "doing"],
        vec!["PRJ-0001", "delete"],
        vec!["PRJ-0001", "delete", "--purge"],
        vec!["PRJ-0001", "delete", "--purge", "--yes-purge"],
        vec!["PRJ-0001", "restore"],
        vec!["PRJ-0001", "claim"],
        vec!["PRJ-0001", "unclaim"],
    ] {
        let target = parse_task(&tokens);
        assert_eq!(target.id, "PRJ-0001", "tokens: {tokens:?}");
    }
    assert!(matches!(
        parse_task(&["PRJ-0001", "move", "done"]).command,
        Some(TaskIdCommand::Move { ref status, top: false, bottom: false, reason: None }) if status == "done"
    ));
    // TCK-0122: --top / --bottom place the card; they conflict.
    assert!(matches!(
        parse_task(&["PRJ-0001", "move", "todo", "--top"]).command,
        Some(TaskIdCommand::Move {
            top: true,
            bottom: false,
            ..
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "move", "todo", "--bottom"]).command,
        Some(TaskIdCommand::Move {
            top: false,
            bottom: true,
            ..
        })
    ));
    assert!(
        try_parse_task_target(&owned(&["PRJ-0001", "move", "todo", "--top", "--bottom"])).is_err()
    );
    assert!(matches!(
        parse_task(&["PRJ-0001", "delete", "--purge"]).command,
        Some(TaskIdCommand::Delete { purge: true, .. })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "delete", "--purge", "--yes-purge"]).command,
        Some(TaskIdCommand::Delete {
            purge: true,
            yes_purge: true
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "restore"]).command,
        Some(TaskIdCommand::Restore)
    ));
    // TCK-0137: the claim verbs take no arguments.
    assert!(matches!(
        parse_task(&["PRJ-0001", "claim"]).command,
        Some(TaskIdCommand::Claim {
            reason: None,
            ttl: None
        })
    ));
    // TCK-6whs: the lease verbs.
    assert!(matches!(
        parse_task(&["PRJ-0001", "claim", "--ttl", "4h"]).command,
        Some(TaskIdCommand::Claim { reason: None, ttl: Some(ttl) }) if ttl == "4h"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "heartbeat"]).command,
        Some(TaskIdCommand::Heartbeat { ttl: None })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "reclaim", "--ttl", "30m"]).command,
        Some(TaskIdCommand::Reclaim { ttl: Some(ttl) }) if ttl == "30m"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "unclaim"]).command,
        Some(TaskIdCommand::Unclaim)
    ));
    assert!(try_parse_task_target(&owned(&["PRJ-0001", "claim", "extra"])).is_err());
    // --yes-purge without --purge is a usage error (exit 1 at the binary level).
    assert!(try_parse_task_target(&owned(&["PRJ-0001", "delete", "--yes-purge"])).is_err());
}

#[test]
fn task_id_document_commands_parse() {
    for tokens in [
        vec!["PRJ-0001", "desc"],
        vec!["PRJ-0001", "desc", "get"],
        vec!["PRJ-0001", "desc", "set"],
        vec!["PRJ-0001", "desc", "append"],
        vec!["PRJ-0001", "spec"],
        vec!["PRJ-0001", "spec", "get"],
        vec!["PRJ-0001", "spec", "set"],
        vec!["PRJ-0001", "spec", "append"],
        // --allow-empty on every writing form (TCK-0006).
        vec!["PRJ-0001", "desc", "set", "--allow-empty"],
        vec!["PRJ-0001", "desc", "append", "--allow-empty"],
        vec!["PRJ-0001", "spec", "set", "--allow-empty"],
        vec!["PRJ-0001", "spec", "append", "--allow-empty"],
        // TCK-0acv.
        vec!["PRJ-0001", "desc", "patch"],
        vec!["PRJ-0001", "spec", "patch"],
        // TCK-z7vr.
        vec!["PRJ-0001", "report", "get"],
        vec!["PRJ-0001", "report", "set"],
        vec!["PRJ-0001", "report", "append", "--allow-empty"],
    ] {
        let target = parse_task(&tokens);
        assert_eq!(target.id, "PRJ-0001", "tokens: {tokens:?}");
    }
    // `desc` with no subcommand defaults to `get`.
    assert!(matches!(
        parse_task(&["PRJ-0001", "desc"]).command,
        Some(TaskIdCommand::Desc { command: None })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "desc", "get"]).command,
        Some(TaskIdCommand::Desc {
            command: Some(DescCommand::Get)
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "desc", "append"]).command,
        Some(TaskIdCommand::Desc {
            command: Some(DescCommand::Append { allow_empty: false })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "spec", "append"]).command,
        Some(TaskIdCommand::Spec {
            command: Some(SpecCommand::Append { allow_empty: false })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "spec", "set", "--allow-empty"]).command,
        Some(TaskIdCommand::Spec {
            command: Some(SpecCommand::Set { allow_empty: true })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "desc", "patch"]).command,
        Some(TaskIdCommand::Desc {
            command: Some(DescCommand::Patch { allow_empty: false })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "spec", "patch", "--allow-empty"]).command,
        Some(TaskIdCommand::Spec {
            command: Some(SpecCommand::Patch { allow_empty: true })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "desc", "set", "--allow-empty"]).command,
        Some(TaskIdCommand::Desc {
            command: Some(DescCommand::Set { allow_empty: true })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "report"]).command,
        Some(TaskIdCommand::Report { command: None })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "report", "patch", "--allow-empty"]).command,
        Some(TaskIdCommand::Report {
            command: Some(ReportCommand::Patch { allow_empty: true })
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "report", "template"]).command,
        Some(TaskIdCommand::Report {
            command: Some(ReportCommand::Template)
        })
    ));
}

#[test]
fn task_id_comment_commands_parse() {
    // TCK-0013's spec reconciles SPEC §6's sketch (journal): the comment
    // text arrives on stdin — no `--stdin-text` flag — with an optional
    // `--src-text` cross-check; `--from` AND `--to` are both required.
    assert!(matches!(
        parse_task(&[
            "PRJ-0001", "comment", "add", "--target", "spec", "--from", "L3-C1", "--to",
            "L6-C270", "--src-text", "The cat jumps"
        ])
        .command,
        Some(TaskIdCommand::Comment {
            command: CommentCommand::Add {
                ref target,
                ref from,
                ref to,
                ref src_text
            }
        }) if target == "spec" && from == "L3-C1" && to == "L6-C270"
            && src_text.as_deref() == Some("The cat jumps")
    ));
    // `--from`/`--to` are required (a bare anchor cannot mean "to EOF" —
    // positions are explicit).
    assert!(try_parse_task_target(&owned(&[
        "PRJ-0001", "comment", "add", "--target", "spec", "--from", "L3-C1"
    ]))
    .is_err());
    // The SPEC §6 `--stdin-text` sketch flag is gone (this ticket's spec
    // wins; the change is logged in its journal).
    assert!(try_parse_task_target(&owned(&[
        "PRJ-0001",
        "comment",
        "add",
        "--target",
        "spec",
        "--from",
        "L3-C1",
        "--to",
        "L6-C270",
        "--stdin-text"
    ]))
    .is_err());

    assert!(matches!(
        parse_task(&["PRJ-0001", "comment", "list", "--target", "desc", "--status", "open"])
            .command,
        Some(TaskIdCommand::Comment {
            command: CommentCommand::List {
                target: Some(ref t),
                status: Some(ref s),
                all: false
            }
        }) if t == "desc" && s == "open"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "comment", "list", "--status", "all", "--all"]).command,
        Some(TaskIdCommand::Comment {
            command: CommentCommand::List {
                target: None,
                status: Some(ref s),
                all: true
            }
        }) if s == "all"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "comment", "edit", "c-000123", "--text", "New body"]).command,
        Some(TaskIdCommand::Comment {
            command: CommentCommand::Edit {
                ref cid,
                ref text
            }
        }) if cid == "c-000123" && text.as_deref() == Some("New body")
    ));

    for sub in ["close", "reopen", "edit", "remove"] {
        assert!(
            matches!(
                parse_task(&["PRJ-0001", "comment", sub, "c-000123"]).command,
                Some(TaskIdCommand::Comment { .. })
            ),
            "comment {sub} must parse"
        );
    }
}

#[test]
fn task_id_question_commands_parse() {
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "add"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Add
        })
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "list", "--status", "open"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::List {
                status: Some(ref s)
            }
        }) if s == "open"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "answer", "q-000045", "--text", "Do A."]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Answer { ref qid, ref text }
        }) if qid == "q-000045" && text == "Do A."
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "approve", "q-000045", "--suggestion", "2"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Approve {
                ref qid,
                suggestion: 2
            }
        }) if qid == "q-000045"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "resolve", "q-000045"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Resolve { ref qid }
        }) if qid == "q-000045"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "reopen", "q-000045"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Reopen { ref qid }
        }) if qid == "q-000045"
    ));
    // TCK-1fxx: the read-only format printer.
    assert!(matches!(
        parse_task(&["PRJ-0001", "question", "template"]).command,
        Some(TaskIdCommand::Question {
            command: QuestionCommand::Template
        })
    ));
}

#[test]
fn task_id_link_commands_parse() {
    assert!(matches!(
        parse_task(&["PRJ-0001", "link", "add", "blocked-by", "PRJ-0031"]).command,
        Some(TaskIdCommand::Link {
            command: LinkCommand::Add {
                ref kind,
                ref other_id
            }
        }) if kind == "blocked-by" && other_id == "PRJ-0031"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "link", "add", "parent", "PRJ-0002"]).command,
        Some(TaskIdCommand::Link {
            command: LinkCommand::Add {
                ref kind,
                ref other_id
            }
        }) if kind == "parent" && other_id == "PRJ-0002"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "link", "remove", "related", "PRJ-0007"]).command,
        Some(TaskIdCommand::Link {
            command: LinkCommand::Remove {
                ref kind,
                ref other_id
            }
        }) if kind == "related" && other_id == "PRJ-0007"
    ));
    assert!(matches!(
        parse_task(&["PRJ-0001", "links"]).command,
        Some(TaskIdCommand::Links)
    ));
}

#[test]
fn asset_edit_subcommands_parse_with_all_flags() {
    let asset = |tokens: &[&str]| {
        let args = [&["PRJ-0001", "asset"], tokens].concat();
        match parse_task(&args).command {
            Some(TaskIdCommand::Asset { command }) => command,
            _ => panic!("not an asset command: {tokens:?}"),
        }
    };
    assert!(matches!(
        asset(&["replace", "a-7k2m9xq", "-", "--if-sha", "0c1d2e3f"]),
        AssetCommand::Replace { asset, path, if_sha: Some(sha) }
            if asset == "a-7k2m9xq" && path == "-" && sha == "0c1d2e3f"
    ));
    assert!(matches!(
        asset(&["replace", "a-7k2m9xq", "next.png"]),
        AssetCommand::Replace { if_sha: None, .. }
    ));
    assert!(matches!(
        asset(&["update", "a-7k2m9xq", "--name", "b.png", "--caption", ""]),
        AssetCommand::Update { asset, name: Some(name), caption: Some(caption) }
            if asset == "a-7k2m9xq" && name == "b.png" && caption.is_empty()
    ));
    assert!(matches!(
        asset(&["versions", "a-7k2m9xq"]),
        AssetCommand::Versions { asset } if asset == "a-7k2m9xq"
    ));
}

/// TCK-0064: the brief leaf parses bare and with post-ID global flags
/// (the stage-two capture must keep swallowing `--json` after the ID).
#[test]
fn brief_parses_with_and_without_json() {
    assert!(matches!(
        parse_task(&["PRJ-0001", "brief"]).command,
        Some(TaskIdCommand::Brief)
    ));
    assert!(matches!(
        parse_task(&["TCK-0001", "brief", "--json"]).command,
        Some(TaskIdCommand::Brief)
    ));
}

#[test]
fn list_parses_with_all_flags() {
    let cli = parse(&[
        "list",
        "--status",
        "todo",
        "--status",
        "doing",
        "--theme",
        "ux",
        "--release",
        "2",
        "--open",
        "--limit",
        "10",
        "--parent",
        "PRJ-0001",
    ]);
    let Commands::List {
        status,
        theme,
        release,
        open,
        closed,
        all,
        limit,
        parent,
        sort,
    } = &cli.command
    else {
        panic!("expected list");
    };
    // TCK-0122: board order is the default sort.
    assert_eq!(sort, "board");
    assert_eq!(status, &["todo", "doing"]);
    assert_eq!(theme, &["ux"]);
    assert_eq!(*release, Some(2));
    assert!(open);
    assert!(!closed);
    assert!(!all);
    assert_eq!(*limit, Some(10));
    assert_eq!(parent.as_deref(), Some("PRJ-0001"));

    assert!(matches!(
        parse(&["list", "--closed"]).command,
        Commands::List { closed: true, .. }
    ));
    assert!(matches!(
        parse(&["list", "--all"]).command,
        Commands::List { all: true, .. }
    ));
    // `--open` and `--closed` conflict (exit 1 at the binary level).
    assert!(Cli::try_parse_from(["ticket", "list", "--open", "--closed"]).is_err());
    assert!(matches!(
        parse(&["list", "--sort", "num"]).command,
        Commands::List { ref sort, .. } if sort == "num"
    ));
    assert!(Cli::try_parse_from(["ticket", "list", "--sort", "priority"]).is_err());
}

#[test]
fn order_and_next_parse() {
    // TCK-0122: `order <status> [get|set]`, `next [--status S] [--brief]`.
    assert!(matches!(
        parse(&["order", "todo"]).command,
        Commands::Order { ref status, command: None } if status == "todo"
    ));
    assert!(matches!(
        parse(&["order", "todo", "get"]).command,
        Commands::Order {
            command: Some(OrderCommand::Get),
            ..
        }
    ));
    assert!(matches!(
        parse(&["order", "backlog", "set"]).command,
        Commands::Order { ref status, command: Some(OrderCommand::Set) } if status == "backlog"
    ));
    assert!(matches!(
        parse(&["next"]).command,
        Commands::Next { ref status, brief: false, claim: false, ttl: None, stream: None } if status == "todo"
    ));
    assert!(matches!(
        parse(&["next", "--status", "doing", "--brief"]).command,
        Commands::Next { ref status, brief: true, claim: false, ttl: None, stream: None } if status == "doing"
    ));
    // TCK-0137: `next --claim`.
    assert!(matches!(
        parse(&["next", "--claim"]).command,
        Commands::Next { ref status, brief: false, claim: true, ttl: None, stream: None } if status == "todo"
    ));
    // TCK-6whs: a lease needs a claim.
    assert!(matches!(
        parse(&["next", "--claim", "--ttl", "2h"]).command,
        Commands::Next { claim: true, ttl: Some(ref ttl), .. } if ttl == "2h"
    ));
    assert!(Cli::try_parse_from(["ticket", "next", "--ttl", "2h"]).is_err());
}

#[test]
fn ready_parses_with_all_flags() {
    // TCK-sc5p.
    assert!(matches!(
        parse(&["ready"]).command,
        Commands::Ready { ref status, explain: false } if status == "todo"
    ));
    assert!(matches!(
        parse(&["ready", "--status", "backlog", "--explain"]).command,
        Commands::Ready { ref status, explain: true } if status == "backlog"
    ));
}

#[test]
fn stream_and_next_stream_parse() {
    // TCK-0138: `stream [set|ready|claim S|release S|clear]`, `next --stream S`.
    assert!(matches!(
        parse(&["stream"]).command,
        Commands::Stream { command: None }
    ));
    assert!(matches!(
        parse(&["stream", "set"]).command,
        Commands::Stream {
            command: Some(StreamCommand::Set)
        }
    ));
    assert!(matches!(
        parse(&["stream", "ready"]).command,
        Commands::Stream {
            command: Some(StreamCommand::Ready)
        }
    ));
    assert!(matches!(
        parse(&["stream", "claim", "A"]).command,
        Commands::Stream { command: Some(StreamCommand::Claim { ref stream }) } if stream == "A"
    ));
    assert!(matches!(
        parse(&["stream", "release", "B-2"]).command,
        Commands::Stream { command: Some(StreamCommand::Release { ref stream }) } if stream == "B-2"
    ));
    assert!(matches!(
        parse(&["stream", "clear"]).command,
        Commands::Stream {
            command: Some(StreamCommand::Clear)
        }
    ));
    assert!(Cli::try_parse_from(["ticket", "stream", "claim"]).is_err());
    // TCK-01fd: no alias for the old name.
    assert!(Cli::try_parse_from(["ticket", "plan"]).is_err());
    assert!(matches!(
        parse(&["next", "--stream", "A", "--claim", "--brief"]).command,
        Commands::Next { brief: true, claim: true, stream: Some(ref s), .. } if s == "A"
    ));
    assert!(Cli::try_parse_from(["ticket", "next", "--stream", "A", "--status", "todo"]).is_err());
}

#[test]
fn search_and_similar_parse() {
    let cli = parse(&["search", "smurf zorglub", "--scope", "all"]);
    let Commands::Search { query, scope } = &cli.command else {
        panic!("expected search");
    };
    assert_eq!(query, "smurf zorglub");
    assert_eq!(scope.as_deref(), Some("all"));

    let cli = parse(&["similar", "PRJ-0042"]);
    let Commands::Similar { id, limit } = &cli.command else {
        panic!("expected similar");
    };
    assert_eq!(id, "PRJ-0042");
    assert_eq!(limit, &None, "--limit defaults to absent (core default 10)");
    let cli = parse(&["similar", "PRJ-0042", "--limit", "3"]);
    let Commands::Similar { id, limit } = &cli.command else {
        panic!("expected similar with limit");
    };
    assert_eq!(id, "PRJ-0042");
    assert_eq!(*limit, Some(3), "--limit parses");
}

#[test]
fn query_parses() {
    for args in [
        &["query", "-has:spec is:open", "--tree", "--limit", "3"][..],
        &["query", "--tree", "--limit=3", "-has:spec is:open"],
    ] {
        let Commands::Query { query, tree, limit } = parse(args).command else {
            panic!("expected query");
        };
        assert_eq!(query, "-has:spec is:open");
        assert_eq!((tree, limit), (true, Some(3)));
    }
    assert!(Cli::try_parse_from(["ticket", "query"]).is_err());
    assert!(Cli::try_parse_from(["ticket", "query", "a", "b"]).is_err());
}

#[test]
fn template_subcommands_parse() {
    let command = |verb: &[&str]| {
        let args = [&["template"], verb].concat();
        match parse(&args).command {
            Commands::Template { command } => command,
            other => panic!("expected template, got {other:?}"),
        }
    };
    assert!(matches!(command(&["list"]), TemplateCommand::List));
    assert!(matches!(
        command(&["show", "bug"]),
        TemplateCommand::Show { name } if name == "bug"
    ));
    assert!(matches!(command(&["install"]), TemplateCommand::Install));
}

#[test]
fn theme_subcommands_parse() {
    // TCK-0008 final surface: `add <name> [--slug] [--description]
    // [--color]`, `rename <slug> [--name] [--description] [--color]`,
    // `delete <slug>`, `list`.
    assert!(matches!(
        parse(&["theme", "list"]).command,
        Commands::Theme {
            command: ThemeCommand::List
        }
    ));
    let cli = parse(&["theme", "add", "User experience"]);
    let Commands::Theme {
        command: ThemeCommand::Add { name, slug, .. },
    } = &cli.command
    else {
        panic!("expected theme add");
    };
    assert_eq!(name, "User experience");
    assert_eq!(slug, &None);
    let cli = parse(&[
        "theme",
        "add",
        "User experience",
        "--slug",
        "ux",
        "--description",
        "Look and feel",
        "--color",
        "#a1b2c3",
    ]);
    let Commands::Theme {
        command:
            ThemeCommand::Add {
                name,
                slug,
                description,
                color,
            },
    } = &cli.command
    else {
        panic!("expected theme add with flags");
    };
    assert_eq!(name, "User experience");
    assert_eq!(slug.as_deref(), Some("ux"));
    assert_eq!(description.as_deref(), Some("Look and feel"));
    assert_eq!(color.as_deref(), Some("#a1b2c3"));

    let cli = parse(&["theme", "rename", "ux"]);
    let Commands::Theme {
        command: ThemeCommand::Rename { slug, .. },
    } = &cli.command
    else {
        panic!("expected theme rename");
    };
    assert_eq!(slug, "ux");
    let cli = parse(&[
        "theme",
        "rename",
        "ux",
        "--name",
        "User experience v2",
        "--description",
        "All surfaces",
        "--color",
        "#000000",
    ]);
    let Commands::Theme {
        command:
            ThemeCommand::Rename {
                slug,
                name,
                description,
                color,
            },
    } = &cli.command
    else {
        panic!("expected theme rename with flags");
    };
    assert_eq!(slug, "ux");
    assert_eq!(name.as_deref(), Some("User experience v2"));
    assert_eq!(description.as_deref(), Some("All surfaces"));
    assert_eq!(color.as_deref(), Some("#000000"));

    assert!(matches!(
        parse(&["theme", "delete", "ux"]).command,
        Commands::Theme {
            command: ThemeCommand::Delete { ref slug }
        } if slug == "ux"
    ));

    // The TCK-0001 provisional shapes are gone (this ticket owns the
    // surface change): `add <slug> <name>` and `rename <slug> <new-name>`
    // no longer parse (two positionals).
    assert!(Cli::try_parse_from(["ticket", "theme", "add", "ux", "User experience"]).is_err());
    assert!(
        Cli::try_parse_from(["ticket", "theme", "rename", "ux", "User experience v2"]).is_err()
    );
}

#[test]
fn sync_and_skill_parse() {
    let cli = parse(&[
        "sync",
        "--keep-file",
        "docs/tasks/x/ticket.md",
        "--keep-db",
        "docs/tasks/x/ticket.md",
    ]);
    let Commands::Sync {
        keep_file,
        keep_db,
        all,
        repair,
        reindex,
    } = &cli.command
    else {
        panic!("expected sync");
    };
    assert_eq!(keep_file.as_deref(), Some("docs/tasks/x/ticket.md"));
    assert_eq!(keep_db.as_deref(), Some("docs/tasks/x/ticket.md"));
    assert!(
        !all && !repair && !reindex,
        "audit defaults: live tickets, no repair, no reindex"
    );

    // TCK-0011 additions over SPEC §6's sketch (logged in its journal):
    // `--all` audits tombstoned tickets, `--repair` creates missing only.
    // TCK-0016 adds `--reindex` (full FTS rebuild before the audit).
    let cli = parse(&["sync", "--all", "--repair"]);
    let Commands::Sync { all, repair, .. } = &cli.command else {
        panic!("expected sync");
    };
    assert!(*all && *repair);
    let cli = parse(&["sync", "--reindex"]);
    let Commands::Sync { reindex, .. } = &cli.command else {
        panic!("expected sync");
    };
    assert!(*reindex);

    // TCK-0012: `--yes` accepts defaults (never prompts); the flag surface
    // is `--agent zcode|claude|cursor|all`, `--instructions
    // agents|claude|both|none`.
    let cli = parse(&[
        "skill",
        "install",
        "--agent",
        "zcode",
        "--instructions",
        "both",
        "--yes",
    ]);
    let Commands::Skill { command } = &cli.command else {
        panic!("expected skill");
    };
    let SkillCommand::Install {
        agent,
        instructions,
        yes,
    } = command
    else {
        panic!("expected skill install");
    };
    assert_eq!(agent.as_deref(), Some("zcode"));
    assert_eq!(instructions.as_deref(), Some("both"));
    assert!(*yes);
    assert!(matches!(
        parse(&["skill", "install"]).command,
        Commands::Skill {
            command: SkillCommand::Install {
                agent: None,
                instructions: None,
                yes: false
            }
        }
    ));
    assert!(matches!(
        parse(&["skill", "uninstall"]).command,
        Commands::Skill {
            command: SkillCommand::Uninstall
        }
    ));
}

#[test]
fn version_parses() {
    assert!(matches!(parse(&["version"]).command, Commands::Version));
}

#[test]
fn hidden_merge_file_parses_and_stays_out_of_root_help() {
    // TCK-0135: git's driver invocation shape.
    let cli = parse(&[
        "merge-file",
        ".merge_file_O",
        ".merge_file_A",
        ".merge_file_B",
        "--marker-size",
        "9",
        "--path",
        "docs/tasks/PRJ-k3v9-X/ticket.md",
    ]);
    let Commands::MergeFile {
        base,
        ours,
        theirs,
        marker_size,
        path,
    } = &cli.command
    else {
        panic!("expected merge-file");
    };
    assert_eq!(base.to_str(), Some(".merge_file_O"));
    assert_eq!(ours.to_str(), Some(".merge_file_A"));
    assert_eq!(theirs.to_str(), Some(".merge_file_B"));
    assert_eq!(*marker_size, Some(9));
    assert_eq!(path.as_deref(), Some("docs/tasks/PRJ-k3v9-X/ticket.md"));
    assert!(matches!(
        parse(&["merge-file", "o", "a", "b"]).command,
        Commands::MergeFile {
            marker_size: None,
            path: None,
            ..
        }
    ));
    // Hidden: the frozen root help never names it.
    use clap::CommandFactory;
    let help = Cli::command().render_help().to_string();
    assert!(!help.contains("merge-file"), "{help}");
}

#[test]
fn global_flags_work_at_root_and_leaf_positions() {
    // Root position (before the subcommand).
    let cli = parse(&["--json", "--project", "PRJ", "list"]);
    assert!(cli.json);
    assert_eq!(cli.project.as_deref(), Some("PRJ"));

    // Leaf position on a root-tree command.
    let cli = parse(&["list", "--json", "--project", "PRJ"]);
    assert!(cli.json);
    assert_eq!(cli.project.as_deref(), Some("PRJ"));

    // Post-ID position on `task <ID> …` — swallowed by the external capture
    // at stage one, recovered by the stage-two re-parse (journal Run 1).
    let cli = parse(&[
        "task",
        "PRJ-0001",
        "question",
        "add",
        "--json",
        "--project",
        "PRJ",
    ]);
    assert!(!cli.json, "stage one must not see post-ID flags");
    let Commands::Task {
        command: TaskCommand::Other(tokens),
    } = &cli.command
    else {
        panic!("expected external capture");
    };
    let target = parse_task(&tokens.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(target.id, "PRJ-0001");
    assert!(target.json);
    assert_eq!(target.project.as_deref(), Some("PRJ"));
}

// TCK-0003 journal forward note (verifier Run 2 finding 5): `ticket_project_
// env_is_honored` here used `std::env::set_var("TICKET_PROJECT", …)` — a
// parallel-test race. It moved to tests/cli/exec.rs (`ticket_project_env_
// folds_into_the_binary`) as a binary-level assert_cmd `.env()` test
// (child-process env, parallel-safe). The clap env hook is unchanged; this
// file stays free of process-env mutation.
