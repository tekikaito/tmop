#!/usr/bin/env bash
# Fails when tests leave a file or folder behind in the system temp folder (#356), and prints
# what was left. Tests that need a folder there use `tmop::testenv::TempDir`, which removes it.
#
#   scripts/check-temp-leftovers.sh           run the library tests and the non-Docker integration
#                                             tests with the temp folder pointed at a new, empty one
#   scripts/check-temp-leftovers.sh FOLDER    only check FOLDER: CI, after its test step ran with
#                                             TMPDIR (TMP and TEMP on Windows) pointing there
#
# Without FOLDER the script builds the tests first, with the usual temp folder, so that nothing
# the compiler or linker writes is counted. It needs a bash (Git Bash on Windows).
set -uo pipefail

# Names that may stay, because a test cannot remove them (for example a file the operating system
# makes on its own). One `case` pattern per line, each with a comment that says why.
allowed() {
  case "$1" in
    *) return 1 ;;
  esac
}

# Prints what is left in folder $1; fails when there is something.
check() {
  if [ ! -d "$1" ]; then
    echo "No such folder: $1 (the tests did not run with their temp folder there)"
    return 2
  fi
  local left=0 name
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    allowed "$name" && continue
    echo "left in the temp folder: $name"
    left=$((left + 1))
  done <<< "$(ls -A "$1")"
  if [ "$left" -gt 0 ]; then
    echo "$left item(s) left behind. A test that needs a folder or file under the temp folder uses tmop::testenv::TempDir (CONTRIBUTING.md)."
    return 1
  fi
  echo "Temp folder ok: the tests left nothing behind."
}

if [ $# -gt 0 ]; then
  check "$1"
  exit
fi

cd "$(dirname "$0")/.." || exit 2
targets=(--lib)
for f in tests/*.rs; do
  name=$(basename "$f" .rs)
  case "$name" in
    docker_*) ;; # these create containers; CI's test step covers them
    *) targets+=(--test "$name") ;;
  esac
done
cargo test --locked "${targets[@]}" --no-run || exit 2

dir=$(mktemp -d) || exit 2
trap 'rm -rf "$dir"' EXIT
native=$dir
if command -v cygpath >/dev/null 2>&1; then
  native=$(cygpath -w "$dir")
fi
TMPDIR=$native TMP=$native TEMP=$native cargo test --locked "${targets[@]}"
status=$?
check "$dir" || exit 1
exit "$status"
