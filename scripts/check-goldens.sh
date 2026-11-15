#!/bin/sh
# Golden-contract governance (TCK-0009, SPEC §6 "format is a contract"):
# a change that touches any golden file under crates/ticket/tests/golden/
# — subdirectories included: golden/mirror/ pins the markdown mirror's file
# bytes (TCK-5akk, SPEC §5.2) — must co-occur with an MD_FMT_VERSION change
# in crates/ticket/src/render/mod.rs on the same diff. Runs from CI (the
# gate job) and `just check-goldens`.
#
# New and changed goldens count alike: an added file is a change. The pair
# check accepts any added or removed line mentioning MD_FMT_VERSION, so an
# additive pin that keeps the value pairs with a doc-comment paragraph on
# the constant (the established marker form) instead of a bump.
#
# Diff base: origin/main when it exists (CI / PRs — compares the checked-out
# merge result against main), else HEAD (the local pre-commit state: covers
# staged + unstaged working-tree changes). Both the committed-since-base
# diff and the working-tree diff are considered, plus untracked (brand-new,
# not yet `git add`ed) golden files, so a fresh pin fails locally before it
# is staged rather than only in CI.
set -eu

GOLDEN_DIR="crates/ticket/tests/golden"
VERSION_FILE="crates/ticket/src/render/mod.rs"

if ! command -v git >/dev/null 2>&1; then
    echo "check-goldens: git not found — skipping (not a repository context)"
    exit 0
fi

if git rev-parse --verify -q origin/main >/dev/null 2>&1; then
    BASE=origin/main
else
    BASE=HEAD
fi

changed_goldens=$(
    {
        git diff --name-only "$BASE" -- "$GOLDEN_DIR"
        git diff --name-only HEAD -- "$GOLDEN_DIR"
        git ls-files --others --exclude-standard -- "$GOLDEN_DIR"
    } | sort -u
)

if [ -z "$changed_goldens" ]; then
    echo "check-goldens: no golden-file changes"
    exit 0
fi

# The pair rule: the same diff must also touch the MD_FMT_VERSION line.
version_changed=$(
    {
        git diff "$BASE" -- "$VERSION_FILE"
        git diff HEAD -- "$VERSION_FILE"
    } | grep -c '^[+-].*MD_FMT_VERSION' || true
)

if [ "$version_changed" -eq 0 ]; then
    echo "check-goldens: FAIL — golden files changed without an MD_FMT_VERSION bump:"
    echo "$changed_goldens" | sed 's/^/  /'
    echo "The markdown output is a versioned contract (SPEC §6): bump MD_FMT_VERSION"
    echo "in $VERSION_FILE in the same change (or, for an additive pin that keeps"
    echo "the value, add a marker paragraph to its doc comment), and re-pin via"
    echo "BLESS=1 cargo test --test render_golden (golden/mirror/: --test mirror)."
    exit 1
fi

echo "check-goldens: OK — golden changes co-occur with an MD_FMT_VERSION change"
