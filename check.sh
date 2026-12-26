#!/bin/sh
# Everything that must hold before a change is kept. The commit hook and CI both run this.
# `./check.sh --all` also plants bugs in the demo and checks that each is caught.
set -eu
cd "$(dirname "$0")"
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT

# Start a check in the background; its output is shown only if it fails.
start() {
  name=$1
  shift
  ( "$@" > "$logs/$name" 2>&1 && echo ok > "$logs/$name.ok" ) &
}
finish() {
  wait
  failed=0
  for name in "$@"; do
    if [ -f "$logs/$name.ok" ]; then
      echo "ok    $name"
    else
      failed=1
      echo "FAIL  $name"
      cat "$logs/$name"
    fi
  done
  [ "$failed" = 0 ]
}

start lint bun run lint
start types bun run typecheck
start web bun run build
finish lint types web

# The driver is compiled into the binary, so this comes after the web build.
start build cargo build --release --workspace --all-targets
finish build

start tests cargo test --release --workspace
start demo ./target/release/tunner run demo
finish tests demo
if [ "${1:-}" = "--all" ]; then
  start planted-bugs bun bench/mutate.ts
  finish planted-bugs
fi
