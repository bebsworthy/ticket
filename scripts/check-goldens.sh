#!/bin/sh
# Golden-contract governance (TCK-0009, SPEC §6 "format is a contract"):
# a change that touches any golden file under crates/ticket/tests/golden/
# must co-occur with an MD_FMT_VERSION change in
# crates/ticket/src/render/mod.rs on the same diff. Runs from CI (the gate
# job) and `just check-goldens`.
#
# Diff base: origin/main when it exists (CI / PRs — compares the checked-out
# merge result against main), else HEAD (the local pre-commit state: covers
# staged + unstaged working-tree changes). Both the committed-since-base
# diff and the working-tree diff are considered; untracked (brand-new)
# golden files only appear once added to the index or a commit.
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
    echo "in $VERSION_FILE in the same change (and re-pin via"
    echo "BLESS=1 cargo test --test render_golden)."
    exit 1
fi

echo "check-goldens: OK — golden changes co-occur with an MD_FMT_VERSION change"
