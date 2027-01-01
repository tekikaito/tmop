#!/usr/bin/env bash
# Reads the changed files of a pull request, one path per line, and prints `false` when all of them
# belong to the website (docs/ without the install scripts, and what writes its roadmap), else `true`: TMOP has to be built and
# tested. No files at all is `true` as well. Used by the `changes` job in .github/workflows/ci.yml.
set -euo pipefail

seen=
while IFS= read -r file || [ -n "$file" ]; do
  [ -n "$file" ] || continue
  seen=1
  case "$file" in
    docs/install.*) echo true; exit 0 ;;
    docs/* | scripts/build-roadmap.mjs | scripts/releases.json) ;;
    *) echo true; exit 0 ;;
  esac
done
if [ -n "$seen" ]; then echo false; else echo true; fi
