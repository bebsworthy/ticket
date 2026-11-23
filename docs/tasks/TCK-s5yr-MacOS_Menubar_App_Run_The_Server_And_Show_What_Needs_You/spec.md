## Decisions (human, 2026-11-23)
- **Stack:** native Swift / SwiftUI `MenuBarExtra` (q-82thnae).
- **Notifications:** badge only in v1; opt-in local alerts come later, in their own ticket with the SPEC §1 edit (q-jtgm085).
- **Distribution:** local build only, through a `just install-menubar` recipe; no signing or notarization, no SPEC change (q-ntekpn3).
- **Icons:** the attached six-state set (below).
- **Server process:** a per-user launchd agent that the app writes and drives with `launchctl`; no `ticket service` command, the CLI is unchanged (q-wch8az0).

## Settings (human, 2026-11-23)
| Setting | Default | Meaning |
|---|---|---|
| Start the ticket server at login | off | launchd starts it at login, with or without the app |
| Open the menubar app at login | off | a login item for the app; independent of the one above |
| Stop the server when quitting the app | off | off: Quit leaves the server running; on: Quit stops it |

The three settings and the third one's default (the human's unticked box) are decided; the two login defaults are proposals. "Stop when quitting" only stops the server the app started through launchd, never a `ticket serve` started by hand. With "start at login" also on, the server comes back at the next login. Opening the app never starts a stopped server: only Start or the login setting does (q-qpps02d). The menu must then show the server as stopped, with Start as the first action.

## Shape
- A SwiftPM package in `macos/`, beside `crates/` and `spa/`: a `Core` library (no SwiftUI: state machine, API decoding, launchd plist, icon choice) and the app. `cargo build` and `just check` must not need Swift. Recipes: `just menubar-test`, `just menubar` (build the bundle), `just install-menubar` (to `~/Applications`).
- **Must build with the Command Line Tools alone**: this machine has no Xcode. Probed with Swift 6.4 / macOS 27 SDK: `@State`, `@Observable` in views, `#Preview` and Swift Testing's `@Test` all fail (their macro plugins ship with Xcode). `@StateObject`, `@ObservedObject`, `@Published`, `@AppStorage`, `MenuBarExtra` and `Settings` build and run. No XCTest either: tests are an executable target with a small assertion runner.
- The bundle is assembled by a script (Info.plist with `LSUIElement`, icons, binary) and ad-hoc signed (`codesign -s -`).
- "Open at login": `SMAppService.mainApp`, showing its real status (it can ask for approval in System Settings).
- It runs the installed `ticket` binary and talks to it **only over HTTP**. It never opens a project's SQLite database or writes `projects.toml`.
- The server is started as `ticket serve --no-open --port <N>` from a neutral directory with `TICKET_PROJECT` unset, so `/` opens the picker (TCK-ej25).

## Icons (human, agreed 2026-11-23)
[Menubar status icons mockup, six states — agreed 2026-11-23](assets/menubar-icons.html); the bundle ships the attached `menubar-*.svg` files as they are.

Six states, monochrome template SVGs (18 pt): filled = server up, outline = server down; never colour alone. Running; running + the to-decide count as text (`99+` above 99); running + dot = newer binary installed; outline + dots = starting or stopping; outline = stopped; outline + `!` = failed. A hand-started server reads as running; the menu says which. No count while the server is down. Every state has an accessibility label and a tooltip. Holes are even-odd paths: AppKit rasterizes SVG masks blurry (checked).

## Data
- Projects, counts and questions: one call, `GET /api/questions` (TCK-st5d): `projects[]` has `open`, `doing`, `to_decide` and `error`; `rows[]` the questions. The badge is the sum of `to_decide`.
- Live: `GET /api/events` (TCK-st5d), refetch on any frame, debounced; poll every 10 s while it is down. Never one feed per project: each project hub polls SQLite every 250 ms and lives until the process exits.
- Send `Host: 127.0.0.1:<port>` (URLSession does) and no `Origin` (TCK-s46e).
- Own server or someone else's: `GET /api/health` on the port must answer the ticket shape, otherwise it is a port conflict.

