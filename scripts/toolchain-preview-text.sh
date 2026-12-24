#!/usr/bin/env bash
# Decides and composes the text for the beta-toolchain preview run
# (.github/workflows/toolchain-preview.yml, #300).
#
#   scripts/toolchain-preview-text.sh status REPORTS_DIR   prints "failed" or "passed"
#   scripts/toolchain-preview-text.sh text   REPORTS_DIR   prints the issue body or comment
#   scripts/toolchain-preview-text.sh pass   REPORTS_DIR   prints the "passes again" comment
#
# REPORTS_DIR holds one folder per platform (as actions/download-artifact leaves them), each with
# platform.txt, version.txt (rustc --version), status.txt ("clippy=N build=N"), clippy.txt (the
# output of cargo clippy) and build.txt (the output of cargo test --no-run). When only one
# artifact matched, the files lie directly in REPORTS_DIR. A platform from $PLATFORMS (default
# "Linux Windows macOS") without a report counts as failed.
#
# Findings are read from the human output of rustc: the lint name (none is printed when the output has none), file:line and the first line of
# the message. They are de-duplicated, and platforms with the very same findings are named
# together. The text stays under $ISSUE_MAX_BYTES (default 60000; GitHub allows 65536 characters).
# Environment (all optional): GITHUB_RUN_ID, GITHUB_SERVER_URL, GITHUB_REPOSITORY.
#
# No reader that stops early is used on a pipe: under pipefail that is a broken pipe (#293).
set -uo pipefail

mode=${1:?usage: toolchain-preview-text.sh status|text|pass REPORTS_DIR}
dir=${2:?usage: toolchain-preview-text.sh status|text|pass REPORTS_DIR}
max=${ISSUE_MAX_BYTES:-60000}
max_findings=${MAX_FINDINGS:-150}
platforms=${PLATFORMS:-Linux Windows macOS}
run_url="${GITHUB_SERVER_URL:-https://github.com}/${GITHUB_REPOSITORY:-tekikaito/tmop}/actions/runs/${GITHUB_RUN_ID:-0}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Platform report folders by platform name.
for f in "$dir"/*/platform.txt "$dir"/platform.txt; do
  [ -f "$f" ] || continue
  name=$(tr -d '\r\n' < "$f")
  [ -n "$name" ] && printf '%s\n' "$(dirname "$f")" > "$work/dir.$name"
done

# findings FILE: "lint<TAB>file:line<TAB>message" for every error or warning block. The lint is
# "-" when the output names none. Backslashes in the path become "/" (Windows reports src\ui\x.rs).
findings() {
  sed 's/\x1b\[[0-9;]*m//g; s/\r$//' "$1" | awk '
    function flush() {
      if (msg != "") {
        if (lint == "") lint = code != "" ? code : "-"
        if (loc == "") loc = "(no location)"
        if (length(msg) > 200) msg = substr(msg, 1, 197) "..."
        print lint "\t" loc "\t" msg
      }
      msg = ""; lint = ""; loc = ""; code = ""
    }
    /^(error|warning)(\[E[0-9]+\])?: / {
      flush()
      line = $0
      if (line ~ /^error: (could not compile|aborting due to)/ || line ~ /^warning: build failed/ || line ~ /^warning: `[^`]*` \(.*\) generated/ ) { msg = ""; next }
      if (match(line, /\[E[0-9]+\]/)) code = substr(line, RSTART + 1, RLENGTH - 2)
      sub(/^(error|warning)(\[E[0-9]+\])?: /, "", line)
      msg = line
      next
    }
    msg != "" && loc == "" && /^ *--> / { l = $0; sub(/^ *--> /, "", l); n = split(l, p, ":"); loc = (n >= 3) ? p[1] ":" p[2] : l; gsub(/\\/, "/", loc); next }
    # The lint name, first one found wins: the Clippy link (index.html#name), the first "-D name"
    # of "`-D name` implied by `-D warnings`" (never "warnings" itself) or "#[warn(name)]" /
    # "#[deny(name)]" of a rustc lint. Dashes become underscores.
    msg != "" && lint == "" && /clippy.*index\.html#[a-z_0-9]+/ { l = $0; sub(/.*index\.html#/, "", l); sub(/[^a-z_0-9].*/, "", l); lint = "clippy::" l; next }
    msg != "" && lint == "" && /`-D [a-z_:0-9-]+` implied by/ { l = $0; sub(/^[^`]*`-D /, "", l); sub(/`.*/, "", l); if (l != "warnings") { gsub(/-/, "_", l); lint = l }; next }
    msg != "" && lint == "" && /`#\[(warn|deny|forbid)\([a-z_:0-9]+\)\]`/ { l = $0; sub(/^[^`]*`#\[[a-z]+\(/, "", l); sub(/\).*/, "", l); lint = l; next }
    END { flush() }
  '
}

failed_list=""
version_list=""
for p in $platforms; do
  : > "$work/f.$p"
  d=""
  [ -f "$work/dir.$p" ] && d=$(cat "$work/dir.$p")
  if [ -z "$d" ] || [ ! -f "$d/status.txt" ]; then
    echo "missing" > "$work/state.$p"
    failed_list+="$p "
    continue
  fi
  st=$(cat "$d/status.txt")
  if [ "$st" = "clippy=0 build=0" ]; then echo ok > "$work/state.$p"; else echo failed > "$work/state.$p"; failed_list+="$p "; fi
  if [ -f "$d/version.txt" ]; then
    v=$(tr -d '\r' < "$d/version.txt")
    case " ${version_list} " in *"|$v|"*) ;; *) version_list+="|$v|" ;; esac
  fi
  : > "$work/raw.$p"
  [ -f "$d/clippy.txt" ] && findings "$d/clippy.txt" >> "$work/raw.$p"
  [ -f "$d/build.txt" ] && findings "$d/build.txt" >> "$work/raw.$p"
  LC_ALL=C sort -u "$work/raw.$p" > "$work/f.$p"
