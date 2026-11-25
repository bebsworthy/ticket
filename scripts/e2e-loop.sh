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
# sync --keep-file → clean → assets → final tree vs golden. Then, in a
# second project: comments (close/reopen/drift), two-actor claims, board
# order + next + streams, search, delete/restore/purge. The git legs:
# checkout pause, merge-driver union, and two real clones of a bare origin
# (separate HOME/registry each) converging through push/pull + sync, the
# comments on a document included. Exit codes and the `changed:`/`imported:`/
# conflict markers are asserted at every step.
#
# Hermeticity (the CONVENTIONS twice-bitten rule): the env exports come
# BEFORE the first binary invocation — temp HOME, temp registry, temp
# models dir, no TICKET_* inheritance (project, actor, worktree), no
# XDG_CONFIG_HOME, no git identity or global/system git config (actors are
# set per call with `run_as`). The workdir is disposable.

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
# No background git maintenance (TCK-59dk): a detached repack must not run
# under a later clone. A config file, not `-c`: a push's receive-pack and
# the binary's own git read it too.
printf '[maintenance]\n\tauto = false\n[gc]\n\tauto = 0\n' > "$WORK/gitconfig"
export GIT_CONFIG_GLOBAL="$WORK/gitconfig"
export GIT_CONFIG_NOSYSTEM=1
unset TICKET_PROJECT TICKET_ACTOR TICKET_WORKTREE XDG_CONFIG_HOME || true
# Set but empty: no agent detection, so a run under an agent reads the same.
export TICKET_AGENT=
# A per-call actor (the claim races); never inherited from the caller.
run_as() {
    a=$1
    shift
    TICKET_ACTOR=$a "$@"
}

STEP=0
# `die` inside `$(t …)` only ends that subshell: it leaves a marker the
# next `step` (and the final line) turns into a failed run.
FAILED="$WORK/FAILED"
rm -f "$FAILED"
die() {
    : > "$FAILED"
    echo "FAIL [step $STEP]: $*" >&2
    echo "--- transcript tail ---" >&2
    tail -40 "$LOG" >&2 2>/dev/null || true
    [ -n "${SERVE_PID:-}" ] && kill "$SERVE_PID" 2>/dev/null
    exit 1
}
step() {
    [ -f "$FAILED" ] && exit 1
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
# TCK-0128, TCK-xm9z: a hash id — `E2E-` + 4+ letters of lowercase Crockford
# base32.
case "$ID" in
    E2E-*[!abcdefghjkmnpqrstvwxyz]*) die "id suffix is not letters of Crockford base32: $ID" ;;
    E2E-?*) ;;
    *) die "no hash id captured from task new: $ID" ;;