## Traps
- **Binary path.** Login items and launchd don't get the shell PATH, so `~/.cargo/bin` is not on it. Find it once, store the absolute path, let the human change it.
- **Actor.** Served writes take the process's actor: `TICKET_ACTOR`, else `git config user.name` (`actor.rs`). Check what a launchd environment resolves to, so web UI writes don't change or lose their actor.
- **Stale binary.** `health.versions.app` cannot detect it: every build says `0.1.0`. Compare the binary's modification time with the server's start time, or add a build id to `version` and `health` (a contract change, so its own decision).
- **Privacy prompts.** macOS may ask before a background process reads projects under Documents, Desktop or iCloud Drive. Test one such project.
- **Quit** follows the third setting below; an app crash or force quit never stops the server.
- **launchd agent.** Absolute binary path, a neutral working directory, log file paths, `KeepAlive: {SuccessfulExit: false}` so it restarts only after a crash. Per launchd.plist(5), `SuccessfulExit` **implies `RunAtLoad`**, so `RunAtLoad` cannot be the login switch. Instead the plist's location is: in `~/Library/LaunchAgents/` when "start at login" is on, in the app's Application Support directory otherwise. Start = `launchctl bootstrap gui/<uid> <plist>`, Stop = `launchctl bootout`. Flipping the setting only moves the file and never touches a running server. Prototyped 2026-11-23 with a throwaway label: bootstrap from a custom path works; SIGKILL restarts after the throttle (within 12 s); a clean SIGTERM stays down and loaded, `kickstart` starts it again; moving the plist leaves the running job alone; a second bootstrap fails with rc 5 and a bootout of an unloaded label with rc 3 (both must read as "already so"); `bootout` returns before the process is gone, so poll before reporting Stopped or restarting. Not tried: login itself.
- **Port conflict** exits 1 and launchd retried it about every 10 s without end in the prototype: check the port before starting, and on repeated failure (`runs` climbing, `last exit code = 1` in `launchctl print`) boot the agent out and show the reason from the log.
- **Uninstall** must boot out the agent and remove the plist, or the server keeps coming back after the app is deleted.
- **SPEC §1** lists notifications and binary distribution channels as out of scope; change it only with the matching answers below.

## Order
TCK-s46e → TCK-ej25 → TCK-st5d → v1. Split v1 into child tickets once the questions are answered.

## Tests
Unit tests for the server state machine (stopped, starting, running, foreign, port conflict, crashed) and API decoding, against a stub HTTP server. Manual runs use a hermetic world and a spare port, never the dogfood project or the real registry.


## As built (2026-11-23)
- `macos/`: `Core` (pure `Machine` reducer, `Engine`, launchd, HTTP), `MenubarUI`, `TicketMenubar`, `menubar-tests`, `menubar-render`. Recipes `menubar-test [integration]`, `menubar`, `install-menubar`, `uninstall-menubar` (`scripts/menubar.sh`). Docs: docs/build.md (what it writes), docs/DEVELOPMENT.md (hermetic runs), docs/CONVENTIONS.md (gotchas). No CLI, API or storage change; SPEC 0.9.39 only names the app as a second client of the JSON API.
- **Ownership** is a socket fact (libproc: the job's pid holds the listener). The only effects are a bootstrap and a bootout of our own label.
- **Stale binary** is decided by inode, not modification time: `cargo install` replaces the file and its mtime can predate the server. No contract change needed.
- **Actor:** launchd resolves `git config user.name` as a terminal does. A shell-exported `TICKET_ACTOR` is not visible to launchd; the hidden default `serverEnvironment` passes one on (docs/build.md).
- **Choices made while building, not ruled on by the human:** an own settings window instead of the `Settings` scene; menu headings as disabled text (two `Section`s draw double separators); tooltip and VoiceOver label set on the `NSStatusBarButton`; "open at login" only from `/Applications` or `~/Applications`; `NumberOfFiles` 8192; `env -u` for `TICKET_PROJECT`/`TICKET_WORKTREE` when set with `launchctl setenv`; one log kept, cut at 4 MB.
- **Not verified:** a real login; registering the login item and its approval state; sleep/wake; the open panel; macOS 13 itself; the privacy prompts for a project under Documents, Desktop or iCloud Drive (the trap above is still open).
