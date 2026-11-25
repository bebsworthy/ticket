//! `ticket` binary entry point: parse → dispatch → envelope → exit code
//! (spec layout). All logic lives in the `ticket` lib crate.

// AGENTS.md: no unwrap/expect on CLI paths — errors flow through
// TicketError. In-crate #[cfg(test)] code is exempt (clippy.toml); the
// integration-test crates under tests/ don't inherit this attribute.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::process::ExitCode;

use clap::Parser;
use serde::Serialize;
use serde_json::Value;

use ticket::cli::{
    self, Cli, CliContext, Commands, DescCommand, LinkCommand, QuestionCommand, ReportCommand,
    SkillCommand, SpecCommand, TaskCommand, TaskIdCommand,
};
use ticket::cli::{
    AssetCommand, CommentCommand, DocCommand, DocCommentCommand, OrderCommand, StreamCommand,
};
use ticket::consts::STORAGE_SCHEMA_VERSION;
use ticket::envelope::{emit, emit_error, Output};
use ticket::error::TicketError;
use ticket::project::commands::InitRequest;
use ticket::render::MD_FMT_VERSION;
use ticket::skill::InstallOptions;
use ticket::store::ContentTarget;
use ticket::task::{
    cmd_content, cmd_link, cmd_links, cmd_list, cmd_report_template, ContentOp, LinkAction,
    ListQuery,
};