esac
SUFFIX=${ID#E2E-}
[ ${#SUFFIX} -ge 4 ] || die "id suffix shorter than 4 chars: $ID"

# --- 3. spec set (stdin payload) ----------------------------------------------------
step "spec set"
out=$(printf '# Plan\n\n1. Walk the loop.\n2. Prove the mirror.\n' | t 0 "$BIN" task "$ID" spec set)
assert_in "$out" "spec"
# TCK-ma7j: created in backlog; todo once it has a spec.
out=$(t 0 "$BIN" task "$ID" move todo)
assert_in "$out" "changed: status: backlog -> todo"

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
# Asset ids are random (TCK-5yyv): the id `asset add` printed.
asset_id() {
    printf '%s\n' "$1" | sed -n 's/^asset \(a-[0-9a-z]*\) ·.*/\1/p' | sed -n 1p
}
step "asset add + reference"
printf '\211PNG\r\n\032\nfake-png-bytes' > "$WORK/shot.png"
out=$(t 0 "$BIN" task "$ID" asset add "$WORK/shot.png" --caption "Loop test shot")
SHOT=$(asset_id "$out")
assert_in "$out" "asset $SHOT · shot.png · image · image/png"
assert_in "$out" "reference: ![Loop test shot](assets/shot.png)"
step "asset flows through show / list / search"
out=$(t 0 "$BIN" task "$ID")
assert_in "$out" "## Assets"
assert_in "$out" "- $SHOT · shot.png · image · image/png"
out=$(t 0 "$BIN" task "$ID" asset list)
assert_in "$out" "| $SHOT | shot.png | image | image/png |"
out=$(t 0 "$BIN" search "loop shot" --scope assets)
assert_in "$out" "$ID"
step "asset byte drift: the file wins, caption stays"
printf '\211PNG\r\n\032\nREPLACED' > "$DIR/assets/shot.png"
out=$(t 0 "$BIN" sync)
assert_in "$out" "imported:"
assert_in "$out" "assets/shot.png · bytes changed"
out=$(t 0 "$BIN" sync)
assert_in "$out" "conflicts: 0"
step "asset types: detected by name, a link reference for non-images"
printf '<!doctype html><p>mock' > "$WORK/mock.html"
out=$(t 0 "$BIN" task "$ID" asset add "$WORK/mock.html")
MOCK=$(asset_id "$out")
assert_in "$out" "asset $MOCK · mock.html · html · text/html ·"
assert_in "$out" "reference: [mock.html](assets/mock.html)"
out=$(t 0 "$BIN" task "$ID" asset remove $MOCK)
assert_in "$out" "asset $MOCK removed"
step "asset remove leaves no trace (and refuses a bogus id)"
t 1 "$BIN" task "$ID" asset remove a-009999 >/dev/null
out=$(t 0 "$BIN" task "$ID" asset remove $SHOT)
assert_in "$out" "asset $SHOT removed"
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
docs/tasks/$ID-Loop_Test/assets.jsonl
docs/tasks/$ID-Loop_Test/discussion.jsonl
docs/tasks/$ID-Loop_Test/history.log
docs/tasks/$ID-Loop_Test/questions.md
docs/tasks/$ID-Loop_Test/spec.md
docs/tasks/$ID-Loop_Test/ticket.md
docs/tasks/_templates/bug.md
docs/tasks/_templates/bug.spec.md
docs/tasks/_templates/feature.md
docs/tasks/_templates/feature.spec.md
docs/tasks/_templates/spike.md
docs/tasks/_templates/spike.spec.md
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

# --- TCK-ztck: comments, actors, board + streams, search, delete/purge -------------------
# A second project, so the golden tree above stays exactly as pinned.
LPROJ="$WORK/proj2"
mkdir -p "$LPROJ"
cd "$LPROJ" || die "cannot enter $LPROJ"
step "legs: a second project with three tickets"
t 0 "$BIN" init LEG --task-dir docs/tasks >/dev/null
LA=$(t 0 "$BIN" task new "Alpha zebrafish" | head -1)
LB=$(t 0 "$BIN" task new "Bravo" | head -1)
LC=$(t 0 "$BIN" task new "Charlie" | head -1)
for id in "$LA" "$LB" "$LC"; do
    case "$id" in LEG-*) ;; *) die "no id captured: $id" ;; esac
    printf 'Walk the legs.\n' | t 0 "$BIN" task "$id" spec set >/dev/null
    t 0 "$BIN" task "$id" move todo >/dev/null
done

step "comments: add → close → reopen"
out=$(printf 'Anchor words here.\n' | t 0 "$BIN" task "$LA" desc set)
assert_in "$out" "desc:"
out=$(printf 'Watch the octopus anchor.\n' \
    | t 0 "$BIN" task "$LA" comment add --target desc --from L1-C1 --to L1-C6)
CID=$(printf '%s\n' "$out" | head -1)
case "$CID" in c-[0-9a-z]*) ;; *) die "no comment id on line 1: $out" ;; esac
out=$(t 0 "$BIN" task "$LA" comment close "$CID")
assert_in "$out" "$CID closed"
out=$(t 0 "$BIN" task "$LA" comment reopen "$CID")
assert_in "$out" "$CID reopened"

step "comments: a desc edit that drops the anchor drifts the comment"
out=$(printf 'Totally different text.\n' | t 0 "$BIN" task "$LA" desc set)
assert_in "$out" "1 drifted"
out=$(t 0 "$BIN" task "$LA")
assert_in "$out" "(drifted · @"
out=$(t 0 "$BIN" task "$LA" comment list --json)
assert_in "$out" "\"id\":\"$CID\""
assert_in "$out" '"status":"open"'
assert_in "$out" '"drifted":true'

