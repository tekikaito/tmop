#!/usr/bin/env bash
# Checks scripts/toolchain-preview-text.sh on sample Clippy output (#300): one platform failing,
# all three failing with the same findings, different findings, a very long output (cut under the
# byte limit without a broken pipe, #293), a platform without a report, and everything passing.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tool="$here/toolchain-preview-text.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail=0
check() { if ! eval "$2"; then echo "FAIL: $1"; fail=1; else echo "ok:   $1"; fi; }

clippy_one() { # lint-name, file, line, message
  cat <<OUT
    Checking tmop v0.25.0 (/work/tmop)
error: $4
  --> $2:$3:9
   |
$3 |     let x = foo();
   |         ^^^^^^^^^
   |
   = help: for further information visit https://rust-lang.github.io/rust-clippy/master/index.html#$1
   = note: \`-D clippy::$1\` implied by \`-D warnings\`
   = help: to override \`-D warnings\` add \`#[allow(clippy::$1)]\`

OUT
}

# platform, state (pass|clippy|build), findings count
make() {
  local d="$work/$4/preview-$1"
  mkdir -p "$d"
  echo "$1" > "$d/platform.txt"
  echo "rustc 1.102.0-beta.3 (abcdef123 2026-12-20)" > "$d/version.txt"
  : > "$d/clippy.txt"; : > "$d/build.txt"
  case "$2" in
    pass) echo "clippy=0 build=0" > "$d/status.txt" ;;
    clippy)
      echo "clippy=101 build=0" > "$d/status.txt"
      for ((i = 0; i < $3; i++)); do clippy_one "lint_$((i % 7))" "src/mod$((i % 3)).rs" "$((10 + i))" "message $i of the lint" >> "$d/clippy.txt"; done
      # the same finding twice (a lib and its test target) and the closing lines of cargo
      clippy_one lint_0 src/mod0.rs 10 "message 0 of the lint" >> "$d/clippy.txt"
      printf 'error: could not compile `tmop` (lib) due to %s previous errors\n' "$3" >> "$d/clippy.txt" ;;
    build)
      echo "clippy=0 build=101" > "$d/status.txt"
      printf 'error[E0308]: mismatched types\n --> src/a.rs:5:3\n  |\n5 | x\n\nerror: could not compile `tmop` (lib test) due to 1 previous error\n' > "$d/build.txt" ;;
  esac
}

run() { GITHUB_RUN_ID=7 "$tool" "$@"; }

# one platform fails
make Linux pass 0 one; make Windows clippy 3 one; make macOS pass 0 one
one=$(run text "$work/one"); one_status=$(run status "$work/one")
check "one failing platform: status failed" '[ "$one_status" = failed ]'
check "one failing platform: only it is named" '[[ "$one" == *"### Windows"* && "$one" != *"### Linux"* && "$one" != *"macOS"* ]]'
check "findings show lint, file:line and message" '[[ "$one" == *"\`clippy::lint_0\` at \`src/mod0.rs:10\`: message 0 of the lint"* ]]'
check "the toolchain version is named" '[[ "$one" == *"rustc 1.102.0-beta.3"* ]]'
check "the run is linked" '[[ "$one" == *"/actions/runs/7"* ]]'
check "a finding repeated in the output appears once" '[ "$(grep -c "message 0 of the lint" <<< "$one")" -eq 1 ]'
check "cargo closing lines are no finding" '[[ "$one" != *"could not compile"* ]]'
check "the finding count is right" '[[ "$one" == *"3 distinct finding(s)"* ]]'

# all three fail with the same findings
make Linux clippy 4 all; make Windows clippy 4 all; make macOS clippy 4 all
all=$(run text "$work/all")
check "same findings: one group with all three names" '[[ "$all" == *"### Linux, Windows, macOS"* ]]'
check "same findings: listed once" '[ "$(grep -c "message 3 of the lint" <<< "$all")" -eq 1 ]'

# different findings stay apart
make Linux clippy 2 diff; make Windows clippy 3 diff; make macOS pass 0 diff
diff=$(run text "$work/diff")
check "different findings: separate sections" '[[ "$diff" == *"### Linux"* && "$diff" == *"### Windows"* && "$diff" != *"Linux, Windows"* ]]'

# a build failure is read too
make Linux build 0 bld; make Windows pass 0 bld; make macOS pass 0 bld
bld=$(run text "$work/bld")
check "a test build error is a finding with its code" '[[ "$bld" == *"\`E0308\` at \`src/a.rs:5\`: mismatched types"* ]]'

# a platform without a report counts as failed
make Linux pass 0 miss; make Windows pass 0 miss
miss=$(run text "$work/miss"); miss_status=$(run status "$work/miss")
check "a missing report fails the run" '[ "$miss_status" = failed ]'
check "a missing report is said so" '[[ "$miss" == *"### macOS"* && "$miss" == *"No report was uploaded"* ]]'

# one artifact directly in the folder
mkdir -p "$work/flat"; cp -r "$work/all/preview-Linux/." "$work/flat/"
flat=$(PLATFORMS=Linux run text "$work/flat")
check "files directly in the folder are found" '[[ "$flat" == *"### Linux"* && "$flat" == *"message 3 of the lint"* ]]'

# all pass
make Linux pass 0 ok; make Windows pass 0 ok; make macOS pass 0 ok
ok_status=$(run status "$work/ok"); ok_text=$(run pass "$work/ok")
check "all passed: status passed" '[ "$ok_status" = passed ]'
check "all passed: comment names the version" '[[ "$ok_text" == *"passes again with rustc 1.102.0-beta.3"* ]]'

# a failure without a readable finding
make Linux pass 0 odd; make Windows pass 0 odd; make macOS pass 0 odd
echo "clippy=101 build=0" > "$work/odd/preview-macOS/status.txt"; echo "something odd" > "$work/odd/preview-macOS/clippy.txt"
odd=$(run text "$work/odd")
check "a failure without findings points to the log" '[[ "$odd" == *"no finding could be read"* ]]'

# a very long output: cut under the byte limit, valid UTF-8, exit 0, quiet, no broken pipe
make Linux clippy 40 big; make Windows clippy 1 big; make macOS pass 0 big
{
  for ((i = 0; i < 4000; i++)); do clippy_one "long_lint_$i" "src/ü€😀/file$i.rs" "$i" "message $i with umlauts äöüß, a euro € and an emoji 😀 to cut inside"; done
} >> "$work/big/preview-Linux/clippy.txt"
cut_ok=1; cut_log=""
for limit in 60000 60001 60002 60003 5000; do
  ( trap "" PIPE; MAX_FINDINGS=100000 ISSUE_MAX_BYTES=$limit GITHUB_RUN_ID=7 exec "$tool" text "$work/big" ) > "$work/big.out" 2> "$work/big.err"
  rc=$?
  size=$(wc -c < "$work/big.out")
  [ "$rc" -eq 0 ] || { cut_ok=0; cut_log="rc=$rc"; }
  [ ! -s "$work/big.err" ] || { cut_ok=0; cut_log="stderr: $(head -n 1 "$work/big.err")"; }
  [ "$size" -le "$limit" ] || { cut_ok=0; cut_log="size=$size>$limit"; }
  perl -MEncode -e 'local $/; $d = <STDIN>; Encode::decode("UTF-8", $d, Encode::FB_CROAK)' < "$work/big.out" 2>/dev/null || { cut_ok=0; cut_log="invalid UTF-8 at limit $limit"; }
done
check "a long output is cut with exit 0, quiet, under the byte limit, valid UTF-8 (${cut_log# })" '[ "$cut_ok" -eq 1 ]'
check "a long output says it was cut" 'grep -q "cut here" "$work/big.out"'
big_default=$(run text "$work/big")
check "the default cap on findings keeps it short and says how many more" '[[ "$big_default" == *"more (see the artifact)"* ]]'
exit $fail
