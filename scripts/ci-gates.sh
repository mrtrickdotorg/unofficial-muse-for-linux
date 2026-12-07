#!/usr/bin/env bash
# The Rust workflow's gates, in its own order, runnable before a push.
#
# CI runs these steps on every push; a slice that is green on a narrower local
# target (say `cargo test -p muse --bin muse`) can still be red in CI, because
# the workflow also runs the workspace suite, the environment guard, the
# display-driven `#[ignore]` checks under xvfb, the workspace lint and the
# shell-window build. This script exists so the same sequence is one command.
#
#   scripts/ci-gates.sh          # every step
#   scripts/ci-gates.sh --fast   # skip the workspace suite (long); keeps the rest
#
# Needs the dev toolchain (GTK 4 + libadwaita + WebKitGTK development packages,
# xauth/xvfb, python3-venv). On this host that is the `ubuntu-dev-box` distrobox:
#
#   distrobox enter ubuntu-dev-box -- bash -lc \
#     'cd /var/home/mrtrick/git/unofficial-muse-for-linux && scripts/ci-gates.sh'
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

fast=0
if [[ "${1:-}" == "--fast" ]]; then
    fast=1
fi

step() {
    printf '\n== %s\n' "$1"
}

step "Check formatting"
cargo fmt --all -- --check

step "Build the workspace"
cargo build --workspace --locked

if [[ "$fast" -eq 0 ]]; then
    # Persistence tests reject /tmp (its ancestors are world-writable) and the
    # local-host tests need TMPDIR at all, exactly as the workflow says.
    step "Run the workspace tests"
    TMPDIR="${TMPDIR:-$HOME/.cache/muse-ci-tmp}" \
        cargo test --workspace --locked
fi

step "Run the environment mutation guard"
cargo test -p muse --locked --test env_guard

step "Run the native GUI checks (ignored tests, under xvfb)"
# The step that caught nine failing pushes in one morning: it drives the real
# widget tree, and the plain bin target never runs these.
if command -v xvfb-run >/dev/null 2>&1; then
    TMPDIR="${TMPDIR:-$HOME/.cache/muse-ci-tmp}" \
        xvfb-run -a cargo test -p muse --locked -- --ignored --test-threads=1
else
    printf '   skipped: xvfb-run is not on PATH (run this in the dev container)\n' >&2
    exit 1
fi

step "Lint the workspace"
cargo clippy --workspace --all-targets --locked -- -D warnings

step "Build the shell window"
cargo build --manifest-path apps/muse-window/Cargo.toml --locked

printf '\nAll gates passed.\n'