step "actors: alice claims, bob loses, no actor refuses, alice unclaims"
out=$(t 0 run_as alice "$BIN" task "$LA" claim)
assert_in "$out" "assignee: alice"
out=$(t 1 run_as bob "$BIN" task "$LA" claim)
assert_in "$out" "already claimed by alice"
out=$(t 1 "$BIN" task "$LA" claim)
assert_in "$out" "no actor identity"
out=$(t 0 run_as alice "$BIN" task "$LA" unclaim)
assert_in "$out" "assignee: alice -> (none)"
out=$(t 0 "$BIN" task "$LA" move todo)
assert_in "$out" "status: doing -> todo"

step "board: list, order, next"
out=$(t 0 "$BIN" list)
assert_in "$out" "| $LA |"
assert_in "$out" "| $LB |"
assert_in "$out" "| $LC |"
out=$(t 0 "$BIN" list --json)
ROWS=$(printf '%s' "$out" | grep -o '"id":"LEG-[0-9a-z]*"' | wc -l | tr -d ' ')
[ "$ROWS" = "3" ] || die "list --json rows: $ROWS, expected 3: $out"
out=$(printf '%s\n%s\n' "$LC" "$LA" | t 0 "$BIN" order todo set)
assert_in "$out" "| 1 | $LC |"
assert_in "$out" "| 2 | $LA |"
out=$(t 0 "$BIN" next)
assert_in "$(printf '%s\n' "$out" | head -1)" "# $LC ·"

step "streams: two streams, s2 after s1"
out=$(printf '## s1\n- %s\n- %s\n\n## s2 after s1\n- %s\n' "$LC" "$LA" "$LB" | t 0 "$BIN" stream set)
assert_in "$out" "stream set · 2 streams · 3 tickets"
out=$(t 0 "$BIN" stream ready)
assert_in "$out" "- s1 ·"
case "$out" in *"s2"*) die "s2 must wait on s1: $out" ;; esac
out=$(t 0 run_as alice "$BIN" stream claim s1)
assert_in "$out" "claimed by alice"
out=$(t 1 run_as bob "$BIN" stream claim s1)
assert_in "$out" "already claimed by alice"
out=$(t 0 run_as bob "$BIN" next --stream s1 --claim)
assert_in "$(printf '%s\n' "$out" | head -1)" "# $LC ·"
assert_in "$out" "assignee: bob"
out=$(t 0 "$BIN" next --stream s2)
assert_in "$out" "next: nothing — stream s2 waits on s1"

step "search: a title word, a comment-body word"
out=$(t 0 "$BIN" search zebrafish)
assert_in "$out" "1 match"
assert_in "$out" "| $LA |"
out=$(t 0 "$BIN" search octopus)
assert_in "$out" "| $LA |"
assert_in "$out" "comment:"

step "delete: tombstone, search hides it, restore is exact"
LD=$(t 0 "$BIN" task new "Doomed walrus" | head -1)
printf 'Doomed description.\n' | t 0 "$BIN" task "$LD" desc set >/dev/null
out=$(t 0 "$BIN" search walrus)
assert_in "$out" "1 match"
# The show view minus its minute-precision `modified` stamp (the restore
# may land in the next minute); the revision line stays compared.
show_stable() { t 0 "$BIN" task "$1" | awk '{ sub(/ · modified [^·]*/, ""); print }'; }
BEFORE=$(show_stable "$LD")
out=$(t 0 "$BIN" task "$LD" delete)
assert_in "$out" "deleted $LD · Doomed walrus"
assert_in "$out" "changed: deleted: (none) ->"
LDDIR=$(ls -d docs/tasks/"$LD"-*) || die "no mirror dir for $LD"
assert_in "$(cat "$LDDIR/ticket.md")" "deleted:"
out=$(t 0 "$BIN" search walrus)
assert_in "$out" "0 matches"
out=$(t 0 "$BIN" task "$LD" restore)
assert_in "$out" "-> (none)"
AFTER=$(show_stable "$LD")
[ "$BEFORE" = "$AFTER" ] || die "restore is not exact:
before:
$BEFORE
after:
$AFTER"

step "purge: the directory goes, _purged.log records it, sync is clean"
out=$(t 0 "$BIN" task "$LD" delete --purge --yes-purge)
assert_in "$out" "purged $LD"
[ -e "$LDDIR" ] && die "purged dir still present: $LDDIR"
assert_in "$(cat docs/tasks/_purged.log)" "purge $LD"
out=$(t 0 "$BIN" sync)
assert_in "$out" "conflicts: 0"
cd "$PROJ" || die "cannot re-enter $PROJ"

