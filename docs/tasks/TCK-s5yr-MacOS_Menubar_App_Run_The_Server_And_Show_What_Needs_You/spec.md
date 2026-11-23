## Decisions (human, 2026-11-23)
- **Stack:** native Swift / SwiftUI `MenuBarExtra` (q-82thnae).
- **Notifications:** badge only in v1; opt-in local alerts come later, in their own ticket with the SPEC §1 edit (q-jtgm085).
- **Distribution:** local build only, through a `just install-menubar` recipe; no signing or notarization, no SPEC change (q-ntekpn3).
- **Server process:** a per-user launchd agent that the app writes and drives with `launchctl`; no `ticket service` command, the CLI is unchanged (q-wch8az0).

## Settings (human, 2026-11-23)
| Setting | Default | Meaning |
|---|---|---|
| Start the ticket server at login | off | launchd starts it at login, with or without the app |
| Open the menubar app at login | off | a login item for the app; independent of the one above |
| Stop the server when quitting the app | off | off: Quit leaves the server running; on: Quit stops it |

The three settings and the third one's default (the human's unticked box) are decided; the two login defaults are proposals. "Stop when quitting" only stops the server the app started through launchd, never a `ticket serve` started by hand. With "start at login" also on, the server comes back at the next login. Opening the app never starts a stopped server: only Start or the login setting does (q-qpps02d). The menu must then show the server as stopped, with Start as the first action.

## Shape
- Its own directory beside `crates/` and `spa/`. `cargo build` and `just check` must not need Xcode; add a separate build recipe and, if any, a separate macOS CI job.
- It runs the installed `ticket` binary and talks to it **only over HTTP**. It never opens a project's SQLite database or writes `projects.toml`.
- The server is started as `ticket serve --no-open --port <N>` from a neutral directory with `TICKET_PROJECT` unset, so `/` opens the picker (TCK-ej25).

## Data
- Projects: `GET /api/projects` carries one `tickets` total per project. Open and doing counts are not there today: either extend it, or accept one request per project.
- Questions: the endpoint and event feed TCK-st5d defines. Do not open one SSE feed per project: each project hub has a watcher polling SQLite every 250 ms (`server/events.rs`) and lives until the process exits.
- Own server or someone else's: `GET /api/health` on the port must answer the ticket shape, otherwise it is a port conflict.

## Traps
- **Binary path.** Login items and launchd don't get the shell PATH, so `~/.cargo/bin` is not on it. Find it once, store the absolute path, let the human change it.
- **Actor.** Served writes take the process's actor: `TICKET_ACTOR`, else `git config user.name` (`actor.rs`). Check what a launchd environment resolves to, so web UI writes don't change or lose their actor.
- **Stale binary.** `health.versions.app` cannot detect it: every build says `0.1.0`. Compare the binary's modification time with the server's start time, or add a build id to `version` and `health` (a contract change, so its own decision).
- **Privacy prompts.** macOS may ask before a background process reads projects under Documents, Desktop or iCloud Drive. Test one such project.
- **Quit** follows the third setting below; an app crash or force quit never stops the server.
- **launchd agent.** Absolute binary path, a neutral working directory, log file paths, `KeepAlive: {SuccessfulExit: false}` so it restarts only after a crash. Per launchd.plist(5), `SuccessfulExit` **implies `RunAtLoad`**, so `RunAtLoad` cannot be the login switch. Instead the plist's location is: in `~/Library/LaunchAgents/` when "start at login" is on, in the app's Application Support directory otherwise. Start = `launchctl bootstrap gui/<uid> <plist>`, Stop = `launchctl bootout`. Flipping the setting only moves the file and never touches a running server. Prototype this first: it is read from the man page, not tested.
- **Port conflict** exits 1, so launchd would retry it (throttled to every 10 s by default) forever: check the port before starting; on repeated failure boot the agent out and show the reason.
- **Uninstall** must boot out the agent and remove the plist, or the server keeps coming back after the app is deleted.
- **SPEC §1** lists notifications and binary distribution channels as out of scope; change it only with the matching answers below.

## Order
TCK-s46e → TCK-ej25 → TCK-st5d → v1. Split v1 into child tickets once the questions are answered.

## Tests
Unit tests for the server state machine (stopped, starting, running, foreign, port conflict, crashed) and API decoding, against a stub HTTP server. Manual runs use a hermetic world and a spare port, never the dogfood project or the real registry.