done

versions=${version_list//||/, }
versions=${versions//|/}
versions=${versions:-unknown version}

if [ "$mode" = status ]; then
  if [ -n "$failed_list" ]; then echo failed; else echo passed; fi
  exit 0
fi

if [ "$mode" = pass ]; then
  printf 'The preview run passes again with %s ([run %s](%s), %s). This issue stays open until a person closes it.\n' "$versions" "${GITHUB_RUN_ID:-?}" "$run_url" "$(date -u +%F)"
  exit 0
fi

# Cuts $1 to at most $2 bytes without a pipe (same as in nightly-issue-text.sh, #293). A multi-byte
# character cut in the middle is dropped whole.
cut_bytes() {
  local LC_ALL=C text=$1 limit=$2 last
  text=${text:0:limit}
  while [ -n "$text" ]; do
    last=$(printf '%d' "'${text: -1}")
    if [ "$last" -ge 128 ] && [ "$last" -lt 192 ]; then text=${text%?}; continue; fi
    if [ "$last" -ge 192 ]; then text=${text%?}; fi
    break
  done
  printf '%s' "$text"
}

head_text="The beta toolchain preview ([run ${GITHUB_RUN_ID:-?}]($run_url), $(date -u +%F)) found problems with **$versions**. This is what the next stable Rust release will report on \`main\`; fix it before then."
tail_text="The full Clippy output and the test build output of each platform are in the artifacts \`toolchain-preview-*\` of the run."

body=""
done_platforms=" "
for p in $failed_list; do
  case "$done_platforms" in *" $p "*) continue ;; esac
  group="$p"
  done_platforms+="$p "
  key=$(cksum < "$work/f.$p")
  state=$(cat "$work/state.$p")
  for q in $failed_list; do
    case "$done_platforms" in *" $q "*) continue ;; esac
    if [ "$(cat "$work/state.$q")" = "$state" ] && [ "$(cksum < "$work/f.$q")" = "$key" ]; then
      group+=", $q"; done_platforms+="$q "
    fi
  done
  count=$(wc -l < "$work/f.$p")
  body+=$'\n'"### $group"$'\n\n'
  if [ "$state" = missing ]; then
    body+="No report was uploaded: the job did not get as far as writing one. See the log of the run."$'\n'
  elif [ "$count" -eq 0 ]; then
    body+="Failed, but no finding could be read from the output. See the log of the run."$'\n'
  else
    body+="$count distinct finding(s):"$'\n\n'
    n=0
    while IFS=$'\t' read -r lint loc msg; do
      n=$((n + 1))
      if [ "$n" -gt "$max_findings" ]; then body+="- ... and $((count - max_findings)) more (see the artifact)"$'\n'; break; fi
      if [ "$lint" = "-" ]; then body+="- at \`$loc\`: $msg"$'\n'; else body+="- \`$lint\` at \`$loc\`: $msg"$'\n'; fi
    done < "$work/f.$p"
  fi
done

reserve=1000
avail=$(( max - ${#head_text} - ${#tail_text} - reserve ))
if [ "$(printf '%s' "$body" | wc -c)" -gt "$avail" ]; then
  body=$(cut_bytes "$body" "$avail")
  body+=$'\n\n'"_The list was too long for an issue and is cut here. The full output is in the artifacts \`toolchain-preview-*\` of the run: ${run_url}_"$'\n'
fi

printf '%s\n%s\n\n%s\n' "$head_text" "$body" "$tail_text"