# --- TCK-0134: a checkout of an older commit pauses auto-import ----------------------
# A separate project (the tree above stays golden). Skipped without git,
# except under CI (where a missing git fails the run).
if command -v git >/dev/null 2>&1; then
    G() {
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
    # TCK-ztck: two real clones of one bare origin, each with its own
    # HOME + registry (separate machines), working concurrently on one
    # ticket's discussion; the union merge of discussion.jsonl and an
    # explicit `sync` after every pull converge both databases.
    step "two clones: A seeds and pushes to a bare origin"
    G -c init.defaultBranch=main init -q --bare "$WORK/origin.git"
    CA="$WORK/clone-a"
    CB="$WORK/clone-b"
    mkdir -p "$CA" "$WORK/home-a" "$WORK/home-b"
    TA() {
        HOME="$WORK/home-a" TICKET_REGISTRY="$WORK/home-a/projects.toml" \
            TICKET_EMBED_MODELS_DIR="$WORK/home-a/models" "$BIN" "$@"
    }
    TB() {
        HOME="$WORK/home-b" TICKET_REGISTRY="$WORK/home-b/projects.toml" \
            TICKET_EMBED_MODELS_DIR="$WORK/home-b/models" "$BIN" "$@"
    }
    cd "$CA" || die "cannot enter $CA"
    G -c init.defaultBranch=main init -q
    G remote add origin "$WORK/origin.git"
    t 0 TA init CLN >/dev/null
    printf '/.ticket/\n' > .gitignore
    CX=$(t 0 TA task new "Shared one" | head -1)
    CY=$(t 0 TA task new "Shared two" | head -1)
    printf 'Shared description.\n' | t 0 TA task "$CX" desc set >/dev/null
    out=$(printf '{"question":"Ship it?"}\n' | t 0 TA task "$CX" question add)
    CQ=$(printf '%s\n' "$out" | grep -o 'q-[0-9a-z]\{7,\}' | head -1)
    [ -n "$CQ" ] || die "no question id: $out"
    # TCK-5yyv: an asset removed before the clone must not shift the ids.
    printf 'first\n' > "$WORK/first.txt"
    out=$(t 0 TA task "$CX" asset add "$WORK/first.txt")
    t 0 TA task "$CX" asset remove "$(asset_id "$out")" >/dev/null
    printf 'shared\n' > "$WORK/shared.txt"
    out=$(t 0 run_as ann TA task "$CX" asset add "$WORK/shared.txt" --caption "Agreed in A")
    CAS=$(asset_id "$out")
    [ -n "$CAS" ] || die "no asset id: $out"
    out=$(t 0 TA sync)
    assert_in "$out" "conflicts: 0"
    G add -A
    G commit -q -m seed
    G push -q origin HEAD:main
    step "two clones: B clones, inits, adopts both tickets"
    G clone -q "$WORK/origin.git" "$CB"
    cd "$CB" || die "cannot enter $CB"
    out=$(t 0 TB init CLN)
    assert_in "$out" "merge driver: registered"
    out=$(t 0 TB sync)
    assert_in "$out" "adopted:"
    assert_in "$out" "$CX-"
    assert_in "$out" "$CY-"
    assert_in "$out" "conflicts: 0"
    step "two clones: asset ids and captions arrive with the clone"
    out=$(t 0 TB task "$CX" asset list)
    assert_in "$out" "| $CAS | shared.txt | text | text/plain | 7 B | Agreed in A |"
    BAS=$(t 0 TB --json task "$CX" asset list)
    cd "$CA" || die "cannot enter $CA"
    AAS=$(t 0 TA --json task "$CX" asset list)
    [ "$AAS" = "$BAS" ] || die "asset lists differ:
A: $AAS
B: $BAS"
    grep -q '"op":"asset.add","id":"'"$CAS"'","by":"ann"' \
        "$CB/docs/tasks/$CX-Shared_one/assets.jsonl" \
        || die "the add does not name its actor"
    step "two clones: A comments and rewords the question while bob answers in B"
    cd "$CA" || die "cannot enter $CA"
    printf 'Comment from clone A.\n' \
        | t 0 TA task "$CX" comment add --target desc --from L1-C1 --to L1-C7 >/dev/null
    # TCK-sydn: the edit travels as a question.edit event.
    out=$(printf '{"question":"Ship it today?","context":"The window closes at five."}\n' \
        | t 0 TA task "$CX" question edit "$CQ")
    assert_in "$out" "· edited "
    G add -A
    G commit -q -m "a: comment"
    cd "$CB" || die "cannot enter $CB"
    out=$(t 0 run_as bob TB task "$CX" question answer "$CQ" --text "Yes, from B")
    assert_in "$out" "by bob"
    G add -A
    G commit -q -m "b: answer"
    # TCK-5yyv: both clones add an asset to the same ticket.
    printf 'from b\n' > "$WORK/from-b.txt"
    t 0 run_as bob TB task "$CX" asset add "$WORK/from-b.txt" --caption "From B" >/dev/null
    G add -A
    G commit -q -m "b: asset"
    cd "$CA" || die "cannot enter $CA"
    printf 'from a\n' > "$WORK/from-a.txt"
    t 0 run_as ann TA task "$CX" asset add "$WORK/from-a.txt" >/dev/null
    t 0 TA task "$CX" asset remove "$CAS" >/dev/null
    G add -A
    G commit -q -m "a: assets"
    step "two clones: A pushes, B pulls (union) + pushes, A pulls"
    cd "$CA" || die "cannot enter $CA"
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TB sync)
    assert_in "$out" "imported:"
    assert_in "$out" "conflicts: 0"
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TA sync)
    assert_in "$out" "imported:"
    assert_in "$out" "conflicts: 0"
    step "two clones: converged discussion, no markers"
    grep -r '<<<<<<<' "$CA/docs" "$CB/docs" >> "$LOG" 2>&1 && die "conflict markers in a clone"
    cd "$CA" || die "cannot enter $CA"
    AAS=$(t 0 TA --json task "$CX" asset list)
    ACOM=$(t 0 TA --json task "$CX" comment list)
    AQ=$(t 0 TA --json task "$CX" question list --status answered)
    cd "$CB" || die "cannot enter $CB"
    BAS=$(t 0 TB --json task "$CX" asset list)
    [ "$AAS" = "$BAS" ] || die "merged asset lists differ:
