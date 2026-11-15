#!/bin/sh
# TCK-0031 e2e loop driver — the concept's full agent↔human walk, POSIX sh
# (CI-clean on macOS + Linux; no bashisms, no GNU-only tools: sed -i and
# friends are avoided in favor of awk + mv).
#
#   scripts/e2e-loop.sh <ticket-binary> <workdir>
#
# The walk (the ticket's spec): init → task new → spec set → question add
# → approve + answer on the HUMAN side (HTTP against a spawned serve) →
# question list --status answered → resolve both → move done → hand-edit
# ticket.md → any CLI op auto-imports → both-sides conflict →
# sync --keep-file → clean → final tree vs golden. Exit codes and the
# `changed:`/`imported:`/conflict markers are asserted at every step.
#
# Hermeticity (the CONVENTIONS twice-bitten rule): the env exports come
# BEFORE the first binary invocation — temp HOME, temp registry, temp
# models dir, no TICKET_* inheritance (project, actor, worktree), no git
# identity or global/system git config. The workdir is disposable.

set -u

BIN=${1:?usage: e2e-loop.sh <ticket-binary> <workdir>}
WORK=${2:?usage: e2e-loop.sh <ticket-binary> <workdir>}
BIN=$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")

# --- hermetic world (exports FIRST — before any ticket invocation) ---------------
HOME_DIR="$WORK/home"
PROJ="$WORK/proj"
REG="$WORK/projects.toml"
LOG="$WORK/e2e.log"
SPA="$WORK/spa"
mkdir -p "$HOME_DIR" "$SPA"
: > "$REG"
echo '<html>spa</html>' > "$SPA/index.html"
export HOME=$(cd "$HOME_DIR" && pwd)
export TICKET_REGISTRY=$REG
export TICKET_EMBED_MODELS_DIR="$HOME_DIR/models"
export GIT_CONFIG_GLOBAL=/dev/null
export GIT_CONFIG_NOSYSTEM=1
unset TICKET_PROJECT TICKET_ACTOR TICKET_WORKTREE || true

STEP=0
die() {
    echo "FAIL [step $STEP]: $*" >&2
    echo "--- transcript tail ---" >&2
    tail -40 "$LOG" >&2 2>/dev/null || true
    [ -n "${SERVE_PID:-}" ] && kill "$SERVE_PID" 2>/dev/null
    exit 1
}
step() {
    STEP=$((STEP + 1))
    echo "== step $STEP: $*" | tee -a "$LOG"
}
# Run the CLI, assert the exit code, log the output.
t() {
    expect=$1
    shift
    out=$("$@" 2>&1)
    code=$?
    printf '%s\n' "$out" >> "$LOG"
    [ "$code" -eq "$expect" ] || die "$* exited $code, expected $expect"
    printf '%s' "$out"
}
assert_in() {
    text=$1
    needle=$2
    case "$text" in
        *"$needle"*) ;;
        *) die "output missing [$needle]: $text" ;;
    esac
}

cd "$PROJ" 2>/dev/null || true
mkdir -p "$PROJ"
cd "$PROJ" || die "cannot enter $PROJ"

# --- 1. init ----------------------------------------------------------------------
step "init"
out=$(t 0 "$BIN" init E2E --path "$PROJ" --task-dir docs/tasks)
assert_in "$out" "initialized project E2E"

# --- 2. task new → capture the id --------------------------------------------------
step "task new"
out=$(t 0 "$BIN" task new "Loop test")
ID=$(printf '%s\n' "$out" | head -1)
# TCK-0128: a hash id — `E2E-` + 4+ lowercase Crockford chars, never all
# digits (the all-digit shape is reserved for legacy ids).
case "$ID" in
    E2E-*[!0-9a-hjkmnp-tv-z]*) die "id suffix is not lowercase Crockford base32: $ID" ;;
    E2E-[0-9]*[a-z]* | E2E-[a-z]*) ;;
    *) die "no hash id captured from task new: $ID" ;;