fn main() -> ExitCode {
    cli::init_tracing();
    // TCK-pcmt: usage errors exit 1 (and emit the `usage` envelope under
    // `--json`); `--help`/`--version` keep clap's output and exit 0.
    let cli = Cli::try_parse().unwrap_or_else(|err| cli::exit_on_parse_error(&err));
    // TCK-0135: the git merge driver runs inside `git merge` — no project,
    // no store, no envelope; its exit code is exactly 0 or 1 (git reads
    // 128+ as a crashed driver and fails the whole merge).
    if let Commands::MergeFile {
        base,
        ours,
        theirs,
        marker_size,
        path,
    } = &cli.command
    {
        return ExitCode::from(ticket::mirror::merge::merge_file(
            base,
            ours,
            theirs,
            *marker_size,
            path.as_deref(),
        ));
    }
    // TCK-0135: `ticket init` registers THIS binary as the merge driver.
    ticket::project::git_driver::declare_binary();
    let mut ctx = CliContext::from(&cli);
    match run(&cli, &mut ctx) {
        Ok(out) => {
            let attention = out.needs_attention_code();
            emit(&out, ctx.json);
            if attention {
                // "Needs attention" (CONVENTIONS): the operation committed
                // (envelope ok:true) but drift was detected — a human (or
                // M2's import) must resolve the file side. TCK-0011.
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            let err = ticket::read_id::suggest_in(err, &ctx, &cli.written_ids());
            emit_error(&err, ctx.json);
            ExitCode::from(err.exit_code())
        }
    }
}

/// Dispatch every command. Implemented: `version` (TCK-0001), `init` and
/// `project list|show|register|unregister|questions` (TCK-0003), `task new|show|
/// update|move|edit|delete|restore` (TCK-0004, the ticket CRUD lifecycle),
/// `task <ID> desc|spec [get|set|append]` (TCK-0006, the content
/// commands), `task <ID> link add|remove …` + `links` (TCK-0007),
/// `theme list|add|rename|delete` (TCK-0008, the theme registry), `list`
/// (TCK-0009, the frozen markdown table + filters), `sync` as the mirror
/// convergence engine — warn-only audit in TCK-0011, files→DB
/// auto-import and no-row adoption since TCK-0017, and conflict
/// resolution (`--keep-file`/`--keep-db`, the TTY picker, lost+found)
/// since TCK-0018 — `skill install|uninstall` (TCK-0012, the
/// local agent skill), `task <ID> question add|list|answer|approve|
/// resolve` (TCK-0015, the §4.3 lifecycle), `search` over FTS5 with
/// `sync --reindex` as its repair hammer (TCK-0016), `serve` — the
/// axum server skeleton: loopback bind, embedded SPA + history fallback,
/// `/api/health` + 501 stubs, browser open, graceful shutdown (TCK-0019);
/// `similar` (TCK-0030, the last spec stub, now live under the optional
/// `embeddings` feature — hidden with a helpful pointer otherwise).
fn run(cli: &Cli, ctx: &mut CliContext) -> Result<Output, TicketError> {
    match &cli.command {
        Commands::Init {
            shortcode,
            path,
            task_dir,
            force_register,
            no_templates,
        } => ticket::project::commands::cmd_init(InitRequest {
            shortcode,
            path: path.as_deref(),
            task_dir: task_dir.as_deref(),
            force_register: *force_register,
            templates: !no_templates,
        }),
        Commands::Serve { port, no_open } => ticket::server::cmd_serve(*port, *no_open, ctx),
        Commands::Project { command } => ticket::project::commands::cmd_project(command, ctx),
        Commands::Task { command } => run_task(command, ctx),
        Commands::List {
            status,
            theme,
            release,
            open,
            closed,
            all,
            limit,
            parent,
            sort,
        } => cmd_list(
            &ListQuery {
                statuses: status.clone(),
                themes: theme.clone(),
                release: *release,
                open: *open,
                closed: *closed,
                all: *all,
                limit: *limit,
                recent_closed_first: false,
                board_order: sort == "board",
                parent: parent.clone(),
                ready: false,
                query: None,
            },
            ctx,
        ),
        Commands::Order { status, command } => match command {
            None | Some(OrderCommand::Get) => ticket::task::order::cmd_order_get(status, ctx),
            Some(OrderCommand::Set) => ticket::task::order::cmd_order_set(status, ctx),
        },
        Commands::Next {
            status,
            brief,
            claim,
            ttl,
            stream,
        } => ticket::task::order::cmd_next(
            status,
            stream.as_deref(),
            *brief,
            *claim,
            ttl.as_deref(),
            ctx,
        ),
        Commands::Ready { status, explain } => {
            ticket::task::order::cmd_ready(status, *explain, ctx)
        }
        Commands::Changes { since, mark } => ticket::changes::cmd_changes(since, *mark, ctx),
        Commands::Doc {
            command: DocCommand::Comment { command },
        } => match command {
            DocCommentCommand::List { path, status, all } => {
                ticket::doc_comments::cmd_list(path.as_deref(), status, *all, ctx)
            }
            DocCommentCommand::Close { cid, note } => {
                ticket::doc_comments::cmd_close(cid, note.as_deref(), ctx)
            }
            DocCommentCommand::Reopen { cid } => ticket::doc_comments::cmd_reopen(cid, ctx),
        },
        Commands::Stream { command } => match command {
            None => ticket::streams::cmd_stream_show(ctx),
            Some(StreamCommand::Set) => ticket::streams::cmd_stream_set(ctx),
            Some(StreamCommand::Ready) => ticket::streams::cmd_stream_ready(ctx),
            Some(StreamCommand::Claim { stream }) => ticket::streams::cmd_stream_claim(stream, ctx),
            Some(StreamCommand::Release { stream }) => {
                ticket::streams::cmd_stream_release(stream, ctx)
            }
            Some(StreamCommand::Clear) => ticket::streams::cmd_stream_clear(ctx),
        },
        Commands::Search { query, scope } => {
            ticket::search::cmd_search(query, scope.as_deref(), ctx)
        }
        Commands::Query { query, tree, limit } => {
            ticket::query::cmd_query(query, *tree, *limit, ctx)
        }
        Commands::Similar { id, limit } => similar_dispatch(id, *limit, ctx),
        Commands::Index { command } => index_dispatch(command, ctx),
        Commands::Theme { command } => ticket::theme::cmd_theme(command, ctx),
        Commands::Template { command } => ticket::templates::cmd_template(command, ctx),
        Commands::Sync {
            keep_file,
            keep_db,
            all,
            repair,
            reindex,
        } => ticket::sync::cmd_sync(
            keep_file.as_deref(),
            keep_db.as_deref(),
            *all,
            *repair,
            *reindex,
            ctx,
        ),
        Commands::Skill { command } => match command {
            SkillCommand::Install {
                agent,
                instructions,
                yes,
            } => ticket::skill::cmd_install(&InstallOptions {
                agent: agent.clone(),
                instructions: instructions.clone(),
                yes: *yes,
            }),
            SkillCommand::Uninstall => ticket::skill::cmd_uninstall(),
        },
        Commands::Version => Ok(version_output()),
        // Handled in `main()` before dispatch; unreachable here.
        Commands::MergeFile { .. } => Err(TicketError::new(
            ticket::error::ErrorKind::Invalid,
            "merge-file is git's merge driver and runs before dispatch",
        )),
    }
}

/// Dispatch `task`: `new` is a named subcommand; `<ID> …` goes through the
/// external capture + two-stage re-parse (see `ticket::cli`).
fn run_task(command: &TaskCommand, ctx: &mut CliContext) -> Result<Output, TicketError> {
    match command {
        TaskCommand::New {
            title,
            status,
            theme,
            release,
            parent,
            key,
            template,
        } => ticket::task::cmd_new(
            &ticket::task::NewTask {
                title,
                status: status
                    .as_deref()
                    .map(ticket::task::parse_status_arg)
                    .transpose()?,
                theme: theme.as_deref().map(Some),
                release: release.map(Some),
                parent: parent.as_deref(),
                key: key.as_deref(),
                template: template.as_deref(),
            },
            ctx,
        ),
        TaskCommand::Other(tokens) => {
            let target = cli::parse_task_target(tokens);
            // Merge the stage-two copies of the global flags
            // (`ticket task <ID> … --json --project …`).
            ctx.json = ctx.json || target.json;
            if ctx.project.is_none() {
                ctx.project.clone_from(&target.project);
            }
            match &target.command {
                // Bare `ticket task <ID>` shows the ticket (SPEC §6).
                None => ticket::task::cmd_show(&target.id, ctx),
                Some(TaskIdCommand::Update { reason }) => {
                    ticket::task::cmd_update(&target.id, reason.as_deref(), ctx)
                }
                Some(TaskIdCommand::Edit) => ticket::task::cmd_edit(&target.id, ctx),
                Some(TaskIdCommand::Move {
                    status,
                    top,
                    bottom,
                    reason,
                }) => ticket::task::cmd_move(
                    &target.id,
                    status,
                    *top,
                    *bottom,
                    reason.as_deref(),
                    ctx,
                ),
                Some(TaskIdCommand::Delete { purge, yes_purge }) => {
                    ticket::task::cmd_delete(&target.id, *purge, *yes_purge, ctx)
                }
                Some(TaskIdCommand::Restore) => ticket::task::cmd_restore(&target.id, ctx),
                Some(TaskIdCommand::Claim { reason, ttl }) => {
                    ticket::task::cmd_claim(&target.id, reason.as_deref(), ttl.as_deref(), ctx)
                }
                Some(TaskIdCommand::Heartbeat { ttl }) => {
                    ticket::task::cmd_heartbeat(&target.id, ttl.as_deref(), ctx)
                }
                Some(TaskIdCommand::Reclaim { ttl }) => {
                    ticket::task::cmd_reclaim(&target.id, ttl.as_deref(), ctx)
                }
                Some(TaskIdCommand::Unclaim) => ticket::task::cmd_unclaim(&target.id, ctx),
                // Link commands (TCK-0007, SPEC §4.4).
                Some(TaskIdCommand::Link { command }) => match command {
                    LinkCommand::Add { kind, other_id } => {
                        cmd_link(&target.id, LinkAction::Add, kind, other_id, ctx)
                    }
                    LinkCommand::Remove { kind, other_id } => {
                        cmd_link(&target.id, LinkAction::Remove, kind, other_id, ctx)
                    }
                },
                Some(TaskIdCommand::Links) => cmd_links(&target.id, ctx),
                // The agent briefing (TCK-0064, SPEC §6).
                Some(TaskIdCommand::Brief) => ticket::brief::cmd_brief(&target.id, ctx),
                // Comment commands (TCK-0013, SPEC §4.2).
                Some(TaskIdCommand::Comment { command }) => match command {
                    CommentCommand::Add {
                        target: ctarget,
                        from,
                        to,
                        src_text,
                    } => ticket::comments::cmd_comment_add(
                        &target.id,
                        ctarget,
                        from,
                        to,
                        src_text.as_deref(),
                        ctx,
                    ),
                    CommentCommand::List {
                        target: ctarget,
                        status,
                        all,
                    } => ticket::comments::cmd_comment_list(
                        &target.id,
                        ctarget.as_deref(),
                        status.as_deref(),
                        *all,
                        ctx,
                    ),
                    CommentCommand::Close { cid } => {
                        ticket::comments::cmd_comment_close(&target.id, cid, ctx)
                    }
                    CommentCommand::Reopen { cid } => {
                        ticket::comments::cmd_comment_reopen(&target.id, cid, ctx)
                    }
                    CommentCommand::Edit { cid, text } => {
                        ticket::comments::cmd_comment_edit(&target.id, cid, text.as_deref(), ctx)
                    }
                    CommentCommand::Remove { cid } => {
                        ticket::comments::cmd_comment_remove(&target.id, cid, ctx)
                    }
                },
                // Question commands (TCK-0015, SPEC §4.3).
                Some(TaskIdCommand::Question { command }) => match command {
                    QuestionCommand::Add => ticket::questions::cmd_question_add(&target.id, ctx),
                    QuestionCommand::List { status } => {
                        ticket::questions::cmd_question_list(&target.id, status.as_deref(), ctx)
                    }
                    QuestionCommand::Answer { qid, text } => {
                        ticket::questions::cmd_question_answer(&target.id, qid, Some(text), ctx)
                    }
                    QuestionCommand::Approve { qid, suggestion } => {
                        ticket::questions::cmd_question_approve(&target.id, qid, *suggestion, ctx)
                    }
                    QuestionCommand::Resolve { qid } => {
                        ticket::questions::cmd_question_resolve(&target.id, qid, ctx)
                    }
                    QuestionCommand::Reopen { qid } => {
                        ticket::questions::cmd_question_reopen(&target.id, qid, ctx)
                    }
                    QuestionCommand::Edit { qid } => {
                        ticket::questions::cmd_question_edit(&target.id, qid, ctx)
                    }
                    QuestionCommand::Unapprove { qid, suggestion } => {
                        ticket::questions::cmd_question_unapprove(&target.id, qid, *suggestion, ctx)
                    }
                    QuestionCommand::Unanswer { qid } => {
                        ticket::questions::cmd_question_unanswer(&target.id, qid, ctx)
                    }
                    QuestionCommand::Clarify { qid, note } => {
                        ticket::questions::cmd_question_clarify(
                            &target.id,
                            qid,
                            note.as_deref(),
                            ctx,
                        )
                    }
                    QuestionCommand::Unclarify { qid } => {
                        ticket::questions::cmd_question_unclarify(&target.id, qid, ctx)
                    }
                    QuestionCommand::Template => {
                        ticket::questions::cmd_question_template(&target.id, ctx)
                    }
                },
                // Asset commands (TCK-0086, SPEC §4.6).
                Some(TaskIdCommand::Asset { command }) => match command {
                    AssetCommand::Add {
                        path,
                        name,
                        caption,
                    } => ticket::assets::cmd_asset_add(
                        &target.id,
                        path,
                        name.as_deref(),
                        caption.as_deref(),
                        ctx,
                    ),
                    AssetCommand::List => ticket::assets::cmd_asset_list(&target.id, ctx),
                    AssetCommand::Get { asset, out } => {
                        ticket::assets::cmd_asset_get(&target.id, asset, out.as_deref(), ctx)
                    }
                    AssetCommand::Replace {
                        asset,
                        path,
                        if_sha,
                    } => ticket::assets::cmd_asset_replace(
                        &target.id,
                        asset,
                        path,
                        if_sha.as_deref(),
                        ctx,
                    ),
                    AssetCommand::Update {
                        asset,
                        name,
                        caption,
                    } => ticket::assets::cmd_asset_update(
                        &target.id,
                        asset,
                        name.as_deref(),
                        caption.as_deref(),
                        ctx,
                    ),
                    AssetCommand::Versions { asset } => {
                        ticket::assets::cmd_asset_versions(&target.id, asset, ctx)
                    }
                    AssetCommand::Remove { asset } => {
                        ticket::assets::cmd_asset_remove(&target.id, asset, ctx)
                    }
                },
                // Content commands (TCK-0006): bare `desc`/`spec` = get.
                Some(TaskIdCommand::Desc { command }) => {
                    let (op, allow_empty) = match command {
                        None | Some(DescCommand::Get) => (ContentOp::Get, false),
                        Some(DescCommand::Set { allow_empty }) => (ContentOp::Set, *allow_empty),
                        Some(DescCommand::Append { allow_empty }) => {
                            (ContentOp::Append, *allow_empty)
                        }
                        Some(DescCommand::Patch { allow_empty }) => {
                            (ContentOp::Patch, *allow_empty)
                        }
                    };
                    cmd_content(&target.id, ContentTarget::Desc, op, allow_empty, ctx)
                }
                Some(TaskIdCommand::Spec { command }) => {
                    let (op, allow_empty) = match command {
                        None | Some(SpecCommand::Get) => (ContentOp::Get, false),
                        Some(SpecCommand::Set { allow_empty }) => (ContentOp::Set, *allow_empty),
                        Some(SpecCommand::Append { allow_empty }) => {
                            (ContentOp::Append, *allow_empty)
                        }
                        Some(SpecCommand::Patch { allow_empty }) => {
                            (ContentOp::Patch, *allow_empty)
                        }
                    };
                    cmd_content(&target.id, ContentTarget::Spec, op, allow_empty, ctx)
                }
                Some(TaskIdCommand::Report { command }) => {
                    let (op, allow_empty) = match command {
                        None | Some(ReportCommand::Get) => (ContentOp::Get, false),
                        Some(ReportCommand::Set { allow_empty }) => (ContentOp::Set, *allow_empty),
                        Some(ReportCommand::Append { allow_empty }) => {
                            (ContentOp::Append, *allow_empty)
                        }
                        Some(ReportCommand::Patch { allow_empty }) => {
                            (ContentOp::Patch, *allow_empty)
                        }
                        Some(ReportCommand::Template) => {
                            return cmd_report_template(&target.id, ctx)
                        }
                    };
                    cmd_content(&target.id, ContentTarget::Report, op, allow_empty, ctx)
                }
            }
        }
    }
}

/// `ticket similar <ID>` (TCK-0030): live under `--features embeddings`;
/// a helpful pointer error otherwise — the same hidden-command contract
/// `index` rides (the command EXISTS and parses in every build but is
/// HIDDEN from help in default ones; a user who finds it gets the
/// rebuild hint, not a parse error).
fn similar_dispatch(
    id: &str,
    limit: Option<usize>,
    ctx: &mut CliContext,
) -> Result<Output, TicketError> {
    #[cfg(feature = "embeddings")]
    {
        ticket::embed::similar::cmd_similar(id, limit, ctx)
    }
    #[cfg(not(feature = "embeddings"))]
    {
        let _ = (id, limit, ctx);
        Err(TicketError::embeddings_feature_missing())
    }
}

/// `ticket index …` (TCK-0029): live under `--features embeddings`; a
/// helpful pointer error otherwise. The command EXISTS (and parses) in
/// every build but is HIDDEN from help in default ones, so the frozen
/// help bytes never change — a user who finds it gets the rebuild hint,
/// not a parse error.
fn index_dispatch(
    command: &ticket::cli::IndexCommand,
    ctx: &mut CliContext,
) -> Result<Output, TicketError> {
    #[cfg(feature = "embeddings")]
    {
        ticket::embed::commands::cmd_index(command, ctx)
    }
    #[cfg(not(feature = "embeddings"))]
    {
        let _ = (command, ctx);
        Err(TicketError::embeddings_feature_missing())
    }
}

// Field declaration order fixes the JSON key order, independent of
// serde_json's default alphabetical `Value` map ordering.
#[derive(Serialize)]
struct VersionData {
    version: &'static str,
    storage_schema: u32,
    md_fmt: u32,
}

/// `ticket version`: CLI semver plus the storage schema and markdown-format
/// versions. The JSON key is `md_fmt` — the spelling SPEC §6's contract
/// governance fixes (`{"md_fmt": 1}`); the markdown line stays human-worded.
/// The constant lives in `ticket::render` next to the contract it versions.
fn version_output() -> Output {
    let data = VersionData {
        version: env!("CARGO_PKG_VERSION"),
        storage_schema: STORAGE_SCHEMA_VERSION,
        md_fmt: MD_FMT_VERSION,
    };
    Output::new(
        format!(
            "ticket {}\nstorage schema: {}\nmarkdown format: {}",
            data.version, data.storage_schema, data.md_fmt,
        ),
        serde_json::to_value(&data).unwrap_or(Value::Null),
    )
}
