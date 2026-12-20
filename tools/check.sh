#!/bin/bash
# One-call verification: build + test + clippy + fmt of the files you touched.
#
#   tools/check.sh [changed-file.rs ...]
#
# Run it in the background like any cargo command (the harness's form — AGENTS.md,
# "Running cargo so progress stays visible") — one log to read instead of four.
#
# Files passed as arguments are rustfmt-ed (nightly rustfmt, per AGENTS.md).
# With no arguments fmt is skipped on purpose: never fmt files you did not
# change — the user's parallel WIP may sit unstaged in them.
set -u
cd "$(dirname "$0")/.."

failed=""

echo "== cargo build"
# A broken build fails test and clippy with the same errors — stop here rather
# than print them three times.
cargo build --message-format=short 2>&1 || { echo "check: FAILED (build)"; exit 1; }

echo "== cargo test"
cargo test -q --message-format=short 2>&1 || failed="$failed test"

echo "== cargo clippy"
cargo clippy --all-targets --message-format=short -- -D warnings 2>&1 || failed="$failed clippy"

# Every rebuild leaves a full set of orphaned incremental .o files in
# target/debug/deps (macOS unpacked debuginfo) — unpruned they reached 127 GB.
tools/prune-target-objects.sh

if [ "$#" -gt 0 ]; then
    echo "== rustfmt $*"
    # rustfmt directly, not `cargo fmt --`: the latter formats the whole
    # package no matter the file arguments and rewrites files nobody touched
    # (review 7: three stray reformats rode in on a one-file call). The
    # .rustfmt.toml carries edition = 2024, so let-chains parse as written.
    ~/.rustup/toolchains/nightly-aarch64-apple-darwin/bin/rustfmt "$@" \
        || failed="$failed fmt"
fi

if [ -n "$failed" ]; then
    echo "check: FAILED ($failed)"
    exit 1
fi
echo "check: OK"
