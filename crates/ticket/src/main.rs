//! `ticket` binary entry point: parse → dispatch → envelope → exit code
//! (spec layout). All logic lives in the `ticket` lib crate.

use std::process::ExitCode;

use clap::Parser;
use serde::Serialize;
use serde_json::Value;

use ticket::cli::{self, Cli, CliContext, Commands, TaskCommand, TaskIdCommand};
use ticket::consts::{MD_FMT_VERSION, STORAGE_SCHEMA_VERSION};
use ticket::envelope::{emit, emit_error, Output};
use ticket::error::TicketError;

fn main() -> ExitCode {
    cli::init_tracing();
    let cli = Cli::parse();
    let mut ctx = CliContext::from(&cli);
    match run(&cli, &mut ctx) {
        Ok(out) => {
            emit(&out, ctx.json);
            ExitCode::SUCCESS
        }
        Err(err) => {
            emit_error(&err, ctx.json);
            ExitCode::from(err.exit_code())
        }
    }
}

/// Dispatch every command. Implemented: `version` (TCK-0001), `init` and
/// `project list|show|register|unregister` (TCK-0003), and `task new|show|
/// update|move|edit|delete|restore` (TCK-0004, the ticket CRUD lifecycle);
/// everything else returns a not-implemented stub naming the ticket that
/// will implement it (spec: "Stubs").
fn run(cli: &Cli, ctx: &mut CliContext) -> Result<Output, TicketError> {
    match &cli.command {
        Commands::Init {
            shortcode,
            path,
            task_dir,
            force_register,
        } => ticket::project::commands::cmd_init(
            shortcode,
            path.as_deref(),
            task_dir.as_deref(),
            *force_register,
        ),
        Commands::Serve { .. } => stub("TCK-0019"),
        Commands::Project { command } => ticket::project::commands::cmd_project(command, ctx),
        Commands::Task { command } => run_task(command, ctx),
        Commands::List { .. } => stub("TCK-0009"),
        Commands::Search { .. } => stub("TCK-0016"),
        Commands::Similar { .. } => stub("TCK-0030"),
        Commands::Theme { .. } => stub("TCK-0008"),
        Commands::Sync { .. } => stub("TCK-0011"),
        Commands::Skill { .. } => stub("TCK-0012"),
        Commands::Version => Ok(version_output()),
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
        } => ticket::task::cmd_new(title, status.as_deref(), theme.as_deref(), *release, ctx),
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
                Some(TaskIdCommand::Update) => ticket::task::cmd_update(&target.id, ctx),
                Some(TaskIdCommand::Edit) => ticket::task::cmd_edit(&target.id, ctx),
                Some(TaskIdCommand::Move { status }) => {
                    ticket::task::cmd_move(&target.id, status, ctx)
                }
                Some(TaskIdCommand::Delete { purge, yes_purge }) => {
                    ticket::task::cmd_delete(&target.id, *purge, *yes_purge, ctx)
                }
                Some(TaskIdCommand::Restore) => ticket::task::cmd_restore(&target.id, ctx),
                Some(TaskIdCommand::Link { .. }) | Some(TaskIdCommand::Links) => stub("TCK-0007"),
                Some(TaskIdCommand::Comment { .. }) => stub("TCK-0013"),
                Some(TaskIdCommand::Question { .. }) => stub("TCK-0015"),
                Some(TaskIdCommand::Desc { .. }) | Some(TaskIdCommand::Spec { .. }) => {
                    stub("TCK-0006")
                }
            }
        }
    }
}

/// Every unimplemented command lands here (spec stubs).
fn stub(ticket: &str) -> Result<Output, TicketError> {
    Err(TicketError::not_implemented(ticket))
}

// Field declaration order fixes the JSON key order, independent of
// serde_json's default alphabetical `Value` map ordering.
#[derive(Serialize)]
struct VersionData {
    version: &'static str,
    storage_schema: u32,
    markdown_format: u32,
}

/// `ticket version`: CLI semver plus the storage schema and markdown-format
/// versions (constants live in `ticket::consts`).
fn version_output() -> Output {
    let data = VersionData {
        version: env!("CARGO_PKG_VERSION"),
        storage_schema: STORAGE_SCHEMA_VERSION,
        markdown_format: MD_FMT_VERSION,
    };
    Output::new(
        format!(
            "ticket {}\nstorage schema: {}\nmarkdown format: {}",
            data.version, data.storage_schema, data.markdown_format,
        ),
        serde_json::to_value(&data).unwrap_or(Value::Null),
    )
}