A: $AAS
B: $BAS"
    assert_in "$AAS" '"caption":"From B"'
    assert_in "$AAS" '"filename":"from-a.txt"'
    case "$AAS" in *"$CAS"*) die "A's removal did not travel: $AAS" ;; esac
    [ -f "$CB/docs/tasks/$CX-Shared_one/assets/shared.txt" ] && die "the removed file is back in B"
    BCOM=$(t 0 TB --json task "$CX" comment list)
    BQ=$(t 0 TB --json task "$CX" question list --status answered)
    assert_in "$ACOM" "Comment from clone A."
    assert_in "$AQ" "\"id\":\"$CQ\""
    assert_in "$AQ" "Yes, from B"
    assert_in "$AQ" "Ship it today?"
    assert_in "$AQ" '"edited":"'
    [ "$ACOM" = "$BCOM" ] || die "comment lists differ:
A: $ACOM
B: $BCOM"
    [ "$AQ" = "$BQ" ] || die "question lists differ:
A: $AQ
B: $BQ"
    # TCK-33rh: A replaces and renames its asset while B captions it.
    step "two clones: a replace and a rename travel"
    cd "$CA" || die "cannot enter $CA"
    out=$(t 0 TA task "$CX" asset list)
    AID=$(printf '%s\n' "$out" | sed -n 's/^| \(a-[0-9a-z]*\) | from-a.txt .*/\1/p')
    [ -n "$AID" ] || die "no id for from-a.txt: $out"
    printf 'from a, second\n' > "$WORK/from-a-2.txt"
    out=$(t 0 run_as ann TA task "$CX" asset replace "$AID" "$WORK/from-a-2.txt")
    assert_in "$out" " · v2"
    assert_in "$out" "→ .ticket/lost+found/$CX-from-a.txt-"
    out=$(t 0 run_as ann TA task "$CX" asset update "$AID" --name final.txt)
    assert_in "$out" "renamed: from-a.txt → final.txt"
    G add -A
    G commit -q -m "a: replace and rename"
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    t 0 run_as bob TB task "$CX" asset update "$AID" --caption "Caption from B" >/dev/null
    G add -A
    G commit -q -m "b: caption"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TB sync)
    assert_in "$out" "conflicts: 0"
    BAS=$(t 0 TB --json task "$CX" asset list)
    BVER=$(t 0 TB --json task "$CX" asset versions "$AID")
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TA sync)
    assert_in "$out" "conflicts: 0"
    AAS=$(t 0 TA --json task "$CX" asset list)
    AVER=$(t 0 TA --json task "$CX" asset versions "$AID")
    [ "$AAS" = "$BAS" ] || die "edited asset lists differ:
