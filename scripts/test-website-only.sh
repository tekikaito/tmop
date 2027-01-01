#!/usr/bin/env bash
# Checks scripts/website-only.sh on made-up lists of files.
set -euo pipefail
cd "$(dirname "$0")"

check() { # <expected> <what> <file>...
  local want=$1 what=$2 got
  shift 2
  got=$(printf '%s\n' "$@" | ./website-only.sh)
  [ "$got" = "$want" ] || { echo "FAIL: $what: expected $want, got $got" >&2; exit 1; }
  echo "ok:   $what"
}

check false "pages and pictures" docs/index.html docs/screenshots/summary.png
check false "the roadmap and what writes it" docs/roadmap.html scripts/build-roadmap.mjs scripts/releases.json
check true "another script" docs/roadmap.html scripts/check-temp-leftovers.sh
check true "a page and the program" docs/index.html src/main.rs
check true "the program and a page" src/main.rs docs/index.html
check true "the install script for Linux and macOS" docs/index.html docs/install.sh
check true "the install script for Windows" docs/install.ps1
check true "the README, which the tests read" README.md
check true "a folder whose name only begins like docs" docs-old/index.html
check true "a docs folder somewhere else" src/docs/index.html
check true "no files"
