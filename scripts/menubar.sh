#!/bin/sh
# The macOS menubar app (TCK-s5yr, docs/build.md): test, bundle, install.
#
#   scripts/menubar.sh test [FILTER]        unit tests
#   scripts/menubar.sh test integration     a real launchd agent, throwaway label
#   scripts/menubar.sh render OUT_DIR       PNGs of icons, menu and settings
#   scripts/menubar.sh build                macos/build/Ticket.app
#   scripts/menubar.sh install              build, then ~/Applications/Ticket.app
#   scripts/menubar.sh uninstall            agent, plist and app; not the log
#
# For tests of this script: MENUBAR_LABEL replaces the launchd label and is
# required when HOME is not the account's own, so that a run in a temporary
# HOME cannot boot out the real agent.

set -eu

say() { printf '%s\n' "$*"; }
die() { printf 'menubar: %s\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || die "the menubar app is for macOS only"
# xcrun and the /usr/bin shims open an installer dialog when there are no tools.
tools=$(xcode-select -p 2>/dev/null) && [ -d "$tools" ] ||
    die "Swift is missing: xcode-select --install"

repo=$(cd "$(dirname "$0")/.." && pwd)
package=$repo/macos
bundle=$package/build/Ticket.app
executable=Contents/MacOS/TicketMenubar

# The two toolchains do not share build products. (Under the Command Line
# Tools SwiftPM itself links with XCTest's search paths, which they lack: the
# "ld: warning: search path … not found" lines are its own.)
case $tools in
    */CommandLineTools*) scratch=$package/.build/clt ;;
    *) scratch=$package/.build/xcode ;;
esac

swift_build() { xcrun swift build --package-path "$package" --scratch-path "$scratch" "$@"; }
built() { swift_build "$@" --show-bin-path; }

cmd_test() {
    swift_build --product menubar-tests
    if [ "${1:-}" = integration ]; then
        shift
        cargo build --bin ticket --manifest-path "$repo/Cargo.toml"
        exec "$(built)/menubar-tests" integration "$repo/target/debug/ticket" "$@"
    fi
    exec "$(built)/menubar-tests" "$@"
}

cmd_render() {
    swift_build --product menubar-render
    exec "$(built)/menubar-render" "$package/Resources" "${1:?render OUT_DIR}"
}

cmd_build() {
    swift_build -c release --product TicketMenubar
    next=$package/build/.Ticket.app.next
    rm -rf "$next"
    mkdir -p "$next/Contents/MacOS" "$next/Contents/Resources"
    cp "$package/Info.plist" "$next/Contents/Info.plist"
    cp "$package"/Resources/menubar-*.svg "$package/Resources/AppIcon.icns" "$next/Contents/Resources/"
    cp "$(built -c release)/TicketMenubar" "$next/$executable"
    codesign --force --sign - "$next" 2>/dev/null || die "codesign failed"
    codesign --verify --strict "$next" || die "the signature does not verify"
    rm -rf "$bundle"
    mv "$next" "$bundle"
    say "built $bundle"
}

# Where things are installed, and which agent is ours.
locate() {
    own_home=$(eval "printf '%s' ~$(id -un)")
    if [ "${HOME:?}" != "$own_home" ] && [ -z "${MENUBAR_LABEL:-}" ]; then
        die "HOME is not $own_home: set MENUBAR_LABEL for a test run"
    fi
    label=${MENUBAR_LABEL:-dev.ticket.serve}
    applications=$HOME/Applications
    app=$applications/Ticket.app
    agents=$HOME/Library/LaunchAgents
    support="$HOME/Library/Application Support/dev.ticket.menubar"
    logs=$HOME/Library/Logs/ticket
}

# The processes of one bundle, matched by the exact path of the executable.
pids_of() {
    ps -axo pid=,comm= | awk -v path="$1/$executable" '
        { pid = $1; sub(/^ *[0-9]+ +/, ""); if ($0 == path) print pid }'
}

# SIGTERM ends the app without its quit handling, so the server goes on.
quit_app() {
    was_running=
    for pid in $(pids_of "$app"); do
        was_running=1
        kill "$pid" 2>/dev/null || true
        tries=0
        while kill -0 "$pid" 2>/dev/null; do
            tries=$((tries + 1))
            [ "$tries" -le 50 ] || die "Ticket.app (pid $pid) does not quit"
            sleep 0.1
        done
    done
}

cmd_install() {
    locate
    cmd_build
    mkdir -p "$applications"
    next=$applications/.Ticket.app.next
    old=$applications/.Ticket.app.old
    rm -rf "$next" "$old"
    cp -R "$bundle" "$next"
    quit_app
    if [ -e "$app" ]; then mv "$app" "$old"; fi
    if ! mv "$next" "$app"; then
        if [ -e "$old" ]; then mv "$old" "$app"; fi
        die "could not install to $app"
    fi
    rm -rf "$old"
    say "installed $app"
    others=$(ps -axo pid=,comm= | grep "/Ticket.app/$executable\$" || true)
    [ -z "$others" ] || say "another copy is running, quit it first: $others"
    if [ -z "$was_running" ]; then
        say "open it with: open \"$app\""
    elif [ -n "${MENUBAR_LABEL:-}" ]; then
        say "not reopened: a test run"
    else
        open "$app"
        say "reopened; the server was left as it was"
    fi
}

cmd_uninstall() {
    locate
    quit_app
    if [ -x "$app/$executable" ] && [ -z "${MENUBAR_LABEL:-}" ]; then
        "$app/$executable" --unregister-login-item ||
            say "the login item could not be removed: see System Settings, Login Items"
    fi
    # Not loaded is rc 3 (or 113); anything else left loaded is an error.
    target=gui/$(id -u)/$label
    launchctl bootout "$target" 2>/dev/null || true
    tries=0
    while launchctl print "$target" >/dev/null 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -le 100 ] || die "$label is still loaded: launchctl bootout $target"
        sleep 0.1
    done
    rm -f "$agents/$label.plist" "$support/$label.plist" "$support/menubar.lock"
    rmdir "$support" 2>/dev/null || true
    rm -rf "$app"
    say "removed the agent $label, its plist and $app"
    say "left in place: the logs in $logs and the settings (defaults delete dev.ticket.menubar)"
}

command=${1:-}
[ $# -gt 0 ] && shift
case $command in
    test | render | build | install | uninstall) "cmd_$command" "$@" ;;
    *) die "usage: menubar.sh test|render|build|install|uninstall" ;;
esac
