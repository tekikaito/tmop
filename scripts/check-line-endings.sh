#!/usr/bin/env bash
# Fails when a tracked text file is stored with CRLF line endings (#311). Looks at the index
# content (git ls-files --eol, column i/), skips files marked binary or -text, prints one line
# per file and one sentence on how to fix it. Reads the whole list first, so no pipe is closed
# early under pipefail (#293).
set -uo pipefail
bad=$(git ls-files --eol | awk '$1 == "i/crlf" || $1 == "i/mixed" { sub(/^[^\t]*\t/, ""); print }') || exit 2
if [ -z "$bad" ]; then
  echo "Line endings ok: all tracked text files are stored with LF."
  exit 0
fi
while IFS= read -r f; do
  attr=$(git check-attr text -- "$f")
  case "$attr" in *": text: unset"*) continue ;; esac
  echo "CRLF line endings in the index: $f"
  found=1
done <<< "$bad"
if [ -z "${found:-}" ]; then
  echo "Line endings ok: all tracked text files are stored with LF."
  exit 0
fi
echo "Fix: convert these files to LF (for example with dos2unix) and commit them again; text files in this repository are stored with LF."
exit 1
