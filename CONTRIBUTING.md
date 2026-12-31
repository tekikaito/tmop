# Contributing to TMOP

Thanks for helping. Bug reports, ideas, translations of wording, skins and code are all welcome.

## Reporting a bug or asking for a feature

Open an [issue](https://github.com/tekikaito/tmop/issues/new/choose). For a bug, please include
your operating system and TMOP version (shown in *Settings*, in the About section). If TMOP does not start
on Windows, attach `%LOCALAPPDATA%\TMOP\startup-error.log`. Security problems go through
[SECURITY.md](SECURITY.md), not an issue.

## Building

Install [Rust](https://rustup.rs) and run:

```sh
cargo build --release
cargo test
```

## Screenshots

`TMOP --screenshot=out.png --page=performance --device=disk --window-size=1584x877` makes the
window render its own frame to a PNG after `--wait=` seconds (default 25, so the graphs have
history) and exit; nothing is captured from the desktop. Add `--theme=<id>` (`dark`, `light`,
`high-contrast`, `nord`, `solarized-light`, `classic-dark`, `classic-light`, or one with drawings: `unicorn`,
`starry-night`, `cherry-blossom`, `dragon`, `deep-space`, `neon-city`, `mountains`, `forest`, `ocean`),
`--settings-section=graphs`, or `--frames=N --every=MS` for numbered frames (`out-0001.png`, ...).
The run reads real data from your machine but uses a private settings folder (`--shot-home=<dir>`;
without `--shot-home=` each run uses a folder of its own and removes it at the end), shows a neutral
host and user name and no IP address. Look at every image before you commit it: the Processes,
Services and Connections pages list your running programs.

## Before you open a pull request

CI runs the same checks on Windows, Linux and macOS, so please run them first:

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

- A test that needs a folder or a file under the system temp folder uses
  `tmop::testenv::TempDir` (`crate::testenv::TempDir` inside the library), which removes it when
  the test ends, also when it fails. Do not build a path from `std::env::temp_dir()` and create
  something there. CI fails when tests leave anything behind; `scripts/check-temp-leftovers.sh`
  checks it on your machine.
- The Docker tests create containers and are skipped unless `TMOP_DOCKER_TESTS=1` is set; CI
  runs them.
- How the tests are organised, how to run them and measure coverage: [TESTING.md](TESTING.md).
- Keep a pull request to one change, and say what it does and why.
- Files are stored with LF line endings, and CI checks it (`scripts/check-line-endings.sh`). If the check fails, convert the named files back to LF (for example with `dos2unix`) and commit again.
- A new reader (anything that asks the system for a figure) comes with a pure decode function,
  separate from the system call, and a test that feeds it input captured from a real system
  (or, for hardware you do not have, input written from the documentation and marked so), plus
  cut-short and malformed input. Reviewers check for it. See "Reader fixtures" in
  [TESTING.md](TESTING.md).
- TMOP runs on Windows, Linux and macOS. Where a system can't provide something, TMOP hides it,
  or shows "—" or "No reading", instead of showing zeros; please keep to that.
- Wording shown to users is plain, direct English.
- By contributing you agree that your work is released under the project's
  [GPL-3.0](LICENSE) license.