A: $AAS
B: $BAS"
    [ "$AVER" = "$BVER" ] || die "version lists differ:
A: $AVER
B: $BVER"
    assert_in "$BAS" '"filename":"final.txt"'
    assert_in "$BAS" '"former_names":["from-a.txt"]'
    assert_in "$BAS" '"caption":"Caption from B"'
    assert_in "$BVER" '"n":2,'
    assert_in "$BVER" '"by":"ann"'
    BDIR="$CB/docs/tasks/$CX-Shared_one/assets"
    [ "$(cat "$BDIR/final.txt")" = "from a, second" ] || die "the new bytes did not travel"
    [ -f "$BDIR/from-a.txt" ] && die "the old name is still in B"
    # TCK-6cbv: bob withdraws his answer and asks for more context in B;
    # A's `next` names the request, A answers it by editing, B sees the
    # flag cleared.
    step "two clones: bob asks for context in B, A answers by editing"
    cd "$CB" || die "cannot enter $CB"
    out=$(t 0 run_as bob TB task "$CX" question unanswer "$CQ")
    assert_in "$out" "## $CQ · open"
    out=$(t 0 run_as bob TB task "$CX" question clarify "$CQ" --note "Which window?")
    assert_in "$out" "> **Clarify** ("
    assert_in "$out" "by bob): Which window?"
    G add -A
    G commit -q -m "b: clarify"
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TA sync)
    assert_in "$out" "conflicts: 0"
    out=$(t 0 TA next)
    assert_in "$out" "clarify requested: $CX $CQ"
    out=$(printf '{"question":"Ship it before the five o'"'"'clock window?","context":"The release window closes at 17:00 CET."}\n' \
        | t 0 TA task "$CX" question edit "$CQ")
    case "$out" in *"Clarify"*) die "the edit left the clarify flag: $out" ;; esac
    G add -A
    G commit -q -m "a: answer the clarify request"
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    G pull -q --no-rebase origin main
    forward_mtimes
    t 0 TB sync >/dev/null
    out=$(t 0 TB --json task "$CX" question list)
    assert_in "$out" '"clarify":null'
    assert_in "$out" "five o'clock window"
    grep -q '"op":"question.clarify"' "$CB/docs/tasks/$CX-Shared_one/discussion.jsonl" \
        || die "the clarify request left the log"
    step "two clones: a ticket born in B reaches A"
    CZ=$(t 0 TB task new "Born in B" | head -1)
    t 0 TB sync >/dev/null
    G add -A
    G commit -q -m "b: new ticket"
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TA sync)
    assert_in "$out" "adopted:"
    assert_in "$out" "$CZ-"
    out=$(t 0 TA task "$CZ")
    assert_in "$out" "# $CZ · Born in B"
    # TCK-z7vr: the report file appears with the first report and imports
    # in the other clone.
    step "two clones: a report written in A is read in B"
    ls "$CB"/docs/tasks/*/report.md >/dev/null 2>&1 && die "a report.md nobody wrote"
    printf '## Result\nShipped from A.\n' | t 0 TA task "$CX" report set >/dev/null
    G add -A
    G commit -q -m "a: report"
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TB sync)
    assert_in "$out" "conflicts: 0"
    out=$(t 0 TB task "$CX" report)
    assert_in "$out" "Shipped from A."
    out=$(G status --porcelain)
    [ -z "$out" ] || die "the import changed files: $out"
    # TCK-5mw7: a comment on the report travels, as the log's one v3 line.
    step "two clones: a comment on the report in B is read in A"
    printf 'How was it checked?\n' \
        | t 0 TB task "$CX" comment add --target report --from L2-C1 --to L2-C8 >/dev/null
    grep '"target":"report"' "$CB/docs/tasks/$CX-"*/discussion.jsonl | grep -q '^{"v":3,' \
        || die "the report comment is not a v3 line"
    grep '"target":"desc"' "$CB/docs/tasks/$CX-"*/discussion.jsonl | grep -q '^{"v":2,' \
        || die "a comment on the description is not a v2 line"
    G add -A
    G commit -q -m "b: report comment"
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    G pull -q --no-rebase origin main
    forward_mtimes
    out=$(t 0 TA sync)
    assert_in "$out" "conflicts: 0"
    ACOM=$(t 0 TA --json task "$CX" comment list --target report)
    assert_in "$ACOM" "How was it checked?"
    assert_in "$ACOM" '"target":"report"'
    assert_in "$ACOM" '"src_text":"Shipped"'
    assert_in "$ACOM" '"drifted":false'
    # TCK-2gjd: comments on a document. There is no `add` on the command
    # line, so the lines are written by hand. Each clone closes one, and the
    # union merge keeps both sides' lines.
    step "two clones: comments on a document, one closed in each"
    printf 'Plan A\n\nShip it.\n' > notes.md
    mkdir -p docs/tasks/_docs
    cat > docs/tasks/_docs/comments.jsonl <<'EOF'
{"v":1,"eid":"71b8172b755b65cb","at":"2026-01-02T03:04:05Z","n":0,"op":"comment.add","id":"c-7k2m9xq","by":"ann","path":"notes.md","from":"L1-C1","to":"L1-C7","src":"Plan A","text":"Which plan?"}
{"v":1,"eid":"76ff42c2bdda93af","at":"2026-01-02T03:04:05Z","n":1,"op":"comment.add","id":"c-3t8w5ab","by":"ann","path":"notes.md","from":"L3-C1","to":"L3-C9","src":"Ship it.","text":"When?"}
EOF
    out=$(t 0 TA doc comment list)
    assert_in "$out" "### c-7k2m9xq · L1-C1 → L1-C7 · open"
    G add -A
    G commit -q -m "a: a document and two comments"
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    G pull -q --no-rebase origin main
    t 0 run_as bob TB doc comment close c-3t8w5ab --note "Said when" >/dev/null
    printf 'A new first line.\n\nPlan A\n\nShip it on Friday.\n' > notes.md
    G add -A
    G commit -q -m "b: close a comment"
    G push -q origin HEAD:main
    cd "$CA" || die "cannot enter $CA"
    t 0 run_as ann TA doc comment close c-7k2m9xq >/dev/null
    out=$(t 1 TA doc comment close c-7k2m9xq)
    assert_in "$out" "c-7k2m9xq"
    t 0 run_as ann TA doc comment reopen c-7k2m9xq >/dev/null
    G add -A
    G commit -q -m "a: close a comment and reopen it"
    G pull -q --no-rebase origin main
    out=$(t 0 TA sync)
    assert_in "$out" "conflicts: 0"
    ADOC=$(t 0 TA --json doc comment list --status all)
    out=$(t 0 TA doc comment list)
    assert_in "$out" "### c-7k2m9xq · L3-C1 → L3-C7 · open"
    case "$out" in *"c-3t8w5ab"*) die "the comment B closed is open in A: $out" ;; esac
    G push -q origin HEAD:main
    cd "$CB" || die "cannot enter $CB"
    G pull -q --no-rebase origin main
    out=$(t 0 TB sync)
    assert_in "$out" "conflicts: 0"
    BDOC=$(t 0 TB --json doc comment list --status all)
    [ "$ADOC" = "$BDOC" ] || die "document comment lists differ:
A: $ADOC
B: $BDOC"
    assert_in "$BDOC" '"note":"Said when"'
    assert_in "$BDOC" '"closed_by":"bob"'
    cd "$PROJ" || die "cannot re-enter $PROJ"
else
    [ -n "${CI:-}" ] && die "git leg needs git in CI"
    echo "git leg skipped: git not on PATH" | tee -a "$LOG"
fi

[ -f "$FAILED" ] && exit 1
echo "E2E LOOP OK ($STEP steps)" | tee -a "$LOG"
