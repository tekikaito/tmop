#!/usr/bin/env bash
# Checks scripts/nightly-issue-text.sh on sample report folders (#277): one platform in a folder,
# one platform directly in the folder, two platforms, a very long report (also several MB, cut under
# the byte limit without a broken pipe, #293), no report.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tool="$here/nightly-issue-text.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
check() { if ! eval "$2"; then echo "FAIL: $1"; fail=1; else echo "ok:   $1"; fi; }

report() { # platform, extra input lines
  {
    echo "# Nightly property run failed"; echo
    echo "Seed **42**, 64 cases per property, on $1 (run time 3 s)."; echo
    echo "## Failing tests"; echo
    echo '```'; echo "test x::props::p FAILED"; echo '```'; echo
    echo "## Minimal failing input"; echo; echo '```'
    echo "Test failed: minimal"
    for ((i = 0; i < $2; i++)); do echo "line $i of the input, padded with some text to make it longer"; done
    echo '```'
  }
}

mkdir -p "$work/one/property-report-Linux" "$work/two/property-report-Linux" "$work/two/property-report-Windows" "$work/flat" "$work/long/property-report-Linux" "$work/none"
report Linux 5 > "$work/one/property-report-Linux/property-report.md"
report Linux 5 > "$work/two/property-report-Linux/property-report.md"
report Windows 5 > "$work/two/property-report-Windows/property-report.md"
report Windows 5 > "$work/flat/property-report.md"
report Linux 5000 > "$work/long/property-report-Linux/property-report.md"

one=$(GITHUB_RUN_ID=7 "$tool" "$work/one")
two=$(GITHUB_RUN_ID=7 "$tool" "$work/two")
flat=$(GITHUB_RUN_ID=7 "$tool" "$work/flat")
long=$(GITHUB_RUN_ID=7 "$tool" "$work/long")
none=$(GITHUB_RUN_ID=7 "$tool" "$work/none")

check "one platform in a folder has its section" '[[ "$one" == *"### Linux"* && "$one" == *"test x::props::p FAILED"* ]]'
check "one platform directly in the folder has its section and name" '[[ "$flat" == *"### Windows"* && "$flat" == *"line 4 of the input"* ]]'
check "two platforms have both sections" '[[ "$two" == *"### Linux"* && "$two" == *"### Windows"* ]]'
check "a long report is cut under the limit" '[ "$(printf "%s" "$long" | wc -c)" -lt 65000 ]'
check "a long report says it was cut and where the rest is" '[[ "$long" == *"cut here"* && "$long" == *"property-failure-"* ]]'
check "a cut report keeps its code fences closed" '[ $(( $(printf "%s\n" "$long" | grep -c "^\`\`\`") % 2 )) -eq 0 ]'
check "no report gives a pointer to the run" '[[ "$none" == *"No report file"* ]]'

# A cut must not give the writer a broken pipe, must stay under the limit in bytes and must not end
# in half a character (#293). The report is a few MB, far more than a pipe holds, so a writer is
# certainly still writing when the reader has what it needs. Repeated, as it depends on timing.
# The runner starts jobs with SIGPIPE ignored; there the broken pipe is an error message, not a silent kill.
mkdir -p "$work/huge/property-report-Linux"
report Linux 1 > "$work/huge/property-report-Linux/property-report.md"
{
  echo '```'
  for ((i = 0; i < 40000; i++)); do echo "line $i with umlauts äöüß, a euro €, and an emoji 😀 to cut inside"; done
  echo '```'
} >> "$work/huge/property-report-Linux/property-report.md"
check "the huge report is a few MB" '[ "$(wc -c < "$work/huge/property-report-Linux/property-report.md")" -gt 2000000 ]'
cut_ok=1; cut_log=""
for round in 1 2 3 4 5 6 7 8; do
  for limit in 60000 60001 60002 60003; do
    # SIGPIPE ignored, as when started by the Actions runner: a closed pipe then shows as a write error
    ( trap "" PIPE; ISSUE_MAX_BYTES=$limit GITHUB_RUN_ID=7 exec "$tool" "$work/huge" ) > "$work/huge.out" 2> "$work/huge.err"
    rc=$?
    size=$(wc -c < "$work/huge.out")
    [ "$rc" -eq 0 ] || { cut_ok=0; cut_log="rc=$rc"; }
    [ ! -s "$work/huge.err" ] || { cut_ok=0; cut_log="stderr: $(head -n 1 "$work/huge.err")"; }
    [ "$size" -le "$limit" ] || { cut_ok=0; cut_log="size=$size>$limit"; }
    perl -MEncode -e 'local $/; $d = <STDIN>; Encode::decode("UTF-8", $d, Encode::FB_CROAK)' < "$work/huge.out" 2>/dev/null || { cut_ok=0; cut_log="invalid UTF-8 at limit $limit"; }
  done
done
check "a huge report is cut with exit 0, no error output, under the byte limit, valid UTF-8 (${cut_log# })" '[ "$cut_ok" -eq 1 ]'
check "a huge report still says it was cut" 'grep -q "cut here" "$work/huge.out"'
exit $fail