esac
SUFFIX=${ID#E2E-}
[ ${#SUFFIX} -ge 4 ] || die "id suffix shorter than 4 chars: $ID"

# --- 3. spec set (stdin payload) ----------------------------------------------------
step "spec set"
out=$(printf '# Plan\n\n1. Walk the loop.\n2. Prove the mirror.\n' | t 0 "$BIN" task "$ID" spec set)
assert_in "$out" "spec"

# --- 4. desc set (the hand-edit target) ----------------------------------------------
step "desc set"
out=$(printf 'Original loop description.\n' | t 0 "$BIN" task "$ID" desc set)
assert_in "$out" "desc"

# --- 5. question add (JSONL batch: one to approve, one to answer) ----------------------
step "question add"
out=$(printf '{"question":"Approve the loop?","suggestions":[{"text":"yes"},{"text":"no"}]}\n{"question":"Free-form answer?"}\n' \
    | t 0 "$BIN" task "$ID" question add)
# TCK-0131: question ids are random (`q-` + 7+ Crockford chars) — capture
# them from the inserted table, in batch order.
Q1=$(printf '%s\n' "$out" | grep -o 'q-[0-9a-z]\{7,\}' | sed -n 1p)
Q2=$(printf '%s\n' "$out" | grep -o 'q-[0-9a-z]\{7,\}' | sed -n 2p)
[ -n "$Q1" ] && [ -n "$Q2" ] && [ "$Q1" != "$Q2" ] || die "question ids not printed: $out"

# --- 6. the human side: spawn serve, approve + answer over the API ---------------------
step "spawn serve"
SERVE_ERR="$WORK/serve.err"
"$BIN" serve --port 0 --no-open > "$WORK/serve.out" 2> "$SERVE_ERR" &
SERVE_PID=$!
PORT=
i=0
while [ $i -lt 100 ]; do
    PORT=$(grep -o 'http://127.0.0.1:[0-9]*' "$SERVE_ERR" 2>/dev/null | head -1 | cut -d: -f3)
    [ -n "$PORT" ] && break
    sleep 0.1
    i=$((i + 1))
done
[ -n "$PORT" ] || { cat "$SERVE_ERR" >&2; die "serve never printed its port"; }

api() {
    method=$1
    path=$2
    body=$3
    code=$(curl -s -o "$WORK/api.body" -w '%{http_code}' -X "$method" \
        -H 'content-type: application/json' -d "$body" \
        "http://127.0.0.1:$PORT$path")
    [ "$code" = "200" ] || die "$method $path -> $code: $(cat "$WORK/api.body")"
    grep -q '"ok":true' "$WORK/api.body" || die "$method $path not ok: $(cat "$WORK/api.body")"
}

step "human approves $Q1"
api POST "/api/projects/E2E/tasks/$ID/questions/$Q1/approve" '{"suggestion":1}'

step "human answers $Q2"
api POST "/api/projects/E2E/tasks/$ID/questions/$Q2/answer" '{"text":"Blue, obviously."}'

# The server may go away now; the walk is CLI-side from here.
kill "$SERVE_PID" 2>/dev/null
wait "$SERVE_PID" 2>/dev/null
SERVE_PID=

# --- 7. the agent reads the answers -----------------------------------------------------
step "question list --status answered"
out=$(t 0 "$BIN" task "$ID" question list --status answered)
assert_in "$out" "$Q1"
assert_in "$out" "$Q2"
# The markdown table is identity-only; the answer text rides --json.
out=$(t 0 "$BIN" task "$ID" question list --status answered --json)
assert_in "$out" "Blue, obviously."

# --- 8. resolve both (the agent acted on the answers) ------------------------------------
step "resolve both"
t 0 "$BIN" task "$ID" question resolve "$Q1" > /dev/null
t 0 "$BIN" task "$ID" question resolve "$Q2" > /dev/null

# --- 9. move done (acceptance holds) --------------------------------------------------------
step "move done"
out=$(t 0 "$BIN" task "$ID" move done)
assert_in "$out" "changed: status: todo -> done"

# --- 10. hand-edit ticket.md → the next op auto-imports ---------------------------------------
step "hand-edit + auto-import"
DIR="docs/tasks/$ID-Loop_Test"
F="$DIR/ticket.md"
[ -f "$F" ] || die "expected mirror file $F"
awk '{ sub(/Original loop description\./, "Hand-edited description."); print }' "$F" > "$F.tmp" && mv "$F.tmp" "$F"
out=$(t 0 "$BIN" sync)
assert_in "$out" "imported:"
assert_in "$out" "$DIR/ticket.md"

# --- 11. both-sides conflict (the TCK-0018 crash-window shape via the poison hook) -------------
step "both-sides conflict"
# Hand-edit a frontmatter field the DB side will also move (NOT the title:
# a title import renames the directory mid-crash and buries the point).
# The poisoned update aborts between its DB commit and the mirror write —
# the TCK-0018 crash-window shape a sequential CLI can never produce.
awk '{ sub(/^release:$/, "release: 9"); print }' "$F" > "$F.tmp" && mv "$F.tmp" "$F"
out=$(printf '{"release":2}' | TICKET_TEST_POISON_MIRROR=ticket.md t 134 "$BIN" task "$ID" update)
out=$(t 2 "$BIN" sync)
assert_in "$out" "conflict: 1"
assert_in "$out" "$DIR/ticket.md"

# --- 12. keep-file wins; converge; final audit exit 0 --------------------------------------------
step "keep-file resolution"
out=$(t 0 "$BIN" sync --keep-file "$DIR/ticket.md")
assert_in "$out" "imported:"
out=$(t 0 "$BIN" sync)
assert_in "$out" "conflicts: 0"

# --- 11b. assets: add → reference → hand-replace imports → clone-adopt --------------------------
step "asset add + reference"
printf '\x89PNG\r\n\x1a\nfake-png-bytes' > "$WORK/shot.png"
out=$(t 0 "$BIN" task "$ID" asset add "$WORK/shot.png" --caption "Loop test shot")
assert_in "$out" "asset a-000001 · shot.png · image/png"
assert_in "$out" "reference: ![Loop test shot](assets/shot.png)"
step "asset flows through show / list / search"
out=$(t 0 "$BIN" task "$ID")
assert_in "$out" "## Assets"
assert_in "$out" "- a-000001 · shot.png · image/png"
out=$(t 0 "$BIN" task "$ID" asset list)
assert_in "$out" "| a-000001 | shot.png | image/png |"
out=$(t 0 "$BIN" search "loop shot" --scope assets)
assert_in "$out" "$ID"
step "asset byte drift: the file wins, caption stays"
printf '\x89PNG\r\n\x1a\nREPLACED' > "$DIR/assets/shot.png"
out=$(t 0 "$BIN" sync)
assert_in "$out" "imported:"
assert_in "$out" "assets/shot.png · bytes changed"
out=$(t 0 "$BIN" sync)
assert_in "$out" "conflicts: 0"
step "asset remove leaves no trace (and refuses a bogus id)"
t 1 "$BIN" task "$ID" asset remove a-009999
out=$(t 0 "$BIN" task "$ID" asset remove a-000001)
assert_in "$out" "asset a-000001 removed"
[ -f "$DIR/assets/shot.png" ] && die "asset file should be gone"
out=$(t 0 "$BIN" sync)
assert_in "$out" "conflicts: 0"

# --- 13. the golden tree -----------------------------------------------------------------------------
step "golden tree"
# The poisoned run's abandoned `.tmp` sibling is a faithful crash
# artifact (reported as `stray:`, never removed by design) — assert it
# separately, keep it out of the golden comparison.
STRAYS=$(find docs/tasks -type f -name '.tmp*' | LC_ALL=C sort | wc -l | tr -d ' ')
[ "$STRAYS" = "1" ] || die "expected exactly one crash-artifact temp file, got $STRAYS"
TREE=$(find docs/tasks -type f ! -name '.tmp*' | LC_ALL=C sort)
EXPECTED="docs/tasks/.gitignore
docs/tasks/$ID-Loop_Test/discussion.jsonl
docs/tasks/$ID-Loop_Test/history.log
docs/tasks/$ID-Loop_Test/questions.md
docs/tasks/$ID-Loop_Test/spec.md
docs/tasks/$ID-Loop_Test/ticket.md
docs/tasks/_themes/agent-integration.toml
docs/tasks/_themes/cli.toml
docs/tasks/_themes/comments-questions.toml
docs/tasks/_themes/core.toml
docs/tasks/_themes/mirror-sync.toml
docs/tasks/_themes/quality.toml
docs/tasks/_themes/search.toml
docs/tasks/_themes/storage.toml
docs/tasks/_themes/web-ui.toml"
# (TCK-0132: the first sync writes the theme registry mirror, one
# `_themes/<slug>.toml` per theme — the nine seeded defaults here.)
[ "$TREE" = "$EXPECTED" ] || die "tree mismatch:
got:
$TREE
expected:
$EXPECTED"

FINAL=$(cat "$F")
assert_in "$FINAL" "status: done"
assert_in "$FINAL" "title: Loop test"
assert_in "$FINAL" "release: 9"
assert_in "$FINAL" "Hand-edited description."
assert_in "$FINAL" "closed:"
# TCK-0133: the board order lives in each ticket.md (a closed ticket
# carries a bare rank:); no project-level _board.md exists.
assert_in "$FINAL" "rank:"
# TCK-0130: the status history lives beside ticket.md, ending in the
# current status (and the frontmatter no longer carries a history: block).
HLOG=$(cat "$DIR/history.log")
assert_in "$HLOG" "done@"
case "$FINAL" in *"history:"*) die "ticket.md still carries a history: block" ;; esac
QMD=$(cat "$DIR/questions.md")
assert_in "$QMD" "## Resolved"
assert_in "$QMD" "$Q1"
assert_in "$QMD" "$Q2"
# TCK-0131: the discussion travels as an append-only event log — one line
# per op (2 adds, approve, answer, 2 resolves), the questions.md source.
DLOG=$(cat "$DIR/discussion.jsonl")
[ "$(printf '%s\n' "$DLOG" | wc -l | tr -d ' ')" = "6" ] || die "expected 6 events: $DLOG"
assert_in "$DLOG" '"op":"question.resolve"'

# --- TCK-0134: a checkout of an older commit pauses auto-import ----------------------
# A separate project (the tree above stays golden). Skipped without git,
# except under CI (where a missing git fails the run).
if command -v git >/dev/null 2>&1; then
    G() {
        GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 \
            GIT_AUTHOR_NAME=e2e GIT_AUTHOR_EMAIL=e2e@example.invalid \
            GIT_COMMITTER_NAME=e2e GIT_COMMITTER_EMAIL=e2e@example.invalid \
            git "$@" >> "$LOG" 2>&1 || die "git $*"
    }
    # Git writes mtime = now; the check pass reads only files touched more
    # than 2 s after their generation. Instead of sleeping out that slack,
    # date every mirror file far ahead after git rewrote the tree (POSIX
    # `touch -t`; unchanged bytes are skipped by hash, so this only widens
    # the candidate set).
    forward_mtimes() {
        find docs/tasks -type f -exec touch -t 209901010000 {} + || die "touch mirror mtimes"
    }
    GPROJ="$WORK/gitproj"
    mkdir -p "$GPROJ"
    cd "$GPROJ" || die "cannot enter $GPROJ"
    step "git leg: a committed project"
    G init -q
    t 0 "$BIN" init G2E >/dev/null
    printf '/.ticket/\n' > .gitignore
    GA=$(t 0 "$BIN" task new "Edited later" | head -1)
    GB=$(t 0 "$BIN" task new "Bystander" | head -1)
    t 0 "$BIN" sync >/dev/null
    G add -A
    G commit -q -m seed
    G tag old
    printf '{"release": 2}' | t 0 "$BIN" task "$GA" update >/dev/null
    G add -A
    G commit -q -m edit
    step "git leg: checkout the earlier commit → the mutation pauses"
    G checkout -q old
    forward_mtimes
    out=$(printf '{"release": 5}' | t 2 "$BIN" task "$GB" update)
    assert_in "$out" "git HEAD moved since the last"
    assert_in "$out" "auto-import is paused"
    out=$(t 0 "$BIN" --json task "$GA")
    assert_in "$out" '"release":2'
    step "git leg: checkout back → clean"
    G checkout -q -
    forward_mtimes
    out=$(printf '{"release": 6}' | t 0 "$BIN" task "$GB" update)
    case "$out" in *"auto-import is paused"*) die "still paused: $out" ;; esac
    t 0 "$BIN" sync >/dev/null
    # TCK-0135: init registered the ticket.md merge driver; two branches
    # adding different `blocks` edges to one ticket merge without markers.
    step "git leg: the merge driver unions concurrent link additions"
    out=$(t 0 "$BIN" init G2E)
    assert_in "$out" "merge driver: present"
    GC=$(t 0 "$BIN" task new "Third" | head -1)
    t 0 "$BIN" sync >/dev/null
    G add -A
    G commit -q -m third
    GMD=$(ls -d docs/tasks/"$GA"-*)/ticket.md
    G checkout -q -b side
    awk -v id="$GB" '{ if ($0 == "blocks: []") print "blocks: [" id "]"; else print }' \
        "$GMD" > "$GMD.tmp" && mv "$GMD.tmp" "$GMD"
    G commit -q -a -m "side: $GA blocks $GB"
    G checkout -q -
    forward_mtimes
    t 0 "$BIN" task "$GA" link add blocks "$GC" >/dev/null
    G add -A
    G commit -q -m "main: $GA blocks $GC"
    G merge -q --no-edit side
    forward_mtimes
    out=$(cat "$GMD")
    case "$out" in *"<<<<<<<"*) die "markers after a driver merge: $out" ;; esac
    out=$(t 0 "$BIN" sync)
    assert_in "$out" "imported: 1"
    out=$(t 0 "$BIN" --json task "$GA" links)
    assert_in "$out" "\"id\":\"$GB\""
    assert_in "$out" "\"id\":\"$GC\""
    cd "$PROJ" || die "cannot re-enter $PROJ"
else
    [ -n "${CI:-}" ] && die "git leg needs git in CI"
    echo "git leg skipped: git not on PATH" | tee -a "$LOG"
fi

echo "E2E LOOP OK ($STEP steps)" | tee -a "$LOG"
