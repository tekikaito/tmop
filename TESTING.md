# Testing

## Kinds of tests

- **Pure unit tests.** Small `#[cfg(test)] mod tests` blocks at the bottom of the source file they
  test, for formatting, unit conversion, rate and percentage maths, settings and so on (for
  example `src/alerts.rs`, `src/settings.rs`, `src/metrics/cost.rs`). Most of the suite is this.
- **Property tests.** Rules that must hold for each of many generated inputs, checked
  ([proptest](https://docs.rs/proptest)); see [Property tests](#property-tests) below.
- **Parser tests on captured output.** The text a system tool or file produces is pasted into the
  test as a string and parsed, so no real system is needed (for example `src/metrics/mac_parse.rs`,
  `src/metrics/procfs.rs`, `src/pro/plist.rs`, `src/pro/drivers/linux.rs`, `src/process/netio.rs`).
- **Headless UI and graph tests.** They build an `egui::Context` without a window, run a frame and
  check what was drawn or what state changed (for example in `src/ui/kit.rs`, `src/ui/hardware.rs`,
  `src/ui/drivers_page.rs`, `src/ui/diskspace_page.rs`). Nothing is shown on screen.
  **No test can open anything on the desktop.** What TMOP shows outside its window (a folder, a file, a web page, a file dialog,
  a notification, a message box, a permission prompt, another program) goes through `platform::outside::through`. Only `main`
  opens that gate; everywhere else a request is written down, nothing happens, and a test can read the requests with
  `outside::take`. A test in `src/platform/outside.rs` counts the calls that could open something in each file, so a new one
  fails it until it is behind the gate and counted. Programs without a window (curl, ssh, wsl, docker compose) are in the same list.
- **The measurement of a model** for the assistant is no test: a person runs it by hand against a local model. Its
  counting and its cases are tested in `tests/assistant_eval.rs`; see
  [Measuring a model for the assistant](#measuring-a-model-for-the-assistant). What three local models
  reached is in [docs/assistant-measurement.md](docs/assistant-measurement.md).
- **Live tests.** They use the real machine: the real file system, processes, services, a Docker
  engine. The Docker suites are in `tests/docker_*.rs` (shared helpers in `tests/common/`); they
  connect the way TMOP does, run only with `TMOP_DOCKER_TESTS=1` (see
  [Docker tests](#docker-tests)) and skip when no engine with Linux containers answers.
  `tests/cli.rs`, `tests/dump_pipe.rs` and `tests/mcp.rs` run the built program. Some live tests are OS-specific
  (`tests/startup_toggle_linux.rs`, `src/tray/win.rs`).
- **Tests with a precondition.** Some tests need something a laptop may not have: a Docker
  engine, an X server (`TMOP_TEST_X11_DISPLAY`), root, bind mounts, systemd, `/dev/shm` as a
  file system of its own, `/` on a block device, launchd, an elevated Windows service, the
  Restart Manager. They go through `src/testenv.rs`: without the precondition the test skips and
  prints a `skipped <test> (<group>): <why>` line, which shows in a normal `cargo test` run. Where
  a CI job provides the precondition it sets the group's variable, and a skip there is a failure
  instead:

  | Group | Variable | Required in |
  |---|---|---|
  | docker | `TMOP_TEST_REQUIRE_DOCKER` | Linux x86_64 (Test), Coverage Linux |
  | x11 | `TMOP_TEST_REQUIRE_X11` | Linux x86_64 (Test), Coverage Linux |
  | mount | `TMOP_TEST_REQUIRE_MOUNT` | Linux x86_64 (as root) |
  | root | `TMOP_TEST_REQUIRE_ROOT` | Linux x86_64 (as root) |
  | systemd | `TMOP_TEST_REQUIRE_SYSTEMD` | Linux x86_64 (Test and as root), Linux aarch64 |
  | shm | `TMOP_TEST_REQUIRE_SHM` | Linux x86_64 (Test), Linux aarch64 |
  | block-root | `TMOP_TEST_REQUIRE_BLOCK_ROOT` | Linux x86_64 (Test), Linux aarch64 |
  | launchd | `TMOP_TEST_REQUIRE_LAUNCHD` | macOS |
  | windows-service | `TMOP_TEST_REQUIRE_WINDOWS_SERVICE` | Windows x86_64 |
  | restart-manager | `TMOP_TEST_REQUIRE_RESTART_MANAGER` | Windows x86_64 |
  | keystore (a store for secrets, and `TMOP_TEST_REAL_KEYSTORE=1`; see [The store for the key](#the-store-for-the-key-srcassistantkeystore)) | `TMOP_TEST_REQUIRE_KEYSTORE` | Windows x86_64, Linux x86_64 (Key store step), macOS |
  | curl (the program, for `src/assistant/net/`; Linux and macOS) | `TMOP_TEST_REQUIRE_CURL` | Linux x86_64 (Test), Linux aarch64, macOS |
  | openssl (the program, 1.1.1 or later, for a TLS server; on Windows the one of Git) | `TMOP_TEST_REQUIRE_OPENSSL` | Linux x86_64 (Test), Linux aarch64, macOS, Windows x86_64 |
  | ipv6 (`::1` can be listened on) | `TMOP_TEST_REQUIRE_IPV6` | nowhere; a skip shows in the log |
  | identity (a readable user and computer name) | `TMOP_TEST_REQUIRE_IDENTITY` | nowhere; a skip shows in the log |

  The Docker suites skip on Windows and macOS: the Windows runner's engine runs Windows
  containers and the macOS runner has none.

  With `TMOP_TEST_REPORT` set to a file, each such test appends `ran`, `skipped` or `failed`
  with its group and name; every CI test job sets it and shows the counts per group in its
  summary (`scripts/test-report.sh`), so a test that stopped running is visible. The Linux CI job
  runs the root ones a second time under `sudo`.
- **Smoke steps.** The Linux CI job also starts the built program with `--screenshot` once on a
  headless Wayland compositor (weston) and once on Xvfb (X11), and fails if the window does not
  open (`.github/workflows/ci.yml`). Both also check that a background pixel of the frame is fully
  opaque. Three more runs cover the background opacity (see
  [Background opacity](#background-opacity-291)). They are not cargo tests and are not part of the
  coverage figures. They pass `--shot-home=`; without it each run uses a folder of its own and
  removes it at the end.
- `install.sh` end to end: `packaging/linux/test-install.sh`, run from CI.

## Running them

```sh
cargo test --locked                # everything for this OS
cargo test --locked --lib          # unit tests only, no Docker needed
cargo test --locked metrics::      # a single module
```

### Docker tests

The `tests/docker_*.rs` tests create containers on a real engine, so they are off unless you ask
for them (#349). Without `TMOP_DOCKER_TESTS=1` each one skips with a line that says so, and no
engine is contacted. To run them:

```sh
TMOP_DOCKER_TESTS=1 cargo test --locked --test 'docker_*'                          # sh
$env:TMOP_DOCKER_TESTS = '1'; cargo test --locked --test 'docker_*'                # PowerShell
```

CI sets the variable where the engine is required (CI's Linux x86_64 job and Coverage on Linux);
there `TMOP_TEST_REQUIRE_DOCKER` still turns a skip into a failure. Every test removes its
containers. If one cannot be removed, the test prints `LEFT BEHIND` with the `docker rm -f` command
and fails. The containers the tests create also end by themselves within five minutes, unless the
engine cannot stop their process (TMOP's own volume helpers, which the file tests start, live for
a day).

Code under `#[cfg(windows)]`, `#[cfg(target_os = "linux")]` or `#[cfg(target_os = "macos")]` only
compiles, and so only runs, on that OS.

### Temporary files

A test that needs a folder or a file under the system temp folder takes it from
`testenv::TempDir::new("tag")` (`src/testenv.rs`, used by the unit tests and by `tests/`): a new
folder of its own, removed with its content when the value is dropped, also when the test panics
(#356). Keep the value in a named binding for as long as the folder is needed. The CI test steps on
Linux x86_64 and Windows x86_64 run with the temp folder pointed at an empty one and then fail if
anything is left in it. The same locally, without the Docker tests:

```sh
scripts/check-temp-leftovers.sh
```

## Replacing a file that is still held open (#376)

- 160. On Windows, a virus scanner or the search indexer can have a file that was just written
  open without delete sharing. The autostart switch's rename over such a file and its removal of
  one are tried up to 5 times, 40 ms apart, on "access denied" (5) and on a sharing violation
  (32) only; any other error and the last refusal are returned. Elsewhere each runs once.

Tests in `pro::inventory::toggle`; they count tries and pauses and time nothing.

The retry is for a short hold. Under load, Windows also refused for more than 5 s to rename
anything over a file made by hard link (`create_file`), while it could still be opened exclusively;
`xdg_edited_copy_is_kept` therefore saves its edit as a new file.

## Showing a file that is gone (#422)

- 239. Before the file manager or the Properties dialog is asked for a file or folder, TMOP looks
  whether it is there (`platform::outside::show`, the one way to make such a request). If nothing is
  at the path, the system is not asked and the place that asked says so: "There is no file or folder
  at …", on Flight Recorder "This recording is no longer at …" in the status line. A path that TMOP
  may not look at is left to the system.

Tests in `platform::outside` and `process`, and `tests/missing_recording_frame.rs`, which right-clicks
a recording in the app without a window.

## The policy table in a narrow window (#424)

- 241. The policy table of *Power & Freq* never draws a name or a value over another text or past
  its card. Each column is as wide as its widest text where all fit. Where they do not, names and
  values wrap to a second line, and a value still too long is cut with an ellipsis and shown whole
  on hover.

`tests/power_policy_frame.rs` draws the real window without a window, from 900 wide up, with the
values the readers of the three systems give, made up. The column widths are a pure function with a
test in `ui::power_page`.

## The smallest window and a failed benchmark (#427)

242. In the smallest window TMOP allows (900 by 600, `with_min_inner_size`) and at 1366 by 768,
     no two texts of *Disk Space* and *Services* lie over each other, and what stands below the
     first view is reached by the wheel (`tests/small_window_frame.rs`).
243. Beside its side panel at 1366 the *Services* table does not scroll sideways. The test uses the
     columns of the system it runs on (`tests/small_window_frame.rs`).
244. What failed in a benchmark run is still said on the run card after the run, until the next one
     (`pro::bench`).

## The compact mode (#441)

245. The compact mode and the full view each keep their own size and place. Switching, maximizing and
     closing TMOP at any frame never give one mode the other's values, also when the system answers
     up to half a second late. The system is a made-up one (`ui::window_mode`, `ui::compact`). A
     settings file without the new keys loads as before (`settings`).
246. TMOP opens in the mode used last; a size, `--maximized`, a screenshot or a page asked for on the
     command line opens the full view (`ui::compact`, the decision without a window).
247. On the compact page no two texts lie over each other and none leaves the window, from the
     smallest window up, at three scale factors, light and dark, with missing, held and very long
     readings and without a GPU, and below TMOP's own title bar. A held GPU reading is faint. The
     full view's header does the same at 900. Both hold in English and in German
     (`tests/compact_frame.rs`), and no German text is cut off where the English one is not
     (`tests/language_frame.rs`).
248. In the compact mode the dialogs that end an app fit the smallest window: their buttons are whole,
     and the text above them is reached by the wheel (`tests/compact_frame.rs`).
249. *End task* there asks about the root process of the picked app, not its busiest one. It is off
     for an app with any process of the system, and a tree with one is not ended as a whole
     (`ui::compact`). When the app exits nothing is picked, also when it starts again at once
     (`tests/compact_frame.rs`).
250. Ending a process tree ends the processes the dialog counted that are still there, whatever has
     become of the tree, and no others (`ui::process_actions`).
251. Without a verdict (the first readings, or nothing could be read) the verdict's icon is neutral,
     not a check mark (`ui::compact`, `ui::health`).
252. A click on a reading of the compact page (CPU, memory, disk, GPU, network) opens its view of
     Performance in the full view, but not while a dialog is open (`tests/compact_frame.rs`).

## The switch and the activity card on Performance (#217)

255. The GPU and the Disk card have the switch "grouped | separate" in their head from two GPUs or
     two disks on. It does what the entries of the right-click menu do and nothing else. No other
     text lies over it at any width; where the title would get too little room beside it, it has a
     row of its own. It stays where it is while the figures change.
256. "GPU activity" is always on the GPU view, collapsed to its header row until it is opened;
     whether it is open is saved. While it is collapsed and the GPUs are grouped, the figures only it
     shows are not measured, so a laptop's second GPU can power down (`gpu_detail_shown`).

`tests/performance_cards_frame.rs` draws the page in the real app without a window, with made-up GPUs
and disks, and clicks on it.

## The header stays still

257. The search field and the readouts in the header stay where they are, and as wide as they are,
     while the figures change: each figure has the room of "100%", also while it is a dash,
     and a longer text is cut off there (`tests/header_search_frame.rs`).
259. The rail has the window's whole height and starts with the T; the header lies beside it and does
     not say "TMOP" (same test). On Windows TMOP draws the title bar, unless `TMOP_TITLEBAR=native`
     (`platform::desktop` tests).
260. Every page has the same space to the rail and to the window's edge, `PAGE_PAD`, and the machine's
     name in the header stands in line with it. The scroll bar of a page lies in that space (same test).
261. Below, a page ends at that distance from the status bar. A page that scrolls runs on to the bar
     and has the space at the end of its content, so that nothing is cut off above the bar (same test).
262. A theme's drawings (#460) lie only where the page leaves room: never under a text at any of seven
     window sizes in English and in German, not at all where they would be too small, on Summary while it reports pressure,
     with "Decorations" off, or (outside the card) with a see-through background. A theme without
     drawings, a copy and an exported file have none (`tests/decor_frame.rs`, `ui::decor` and
     `palette` tests).

## No wall-clock timing, no shared state

A test in the gating run must pass on a busy machine, beside the other tests (cargo runs them on
threads of one process) and beside other test runs. So it does not depend on how fast the
wall clock moves or on state another test can change:

- **Timing decisions are pure functions.** When something is due (a sample, a battery reading)
  is decided by a function of the elapsed time and the flags, tested with made-up durations
  (`next_sample` in `src/metrics/mod.rs`, `next_step` in `src/lowpower.rs`). The thread around
  it is tested only for what the function cannot show.
- **Wait for the event, not for a while.** A test of a real thread waits for what the thread
  reports (a channel message, the end of the thread, a counter) instead of sleeping a set time
  and then checking. The limit on such a wait is generous (tens of seconds) and fails only when
  the thing never happens. A short sleep is fine only before checking that something did *not*
  happen, since a slow machine cannot make that check fail.
- **No upper bound on wall time for work.** Do work until its effect shows (for example until
  the thread's CPU time grows), not for a set number of milliseconds.
- **Own folders and names.** Each test uses a scratch folder, file or pipe name of its own (with
  the process id, and a counter or tag), never a fixed path or the user's settings.
- **No process-global state.** Environment variables and global statics are shared by every test
  in the process: a test does not set an environment variable another test reads, and passes
  paths or values as arguments instead. Where a global flag must be set, only to the value every
  test wants.

To find tests that break this, run the library test binary several times at once, with many
threads, and look for failures (from Git Bash):

```sh
cargo test --locked --lib --no-run   # prints the path of the test binary
for c in 1 2 3 4 5 6; do target/debug/deps/tmop-<hash> -q --test-threads 64 > run$c.log 2>&1 & done; wait
grep -l panicked run*.log
```

## Property tests

`src/metrics/props.rs` states the rules of the time and rate core in plain English at its top
(rates from counters, CPU shares from ticks, watts from energy counters, the history, its time
stamps and gaps) and checks each one with a few hundred generated inputs, the awkward ones
included: counters that go back or wrap, no time or days between readings, equal time stamps,
NaN and infinite values, capacities of 0 and 1, very long histories. That list is the start of
TMOP's written specification; a change to the core that breaks a rule fails here.

```sh
cargo test --locked --lib metrics::props                      # the rules, about half a second
PROPTEST_RNG_SEED=7 PROPTEST_CASES=5000 cargo test --locked --lib metrics::props   # search further
```

The runs are deterministic: a fixed seed and a fixed number of cases, unless the two variables
above are set. When a rule fails, proptest prints the smallest input that breaks it and writes
its seed to `proptest-regressions/metrics/props.txt`. Commit that file with the fix (every run
replays it first), and keep the smallest case as a named `#[test]` beside the code it concerns
(as `an_interface_that_comes_back_up_is_no_burst` in `src/metrics/common.rs`). An input that
cannot occur is left out of the generator, with a comment saying why; a rule is never weakened to
make it pass.

### Nightly run with a random seed

The gating runs use a fixed seed, so they try the same cases every time. To look elsewhere, the
workflow `.github/workflows/nightly-properties.yml` runs the property tests once a night (02:47
UTC) on Linux and on Windows with a random seed and 50,000 cases per property. It never gates a
pull request. It can also be started by hand (Actions, Nightly properties, Run workflow) with a
seed and a number of cases.

- **Time.** The workflow builds the tests optimised (`CARGO_PROFILE_TEST_OPT_LEVEL=2`); the cases,
  assertions and overflow checks are those of an unoptimised build. A run with no build cache took
  about 14 minutes on Linux and 24 on Windows (December 2026). The test step is limited to 60
  minutes and the job to 75.
- **Which tests.** `scripts/property-tests.sh` runs every test whose path contains `props::` (the
  `props` modules: `metrics::props`, `metrics::reading::props`, `metrics::windecode::props`,
  `process::windecode::props`, `docker::props`, `ui::ground::props`, `ui::graph_map::props`, `ui::widgets::pixels::props`, `ui::health::props`,
  `ui::processes::props`, `metrics::nvml::props`, `metrics::pawnio::props`,
  `pro::power::windecode::props`, `pro::drivers::windecode::props`, `assistant::props`,
  `assistant::address::props`, `assistant::config::props`, `assistant::keystore::props`) plus the six property tests
  that sit in the `tests` module of `alerts.rs`, `docker/backend.rs`, `pro/recorder.rs` and
  `ui/mod.rs` (listed by name in the script). Put a new property test in a module named `props`
  and it is picked up; the script warns when a file with a `proptest!` block is not known to it.
- **The seed** is printed in a banner at the top of the log and written to the job summary, with
  the case count and the run time.
- **When it fails** the job fails, its summary lists the failing tests, proptest's minimal failing
  input and the command to reproduce, and one issue titled "Nightly property run failed" (label
  `nightly`, created on first use) is opened, or, when one is open already, gets a comment per
  night. The issue step runs only on the default branch, for the schedule or a manual run, with
  only `issues: write`. The artifacts `property-failure-Linux` / `-Windows` hold the saved
  regression file and the log.
- **When it runs out of time** the test step fails at its limit and is reported like a failure;
  the report says the run did not finish. A job stopped by the job limit ends as cancelled and is
  reported too. A run cancelled by hand posts nothing.
- **Reproduce** a failure on your machine with the seed from the summary:

  ```sh
  scripts/property-tests.sh 1737059175 50000     # seed, cases (needs a bash, Git Bash on Windows)
  PROPTEST_RNG_SEED=1737059175 PROPTEST_CASES=50000 cargo test --locked --lib -- props::   # one module group
  ```

  The seed fixes the cases for one OS and one build; a failure found on Windows may need Windows.
- **Commit the case.** The failing run wrote its case into `proptest-regressions/<module path>.txt`
  (a `cc <hash>` line). Download it from the artifact, put it at the same path in the repository,
  commit it with the fix and add the smallest input as a named `#[test]` (see above). Every run
  replays that file first, so the case stays covered.
- **Two limits of GitHub.** Scheduled workflows run only from the default branch (a change to the
  schedule takes effect when it is on `main`), and GitHub disables them after 60 days without
  repository activity: if nightly runs stop, open the Actions tab and enable the workflow again.

### Nightly comparison with the system's own tools

The workflow `.github/workflows/nightly-system-tools.yml` (#246) builds TMOP as released once a night (03:17 UTC) on Linux, Windows and macOS and compares its readings with those of the system's own tools on the same machine: `typeperf` on Windows; `vmstat`, `free`, `ip`, `ps` and `df` on Linux; `top`, `iostat`, `vm_stat`, `netstat` and `sysctl` on macOS. It never gates a pull request and can be started by hand (Actions, Nightly system tools, Run workflow).

- **What is compared.** CPU usage and kernel time, processors, memory, commit charge, swap, disk and network traffic, disk active time, volumes, processes, threads, handles and uptime, each where the system has a tool for it. The list with the tolerances is `CHECKS` in `scripts/compare-system-tools.py`. Clocks, temperatures, power and GPUs are not compared: the runners do not have them.
- **How.** Two programs never read at the same moment. So the script keeps the machine evenly busy (half the processors, a slow writer, a slow download), starts `TMOP --dump --json` again and again next to the tools, and compares the medians of both series. The tolerances are wide: they find a wrong unit, a factor, a device counted twice or a counter that stands still, not the last percent. When a value is off, everything is measured a second time, and only what is off both times counts.
- **The result.** The table of every night is in the job summary, small differences included. When something is off twice, or the comparison could not be made, the run fails and one issue titled "TMOP's values differ from the system's own tools" (label `system-tools`) is opened, or, when one is open already, gets a comment. The issue step posts only on the default branch.
- **Run it yourself** (two minutes at most, with load on the processor and the disk; the output of the tools is read in English only):

  ```sh
  cargo build --locked --release
  python3 scripts/compare-system-tools.py target/release/TMOP
  ```

`scripts/test-compare-system-tools.py` checks the parsers and the comparison on sample output, in the Linux CI job.

### Beta toolchain preview

CI builds with the `stable` toolchain, so a new Rust release can turn `main` red on the day it comes out. The workflow `.github/workflows/toolchain-preview.yml` runs `cargo clippy --locked --all-targets -- -D warnings` and `cargo test --locked --no-run` with the `beta` toolchain on Linux, Windows and macOS every Wednesday (04:23 UTC) and on request (Actions, Toolchain preview, Run workflow). It never gates a pull request.

When it finds something, one issue titled "Beta toolchain preview found problems" (label `toolchain-preview`) is opened, or, when one is open already, gets a comment. It names the toolchain version and lists per platform the lint, the file and line and the message. When the run passes again the open issue gets a comment saying so; a person closes it. Fix the findings on `main` before the next stable release. The full output is in the artifacts `toolchain-preview-*` of the run. The text is composed by `scripts/toolchain-preview-text.sh`, checked by `scripts/test-toolchain-preview-text.sh` in the Linux CI job.

## Graphs

Every graph turns stored samples into screen points through one pure module,
`src/ui/graph_map.rs`: values, sample times, a rectangle and a value scale in; runs of points,
dots, the sample under the pointer and the top of the axis out. It reads no clock, takes no lock
and does not touch egui's `Ui`, `Painter` or `Context`, so it can be tested without a window. The
painting functions in `src/ui/widgets.rs` only hand its points to the painter.

Its rules continue the numbered list of `src/metrics/props.rs` (rules 24-32, written out at the
top of `graph_map.rs`): x by capture time and never by index, the newest sample at the right edge,
old samples clipped and never squeezed, no line across a gap or a sample without a reading (NaN,
never drawn as 0), a dot for an isolated sample, every point inside the rectangle, resizing as an
affine map, an axis top that is never below the values and stays put when a smaller value is
appended, the printed current value equal to the newest drawn sample, and the hover readout
naming the point nearest on screen. `src/ui/graph_map/props.rs` checks them with generated
inputs, against the answer worked out another way (a sample's age from its time stamp, the
nearest point by trying every one), and with metamorphic checks (leave samples out, move or
resize the rectangle). The last rule is a test of the whole chain: fixed readings go through the
real sampler thread (`Sampler::start_with` with a fake source) and the history to exact points
and text, for CPU and a network rate.

```sh
cargo test --locked --lib ui::graph_map                       # the graph rules, about a second
PROPTEST_RNG_SEED=7 PROPTEST_CASES=5000 cargo test --locked --lib ui::graph_map   # search further
```

Rules 60-62 (#256) extend the list to samples taken on other clocks. A recording's rows are
placed by the local time written in each row: the rows of one second spread over it, a gap where
the spacing is more than twice the usual one plus a second (TMOP closed, the PC asleep,
recording paused), a clock set back (the end of summer time) is a gap but never moves the axis
back, and the time labels and the readout print the recorded time of the nearest row. A long
recording is drawn dense: per pixel column at most four points (first, lowest, highest, last), so
the drawing cost does not grow with the number of rows and no peak is lost. Rules 63-65, written
out at the top of `src/docker/backend.rs`, cover the container stats: rates over the engine's own
`read` stamps, the first message of a stream without a rate, a gap where a message was missed or
came late (against the container's own typical interval, so Podman's 5 s stream or a busy engine
is one line) or a new stream began, and totals over the containers that have the figure (a
container without networking does not make the network total "—"). They are checked in `src/ui/graph_map/props.rs`, `src/docker/backend.rs`,
`src/docker/model.rs` and `src/ui/recorder_page.rs` (a recording in the 0.24.0 format), and
against a real engine in `tests/docker_stats.rs` (a Docker suite, see above).

```sh
cargo test --locked --lib -- ui::graph_map docker:: recorder_page   # rules 60-65
```

Settings, the regression file (`proptest-regressions/ui/graph_map/props.txt`) and the named
regression tests work as for the core's rules above. What these tests do not see is most of the
painting itself (line width, glow, fill, the easing of an auto-scaled top); for a change there,
compare headless renders before and after (run a frame, tessellate, rasterise on the CPU) or look
at the running program.

Rules 232-238 (#419) are about the painting and the frames, checked on pixels: `src/ui/widgets/pixels.rs`
draws a graph without a window, tessellates it with egui and fills the triangles in on the CPU, at
display scales of 100, 125, 150 and 200 %.

- 232. A dashed line is a row of dashes of 6 points with flat ends and gaps of 4, as strong as the
  stroke is wide, whatever the spacing of the samples. The gaps have fixed places, counted from the
  left edge, and the line moves through them. A level line stands practically still from one picture
  to the next: at most 0.3 % of its ink was measured to change (0.2 % in a Summary graph), at its
  right end, and the test allows 0.5 %. A noisy or spiky line changes at most 1.4 times as much as
  the solid line does in the same step, also when a sample arrives or leaves. A gap hides at most 4
  points of the line to each side of its middle, so a steep part shows through and a spike is never
  lost; the price is that a line with many spikes looks almost solid. A gap never hides the last 2
  points at an end, so a short run leaves its mark (rule 27). A line with a coordinate of 100,000
  points or more is drawn solid.
- 233. A line at 0 % or 100 % is painted as strongly as one in the middle of the graph, at every
  width a graph is drawn with: neither edge cuts part of it off.
- 234. While something moves, a frame is due one interval of the configured frame rate after the
  start of the one before (`Pacer` in `src/ui/mod.rs`), not after its end. After every frame there
  is a rest of at least a quarter of its cost, for which the smaller of the last two frames' costs
  is taken (or this frame's own work, when that is more), so one slow frame does not hold up the
  next. While nothing moves, the next frame waits for the heartbeat (`lowpower::heartbeat`).
  `tests/frame_rate_frame.rs` reads the delay the real window asks egui for at 30, 60 and 120 a
  second, and that it asks for no such rate while nothing moves; a test in `src/ui/mod.rs` hands
  the app the cost of slow frames and reads the longer rest, and the heartbeat. The rate a monitor
  shows is not tested.
- 235. In a graph that glides, the upright grid lines glide by parts of a pixel as the trace does;
  in one that stands still they are sharp. Upright grid lines exist in the popout's graph skin and
  in the graphs of a Docker container, and only the first glides.
- 236. A graph that glides moves by the time samples are taken at, not by when a frame sees them.
  Its right edge shows the time one update and a tenth of a second before now (a quarter of an
  update at rates above 2.5 a second), so every point moves left at one speed all the time, also
  when a sample comes late, early or right after another one, after a stall of any length, and back
  from sleep once the first sample is there. Another update rate changes the scale, as before.
- 237. While the next sample is late, the line is held level at the newest value up to the right
  edge. At one a second a sample is ordinarily there before that begins. The hold ends where a
  sample would come after a gap (twice the interval and 0.25 s after the newest one: at one a second
  it shows for 1.15 s at most); from then on the edge is empty and the marker of the current value
  is gone.
- 238. In a graph that glides, the upright grid lines stand at whole updates of the sample clock, so
  they keep their distance and speed when a sample comes late.
- 245. Over the empty edge of rule 237 the hover readout of a *Performance* graph is a dash with the time
  under the pointer, and the cursor line stands at the pointer. While the edge is empty, all times of
  the readout count from now.
- 258. A value of the newest sample is a current one up to the gap limit (twice the update interval
  and 0.25 s), where the edge of rule 237 empties; the values, not the graph, also get the time the
  last sample took to read, but at most 2 s of it, so a slow computer at a steady pace marks nothing
  up to there, and one very slow sample puts nothing off (at one update a second the mark comes at
  most 6.25 s after the sample, the dash 12.5 s). From then on it stays, faint and with its age ("12 s
  ago"), and 10 s after the sample, or after twice the gap limit where that is later, it is "—", never
  0. This holds for the header, *Summary*, *Performance*, *Power*, the tiles above *Processes*, the
  popout and the compact mode, whose headline then says it in place of the verdict. Marking moves nothing and covers nothing, and the drawing beside a *Performance* graph does
  not open again for it. The readout of a graph that does not glide counts from now as well. The next
  sample is current at once. Paused updates are no delay. While no sample comes, one frame is drawn at
  each change of the age. In the header the age is in the hover text, and the status bar shows it,
  also after the values are gone, with "No new readings" in place of "healthy". *Summary* then keeps
  the layout and the levels of the last sample, but says only "No new readings for 30 s.", with
  neither a check nor "good". Hints such as "No temperature source" go by the last sample. Showing the
  window from the notification area counts as going on after a pause. Process tables are not marked.
  Every language says that a value is old: the words are warnings in the text table (`ui::age_words`), and
  the frame test runs in English and German.

```sh
cargo test --locked --lib -- ui::widgets::pixels frames_come a_slow_frame the_app_rests   # rules 232-235
cargo test --locked --lib -- ui::graph_map::glide a_gliding   # rules 236-238
cargo test --locked --lib -- over_the_empty_edge   # rule 245
cargo test --locked --lib -- metrics::age ui::age_words a_still_graph the_app_rests   # rule 258
cargo test --locked --test old_values_frame   # rule 258
cargo test --locked --test frame_rate_frame
```

Rules 66-72 (#269, written out at the top of `src/docker/backend.rs`) say what a missing Docker value is.
A Windows container's CPU share, memory and block I/O are read as `docker stats` reads them, from the
fixture `src/docker/fixtures/stats_windows.json` (shaped after the engine's source; no Windows engine
produced it); the Flight Recorder's Docker columns are empty for no reading, and the reader accepts
that (and files from before); an engine count, size or time, a tar header field, a pull layer's
bytes and a star count that is not there is no reading ("—"), a prune says only what the engine said; a
stats stream that stalls (the gap rule's lateness) stops being the current value of the table,
the tiles and the totals; a start or stop of a container already in that state is information; a
recording is read on a worker with a "Loading" card. The time is passed in (the sample clock's
seconds), so the Docker stats tests do not sleep. The property tests are in `src/docker/props.rs`.

```sh
cargo test --locked --lib -- docker:: ui::docker pro::recorder recorder_page   # rules 66-72
```

## Readings

A value TMOP shows, records or prints is measured, estimated or not there at all (#243). The
snapshot holds a value that can be missing as an `Option`, never as 0; whether a field is
measured or estimated is fixed per field, in its accessor (`CpuSample::total`, ...), which wraps
it in a `Reading` (`src/metrics/reading.rs`). That type is the one way from such a field to text
("—" for no reading, " (est.)" after an estimate), to `--dump` ("n/a"), to a CSV cell (empty) and
to a graph value (NaN, which the graphs never draw). The CPU shares, the current CPU clock and
the disk and network figures and every GPU figure go this way; the others follow in later steps.

Rules 33-37, written out at the top of `reading.rs`, continue the numbered list: no reading is
never shown as a number, a value shows as itself, an estimate is always marked (by its label or
beside its value), a CSV cell (and a Flight Recorder row) reads back as written, and an
alert takes no input from no reading and fires only on a stretch its values stand for (no more
than three samples in a row without one). Rules 38-41 add: the base clock is never shown as the current clock (it has its
own label, "Base speed"); a rate needs two readings, so the first sample, unreadable counters or
a disk that is gone give no reading, never 0; network utilisation exists only with a known link
speed; and the health verdict speaks only of the readings it has. Rules 42-44 cover the GPUs: a
figure the system does not report is no reading (never 0 or "0 B") and a machine without a GPU
shows no GPU panel; Apple Silicon's memory is "Unified memory"; a held reading and a GPU asleep
are marked. Rule 45: the estimate mark goes in a label ("CPU package power (est.)", "Battery
health (est.)", "Power (est.)") or after the value in running text ("1 h 30 min left (est.)"),
never into a unit slot. Rules 46-48 cover the processes: a figure of one process TMOP could not
read (another user's process: on Linux its I/O and open files, on macOS nearly all its figures) is
no reading and never names a process as the busiest; a figure of several processes (a group row,
an app, a user) is the sum of the members with a reading (GPU use: the busiest member's, a lower bound when the others used enough to raise it; a peak, as App history's peak memory, is exact), marked "≥" when some member has none
(`Total`); and sorting puts no reading after every figure in either direction, in a total
order. Rule 49: every battery figure the system gives as "unknown" (or out of range) is no
reading, a rate of 0 only where the system reported it, and the low-power mode follows the power
source alone, an unknown one counting as mains. Rule 50: one wording for no reading: "—" in a
value slot (`NONE_TEXT`), "No reading" as a caption (`NONE_CAPTION`), `n/a` in `--dump`, an empty
CSV cell; a figure the system never gives is hidden. `reading::wording` scans the source for the
spellings it replaced ("N/A" anywhere in a literal, "no sensor", "not reported", ...) and lists each exception, counted, with its
reason. Rule 51: the placeholder before the first sample (sample 0) carries no readings: memory in
use, the up time and the process and thread counts are `None` there (and after a failed read),
so no page shows "RAM 0%", "0 B" or "0 processes" (`the_placeholder_carries_no_readings`;
how the pages draw it is not tested, only looked at in renders). Rules 33-51 are checked with
generated inputs in `reading.rs`, `src/metrics/props.rs`, `src/ui/mod.rs`, `src/ui/health.rs`,
`src/ui/processes.rs`, `src/pro/recorder.rs`, `src/pro/power/parse.rs`, `src/alerts.rs` and
`src/dump.rs`.

Rule 52 (#253), written out in the doc comment of `Stretch` in `src/ui/health.rs`: how long a
level has lasted ("This has lasted 3 min", "Elevated · 3 min", and the 30 s CPU or disk must stay
critical before the verdict says Critical) is timed by the stamps of the samples (`Stretch`,
`Pressure`), never by the frame clock. A stretch starts at the first sample with its level and
ends at a sample taken more than `MAX_GAP` (30 s, the alerts' limit) after its newest sample with
a reading (a sleep, a long pause, a stalled sampler), at a sample earlier than that one (a clock
that went back), at a different level, and at more than `MAX_MISSING` samples in a row without a
reading (fewer change nothing: a missing reading is neither busy nor calm). A late sample, a short
pause, a changed refresh interval and the slow samples of low-power mode do not end it. Its length
is the time from its first sample to the newest one with a reading, so it never exceeds the time
since its first sample and never goes down while it continues. Samples the history dropped before
the page read them are not guessed at: the stretch starts again at the oldest sample still there,
so it can come out shorter than it was, never longer. At start-up the sampler takes its second
sample 250 ms after the first (or one interval, when that is shorter), so the first rates show
soon and are measured over a span long enough; then one per interval (`next_sample` in
`src/metrics/mod.rs`, tested without a clock). The property tests are in `src/ui/health/props.rs`.

Rule 54 (#284), listed with the rules of the sample clock in `src/metrics/props.rs`: a per-process
rate turned back into an amount (App history's I/O) is counted over a measured span, never the
configured interval: the time since the last sample the window saw (`app_span`), so missed
samples count at the newest rate (exact for a steady load, approximate otherwise); for the first
sample seen, over what its own rates cover (`Snapshot::rate_span`, the sampler's time between
samples, close to but not exactly each collector's own span). The first samples after a start in
each sampling mode, a missed sample, a blocked window and a gap after a sleep are tested.

`TMOP --dump` is written by a pure function of one sample (`src/dump.rs`). Its golden tests print
a fixed sample with measured values, an estimate and values without a reading, and each GPU case
(none, no memory figures, asleep or held, unified memory), and compare the
text line for line, so a change in what is printed is always deliberate: change the expected
text in the same commit.

```sh
cargo test --locked --lib -- metrics::reading dump:: pro::recorder pro::power alerts:: ui::processes::props   # the readings
```

## The CPU held back (#220)

- **Rule 268, only what the system reports.** `src/metrics/cpu_limit.rs` reads Windows' `% Performance Limit` and `Performance Limit Flags`, and on Linux
  the counts in `cpu*/thermal_throttle`. Held is a limit that is shown as less than 100 %, or a count that rose since the sample before. No
  limit, a limit of 0, and the first sample on Linux are "not told", a gap in the history and never "not held". The flags are shown
  as a number and decide nothing, as their meaning is not documented. Counts read more than 4.25 s apart (a pause, a sleep) are not compared, as
  the rise may be long past. The frequency limit is shown only below the maximum clock, which Windows gives where there is no limit. Nothing is concluded from a low clock or a high temperature.
- **Rule 269, where the mark is** (`src/ui/power_page/limit.rs`): in the clock history a held sample covers the time since the sample
  before it, but no gap. The mark is a thin line below the graph, in a red that has 3:1 on the card of
  every built-in palette. It moves with the traces, is at least 4 points wide, stays within the graph's width and never lies over another mark. While a
  sample is late, the trace is held up to the edge and the mark is not: nothing was reported for that time yet. At the pointer a mark says how far
  the CPU was held and when; on Linux only when it was counted, as the system gives no length. In the CPU details the line is there only
  where the system reports a limit.

```sh
cargo test --locked --lib -- metrics::cpu_limit power_page::limit
```

Not covered: a real throttled CPU on either system. Windows' counter stayed at 100 % on the one desktop it was looked at, so whether it shows a
limit that the processor sets by itself is not known.

## The JSON snapshot (#340)

`TMOP --dump --json` prints `src/snapshot.rs`'s `Document`, a pure function (`build`) of one
sample, its processes, a privacy level and an `Identity` (user name, profile folder, computer
name, serial numbers). Rules 79-82, written out at the top of that file: a value without a reading
is `{"reading": "not readable", "value": null}`, never 0 (79); three levels, `numbers`, `names`
and `paths`, none with a command line, a window title or a process's account (80); `redact`
replaces the profile folder, the user and computer names and serials by fixed placeholders, whole
words only, and a common-word or short name only as a whole path component (81); `version` is 1
and a new section is an optional field, and every string is a `Text` that a raw `String` cannot
stand in for (82). Without the user or computer name from the system there is no snapshot at
`names` or `paths`: the start option says so and exits with 1 (80). The tests build the document from made-up input:
a golden list of every field path, the same shape at every level, a sample without readings
where every figure is "not readable", the leaks of each level, and `redact` on user names in
paths, letter case, common words, UNC paths, short names, file names and serials. One test runs
the test binary again as a child process with the identity variables set to other values, to check
that the system calls, not the environment, name the user and the PC; the refusal's exit code is
tested on the function `main` calls (`snapshot::run`), as the built program cannot be made to
lose its identity. `tests/dump_json.rs` runs the built
program with `--dump --json` and parses its output, on every CI system.

```sh
cargo test --locked --lib snapshot::
cargo test --locked --test dump_json
```

## What the pages decide

A page's drawing code also decides what is shown: which text for a state, which columns, which
order, which colour class, where a click leads. Such a decision is a small pure function next to
the drawing (data in, text, an enum or a list out), with its rule in the doc comment and tests
for the normal case and the edges (no reading, empty lists, each variant, the thresholds). The
first batch (#301) covers the Summary page (`src/ui/summary.rs`: the resource levels, the hero's
button, the CPU and GPU card footers, the Top consumers columns and cells, "Where the memory
went", the tile status lines) and the GPU activity overview (`src/ui/gpu_activity.rs`: its sort
order and memory cell). The second batch adds:

- the Performance page (`src/ui/performance.rs`): the figure on each device card (`dev_value`:
  the CPU share with a live clock only, the memory pair, both network rates or a dash, the hottest
  temperature with the held mark, the running containers), which GPU or disk is shown on its own
  when the selected one is gone (`shown_one`), and when the page falls back to the CPU
  (`page_device`);
- "What is my PC doing?" on the Summary page (`doing_sentence`, `doing_hot`, `doing_second`,
  `doing_buttons`: the sentence per bottleneck, "across N processes", the colour of its figure,
  the line under it and the buttons) and the Top consumers CPU bar and empty text
  (`consumer_bar`, `consumers_empty`). Since #317 also: which app the card names as the cause
  and on a tie (`leader`, the first in the page's order), the verdict's busiest app
  (`busiest_app`), both only with a figure above what prints as 0 (`shows`, decided on the
  printed text); what the sentence says with no such app, by how many apps were read and
  whether it is the first sample (`doing_read`, `doing_says`); the figure's colour taken from the
  bottleneck's level and drawn in its colour (`doing_hot`, `hot_color`);
- the Power & Freq page (`src/ui/power_page.rs`): the Clock and Fastest core tiles with a bar
  only where a maximum is known (`clock_tile`, `fastest_tile`), the scheme tile (`scheme_tile`:
  the singular for one plan, a dash and the error after a failed reading), the power source tile
  for each state of the reading (`battery_tiles`, `power_read`: not read yet, failed, read), the
  text beside "Per-core clock" (`per_core_header`), and the policy card's table with one or
  two value columns, "not reported", the error or loading (`policy_card`, `policy_heads`).
- counts followed by a word (#322): the one shared helper `widgets::counted` and, for every place that prints "N things", a small pure function (status bar, Processes subtitle and "more" row, inventory pages, cleanup and disk pages, benchmark, apps, drivers, connections and recorder subtitles, the Docker stack line, the CPU head's sub line) tested with 0, 1 and 2: exactly one reads in the singular, 0 stays plural.

#313 adds, on the Performance page, the CPU details' cache facts (`cache_text`: a size, "None"
for a level the processor is known to have none of, "None listed" for a level the system's list
has no entry of, "—" for no reading), the "Cores" and "Sockets" figures beside the CPU graph
(`cores_figure`, `sockets_figure`: "—" in place of each part that was not read) and when the
"Cached" fact of the Memory card gets its hover text (`cache_note_needed`). Each cache level is a
`pro::inventory::CacheSize` from the reader on; `CacheSize::of` holds the rule, and each reader
(`parse_topology`, `summarize_cpus`, `mac_caches`) says when the system answered. Their tests use
hand-written inputs in `src/pro/inventory.rs` and `src/pro/inventory/parse.rs`.

#323 adds, in the GPU activity process table, the sort key of the Engines column (`engines_key`,
`engines_order`): the load of the first engine the cell shows, as printed and then as read, then
the cell's text, with no engine reading last in both directions. It is taken from the same data as
the cell text (`engines_cell`), and a generated test checks the order is total and consistent.

The third batch (#301) adds three more: the other cells of the GPU activity process table
(`process_name`: "Process N" for a PID the process list does not know; `process_gpu`: the
adapter's number when narrow, its title otherwise, "GPU" for an id among no adapter;
`process_opened`: a double-click opens a process only with a known start time), the top-consumer
sparklines on the Performance page (`spark_step`: a group with a line gets a gap for no reading,
never 0 (rule 46); one without starts a line only above 0) and the Summary timeline
(`event_line`: the text and colour role of a start, an exit and a note, `event_clock`: the time
under it). An empty or white-space process name in the table reads "Process N" like an unknown PID (#328; the Connections page's process column the same with "PID N"). The same on Linux and macOS at the source (#330): the pure `process::name_or_pid` (empty, white space or only NULs; a name with text is not trimmed) behind `procfs::row_name` and `darwin::row_name`; Windows keeps its own rule in `windecode`.

What a click does to the app's state is tested the same way (#301): the change is a function of the
fields it may touch, with each target or menu entry listed in its doc comment, and the tests
compare the whole state afterwards, so a change to any other field fails too. That is `click`
(every place a click on the Summary page leads, `src/ui/summary.rs`), and `apply_menu` in
`src/ui/gpu_activity.rs` and `src/ui/disk_drives.rs` (the entries of the GPU and disk context
menus).

A doc comment that says "Recorded fault" describes behaviour that looks wrong against the rules
and is kept as it is until its own issue. The tests either leave such a case out or, where an
assertion covers it, say in its message that it is the recorded fault, so a fix changes that test
knowingly. Each test group was checked
against small deliberate faults in the code (see #303 and the second batch's pull request), and
each refactor against the code it replaced on many generated inputs. Tests that only run drawing
code to raise the coverage figure are not wanted.

```sh
cargo test --locked --lib -- ui::summary ui::gpu_activity ui::performance ui::power_page pro::inventory
```

## Table rows that carry a label (#373)

- 135. The group row of the Processes table ("APPS · 142") is washed with the text colour at 2 % as
  egui premultiplies it (`group_wash`): it differs from an ordinary row by 6 levels of 255 at most.
  `with_alpha` keeps egui 0.29's premultiplication, which on a dark palette gives many times that.
- 136. The label of a group row and of a "more processes" row is faint text where that has 3:1 on
  the row, otherwise dim text or text (`row_label_color`); every built-in palette reaches 3:1.

Pure tests in `ui::processes::row_band_tests`; the painted frame is not tested.

## A jump to Processes (#370)

A click elsewhere that selects a process (`ui::show_process`) leaves a jump for the next frame of the
Processes page, which acts on it once:

- 155. The tab shown stays if it lists the process, otherwise *All* is shown. A process that is not
  in the live list any more, or is not listed at all, changes nothing: no tab, no group, no scrolling.
- 156. Only what hides the row is opened: the closed groups or tree nodes above it, and "show all
  members" of its group if the row would be behind the "more" line. It lasts for the session, as a
  click does, and is no setting.
- 157. The list scrolls to the row once. A row already in view does not move it. Scrolling by hand
  afterwards, a new sample and a new order do not bring the list back; a selection made on the page
  itself does not start a jump.
- 158. The details view, if open, gives way to the list.

The decisions are pure (`reveal`, `tabs_of`, `jump_path`), with tests in `ui::processes::tests` and a
generated one in `ui::processes::props`. `tests/jump_frame.rs` draws the page without a window with a
made-up list and checks that the row lies inside the visible part of the list.

```sh
cargo test --locked --lib -- ui::processes
cargo test --locked --test jump_frame
```

## The question before a signal (#423)

- 240. A signal that by default ends a process (SIGTERM, SIGKILL, SIGINT, SIGHUP, SIGQUIT)
  asks before it is sent. The question names the signal, the process and its PID, and says
  in one sentence what the signal means (`Signal::meaning`), without promising what a program does
  with a signal that it may handle. SIGSTOP, SIGCONT, SIGUSR1 and SIGUSR2 are sent at once.

`tests/signal_question_frame.rs` draws each question in the app without a window, on every system.

## Clean-up candidates (#339)

Disk Space's Candidates view lists what TMOP works out from the scan and from what it knows about
the PC. The rules are written out at the top of `src/pro/candidates.rs`; each is a pure function
tested with made-up trees, inventories and times (a fixed "now", no wall clock), the duplicate
finder on files in a temporary folder only.

- Rule 73: every candidate has a reason in plain English and one level: *Safe to remove*, *Check
  first* or *Your decision*. Personal files (by extension, or in a personal user folder, the Desktop
  included) are *Your decision* in every group, through one function (`judged`). Nothing is ticked
  for the user: the view asks `is_ticked` only. Candidates need a complete scan (`scan_gate`): a
  running, stopped or partial one gives none, and the view says so. "Nothing found" is said only when
  everything was looked at: each row names what was left out (`area::Skips`, `Group::note`), the
  folders that could not be read, and that the large-file list stops at 500. A few records an
  administrator (MFT) scan cannot decode are not counted in the rows, only in the scan's own note.
- Rule 74: a candidate is never safer than the delete classifier allows (`capped`): Blocked is no
  candidate, Warn is *Check first* with the classifier's reasons added. Tested over every level and
  verdict, with generated groups in `pro::candidates::props`, and through the function the view runs
  (`build_groups`). Removing uses the manual delete's dialog, check and worker, Recycle Bin / Trash
  only: no text of the dialog, in any state, speaks of a permanent delete (`confirm_text`), and no
  skip reason or log line advises one. A link or junction is never offered (`item_facts`). Right
  before each item goes, `live::Keeper` measures it again (a folder is walked) and compares kind,
  size, newest time and file count with the time it was listed (a folder is walked with the normal
  walker then too, `live::walk`, because an administrator scan counts hard links differently); a
  leftover passes rule 75 again, a *Safe to remove* setup file rule 76, on an inventory not older
  than 30 seconds, running programs included (`inputs_now`). `PendingDelete::move_job` hands all
  this to the worker. `trash::Budget` keeps the whole removal under the bin's limit next to what is in
  the bin; an unknown limit or content blocks, and so do a policy that sets the bin's size and a
  folder with bin settings of its own (`decide_limits`, `decide_room`, on made-up registry answers). The tests use temporary folders and made-up bins,
  never the real one.
- Rule 75: possible leftovers (`leftover_call`): a folder directly in ProgramData or the user's
  Roaming, Local or LocalLow (never Program Files or Local\Programs) that no uninstall entry
  (hidden and nameless ones included, with uninstaller and icon paths), service, driver, startup
  entry or running program points to, whose name matches no app, publisher or startup entry (`names::folder_app`, generous
  on purpose), no shared, licence, key, mail, browser, game or tool folder (`shared_name`), without
  keep-worthy contents (`keep`: saves, licences, databases, mail, keys, backups, environments, or more
  than five personal files, by names from the scan only), fully read, created and last changed
  more than 180 days ago. The folders are the system's own answers (`SystemPaths`, chosen by
  `decide_user` from made-up answers in the tests): a TMOP started with another `LOCALAPPDATA`,
  `APPDATA` or `USERPROFILE` still searches the real ones, and what the environment names is only
  protected as well. Clean up refuses a `TEMP` that is or holds a system, profile, app-data or
  personal folder (`clean_temp`). An install folder that is a drive, a profile or another broad folder counts
  for nothing (`area::broad_folder`). When services, drivers, startup
  entries or running programs cannot be read, or the configuration of a single service, there
  are no leftovers, and the row says why. Always *Check first*; Windows only, elsewhere "Not available on this
  system yet".
- Rule 76: old installers and archives in Downloads and on the Desktop (`installer_call`): neither
  created nor changed for 90 days *Check first*. *Safe to remove* after 7 days only when all holds: a
  setup-like name ("setup" or "installer" as a word, or a Windows package), the rest of the name equal
  to exactly one installed app's without architecture and version (`names::match_installer`), a named
  architecture the app's, major and minor version equal and the file's version not newer than the
  registry's nor the app name's (`names::pair`), and the app's uninstaller, or its folder with a program in it, on disk
  (`app_is_at`). Two entries with different publishers are never Safe. Files in program and tool
  folders are left out. The publisher is not compared; the reason says so. An `.exe` without a setup-like name is not listed.
- Rule 77: large files (256 MB+) in the user area (`area::Area`: not the folder of anything the
  inventory uses, no app data, dot, tool or game library folder; short tool names like `go` or
  `models` count only at the top of a drive or profile), no program file and in no program folder
  (`area::program_folders`: an executable, library or environment marker in it or above; for `bin`, `lib`,
  `x64` and the like also the folder above), not
  changed for a year (`untouched_call`); a last access within the year keeps a file off, a missing
  or possibly stale one is never "never used". The scan record keeps its size (32 bytes; the
  last-access day uses what was padding) and the scan its speed (`scan_bench`, run by hand).
- Rule 78: duplicates (`dupes`) only when the user starts them, with progress and cancel: same size,
  then a std hash of the head and of the whole file, then byte by byte (tested with a hash that
  always collides). Contents are read on this PC only; nothing is stored, logged or sent. Keys,
  wallets, password databases and mail stores are never read (`keep::sensitive_file`), programs are
  left out. Equal files that take different space on disk (sparse or compressed, off Windows) are not
  found. Cloud placeholders and offline files are never opened
  (tested on a made-up disk that notes every open). Files that are unreadable, changed, blocked, a
  further hard link or carry other data streams are skipped and counted by reason. One copy always
  stays (`dupes::keeper`, `dupes::protect_kept`, folder targets included; a generated test checks
  it), and right before each duplicate goes the kept copy must exist and both files be unchanged
  (`dupes::check_guard`).

```sh
cargo test --locked --lib -- candidates disk_delete
cargo test --locked --release --lib scan_bench -- --ignored --nocapture   # scan speed and record size
```

## Recently cleaned up (#343)

Disk Space's Recent view lists what TMOP removed in the last 30 days and puts back what is still in the bin. It comes from
`deletions.log` and from the bin's own records (`src/pro/recent.rs`, `src/ui/disk_recent.rs`).

- Rule 300: one press of a delete button is one run (`runs`). Each line of the log carries the view, the category and the
  start of its job; lines of older versions, which have none of that, are grouped by their time. Failed and damaged lines are
  left out, and the log is read from its end, 8 MB at most.
- Rule 301: an item of the bin belongs to a line only with the same old path and a time of deletion that fits the job. Two
  lines never share one item. The records are decoded without trusting them (`decode_record`): cut at any length they
  give nothing, never a panic.
- Rule 302: a bin that was not read is "not readable", never "no longer there" and never 0. On macOS TMOP does not list the
  Trash, so the view shows the list and says that the Finder puts items back. Known limit: a drive that is not connected is
  recognised by its missing letter on Windows and below `/media`, `/run/media` and `/mnt` on Linux, not by its identity.
- Rule 303: putting back never overwrites. The move itself fails when something has the name, so there is no gap between a
  look and the move (on Linux there is one on file systems without `RENAME_NOREPLACE`). A missing folder is made again; the record must still be the one that was listed; a path that is relative,
  has `..` in it or is protected by the delete check is refused. That check stops system
  places, not every folder of a program: the row shows the old place. Nothing is removed while something is put back. Nothing moves without a click, and each try is in the log.
- Rule 304: the tests use made-up bins in temporary folders. The round trip through the real bin runs on the CI machines
  only, with one file of its own. `tests/recent_frame.rs` presses *Restore* in the real app, without a window.

```sh
cargo test --locked --lib -- recent
cargo test --locked --test recent_frame
```

## Background opacity (#291)

Whether the main window is created see-through, and what follows, are pure functions in
`src/platform/transparency.rs`, each with its rule in the doc comment. The ones that touch files
take the settings path, and their tests use a folder of their own under the temp folder.

- `wanted`: an opacity below 100 %, and on Windows only with the experimental switch on. A table
  test runs each OS (the `Os` parameter) with the switch on and off and 100, 99, 60 and 30 %;
  another checks that with the defaults every flag passed to eframe (`gl_config_transparency`,
  `window_transparency`) is what it was before.
- `session_blocks`: on X11 only with a compositor known to run and a 32-bit visual.
- `start`, `prepare_start`: `--opaque` switches off and saves (`Start::OptedOut`); a marker left
  by a transparent start that never drew switches off with the note (`Start::Recovered`), and
  the marker goes only once that is saved; a transparent start writes the marker file first
  (`marker_path`, next to the settings file, never in them), and is opaque when it cannot.
- `run_attempt`, `after_run`, `finish_attempt`: the attempt flag is set for the run and ended
  after it, so the panic hook (`startup::panic_shown`) reports again before a retry; only a
  transparent start that failed before its first frame is undone (an error is retried opaque,
  a panic switches off and exits); a clean close is not a failure; the marker is removed only
  by the process that wrote it and has not removed it yet.
- `Confirm`, `Pass`, `pass_kind`, `drawn_after`, `ui::Background`: the marker goes after the
  second painted `ui` pass, or on the first pass of a start hidden in the notification area
  (eframe paints nothing then); never for a minimized window or one created opaque. The file
  name is pinned.
- `opaque_start`, `opaque_request`, `tray::requested_page`: `--opaque` goes to a running TMOP
  first (Windows), which switches the option off without the failure note; only when none
  answers does the start open its own window.
- `session_probe`, `with_marker_check`: a settings folder in which the marker cannot be written
  is said before the restart.
- `ui::background_pressure`, `ui::summary_backdrop`: the pressure cue is the Summary page's
  alone, and its warm gradient at 100 % is the old one.
- `shown_opacity`, `runtime_blocked`, `restart_needed`, `needs_probe`, `note`, `controls`,
  `control_changed`: what Settings shows (the switch on Windows only, the slider enabled, the
  note, the failure note cleared when the control changes) and what is drawn.
- `opacity_from_json` and the settings tests: clamped to 30..=100, anything not a number is 100
  and never makes the file corrupt; an old file loads with the defaults, a new file keeps the
  0.25.x key set (only new keys on top, no `version` bump).
- `Palette::background` (`src/ui/theme.rs`): at 100 % the clear colour, the gradient and the
  Summary page's warm pressure gradient are bit for bit the old ones for every built-in palette;
  below, the clear colour has exactly that alpha and keeps the pressure tint.
- `src/ui/ground.rs` (#352): what is painted behind text while the window is see-through.
  - Rule 106 (`Palette::ground`): at every opacity below 100 %, over a white and a black desktop,
    every text colour (normal, muted, faint, accent, status, on-accent) of every built-in palette
    has a contrast of at least 4.5:1, muted and faint text 3:1, against what is behind it, on the
    page and on each translucent fill (table row, selected row, hottest cell, side card, buttons).
    Where a palette has less at 100 %, it has no less than that. For any palette, a user's
    included, what is behind text is exactly what is behind it at 100 % (margin 0, a property
    test). `skin::contrast` is the WCAG 2 formula, tested against known values.
  - Rule 107 (`plates`): every text, icon and translucent fill a frame draws outside the header,
    rail and status bar has an opaque surface behind it, one drawn before it or a ground. This is
    read from the shapes drawn, not asked for by the pages, so it holds for a new page too.
  - Rule 108: at 100 % nothing is added to the frame, and dialogs, menus and tooltips keep their
    glass (`Palette::window_fill`); below 100 % that fill is opaque.
  - `tests/see_through_frame.rs` runs the real `App::ui` without a window, with private folders,
    at 30 %, 100 % and 30 % again: the ground is the first shape of the frame with the header,
    rail and status bar in it, at 100 % the frame starts with what follows it otherwise, and an
    open dialog is opaque only below 100 %. Below 100 % the section list of Settings stands on one
    rectangle over its whole width and height, the same with a row hovered; at 100 % on none
    (#365).
- `shot::check_background`: the alpha of the background pixel the smoke runs check, within 2.

The CI smoke runs then start the program: with defaults (background pixel alpha 255), with
`backgroundOpacity` 60 on weston and on Xvfb with xcompmgr running (window created see-through,
alpha 153 read back from the frame, the start marker removed after the first painted frame, as
TMOP logs it), `--opaque` after that on weston (option
saved off), and once forced (`TMOP_BACKGROUND_FORCE`, debug builds only) onto an X server without
a 32-bit visual: exit status 1 with TMOP's message, then a normal start that must open an opaque
window with the option switched off. Nothing here runs on Windows or macOS windows; those are
covered by the pure tests only.

```sh
cargo test --locked --lib -- platform::transparency settings:: ui::theme ui::ground shot:: startup:: cli::
```

## Names in other scripts (#397)

TMOP's own fonts have no Chinese, Japanese, Korean, Thai, Arabic, Hebrew or Devanagari characters. An installed font
that has them is looked for when one is missing: `src/fonts/cmap.rs` reads which characters a font has,
`src/fonts/fallback.rs` chooses, `src/fonts/provider.rs` reads the files and gives the font to egui.

- **Rule 216, only a font that has the character.** What counts is the font's own table of characters. Names only
  put the fonts that have it in order. In a family the upright face comes first, then normal width, then regular weight; the order
  in which the files are found decides nothing. Hidden system fonts are not taken, and nothing is looked for when the character is private,
  a control character or one that is never drawn.
- **Rule 217, the system's languages go first.** Chinese characters are drawn differently in China, Taiwan, Japan and
  Korea. The languages of the user interface give the order (Windows: the preferred UI languages; macOS: the preferred
  languages; Linux: `LANGUAGE`, then the first of `LC_ALL`, `LC_MESSAGES` and `LANG`). What they do not name follows as Simplified
  Chinese, Japanese, Traditional Chinese, Korean. For all other scripts and for symbols these large fonts come last.
- **Rule 218, one search for all of TMOP's fonts.** A found font serves every font family and every later character it
  has. The font folders are read once in a run, so a font installed later is seen after a restart.
- **Rule 219, no frame waits for a file.** Nothing is read while no character is missing. Folders and fonts are read on a thread;
  until it is done the boxes are shown, then it asks for a frame. The new font is taken over between two frames.
- **Rule 220, without a font the box stays.** Each character is looked for once, so the search ends.
- **Rule 221, a font file is not trusted.** Every offset and length is checked. From one file at most 262,144 ranges of
  characters are kept (2 MB), from all files 2,097,152 (16 MB), and 128 faces of a collection, whatever a file says. A font whose units per em are
  outside 16 to 16,384 is refused before anything is drawn with it. Then the thread draws the character that is looked for,
  first at a quarter of a pixel per em. A font that cannot be parsed, has nothing to draw for this character or draws it larger than
  32 em is passed over and the next one is tried. This is checked for the character the font was looked for, not for the others
  in it: when a font that is already in use has another character without a picture, nothing is shown for that one, and no other font is tried.
- **Rule 222, limits.** At most 4 MB of a character table, 64 MB for a file, 128 MB and 12 fonts together, and 6 files read for one
  character (a collection is one file: when one face of it fails, the others are not tried). After 12 fonts, or when the
  128 MB are used up, a new script stays as boxes until TMOP is started again. Fonts are read whole, so a font uses as much
  memory as its file has bytes.

The fonts in the tests are made up: tables written byte by byte, and Inter with another character table. No test needs a font
of the machine it runs on. `tests/missing_glyph_frame.rs` runs the real app without a window, with a fonts folder of its
own (Windows). To see what a machine would choose, and how long it takes:

```sh
cargo test --locked --lib -- fonts::
cargo test --locked --test missing_glyph_frame
cargo test --locked --release --lib -- fonts::provider::tests::what_this_machine_chooses --ignored --nocapture
```

Known limits: text from right to left is not laid out reliably by egui. When a Korean name comes first on a system that is not
Korean, Chinese characters that the Korean font has too are drawn by it until the font for Chinese is loaded.

## Languages (#398)

The English texts stand in the code, in the table of `src/i18n/texts.rs`. Every other language is one text file next to it, built
into the program: `src/i18n/de.txt` and `src/i18n/zh-CN.txt`. `src/i18n/file.rs` reads such a file. The words are in
`docs/translating/german-glossary.md` and `docs/translating/chinese-glossary.md`. Simplified Chinese has all texts and is marked as
experimental, as nobody who speaks it has read them all. German so far: the sidebar, the header and the status bar, the popout, the compact mode, the menu of the icon in the
notification area, the menu of a table's header, all sections of the *Settings*, the notifications of the alerts, the *Summary* page, the
*Processes* page with its details, menus and dialogs, the *Performance* page with *GPU activity*, the *Connections* page, the *Power & Freq* page, the *Flight Recorder* page, the *Findings* page, the *Installed Apps* page, the *Benchmarks* page, the *System Info*, *History* (all views), *Startup apps*, *Users* and *Services* pages with the questions before a service is stopped, the *Drivers* page, and the *Disk Space* page with *Clean up*, *Candidates* and the questions before something is deleted, the assistant's panels on *Findings* and *Candidates* without what is sent to the model and what it answers, and the *Docker* page without what the engine, a container or Compose says itself.

- **Rule 223, a text is a whole sentence.** Every language has its own sentence with its own order of the arguments and its
  own plural forms; nothing is glued from parts. Entries that each stand for themselves may be listed side by side, divided by a dot
  ("Recorded problems: 2 findings · 1 source not read"), as may a heading and what it heads. The code names a text and gives its arguments with `tr!`: a key or an argument that does
  not exist, or one that is missing, does not compile. What the code compares is never a text that is shown. The text for a
  count of 1 can do without the number ("this item").
- **Rule 224, a mistake in a language file fails a test, and never shows.** Found are: bad syntax, an unknown key, a key
  that is there twice, an empty text, a missing or additional placeholder, wrong braces, escapes or marks, and a plural form the
  language does not have. In the program such a text, like a missing one, is the English one: never a key, never an empty field.
- **Rule 225, a translation is not outdated unseen.** Each translation carries a fingerprint of the English text it was made
  from. When the English text changes, a test names the text and the new fingerprint, until somebody has looked at the
  translation; the program goes on showing it. A warning, or a question before something is lost, carries the whole English text
  instead, and when that has changed the program shows the English one. Such a text has the mark `@warning` and
  a name that ends in `_question` or `_warning`, or it is in a list in the test (`WARNINGS`), like the button that ends all processes; a
  test requires this also of a text that by its words is one.
- **Rule 226, what programs read stays English.** The command line, `--dump`, `--json`, the MCP server, the keys of files, CSV
  headers, log lines and what a model is told. Only `src/ui/` may use the texts, and there not `csv.rs`, which a test of the
  source files checks. A table is copied and saved with the same CSV in every language, which a test does with each table that has one, and so are the
  settings, a recording, `deletions.log` and the list of candidates. The language is a value that is passed on, not a global. A page names English by the reason for it:
  `i18n::PROGRAMS` for what programs read, `i18n::NOT_YET` for what is still to be translated.
- **Rule 227, the language is a choice, also while TMOP runs.** `appearance.language` is `en`, `de`, `zh-CN` or `system`. Without it TMOP is
  English, so an update changes nothing. `system` takes the first language of the system that TMOP has. Chinese in traditional
  characters (`zh-TW`, `zh-Hant-HK`) is not `zh-CN`. On Linux `LANGUAGE` counts only together with a locale, as for other
  programs: `LANGUAGE=de` without `LANG` is English. An unknown value is English and stays in the file. So does
  `zh-CN` on a machine without a font for it: TMOP is English there and the settings say why. A start in Chinese waits up to 1.5 s
  for the font, so that the first frame has no boxes, and the font for it goes before those of the system's language. After a change everything that is drawn from data has the new language in the next frame: the
  pages, open questions, the popout and the menu of the icon. A finished sentence keeps its language until it is replaced or
  closed: the message in the status bar, the message of the palettes, the first line of the list of what was not deleted, and the
  notices that the Docker page already shows.
- **Rule 228, a translated page shows no English and keeps its layout.** At each window size tested, the German page is compared with
  the English one: a text in both is a figure, a name or a word both languages have. No text is drawn over another one or cut
  off, and no icon is drawn over a text. Chinese pages are not drawn in a test, as not every machine has a font: no Chinese text is
  wider than the wider of the English and the German one by more than a character, except those listed in
  `no_chinese_text_is_wider_than_the_others`.
- **Rule 229, the sidebar has room for 60 points.** The short name of every page in every language fits, also in the heavier
  type of the page shown.
- **Rule 263, a highlighted part is marked in the text.** `*…*` in the table and in the language file, and one part at most.
  `tr_pieces!` gives the pieces with the mark as a property of each, and a dialog title is made of such pieces. An argument is
  never searched for marks or braces: a file named `*a*{b}` is shown as it is.
- **Rule 264, a title is not an identifier.** A column has a key, its English title, which the saved column order and the CSV
  header use, and a title for the page. Settings sections, colour roles, Docker actions and the button of the duplicates row
  are enums, and what a click does is decided by the enum. What is outside `src/ui/` returns such data, and the page turns it into
  a text with a `match` that names every case (`disk_cleanup::category_title` is the example), so a forgotten case does not
  compile and a key is never shown. What programs read too, like the text of a finding, keeps its English there, and the page
  makes its own line beside it (`src/ui/finding_words.rs`) from the rule, the subject, the count and what was measured. When it does not
  know one of them, the whole line is the English one, never half of each. A test fails when a rule of any source has no such line. The data
  behind a finding, its rule's id, and a reason TMOP does not know stay as they are. English, too, is the
  text of the MCP server: when it tells how to allow something, it names the switch in *Settings* by its English label, whatever
  language the window is in.
- **Rule 265, everything a translated page says comes from the table.** In a language only the tests have, each text is put
  between «». The test points at every text and icon of the page and right-clicks it: what has no marks in the page, a tooltip or a
  menu is a figure or a name. The items of an open drop-down list are not looked at, apart from the list of palettes.
- **Rule 266, no English text changes by accident.** `tests/english_texts.txt` has the English texts of each page as drawn on Windows,
  with the tooltips and menus. When a page shows another text, or no longer shows one, the test names the page and both
  texts. A change that is meant updates the file in the same commit: `TMOP_WRITE_ENGLISH=1 cargo test --test language_frame` writes it.
  A line that starts with `? ` is a text that not every PC or run shows, like what differs with administrator rights. The texts are a set for each page, so two labels of a page that
  change places are not found, and neither is a text that only Linux or macOS shows, or an open drop-down list.
- **Rule 267, states and types sort the same way in every language.** States, start types, types and scopes sort by their English word, names
  by what is shown. The filter finds such a word as shown and in English.

`tests/language_frame.rs` runs the real app without a window, with made-up readings and folders of its own. The Docker page gets made-up
objects, and the details of a container a small HTTP server of the test. No test but the `docker_*` ones and those marked `#[ignore]` starts docker or `wsl.exe`:
`engine::wsl` and `docker::stack` refuse outside the program itself (`platform::outside::is_program`), and tests check it for both.
`tests/language_output.rs` runs the built program with German settings.

`tests/language_frame.rs` starts itself once for each entry of its `PARTS`, all at the same time, and puts the English texts of all parts
together for rule 266. A new page goes into the part that is done first; the output has the seconds of each page. To run one part alone,
set `TMOP_TEST_LANGUAGE_PART` to its number and `TMOP_TEST_LANGUAGE_ENGLISH` to a file for its English texts. On x86_64 CI builds the tests
with light optimization (`CARGO_PROFILE_DEV_OPT_LEVEL=1`), which makes this test about three times as fast; the same variable works locally.

```sh
cargo test --locked --lib -- i18n:: rail_labels_fit
cargo test --locked --doc -- i18n
cargo test --locked --test language_frame --test language_output
```

Not covered: the lists of the drop-down fields except the one for the language, whether a tooltip or menu in German fits, and whether the
system's language is read right on a real macOS or Linux desktop (the tests give the values). A program's name that is longer than the ones in the test can still be shortened.

## Theme contrast (#354)

The targets at 100 % opacity, with the WCAG 2 formula: 4.5:1 for normal text, 3:1 for muted and
faint text. `built_in_palettes_meet_the_contrast_targets` (`src/ui/theme.rs`) states them for every
built-in palette: all text colours on the background, the bars, the cards, panels and a table row,
accents and status colours too on the light palettes, text on a selection and on heat-map cells.
Its `EXCEPTIONS` list is all that stays below, and an entry that is not needed any more fails the
test. It does not cover selected rows, buttons, chips, or accents and status colours as text on the
dark palettes.

- 137. On a heat-map cell the text keeps its colour and the fill is limited. The accent wash goes
  from nothing to a cap worked out from the palette (`Palette::heat_cap`): the largest alpha, up
  to 46 of 255, at which the table's text has 4.5:1 on the row as it rests and 3:1 under the
  pointer. A nested row, a new or exited mark and faint text are looked at cell by cell
  (`Palette::heat_fill`): heat never takes the text below 4.5:1 (faint 3:1), or below what it has
  on that row without heat. On a plain row a barely warm cell whose wash is too weak for that gets a
  slightly stronger one, up to the wash of a heat of 0.05. The yellow of a hot figure stays where
  it reads on the cell, and is the table's text colour where it does not. It is never turned into
  the opposite light or dark.
- 138. A label or icon on a selection fill (the selected rail entry, header button, Settings section
  and terminal tab) keeps its colour where it has 4.5:1, otherwise it is picked the same way
  (`Palette::text_on_selection`).
- 139. On a light palette, a status colour (`theme::status`) is darkened, hue kept, as far as it
  takes to have 4.5:1 on the background and on a table row; where no shade has that (a dark
  background), it is left as it was.

Palette files are read as before; rules 137 to 139 apply to them too. Property tests in
`ui::theme::props`.

- 230. The triangle at the right edge of a graph, which marks the current value, has 3:1 on the
  graph's background (`Palette::graph_bg`), the figure for muted and faint text, in every palette
  (#413). It is the palette's text colour (`Palette::graph_marker`); where a palette file's text
  has less there, the colour is picked as in `Palette::readable`. Tested on the drawn shape for
  every built-in palette, and as a property for any palette.
  `tests/graph_marker_frame.rs` draws the real window without a window, with a made-up Docker
  engine: the graphs of a container's Stats tab have the marker in that colour, dark and light,
  and the Performance page's graphs have none.
- 280. Marks that had one fixed colour take it from the palette, or keep it only where it is seen
  (#416). Against what is behind them in every built-in palette: 3:1 for the record ball (at rest the
  dark red gets a ring of `textFaint` where it is not seen alone), the knob of a toggle on its track,
  a UDP socket's dot, the symbol of a process without an icon and the later traces of a graph
  without colour keying; 4.5:1 for the recorder's red digits, the letter of a stand-in app icon and
  the first neutral trace. The record ball stays red. The hover of the window's close button is the same
  red everywhere, with a white cross that has 3:1 on it.
  On a light palette the colours that tell categories apart (disk lists and treemap, the containers
  of a combined Docker log) have 4.5:1, on a dark one 3:1. The share bar of *App history* has 3:1 on its
  card on both (#474).
  `marks_are_seen_on_every_built_in_palette` goes through them, so a new palette is checked too.
- 310. The tint of a new or exited process is never stronger than the text allows: the largest alpha, up to 61 of 255, at
  which the palette's text has 4.5:1 on the row, plain, nested or selected (`Palette::mark_wash`), or up to 8 where that is less, so it is still seen on Nord and on selected rows. The yellow of a hot figure is the table's text colour there where it does not read. The quiet texts of
  such a row (the PID, "+n", a dash, the user) are moved towards the text colour until they have the contrast there that they have on a plain
  row, or 4.5:1 where that is more (`Palette::on_washes`). `mark_tints_follow_the_palette` checks every built-in palette, plain,
  nested and selected rows, while the tint fades. Where the text has little more than 4.5:1 without a tint, or less, it keeps 3:1, or three
  quarters of what it has where that is less.
- 311. The drawing of a resource card on Summary is 48 px beside the figure, or 24 px in the corner above it where the
  texts need the room, and is left out only where the label reaches that corner (`card_drawing`). The room is that of the widest rate on the
  network card and of two digits on the others, so the drawing does not change with the samples; only 100 % can make it small.

## Reader fixtures

A reader is split in two (#244): the system call, which stays in the OS-specific file, and a pure
decoder that turns what the call returned (bytes, a structure, text) into TMOP's values, with no
system call and no `unsafe`. The decoder is tested on input captured from a real machine, on
hand-written input for hardware that machine lacks, and on generated and truncated input.

| Reader | Decoder | Captured input |
|---|---|---|
| Windows: PDH counters (GPU engines and memory, disks, processors, energy meter, page file, thermal zones), processor times and clocks, memory, disk counters, volume extents, disk model, network table, GPU temperature | `src/metrics/windecode.rs` | `tests/fixtures/windows/*.bin`, Windows 11 (see the README there); thermal zones, an Intel GPU, processor groups and a SATA disk hand-written in the tests |
| Windows: `GetSystemTimes`, the hard-fault counters (`SystemPerformanceInformation`), a volume's space, the registry's base clock and display driver sizes | `src/metrics/windecode.rs` | `system_times.bin`, `system_performance_information.bin`, `volume_space.bin`, `registry_*.bin`; older drivers' registry values hand-written |
| Windows: the process list (`SystemProcessInformation`); one process's command line, architecture and creation time | `src/process/windecode.rs` | `tests/fixtures/windows/system_process_information.bin`, `process_*.bin`; a suspended process and 32-bit and ARM processes hand-written |
| Windows: drivers and services (`EnumServicesStatusExW`, `QueryServiceConfigW`) | `src/pro/drivers/windecode.rs` | `services_drivers.bin`, `service_config_disk.bin` |
| Windows: battery (`GetSystemPowerStatus`, `SystemBatteryState`, `BatteryInformation`) | `src/pro/power/windecode.rs` | `system_power_status.bin`, `system_battery_state.bin` (no battery); a laptop and the driver's unknown values hand-written |
| Windows: HWiNFO's shared memory, PawnIO's replies, NVML's answers | `src/metrics/hwinfo.rs`, `src/metrics/pawnio.rs`, `src/metrics/nvml.rs` | none captured (none of them runs on the capturing machine): hand-written in the tests from HWiNFO's, AMD's, Intel's and NVIDIA's documentation |
| Linux: `/proc` and `/sys` files, DRM fdinfo, `.desktop` entries, os-release, `powerprofilesctl` | `src/metrics/procfs.rs`, `src/process/procfs.rs`, `src/metrics/drm_fdinfo.rs`, `src/pro/sysfmt.rs`, `src/pro/power/parse.rs` | none captured: `tests/fixtures/linux/*.txt` (hand-written in the kernel's layout, or the examples of the kernel's documentation and source) and short inputs in the tests (see the README there) |
| macOS: mach CPU ticks, `vm_statistics64`, route messages, IOKit disk and GPU statistics, sysctl values, plists, `pmset` | `src/metrics/mac_parse.rs`, `src/pro/plist.rs`, `src/pro/sysfmt.rs`, `src/pro/power/parse.rs` | none captured: `tests/fixtures/macos/launchd_agent.plist` and values and text in the tests, all hand-written (see the README there) |

A captured file holds no personal data: user and machine names, serial numbers, hardware
addresses, paths with a user name and the names of the user's programs are replaced by neutral
values of the same shape, and the fixture's README says what was changed. Input written by hand
says so in its test's comment.

Rule 53, written out at the top of `src/metrics/windecode.rs`: a decoder given input that is
not what the system would write (cut short, a count or pointer past the end, NaN, infinite,
negative or too large values) gives no reading or leaves the item out; it never panics, never
overflows and never makes the bad value into 0 or a figure outside its range.
`metrics::windecode::props` and `process::windecode::props` check it with generated input,
`every_capture_cut_short` with each captured buffer cut at many lengths. The decoders deny
`unsafe` code, so there is nothing for Miri to check in them; only the system calls use `unsafe`.
The second part of #244 adds `pro::power::windecode::props`, `pro::drivers::windecode::props`,
`metrics::pawnio::props` and `metrics::nvml::props`.

Rule 55, in `src/metrics/reading.rs`: a Windows disk that PDH lists without a read or write rate
has no reading for that rate (a dash on its card, `n/a` in `--dump`, a gap in its graph), never
0; a grouped figure added up from such disks has none either.

Rule 56, written out at `without_bom` in `src/pro/sysfmt.rs`: a text decoder of the Linux and
macOS readers reads the same values with a byte order mark, with CRLF line ends, or both, and
skips a line whose key it does not know (a newer kernel's, or a translated one such as
`Name[de]`) without losing or replacing a known value. The tests named
`a_bom_crlf_or_unknown_key_changes_nothing` check it on each decoder's inputs.

On Windows, `decoders_read_what_the_typed_structures_read` decodes this machine's live buffers
and compares with what the `windows` crate's typed structures read, and `the_offsets_are_the_sdks`
checks the metrics decoders' offsets against those structures. The process list has no such
structure in the `windows` crate: `the_decoder_reads_the_live_buffer_as_the_typed_walk_did` and
`the_offsets_are_the_structures` compare it with a `SYSTEM_PROCESS_INFORMATION` declared by hand
in the tests (the reader's declaration from before #244), not with the SDK.

The captured files must not describe the machine beyond what the tests need; the capture tests
scrub them (`windecode::fixture::scrub_*`: neutral strings and model figures, time stamps moved
to 2020-01-01) and `fixtures_hold_no_machine_data` checks the result. How to capture the files
again: `tests/fixtures/README.md`.

```sh
cargo test --locked --lib -- windecode   # the decoders, their fixtures and rule 53
```

## Findings (#336)

Findings are short facts about real problems the PC recorded, each with a severity, a source, a
first and last time and a count (`src/findings/`). Rules 57-59, 91-97 and 270-277, each written
out at the top of its file:

- Rule 57, the core (`src/findings/mod.rs`):
  - A source that was not read is "not readable" with the reason, or "not available on this system
    yet", and has no findings. A source that stopped at its limit, stopped early or could not decode
    some records was read only in part, with the reason.
  - TMOP never says "no problems". With nothing found it says "none of the problems TMOP looks for"
    when every source was read completely, and "none found in what was read" otherwise. Errors and
    warnings that no rule judges are counted and shown ("412 other warnings and errors not judged").
  - Observations of the same rule about the same subject from the same source are one finding: count
    saturating, first and last time, the worst severity, the latest data (at equal times, the data
    that sorts last, so the input order does not matter). Findings are ordered by severity, then the
    newest, then rule id and subject, the same for any input order.
  - The text is built by TMOP from the data. A name from a record stands in quotes, without control,
    direction or invisible characters and quotes of its own, cut to 100 characters. What the latest
    observation measured follows at the end (`Observation::detail`). A finding says
    when any program could have written its record (`Finding::forgeable`), and when its time is that
    of the next start of the computer (`Finding::at_next_start`). One about how something is now
    (`Finding::is_state`: devices, drives) says "As of the read at 18:02", never "seen 2 times".
  - The devices and the drives are read on threads of their own with a limit of 10 seconds each
    (`Timed`). Without an answer the source is not readable and the others are shown; while the old
    read still hangs, it is not asked again, and its late answer is thrown away. One drive that
    hangs holds up the other drives; the line says so.
  - The page wraps a finding's text to at most three lines, and the hover has all of it, also for the
    source lines. A test lays out the text of every rule at the smallest window with the longest
    names. What TMOP does not read by design, or did not watch, is muted, not a warning, and does
    not count as "read in part" in the summary.
- Rule 58, the Windows Event Log (`src/findings/eventlog/mod.rs`):
  - Channels System and Application, the last 7 days, at most 5000 events each, newest first. One
    call waits at most 10 seconds and one channel takes at most 60 seconds. What was read before an
    error or the time limit is kept and the source is read in part; an error before the first event
    makes the channel not readable, with the reason. The loop runs against a fake source in tests.
  - An event becomes an observation only when it matches a row of the fixed table on all three: the
    row's channel, the provider name as Windows registers it (case ignored, nothing else, so "Event
    Log" or "D I S K" do not match), and the event id. Each row cites the Microsoft page it was
    checked against. An event that names another channel than the one asked for is skipped.
  - By Windows' default access lists any program of a signed-in user can write to the Application
    log under any source name. The System log such a user can only read; services, administrators and
    backup operators can write there. So a finding from the Application log is marked as one any
    program could have written. One from the System log is not, which does not prove it genuine.
  - One unexpected restart is one finding. Every Kernel-Power 41 is an incident. An EventLog 6008
    joins the nearest 41 without one, at most 30 minutes away. A BugCheck 1001 joins the nearest
    earlier 41 with the same stop code that has none yet, however long ago, else such a 41 at most
    30 minutes later. Only when no code can decide does the time: a 1001 without a readable code
    joins the nearest 41 that has a code, and any 1001 the nearest incident without a 41, at most 30
    minutes from the incident's first event. Whatever joins nothing is an incident of its own. A
    1001 never joins a 41 with another code or with code 0. The kind comes from the 41's
    `BugcheckCode` or a 1001 (blue screen, critical), else `PowerButtonTimestamp` (power button
    held, warning), else the cause is unknown (error). The time shown is that of the next start.
  - Texts say what the events prove ("reported a bad block 3 times", "The Application log records a
    crash of ..."). Disk numbers can change between restarts and a volume can appear under two
    names; neither is resolved. App names are grouped without case. NTFS severity follows the
    event's level. An instance of a per-user service Microsoft lists (its name, `_`, at least four
    hexadecimal digits) is grouped under its base name, as information; any other service that ends
    alike is an ordinary one, and so are the translated names on a Windows in another language.
  - An event whose XML is not what Windows writes is skipped and counted, never a panic or a finding
    (rule 53): cut at every length, not well formed, too large, too deep, with hostile entities, a
    System field twice or not a number. System fields count only at `Event/System`. An event of a
    row whose data Windows could not write out, and a 41 without a readable stop code, are skipped
    too. The computer name and user id of an event are not kept.
- Rule 270, what an entry of the systemd journal says (`src/findings/journal/mod.rs`, Linux):
  - Who wrote an entry is decided by the fields journald sets itself, never by its text: kernel
    messages need the transport and the name journald gives to the kernel alone, a failed unit needs
    process 1, and a crash is marked as one any program could have written unless a unit of
    `systemd-coredump` wrote it.
  - Kernel messages count by their beginning only: an I/O, medium, timeout or protection error of a
    disk (not floppy or optical), an error of ext4, Btrfs or XFS (not a wrong
    mount option), a machine check or a memory error
    (corrected or not), and a program ended for want of memory (not at a container's own limit). The
    formats were checked against the sources of the kernel and systemd, named at the top of the file.
  - An entry without the name its rule needs is skipped and counted, any other is "not judged".
  - Known limits: the kernel leaves out repeated messages, so a count is a count of entries. Crashes are
    seen only where `systemd-coredump` records them. Unexpected restarts are not found. A journal that
    was not closed is found from systemd 250 on. One memory error on AMD can be two entries.
- Rule 271, what of the journal was not read: no `journalctl` is "not available on this system"; no
  journal, no right to open it, a failure or no answer in 60 seconds is "not readable" with the reason.
  An account that sees only its own entries, a journal kept in memory only and a journal file that was
  ignored make the source read in part, and how far back it reaches is then not said. At most 5000
  entries of the last 7 days, newest first. Known limits: an entry with a wrong clock can hide older
  ones, and what journald deleted for want of room is not noticed.
- Rule 272, drive health on Linux (`src/findings/udisks/mod.rs`), from what UDisks2 last read:
  - An NVMe drive is judged by rule 96, from the warnings and figures UDisks2 tells. An answer that
    cannot be a drive's is no reading (temperature, or spare, threshold and life used all 0).
  - SATA: error when the drive says it is about to fail; warning from the first value at its maker's
    limit, and from the first bad sector. The data says how many minutes ago UDisks2 read it.
- Rule 273, what was not read there: no `busctl` is "not available on this system"; no UDisks2
  that runs (TMOP does not start it), a `busctl` without JSON, no system bus, no right to ask, or no answer in 10 seconds is "not readable" with the reason. A drive
  without figures (SMART off or missing, not read yet, NVMe with UDisks2 before 2.10, USB and other
  kinds) or with figures older than a day is named with its reason, and the others are read. The serial number in the answer is dropped.
- Rules 274-277, macOS (`src/findings/macos/`):
  - 274, crash reports: a crash of a program is a warning, a kernel panic critical, at the time of the
    next start. Other kinds are read and not shown. One from the user's own folder is marked as one
    any program could have written, and a kernel panic there is "not judged". `Retired` is read too. A folder that may not be opened makes the source read in part.
  - 275, system log: the kernel's "disk2s1: I/O error." and three more such messages, of the last day.
    Without administrator rights it is "not readable", also when the answer is empty instead of an
    error: an empty one counts only when the log shows this account any other entry. After 60 seconds it is read in part.
  - 276, drives: an error when the SMART status is "Failing" or "About to Fail". "Not Supported" is named as a kind TMOP
    cannot read, any other word is no reading. All answers together may take 20 seconds.
  - 277, heat: the thermal state "serious" is a warning, "critical" an error, as it is now. A Mac that
    cannot tell says "nominal", so the page says only that macOS reports no heat problem.
- Rule 59, the user's folder and name (`src/findings/privacy.rs`):
  - Each finding lists the user-profile folders in its subject, text and data: `C:\Users\<name>` or
    `C:\Documents and Settings\<name>` with any drive or device prefix, `.` segments and `Public\..`
    passed over, plus `/home/<name>` and `/Users/<name>`; not Public or Default.
  - `Report::redacted` and `Finding::redacted` replace them in every text field, and what the caller
    knows from the system (`privacy::Known`): the profile folder (also one moved elsewhere), and as
    whole words the user name, the profile folder's own name (they can differ) and the computer's
    name (the short one, the DNS host name and the full DNS name).
  - Spellings compare equal in any case (Unicode case folding), with either slash and any number of
    them, with an accent written as part of the letter or apart, URL-encoded once, and with
    invisible characters in between. Where a name cannot be told from what follows, more is
    replaced, never less; no placeholder is put inside another.
  - Limits: letters with two accents or outside the listed Latin ones are not matched across the two
    accent spellings; text encoded otherwise (base64, encoded twice) and nicknames are not found; nor
    is a name with letters added ("alexs phone"; "alex's phone" is found) or a part of the full name
    that is not in the account name ("Alex Sample's phone" keeps "Sample" for the account "alex"); a
    name that is a common word is replaced wherever that word stands.
- Rule 91, devices with a problem (`src/findings/devices/mod.rs`):
  - A present device is a finding when Windows flags a problem and its code is not 0. The code's name,
    meaning and severity stand in one table, written from Microsoft's list of Device Manager errors.
    A code that is not in it says "problem code N" and nothing more, as a warning.
  - Error: Windows could not start the device or stopped it. Warning: a driver, resources or a setting
    is missing, something shut it down, or it is being reset. Information: the user's own choice, or a state that passes.
    A disabled device (code 22) is the user's own choice, so it is information.
  - The device's name and class are cleaned and quoted. Its instance id, which can hold a serial
    number, is never read. Devices of the same name, class and code are "2 devices".
- Rule 92, devices that were not read: a device that is not there is left out (not listed, gone
  meanwhile, or code 45). One whose state could not be read, or that is flagged without a code, is
  counted, and the source is read in part.
  A list that fails or is empty is not readable, never "nothing found".
- Rule 93, the CPU held below its limit (`src/findings/cpulimit.rs`): in every sample for at least 60
  seconds, at least half of the processors are busy (their own load is 50 % or more), and the average
  clock of those busy processors is below 80 % of the base clock. Idle processors run low on purpose
  and are left out. On a CPU with two or more kinds of cores only the performance cores are judged,
  because it is not known what Windows measures the clock of the other cores against; nobody has
  tried this on such a CPU yet. The price is that a load on a few cores, or on efficiency cores only,
  is not judged. The base clock and not the boost clock is the measure, because a CPU does not
  promise to boost.
- Rule 94, the cause. A limit fits when every sample had one, it was always below 80 %, and the lowest
  and the highest clock of any busy processor in any sample are within 3 points of it. The average
  alone proves nothing.
  - The power plan's maximum processor frequency fits: "the power plan allows at most 50 % and the
    clock stayed there", information. With two kinds of cores both must have the limit; with one
    kind the values for a second kind are ignored.
  - The plan's maximum processor state fits: both figures, and "TMOP cannot tell whether that setting
    explains it", information. Microsoft does not say whether the state is a percentage of the base or
    of the highest clock, and the maximum clock Windows reports can be just the base clock.
  - A frequency limit Windows reports fits: a warning, and information on battery. The text says that
    this does not tell heat from other reasons.
  - Otherwise TMOP does not know why, and names what can do it: information.
  - A change between mains and battery ends the run. Runs on battery are a finding of their own.
- Rule 95, what was not watched: the source says how long it watched and how long the CPU was busy in the
  last 7 days, timed only by the sampler's clock and never by the time of day.
  - Not readable: watched for less than 60 seconds, no reading of each processor, more than 64
    processors (the clocks are those of the first group only), or kinds of cores not known.
  - Read in part, muted: the last sample is older than 30 seconds, gaps of 10 seconds or more (a pause,
    sleep; forgotten after 7 days), or the CPU was never busy for 60 seconds without a break, which is
    not long enough to judge. A warning only when samples come without a reading for over 30 seconds.
  - The last 100 runs are kept.
  - A sample whose time on the sampler's clock is not finite is ignored: it starts, extends and ends
    nothing. A clock that went back ends the run. A run's length is so always finite and not negative.
- Rule 96, drive health (`src/findings/drives/mod.rs`), from an NVMe drive's 512-byte health log:
  - Error: spare below the drive's own threshold, any critical warning bit, 100 % or more of the rated
    life used. Warning: more than 0 media errors over the drive's life, 90 % or more used.
- Rule 97, drives that were not read:
  - TMOP does not read SATA drives yet and cannot read other kinds (USB, SD, storage pools). Each is
    named by its number with the reason, and the others are read all the same. No drive read is not
    readable. Every drive Windows has a name for is asked, whatever its number.
  - A reply that does not repeat the question (NVMe, log page, health log, 512 bytes) is no reading.
    Neither is a log that cannot be a drive's: a temperature outside -50 to 150 degrees Celsius
    (0 kelvins is "not reported"), only reserved warning bits, spare, threshold and used all 0, or
    every counter filled with one byte. With other warning bits a reserved one is said as an unknown
    bit. A spare above 100, or media errors filled with one byte that is not 0, are not read, and the
    source is read in part.
  - Serial number and firmware version are not decoded.

Rules 91-97 are tested with made-up device lists, samples and health logs, each threshold on both
sides, plus property tests for any bytes and samples. On Windows live tests list the real devices, ask
the real drives (printing only counts) and compare the layouts with the Windows headers. No live test
can show a device with a problem, a throttled CPU or a worn drive.

Rules 270 and 271 are tested with made-up entries in the shape `journalctl --output=json` writes, plus
a property test for any message. On Linux a live test reads the real journal and requires every entry
to decode, printing nothing it read. It cannot show an entry of each rule, and no test ran on a PC
that had such an error.

Rules 272 and 273 are tested with made-up answers in the shape `busctl --json=short` prints, and with
the list of the drives cut at every length. A live test asks the real UDisks2 where there is one. No test ran
against a real drive's figures.

Rules 274-277 are tested with made-up reports, log entries and property lists. On macOS a live test
asks the real sources and prints counts and states, no findings. The words of the kernel were checked against Apple's
published sources; the forms of the reports and of `diskutil` are not published, so they rest on
made-up examples. No test ran on a Mac with such a problem.

The Event Log decoder and its rules are tested with made-up XML in the shape `EvtRender` writes
(`src/findings/eventlog/tests.rs`); no event of a real PC is in the repository. On Windows two
tests call the real API. One reads the last day of both channels and requires every event to decode
and to name its channel, printing nothing it read. The other requires a channel that does not exist
to fail with "channel not found". What the Findings page shows (`src/ui/findings_page.rs`) is
decided by pure functions with tests: the subtitle with the time of the read, the source lines, the
empty text, the Summary hero's link and its tooltip (a loader error, "not available on this system
yet" off Windows, the age of an old read), when a read starts, and the local times. The page and
the link get what they show only from functions that poll the loader.

```sh
cargo test --locked --lib -- findings   # rules 57-59, 91-97, 270-277 and the Findings page
```

## History over days (#338)

TMOP writes one row per minute to day files under its data folder (`src/history/`; the line
format is described at the top of `src/history/format.rs`). Rules 87-90 (written out at the top
of `src/history/mod.rs`) continue the numbered list.

- **Rule 87, a row says only what was read**: a figure no sample of the minute had is an empty field,
  never 0; averages are over the samples that had the figure; a process is named by its name
  alone (never its command line) and only with a figure; no minute is written twice (the writer
  reads the last minute of a day file it takes over; after the clock was set back by N days, up to
  N days of rows are left out) and the range read gives one row per minute, the later one winning. `Aggregator` is fed made-up snapshots with made-up times.
- **Rule 88, damage stays local**: a line cut short, changed, not UTF-8, too long, of another version
  or with NaN, an infinite or a negative figure is skipped; a damaged file never stops the read.
  Tested on hand-written lines and files, on files cut and changed in a scratch folder, and with
  generated rows, one changed byte and any bytes (`history::props`).
- **Rule 89, the history stays small, and the newest is kept**: `plan_prune` (age, then a total of
  64 MiB, oldest first, never the file the next row goes to) runs before each append with room for
  the line, so at the limit the oldest day goes and new rows are written; `may_append` keeps a day
  file under 8 MiB. Files go by age only on a steady clock (`ClockGuard`: not in the first ten
  minutes after a start, nor for ten minutes after the date moved by more than a day), also while
  the history is off. The guard covers a short jump, not a clock that stays far ahead: after ten
  minutes the older files go. A TMOP that never runs ten minutes in a row deletes none by age, and
  a file dated in the future stays until its date has passed; the size limit still holds. A file
  that cannot be deleted is passed over and named in Settings. An off switch leaves a marker file:
  it holds against an older TMOP that dropped the setting, and every running writer looks for it
  before each row and stops. "Today" and the time since the start are passed in.
- **Rule 90, one writer**: only the TMOP holding the lock on `history/writer.lock` writes or deletes
  files by age or size (`File::try_lock`); the others write nothing and try again. Before each
  write the writer checks that the folder's lock is still its own (`writer.id`), so a folder
  deleted or moved while TMOP runs never leads to two writers, and the writer recovers by itself.
  Tested with two stores (also with the folder deleted under the first) and with two writer
  threads on one scratch folder, waiting for what the threads report.

- **Rule 312, an hour says only what its rows say** (`src/history/days.rs`): the days and hours are those of
  the local clock, an hour without rows is none, and a figure no row has is none. What is shown for the CPU
  is the highest average of a minute, as nearly every hour has a sample near 100%. `by_hour` is fed made-up
  rows and a made-up clock, also one that goes back an hour; `read` reads a scratch folder.
- **Rule 313, a cell says what was recorded** (`src/ui/day_history.rs`): an hour without rows, one without a
  reading, one that has not begun and a low figure all look different. The page itself is drawn by
  `tests/language_frame.rs`, where a click on a cell shows its hour.

The tests added for the review findings of #346 were each checked to fail with their fix taken out.

```sh
cargo test --locked --lib -- history:: settings:: ui::settings_page ui::day_history
```

## Reports about games

A module (*Settings*, *Modules*), off at first and on Windows only. The rules stand in full in `src/games/mod.rs`.

- **Rule 305, a minute of play.** In at least half of a minute's samples one program had the screen to itself, or was found
  playing before and still runs, and its GPU use was at least 30 % on average. Without a reading of its GPU use nothing is
  concluded. Browsers, players and the like are left out by name. Only window calls are used, never the game's process.
  While the module is off, the window in front is not looked at.
- **Rule 306, an evening of play.** Minutes of the same program with breaks of at most 5 minutes, and at least 10 minutes of
  play. There is no second file: the reports are read from the history, and go with it.
- **Rule 307, the report says only what was read.** A figure no minute had is no reading, never 0. "CPU limited" counts the
  minutes in which the system reported it, and is left out when the system never told.

The tests use made-up readings. What a real game does (exclusive full screen, a launcher with another name, a game that
needs little of the GPU) is not tested.

```sh
cargo test --locked --lib -- games
```

## MCP server (#341)

`src/mcp/` is the protocol layer of a stdio MCP server: `serve(reader, writer, registry, options)`
with hand-written JSON-RPC 2.0 on `serde_json`. Its tests drive `serve` with a fake client over
in-memory pipes and a fake tool registry (`src/mcp/tests.rs`), so no process or real tool is
needed; every run of `serve` in a test has a time limit, so a regression fails instead of hanging.
Where a test must know that the reader has read a line, it sends a line the reader answers itself
(a parse error) and waits for that reply, instead of waiting for a while. Each protocol rule in
the code names the page of the specification it comes from.

Rule 83, written out at the top of `src/mcp/mod.rs`: one JSON message per line, at most 4 MiB a
line, nothing but protocol messages on the output; every line gets exactly one valid JSON-RPC reply
when it is a request or cannot be read, and none when it is a notification or a response; an
error about a line that cannot be read names its id when a top-level string or integer `id` can be
found (`recover_id`, one bounded pass); no input makes the server panic; at most 256 requests and
16 MiB of their lines wait to run (kept as raw lines, parsed when they run), and a request past
either limit is answered at once with `-32603` instead of stopping the reader, so a cancel is
always read; `serve` returns when the input ends. The hostile inputs are tested one by one
(invalid JSON and UTF-8, a lone surrogate, a line over the limit, a lone CR, a BOM, ids that are
null, objects or floats, duplicate ids, a batch, deep nesting, huge numbers, the end of input
inside a line, a closed output, a flood of requests) and with generated lines in
`src/mcp/props.rs`.

Rule 84, in `src/mcp/protocol.rs`: the protocol era is chosen per request: a request with
`io.modelcontextprotocol/protocolVersion` in `_meta` is served statelessly by revision 2026-07-28
(`-32022` listing only 2026-07-28 for another version, `-32602` without the client capabilities,
`resultType` on every result), `initialize` starts the older lifecycle (2025-11-25, 2025-06-18),
and a request with neither gets `-32602`. Client input quoted in an error is cut to 64 characters.
The arguments of a tool are checked against its input schema before it runs
(`src/mcp/schema.rs`, a small subset of JSON Schema; a schema with another keyword is refused).

Rule 85, in `src/mcp/pctext.rs`: text read from the PC is `{"pc_text": …}`, with every hidden
character (General_Category Cc, Cf, Zl, Zp, Co, Cn and the default-ignorable code points, from a
table generated from the Unicode data files by `scripts/gen-hidden-chars.py`) written as
`\u{XXXX}`, a backslash as `\\`, and `"truncated": true` past the limit; a tool error keeps its
own message apart from the PC text it is about; and the server makes every hidden character in a
tool result visible, so none reaches the client. A generated test checks that any such string
comes out as one line that parses back.

Rule 86, in `src/mcp/mod.rs`: requests run one at a time, a `notifications/cancelled` raises the
request's flag as soon as it is read and the cancelled request gets no reply, a panic in a tool
becomes a `-32603` reply, and at the end of input the requests already read get a grace time
before they are cancelled. A tool that checks its flag then ends and `serve` returns; one that
ignores it keeps `serve` waiting, so `--mcp` ends the process after the grace time (rule 114).

### The tools and `--mcp`

`src/tools/` has TMOP's tools as a registry for `serve`; `src/mcp/start.rs` is the start option.
The tools take their data through the small trait `Data`. The tests implement it with made-up data
(a user, a computer, programs and folders that do not exist); `live.rs` implements it for the PC with
calls and no decision. Rules 109-113 are written out at the top of `src/tools/mod.rs`, rule 114 at
the top of `src/mcp/start.rs`, rule 115 at the top of `src/pro/candidates/saved.rs`, rules 116 and 117
at the top of `src/tools/cleanup.rs` and rule 118 at the top of `src/tools/hardware.rs`.

- **Rule 109, one privacy level**, fixed when the process starts. No tool has an argument for it; one
  passed all the same is refused by the schema, and changes nothing even past the schema. Every
  result and the server's instructions name the level.
- **Rule 110, everything goes through the snapshot's gate.** The result types are made with the
  snapshot's `output!`, so a `String` field does not compile. A `Text` knows whether it is TMOP's own
  or the PC's, and the PC's becomes a `pc_text` object. A test walks every string of every result
  of every tool at every level and looks for the seeded names. What each level shows:

  | Field | `numbers` | `names` | `paths` |
  |---|---|---|---|
  | Measurements, times, counts, TMOP's rule ids, severities, source names | yes | yes | yes |
  | Snapshot: CPU and graphics names, drive models and firmware | withheld | replaced | replaced |
  | Snapshot: program names, drive titles | withheld | replaced; withheld when it is a path | replaced |
  | Snapshot: program paths | withheld | withheld | replaced |
  | History: program names (busiest by CPU, by memory) | withheld | replaced; withheld when it is a path | replaced |
  | History: drive titles | withheld | replaced; withheld when it is a path | replaced |
  | Finding: its sentence and what it is about | withheld | replaced, a path in it is `<path>` | replaced |
  | Finding: data that is a number by definition (event id, stop code, percentages) | yes | yes | yes |
  | Finding: any other data, name and value | left out and counted | replaced; a value with a path is withheld, a name with a path is left out with its value and counted | replaced |
  | Source: the reason it was not read, in words from TMOP's own list | yes | yes | yes |
  | Source: any other reason | withheld | replaced, a path in it is `<path>` | replaced |
  | Candidates: totals per category and safety level, time and age of the scan, folders not read | yes | yes | yes |
  | Candidates: why a category was not worked out, what was left out | TMOP's own words, else withheld | replaced, a path in it is `<path>` | replaced |
  | Candidates: the list (category, safety level, TMOP's fixed reason, size, age) | withheld | yes | yes |
  | Candidates: the name of a leftover folder or a setup file that is not *Your decision* | withheld | replaced, the last part of the path only; withheld when it still is a path | replaced |
  | Candidates: the name of anything else (large files, duplicates, archives, disk images, personal files) | withheld | withheld; only an extension of a fixed list | replaced |
  | Candidates: the path, the scanned folder, the reason in full | withheld | withheld | replaced |
  | Drives and devices: disk number, kind, health, problem codes and their meaning | yes | yes | yes |
  | Drives and devices: model, device name, class | withheld | replaced; a device name or class that is a path is withheld | replaced |
  | Drives: serial number, firmware; devices: instance id | never read | never read | never read |

  "Replaced" is rule 81 (user name, profile folder, computer name, serials), for findings after
  rule 59 (also other people's profile folders). Their limits hold here too. `\Device\HarddiskVolume3`
  names a drive and is not a path. A path is anything with a backslash, with a drive letter and a name
  after it (`D:secret.txt`) or with a slash and a name after it, also inside a word
  (`myfolder/secret plan.txt`). Not a path are the known other forms, listed in a test: names of
  Linux kernel threads (`kworker/0:1`), numbers (dates, fractions, `10/100/1000M`), single letters
  (`802.11a/b/g`), abbreviations of at most 5 capitals (`TCP/IP`), units (`MB/s`) and a few words
  (`and/or`). Known limit: a folder and a file whose names both look like such a form (`WORK/PLAN`)
  are taken for one and shown at `names`. At `names` the paths go before rule 59 replaces the
  folders, so a path under a user folder is one `<path>` too.
- **Rule 111, time ranges.** A time needs its zone. Not a time, reversed or empty, more than a minute in
  the future, before 1970, or longer than 91 days is a tool error with a fixed message that quotes nothing. Times
  in results are UTC (`..._utc`, with a `Z`).
- **Rule 112, limits.** Findings: 50 by default, at most 200, with at most 24 data values each. History
  rows: 200, at most 500, the newest kept. Processes: 10 per list, at most 20. A list takes at most
  200,000 bytes of JSON. `total`, `shown`, `cut` and a `note` ("showing the newest 200 of 1,912
  rows; ...") say what is missing. Candidates: 50 by default, at most 200, the largest first. Drives: at
  most 100, devices: at most 200 lines, with 100,000 bytes for each of the two lists; when not even the first item fits, the note says that. Of the
  history at most 64 MB of day files are read (the most TMOP keeps; 91 usual days take about 27 MB), the
  newest first, and the files left out are counted as not read; the read stops between two files when
  the call is cancelled. A combined row shows at most 32 disks and counts the rest. A whole result over 400,000 bytes is a tool error. Tested with
  the longest names of the characters that take the most room.
- **Rule 113, not read is not empty.** A source of findings says "read", "read in part", "not readable" or
  "not available on this system", with the reason, and whether it covers the range. Without any
  source read the list is "not readable". `conclusion` never says "no problems", and when
  every problem found is below `min_severity` it begins with that and how many there are.
  - Both lists of findings are the worst first and, of one severity, those any program could have
    written come last; otherwise the order is that of rule 57. This comes before the cuts to the limit
    and to the bytes, so a flood of such records does not push out a finding of the same severity.
    The *Findings* page keeps the order of rule 57.
  - How something is now (devices, drive health) is never filtered by the time range: it is the list
    `as_it_is_now` with the time of the read, which comes before the other list so it is not overlooked. "Nothing was found" is said only when both lists are empty.
  - Recorded events dated after the end of the range are counted (`after_range`) and the conclusion says
    so. A range without an end, or with one at most 5 minutes before the PC's clock, is meant to reach up
    to now: events dated after the clock (it was wrong and set back) are kept there and marked
    `dated_after_this_pcs_clock`.
  - The log is read newest first. A source that stopped early covers a range only when its last
    record is not newer than the start, and `covers` says how far back it came.
  - The history says that a minute without a row was not recorded or was deleted since, and with the
    numbers when the range begins before the days it is set to keep.
  - The history's states are
  "rows", "rows, read in part", "no rows", "switched off, no rows", "no history yet" or "not readable".
  In history rows `null` is "no reading"; the result says so.
- **Rule 114, the start option.** Only the protocol goes to standard output. Unfitting arguments end with
  code 2, an unreadable user or computer name at `names` and `paths` with code 1. The process ends
  at most 12 seconds after the input ended, or after an answer could not be written because the client
  closed the output (10 to finish, 2 more for a tool that ignores its cancellation). A client that
  closes only the output and asks nothing more is not noticed: the server waits for the end of the
  input. It writes no file and starts no program, with two exceptions: on macOS at `names` and `paths`
  it runs `scutil --get ComputerName` once, and on Linux without a usable home folder looking up TMOP's
  folder creates an empty one in the temp folder.
- **Rule 115, the file of the last scan.** `cleanup-candidates.json` in TMOP's data folder is kept only
  while the setting `candidates.keepList` is on (*Settings → History*, off by default, never switched on
  by an import).
  - The settings file on disk decides, before each write and for the tool. Off: nothing is written, and
    the list and its temporary files are deleted when the switch is flipped, when a TMOP starts and when
    it has a result. A delete that fails is not tried again before that; the tool says "switched off"
    also while the file is there. A TMOP in which the switch was not flipped keeps the file's value
    when it saves its settings. When the settings cannot be saved, the switch shows what is stored, or,
    when that cannot be read, what it showed before the click.
  - The file is a plain snapshot: what the Candidates view last worked out for a scan. The app writes it
    when the view has worked out the candidates of a finished scan, which it does again for the same scan
    when it is shown after TMOP deleted something, and when the comparison for duplicates ended, was
    stopped or failed (in whatever order these come). It writes at no other time: not for the removal
    itself, and not when the switch goes on. The last result wins, in one TMOP never one of an earlier
    scan, by the number of the scan and not by the clock. Between two TMOPs the last write wins; the file
    says which scan it is of.
  - One thread writes, and nothing waits for it. While it writes at most one result waits, and a
    newer one takes its place. TMOP does not wait for it when it ends. When no thread can be started, what
    waits is done with the next thing; a write that failed is not tried again.
  - The file has a format version of its own (1), the time the scan finished, the scanned folder and how
    many folders were not read. It is written beside its place and renamed. A file of a newer version is
    left alone while the switch is on. Temporary files a TMOP left when it ended are deleted by exactly
    their name. Of each category and safety level it keeps the 200 largest items (at most 2,400 rows) and
    at most 4 MiB, with fewer rows when long names need more, and says how many of them it has.
  - The decoder is pure: too large, damaged, cut short, a newer version, totals that do not fit the rows,
    or something the rules cannot give make the whole file "not readable". That is *Safe to remove* for
    anything but a setup file, a warned item that is not *Check first*, or an item of the wrong kind
    for its category. TMOP does not write what it would refuse. Only a missing file is "no scan". Names
    are split as the system does it: a `\` is part of a name on Linux and macOS.
  - Tested with every shorter length of a file, with single changes, with a writer that hangs, with two
    recorders on one folder and with generated bytes in `pro::candidates::props`.
    `tests/keep_list_frame.rs` runs the real app without a window, with private folders: the check at
    the start, a click on the switch, a switch another TMOP flipped, settings that cannot be saved, and
    the Candidates page after a scan and after a delete job (whose result is made up).
    Known limits: the few records an administrator scan cannot decode are not in the file either
    (rule 73); a duplicate whose name differs from that of its kept copy only in bytes that are no
    Unicode is not in the file and not in its totals; a list of a newer version that is larger than 4 MiB
    is not known as one and is written over; and a file changed by hand into another valid one is believed.
- **Rule 116, candidates are from the past and no permission.** The result has the time of the scan in
  UTC and its age, says that files can have changed, and repeats that only the person can delete, in
  TMOP itself. Each item keeps its level; one the delete check warns about says so, and one it blocks is
  only counted. "Switched off", "no scan" and "not readable" have `null` for the list and the totals,
  never 0. The sizes are those of the scan, the reasons and totals (`total_worked_out`,
  `totals_worked_out`) those of when the view last worked them out, and are said to be. The note of a cut
  list only advises what helps.
  - Before a row is listed there is a look whether it is still there (`src/tools/presence.rs`): one
    question for its metadata, a link not followed, no file opened to read it, no folder listed. Only
    paths of the file inside the scanned folder and that folder itself are asked for, and none at
    `numbers`. `presence::check` is pure and gets the answers and the time: the rows go largest first
    until the limit is filled; one that is gone is left out and counted (`left_out_gone`), and so is a
    duplicate whose kept copy is gone.
  - "Cannot tell" is not "gone". Gone is only what the system says is not found (on Windows errors 2 and
    3, not a network path or drive that is not found). When the system answers anything else, or when 3
    seconds are over, the row stays with `still_there_checked` false. When the scanned folder is not known
    to be there before the looks, or after them when something looked gone, that holds for all rows.
    `not_checked` counts them and the explanation says why. A cancel ends the call.
  - The looks run on a thread of their own, so one that hangs does not hold the call. At most 8 such
    threads can be left; with more than that nothing is checked, and the result says that it could not
    be checked now.
  - Known limits: a drive that is mounted on a folder which stays there without it (common on Linux)
    looks like one whose files are gone, and a file replaced by another of the same name is there. The
    scanned folder comes from the file, and a link inside it can lead a look to another place (a path
    with `..` is refused). To use that, someone needs write access to TMOP's data folder, and learns only
    whether something is there.
- **Rule 117, whose name it is.** The rows of the table above for candidates. What is not clearly a
  program's counts as a person's own file. A personal setup file that the delete check warns about is
  *Check first* (rule 74), so it shows its name at `names`. What follows the last dot of a name can be
  part of what a person wrote, so only the endings of a fixed list are shown (`cleanup::EXTENSIONS`).
- **Rule 118, drives and devices.** Every drive is listed, also a healthy one and one whose health was
  not read, with its own reason; a list Windows did not give or ended early says so. The read has the
  time limit of the Findings page and shares its guard, so a drive that hangs is not asked twice.

`tests/mcp.rs` starts the built program with folders of its own, calls every tool, checks that every
line on standard output is JSON-RPC, that each level is the one in force, that the off marker and a
damaged settings file are said, and that no file in the data folder was added, removed or
written. One of its two seeded candidates is not on the disk and has to be missing from the list.
Where the user name or the computer name cannot be read, the tests that need names skip with a
`skipped` line in the log (group `identity`). The first four tools were tried once with a real client
(Claude Code on Windows); the two of rules 115 to 118 have not been.

```sh
cargo test --locked --lib -- mcp:: tools::
cargo test --locked --test mcp
```

## Assistant (#342)

`src/assistant/` is the base of an assistant inside TMOP: the request to a model, the reading of its
response, the check of its answer, in `src/assistant/net/` the network and in `src/assistant/keystore/` the store for
the key. *Settings → Assistant* sets it up and tests it; the panels on Candidates and Findings ask it about the PC. The network is behind the trait `Transport`. For
the pure part `ScriptedTransport` in
`src/assistant/tests.rs` gives queued responses and records every request, so no test of that part uses the network. The
rules are written out at the top of `src/assistant/mod.rs`.

- **Rule 120, the key is never shown.** The type `Secret` prints as `(hidden)` and cannot be serialized;
  the preview has the mask in its place, also for a header of its own (`x-api-key`). In a server's error
  message every part of the key of 8 characters or more is masked. When such a part is there in another
  spelling (letter case, URL or JSON escapes, invisible characters in it), a fixed text replaces the
  whole message. Answers and model names are searched the same way for a key of 16 characters or more: a
  shorter one is a word that a local server ignores (`lm-studio`), and an answer may use it. A key with a
  space, a line break or a character outside ASCII is refused with a fixed message that quotes nothing (for
  addresses see rule 162).
- **Rule 121, what is previewed is what is sent.** One `Outgoing` is made; the preview borrows its body and
  `exchange` sends that same value. An answer that comes after a cancel is dropped.
- **Rule 122, any response is an answer or an error**, never a panic: an error status (its message made
  visible and cut to 300 characters), a page, JSON cut at every length, wrong types, more than 2 MB. An
  `error` in a response with status 200 is an error too, `null` or `false` there is not. Some other
  forms of an error are tolerated, though not documented: `{"object":"error"}`, `detail`, a list with
  one error, and an answer whose `finish_reason` is `error`.
- **Rule 123, thinking is not the answer.** `reasoning`, `reasoning_content` and everything up to the
  last `</think>` are never taken for it, also when the beginning of the thinking is missing. An answer
  that as a whole is one JSON object is kept as it is, also with such a mark in one of its texts. No answer
  with the token limit used up is an error of its own, not an empty answer.
- **Rule 124, data comes only from the results of the tools** (`Cleanup`, `Findings`), so after the
  privacy gate (rule 110). Text of the PC is only inside `pc_text` (rule 85). A list that was not read,
  and its total, are "not readable", never empty and never 0. One source that was read does not speak
  for the others: when any source of a list was not read, the total is "not readable", and
  `recorded_complete` and `as_it_is_now_complete` are `true` only when every source of the list was read
  to the end (for what was recorded: over the whole range) and nothing found was left out for its
  severity. So an empty list with `true` means that nothing was found. Unless everything was read, the conclusion
  is not the tool's sentence ("0 problems recorded ...") but one that begins with what was not read. The
  document for the clean-up task also has the folders not read, whether the list is complete, what is
  gone, and whether the tool cut the list. The data is one JSON document on the last line of the
  message; a `<` in it that does not begin a placeholder of TMOP, and a `[` before a capital or a `/`,
  are written as JSON escapes, so a file name cannot hold a mark of a chat template (`<|im_start|>`,
  `[INST]`). The type `DataLine` does that, and the result of a tool can only be one.
- **Rule 125, fixed words.** The system messages, tasks and schemas have a version. A test holds a hash of
  them: after a change it fails until the version and the hash are changed too.
- **Rule 126, bounded and said.** The messages have at most the characters the caller allows. An entry
  takes at most a quarter of that, and so do all sources of findings together. When there is no room,
  all entries are shortened before one is left out; what room is left goes to the first ones in full.
  The least severe findings go first; of one severity those that any program could have written, then
  the last listed. Of the candidates the smallest go. Entries left out, entries shortened and sources
  without their reason are counted for the preview. With nothing to ask about, or no room for one entry,
  there is no request. Known limit: the tool's own list is cut before that (at most 200 findings and
  200,000 bytes, the newest first in one severity), so a flood of events can keep a finding of the same
  severity out of it; the total in the document counts it.
- **Rule 127, one answer format per request.** A JSON schema, plain JSON mode or neither; without a schema the
  shape is described in the system message. A request with tools has no answer format.
- **Rule 128, a suggestion is never less careful than TMOP.** *Remove* only for *Safe to remove* without
  a warning of the delete check. Any other *remove*, and a word that is not known, becomes *check* and
  is marked, and its explanation is dropped. An unknown id is dropped and counted. Of two entries for
  one item the more careful suggestion holds, with its own text. The meaning of a text is not checked
  otherwise ("this is safe" next to *check* passes), so a page must always show TMOP's own level next to
  the model's text.
- **Rule 129, no statement without evidence.** A statement without a finding id, or with one that was
  not sent (a finding left out for size is one of those), is dropped and counted, also in a count of its own. A confidence that is
  not known is low.
  - With evidence: statements, and next steps that name findings (`Basis::Findings`). A next step with
    an unknown id is dropped.
  - Without: next steps that name none (`Basis::GeneralAdvice`), the explanations of
    candidates, and what the model says was not measured (`ModelWords`). A page must show them with
    their label and never as findings. What TMOP itself could not read is in the sources of the
    findings; the two are never one list.
- **Rule 130, no number that TMOP did not send.** Every number in a text TMOP shows has to be one it sent: for a statement,
  for one of the findings that the statement names; for an explanation, for that candidate. One other and the text is
  dropped and counted, each text once (`with_other_number`, `explanations_dropped`: `figure` or `number`).
  - *An amount* is a number with a unit ("40 GB", "GB: 40", "dozens of gigabytes") or a number right after a measured
    quantity ("a temperature of 85", "load at ninety"). It has to be the same figure in TMOP's own words. Next
    steps and what was not measured may have none.
  - *A number without a unit* ("1912 bad blocks", "Disk 2", "0x7B", a date) has to be anywhere in the entry, names
    and data of the record too, so a name can be repeated. A next step that names no finding, and what was not measured, may
    have any number that was sent for some finding. A file named "Film 40" so allows "40 bad blocks" for that item, but never "40 GB". Not looked at: digits that touch
    capital letters or only one or two small ones ("x64", "USB3", "f1", so also a wrong "KB5031234"), ordinals ("13th"), "win32", "32-bit" and "64-bit", the marks of a list ("1) ... 2) ..."), and numbers in
    words ("one", "two problems"). Looked at: digits that touch three or more small letters, or a "_" ("912blocks", "disk_912_errors").
  - *A number that something beside it changes* is not the one that was sent: "14 thousand errors", "14 K", "14bn", "14e3", "-14", "twice 14",
    unless it was sent like that ("Movie 4K", "code -7").
  - *Two numbers that can be one* have to be sent as they are written, each of them alone is not enough (#408): with 1 and 912 sent,
    "1'912 bad blocks", "1 912", "1/912", "1-912" and "1;912" are dropped. It counts as one when only marks and no space, or only
    spaces, stand between them. No mark is trusted, as they mean different things in different countries. "Disk 1: 912", "1, 912" and
    "1 and 912" are two numbers. A letter without upper and lower case ("\u{2BC}", "万") is such a mark too.
  - *A day beside the name of a month* has to be a day that was sent. "Disk 1 may be failing" is no date: after a
    number "May" is a month only with a capital letter and a year behind or a word like "on" or "since" before; "march" and short forms need the
    capital letter.
  - *The one count a model may make*: a statement may say how many findings it names, as TMOP can check that. The number, in digits, has to stand
    directly before "problem(s)", "issue(s)" or "finding(s)" and be the number of different findings named. Not "2 current
    problems", "2 errors", "2 of 5 problems", "2 problems a day", nor what says how many there are in all ("only 2 problems", "at least 2 problems", "all 2 findings"), and not in an explanation, a next step or what was not measured.
  - *What TMOP sent* is read from the entry exactly as it was in the document (`SentFinding::entry`,
    `SentCandidate::entry`), so what was left out for size or privacy does not count. Figures of a finding are those of
    `text` outside curly quotes, "once" and "twice" too. TMOP writes every name in such quotes and none can
    close them (rule 57), so a figure in a name is not TMOP's. `count` gives no "N times": of a finding about how
    something is now it is a number of things. Figures of a candidate are `size_bytes`, `unchanged_days_at_scan` as days,
    `size` and `unchanged_for` (rule 206), and N of a reason that begins with TMOP's own words up to the age ("Not changed for
    N months"). Its name, its path and other reasons give none.
  - *The same figure*: the same number and the same unit. "1,912" is "1912", "2.20" is "2.2" and "14.0" is "14". "1,4"
    and any number with exactly three decimals never match: "14.000" is fourteen thousand for many. "%" is "percent",
    "15 months" is "15 mo" ("15 Mo" is not, a megabyte in French), "24 min" is "24 minutes". Only times, per cent, bytes ("B" too), KB, MB, GB, TB (as written: "Gb" is not
    "GB") and lengths of time are compared. Nothing is converted or rounded: "480 days" is not "16 months".
  - *What is checked is what is shown.* A text is read as it is, and once more with anything like an HTML tag taken for a
    space. Both have to pass, so "<about 40 GB>" is found and so is "40 <b>GB</b>". Characters written as numbers
    ("&#x31;") are read as themselves. An escape that TMOP writes for a hidden character in a name ("\u{200B}", rule 85) is
    read as that character, so its digits are no number. One of a visible character is left as text.
  - *In doubt it is not the same*: "14x", "14 ×", number words ("fourteen times"), a range (below), a
    rate ("14 times a day"), a word that compares after it ("14 days longer", "14 times its size"), two parts ("1 h 20 min"), a sign or
    another number beside it, or a factor glued to the next number ("30x5x", "3x30m"). "N times" passes only before a few plain words ("and", "on", "with"), and not in a
    text with a word of time anywhere ("in the last hour", "nightly", "Monday", "each", "at start"; but "failed to start 14 times" passes).
  - *A range* is no figure, also when both of its ends were sent: "40 to 60 %", "40-60 %", "40 % to 60 %", "3 up to 14 times". A
    figure after "to" is the end of one only when a number stands before the "to", with or without its unit ("up", "down", "close", "and" and a few more words may
    stand between), or when the sentence has a "from" with a number after it before the "to" ("from 40 % of its base clock to
    60 %"). Any other figure after "to" is compared like one after "at" or "by": "limited to 60 %", "up to 60 %". Two stay out: "to 14 times",
    which can be a factor like "by 14 times", and "up to 2 problems", which does not say how many there are.
  - *Known limits, kept though wrong*: what is said about the figure is not checked. "The clock rose to 60 %" passes when TMOP
    said "at most 60 %", and so do "it fell to 40 % from 60 %" and a range without a "from" and with other words before the "to"
    ("40 % of its base clock to 60 %") when both were sent. "Windows crashed 14 times"
    passes when the statement names a finding about an app that crashed 14 times, and so does "less than 14 times", "It grew 14 times", "93 % chance of failure" when 93 % is
    the wear, and "It grew 2.2 GB in 16 months" when these are the size and the age. "There are 2 problems in total" passes too. A
    statement that names two findings can swap their figures: one is 14 times, the other 3 times, and the text says it the other way
    round. A sentence of TMOP with two figures can be mixed up too: of a drive with 4 % spare and a limit of 10 %, "10 % spare left"
    passes. A plain number can be any of the entry: "124 bad blocks" when 124 is a code in it.
  - *Known to be dropped though correct*: "one 3 times", "14 times the same error", "14 times in the last week", "14 times" beside a name with a word of time in it ("Daily Backup"), "over two
    years", "2 TB" in the name of a drive, "three times"
    for "3 times", as a figure in words is not matched, "2 current problems" for two findings, and two right numbers without a word or a
    clear mark between them ("Disk 1 14 errors", "Disk 1—14 errors", "events 41/1001").
  - Invisible characters, full-width digits, Markdown marks and punctuation between number and unit do not
    hide an amount. No amounts are times as the document writes them ("2025-12-25T18:00:00Z"), model names
    ("i7-13700K", "5600G", "T14s"), and a number of things ("used by 2 programs"). Known limits
    (`src/assistant/amount.rs`), not found as an amount: other words in between ("40 more GB"), amounts without a number
    ("several days"), a rate without a unit ("2 a day"), letters of another script that look like a unit,
    unit words of other languages than English, some marks in between ("40 {GB}", "40 \GB", "15 · times", "15. times", an accent on its own), most single
    letters after a space ("2 A", "3 T", "40 G"), "4K" and "8K", and a reading before an unknown word that
    ends like a plural ("load at 92 spikes"). Their number still has to be one that was sent. Digits in keycaps
    are two numbers that can be one.
- **Rule 205, the model's summary of a clean-up is not shown.** It is free text about the whole list with no level of TMOP beside
  it, and a model writes "all are safe to remove" where TMOP calls none safe. Nothing here can check that. So the
  checked result has no text of it, only that there was one (`Explained::summary_not_shown`), and it is not counted as a
  text with a wrong number. TMOP writes that line itself. The schema still asks for it, so that the form of the
  answer stays as measured.
- **Rule 206, size and age are sent in TMOP's words too.** A candidate has `size` ("2.2 GB") after `size_bytes` and `unchanged_for`
  ("16 months") after `unchanged_days_at_scan`, from the functions the pages use (`format_bytes`, `age_text`), so
  a model can repeat them without converting. They are the same values, so nothing more is sent at any privacy
  level, they stay in a shortened entry, and without a reading of the age there are no words for it.
- **Rule 207, a missing explanation has one reason.** Of two entries for one candidate one is in `entries_dropped`. The other is the
  item, and only when it ends without a text because of a number is it in `explanations_dropped`, once.
- **Rule 214, the request says what the check drops.** For a diagnosis the model is told to write one statement for each finding,
  best without numbers, as TMOP shows the figures beside it. It is told what costs a statement: a number that is not in the
  text of the finding, a number in words, a time span, a rate and a total of problems. The test holds these words against
  the check of rule 130. The check does not rely on them: a model that ignores them loses the statement as before.
- **Rule 215, no list without an end.** A small model can go on with its next steps until the tokens are used up, and of an
  answer that was cut off nothing is shown. So the format of a diagnosis allows at most 12 statements, 3 next steps and 6
  entries of what was not measured (`maxItems`), and the instructions say the last two in words, for a service that gets
  no schema. A longer list does not cost the answer: the first 3 and 6 that may be shown are shown, and the rest is counted
  (`others_too_many`) and said. The test of the connection has a list with `maxItems` in its schema (rule 197), so a service that
  refuses that is asked without a schema.
- **Rule 131, an answer is plain, short text**: no invisible, control or direction characters, at most
  1,000 characters a text and 30 statements. An answer without the JSON asked for is "no checkable
  answer". To find it at most 1 MiB is read, of an answer of at most 256 KiB, 12 levels deep; a cancel
  ends it.
- **Rule 132, a chat can go on.** One tool call that cannot be read (no name, arguments that are no JSON object) does
  not take the others with it: it keeps its id, name and raw arguments and says why. A call without an id
  gets one with the number of the answer in it, so no two of a chat are the same as long as the caller
  counts its requests. `Debug` prints no arguments: they can hold what a server echoed. Fields that only the provider
  understands (a model's thinking, a signature) go back to it unchanged. They are never shown as an answer, but the
  preview has them, since it is the exact body.

The properties in `src/assistant/props.rs` check rules 120 to 132 with generated names, responses and answers.

### The address of the model and the settings

`src/assistant/address.rs` and `src/assistant/config.rs` are pure too: no name is looked up and nothing is
sent. The settings page and the panels use them.

- **Rule 162, one plain form per address.** Two programs can read an odd address differently, and then
  TMOP would say "this PC" while the data goes to another one. So only plain forms are taken: `http` or
  `https`, a name or an address, a port from 1 to 65535, a path of letters, digits and `-._~:`. Refused,
  with a fixed reason that quotes nothing: a user name, a query, a fragment, a backslash, a space or control
  character (a line break or other white space at the beginning or end has a reason of its own; plain
  spaces there do not count), a percent sign, anything outside ASCII, IPv4 that is not four plain decimal numbers
  (`127.1`, `0x7f.1`, `2130706433`, `0177.0.0.1`), IPv6 without brackets, with a zone or with an IPv4
  address in it (`::ffff:127.0.0.1`), a dot at the end of the name, names below `localhost`, addresses
  that belong to no single computer (multicast; `0.0.0.0` and `[::]`, on which a server listens, with a
  reason of their own), `.`, `..` and empty parts of a path, more
  than 512 bytes. What is taken has one written form (small letters, no default port, no slash at the
  end), and that form is what is sent to.
- **Rule 163, the place comes from the text alone.** *This PC* is `127.0.0.0/8`, `::1` or exactly
  `localhost`. *Your network* is `10/8`, `172.16/12`, `192.168/16`, `169.254/16`, `fc00::/7` and
  `fe80::/10`. Everything else is *the internet*: every other name, also one of a computer at home,
  and `100.64/10`, which an internet provider shares between its customers. (The Connections page calls that
  range "LAN", because private overlay networks use it. There it is only a label.)
- **Rule 164, a key goes only where it may.** Over https always; over plain http to this PC, with a warning to
  your network, never to the internet.
- **Rule 165, data that TMOP sends beyond this PC has a notice** with the host in its written form and the place. For
  an address on this PC there is none. A program there can pass the data on, such as Ollama with a cloud model. TMOP
  cannot see that, and the settings page says so.
- **Rule 166, the mode is never trusted alone.** `remote` in the settings is needed for every address that is
  not this PC. `local` with such an address is off, with the reason, and so is any mode without an address
  that is taken. An unknown mode is off.
- **Rule 167, a damaged field costs only itself.** Each field falls back alone and the other settings
  stay, as long as the parser can read the file as JSON. What it cannot read (`1e999`, a broken escape such
  as `"\ud800"`, more than about 128 levels) costs the whole file, as in every other section: it is renamed
  to `settings.json.corrupt.<time>` and TMOP starts with the defaults. Numbers are held to their limits (10 to 1,800 seconds, 256 to 16,384 tokens,
  the time of the last test to the year 9999). A level of
  privacy that is not known is `numbers`, and an unknown word for the tools is `off`.
- **Rule 168, no key in the settings.** The section has no field for one. An unknown field is dropped, and
  its name is not printed. Of an address that is refused only the reason is kept, since it could have a key
  in it. Known limits: a key typed where it does not belong is not recognised and is saved, as the host
  (then the notice shows it too) or a part of the path of an address, as the name of the model or of the
  preset, and the same in the remembered test (`probe.baseUrl`, `probe.model`). A key that somebody wrote
  into the file by hand stays there until TMOP saves its settings. The copies that TMOP sets aside,
  `settings.json.corrupt.<time>` and `settings.v12.bak`, are the original files: a key in one of them stays
  until somebody deletes that file.
- **Rule 169, a test counts only for what was tested.** The remembered result holds while the address (in
  its written form) and the model are the same.

Not covered: what the system makes of the name `localhost` (its hosts file can say something else).
The properties are in the `props` modules of the two files.

```sh
cargo test --locked --lib -- assistant::
```

### The network (`src/assistant/net/`)

Windows uses WinHTTP, Linux and macOS the program `curl`. Each test starts its own server on `127.0.0.1`
(one on `::1`) with a port the system chooses and an answer written by hand; no test sends anything elsewhere.
The same tests run on every system against that system's code. What decides them is an event at the
server or the kind of error, not a measured time.
The test for "nobody there" asks at the port of a client that was bound before it connected; on Linux a test goes through the
whole range of client ports to see that no connection to such a port reaches itself, as one to the port of any
other client can (#442). A test server that serves more than one request says `Connection: close`: WinHTTP keeps a
connection for the next request, also one of another session, which is lost when the server closes just then.

- **Rule 140, a request goes out as it is.** Method, address, headers and body arrive unchanged (all byte
  values, up to 256 KB and once 1.2 MB). Only `Host`, `Content-Length` and WinHTTP's `Connection` are added. The
  adapter sets `User-Agent: TMOP/<version>`, and a test compares the headers of the preview with those that arrive.
- **Rule 141, one request, one server.** No redirect is followed (301, 302, 303, 307, 308: a second server is not
  even connected to), no demand for a sign-in answered, no cookie kept.
- **Rule 142, a request to this PC or into your network uses no proxy**, over http and https. Only one to the
  internet may use the proxy of the system. The place of the checked address (rule 163) decides, not a second look at
  the host. That look is still made, but only to refuse: a host that rule 162 does not take, or one that does not fit
  the place, is not sent to. On Windows a test checks the value TMOP chooses for the session, for each place; a wrong
  argument in the `WinHttpOpen` call itself would not be noticed, since WinHTTP does not give it back. On Linux and
  macOS a real curl gets a proxy of the test through its environment. The test sees that requests to this PC and to
  `192.168.1.20`, `10.0.0.7` and `fd00::1` do not reach that proxy, and that one to the internet does. For the three
  private addresses curl is told to connect to the test's own server, so nothing goes into the network. Not tested: the
  proxy settings of a real system, and what a VPN or a router does with the request. A name at home such as `nas.local`
  counts as the internet (rule 163), so a request to it may use the proxy.
- **Rule 143, the key is only in the request.** Not in an error, and not on a command line or in an
  environment: on Linux a test reads `/proc` while curl runs and the server holds back its answer. On macOS this
  rests on the fixed command line `curl -q -K /dev/fd/N`.
- **Rule 144, a cancel ends a request at any point:** before the start, while waiting, in the middle of an
  answer, and while bytes come without a pause. The server sees the connection close.
- **Rule 145, the total time always holds**, also with a byte every 20 ms. The limit for the connection ends a
  TLS greeting nobody answers, and does not end a slow answer. On Windows the limits are also read back from WinHTTP.
- **Rule 146, at most 2 MB:** exactly the limit is an answer, one byte more and an endless body are the error.
- **Rule 147, a whole answer or a fixed error.** Any status with its body is an answer. A connection that closes
  before the announced length or the last chunk is an error, never a shorter body, and so is a length that is no
  number. Both a length and a `Transfer-Encoding`, an encoding other than `chunked`, or two lengths that differ are an
  error even when the answer is whole: WinHTTP and curl do not always tell when such a one is cut off.
- **Rule 148, what cannot be written as it is goes nowhere:** line breaks, a name or `#` in the address, `..` in
  its path, a port that is not 1 to 65535 in digits, a method other than `GET` and `POST`. The server sees no byte.
- **Rule 149, curl is under control.** The config file is read back by the rules of curl's own parser. It goes
  through a pipe of its own and the body through standard input: a curl that cannot open `/dev/fd/N` then has no
  address and sends nothing (tested with a number that is not open). An answer below 400 counts only when curl says
  it sent the whole body. A proxy that refuses a tunnel is "no connection". Only a `curl` in a whole path of PATH is started. `SSLKEYLOGFILE` and `QLOGDIR` are taken
  out of its environment, since with them it can write the secrets of a connection to a file, and so is
  `TMOP_ASSISTANT_KEY` (see also rule 187). The variables for a
  proxy and for certificates (`https_proxy`, `NO_PROXY`, `CURL_CA_BUNDLE`, `SSL_CERT_FILE`, `SSL_CERT_DIR`) stay on
  purpose, as company networks need them. No `.curlrc` counts. A curl that is missing or older than 7.63 is an error
  of its own (tested with scripts in its place), and one that is ended early is killed with all it started, and
  reaped.
- **Rule 150, only a right certificate gets the request.** `openssl s_server` on `127.0.0.1`, with certificates made
  for the test: a right one gets the request and its answer comes back, also when the server asks for a certificate
  of the client. One of an unknown authority, for another host or expired is "no connection", and the server decrypts
  no byte of the request. No certificate store is touched: curl gets the test's authority through
  `CURL_CA_BUNDLE`. On Windows the last two and the right one run with "unknown authority" ignored, a switch that
  exists only in tests, so a full trust chain is not tested there. That no such flag is set otherwise is read
  back from WinHTTP.
- **Rule 151, `Retry-After` is read as seconds or not at all.** curl writes all headers to standard
  error, before TMOP's own marks. A header with TMOP's own marks in it cannot change the status.
- **Rule 152, no other program gets an end of a pipe to curl**, whichever part of TMOP or of a library starts it. All
  four (config with the key, body, answer, status) are closed in every other program from the moment they exist: on
  Linux through `pipe2`, on macOS as named pipes opened with `O_CLOEXEC` whose name is gone before a byte is
  written. Tests check the mark on both ends, that no name stays, that TMOP keeps no end of the config pipe, and on
  macOS that all four pipes curl gets are of this kind, so one made in another way is noticed. That there is no
  moment without the mark is read in the sources of `std` and of the macOS kernel, not tested. curl in turn gets no
  descriptor of others, and a start that hangs ends with the total time or a cancel.
- **Rule 153, an answer without a status is not an answer.** curl before 7.66 takes any bytes for HTTP/0.9.

### The store for the key (`src/assistant/keystore/`)

Windows uses the Credential Manager, macOS the Keychain, Linux the Secret Service through the program
`secret-tool`. What the raw codes and outputs of all three mean is decided by pure functions (`raw.rs`), which
are tested on every system with made-up values.

- **Rule 170, the key stays in its place:** the system's store, memory, or the environment. No type, error or
  failed call shows a part of it in `{}` or `{:?}`. A test runs every call in a process of its own and reads what
  it printed, and another checks that the code of the module calls nothing that writes a log or a file.
- **Rule 171, one address, one key.** The id is made from a checked address: `https://host:port`, with the host in
  lower case, an IP address in its one usual form, and always a port. The path does not count. The scheme does: a key
  that was stored for https is not found for the same host and port over plain http. A host in any other form is
  refused and never changed into something that fits. This is about stored keys. The key from the environment
  belongs to no address: it goes to the one in the settings, http or https, where rule 164 lets a key go.
- **Rule 172, TMOP says where the key is, and it is true.** `TMOP_ASSISTANT_KEY` wins, then the system's store.
  Memory until TMOP closes is used only when TMOP cannot reach a store now. One that is locked, slow or failing at the
  start stays the store in use, and its calls give the error. On Linux a store that is not started and that nothing
  starts gives the same message as none, so an older key can still be in one while memory is used; a page has to
  say "cannot reach a key store now".
- **Rule 173, the environment is read only.** Its key is not copied into a store and cannot be changed or
  removed from TMOP. One that cannot be a key is an error, and the stored key is not used in its place. How it is
  read is rule 187.
- **Rule 174, "no key" is not an error, and an error is not "no key".** Errors are fixed words, at most with the
  number the system gave. On Windows the calls run in tests against a stand-in for the four system functions, which
  also sees that what was read is overwritten and freed once. On macOS a new key takes the place of the old one in two
  steps; when an old one is gone and the new one is not there, in whichever round, the error says so, also when
  several keychains had one and only some were removed.
- **Rule 175, `secret-tool` is under control.** Only one in a whole path of PATH is started. The key goes through
  standard input, never on the command line or in the environment, and without a line break, which would become part
  of it. Each run is ended after 60 seconds: `set` takes at most one minute, `get` and `open` two, `remove` three. When a
  change was begun and its end was not seen, the error says that the result is not known. It answers in the same way for a missing
  and for a locked key, so a second question tells them apart, and a key counts as removed only when it is gone.
  `LC_ALL=C` makes only its own messages English; those of the service come from another process. A key in a
  collection that was the default one earlier is not replaced (not tested). The tests use a shell script
  that behaves as the source of `secret-tool` says (the findings are at the top of `linux.rs`).
- **Rule 176, TMOP overwrites the copies it owns** before they are freed: each `Secret` with its spare room, the output
  of `secret-tool`, what `CredReadW` gave, and the data made for the Keychain. Not the data the Keychain gives,
  copies inside the libraries of the system and in the memory where the process environment was, the UTF-16 copy that
  Windows makes while the variable is read, the copy in the command that starts the new TMOP after an update, the key
  from the environment (it is kept until TMOP ends), what a text left behind when it grew before
  it became a `Secret`, and the header text for the network. A test sees that the overwriting is called and gives zeros,
  not that the compiler kept it; for that the writes are volatile.
- **Rule 177, tests keep away from the real store.** Two tests write to it, the second on macOS only, with made-up
  keys under names of their own ending in `.invalid`. Both remove their entries also when they fail, but not when they
  are killed. They run only with `TMOP_TEST_REAL_KEYSTORE=1`, which CI sets. The first makes a whole round trip.
  On Linux CI it runs twice: without a Secret Service, where it checks that the key is then kept in memory, and with a GNOME Keyring started for it, which it also locks
  (`TMOP_TEST_LOCK_KEYSTORE=1`; do not set this on your own desktop). On macOS it tells the Keychain not to show a
  dialog; if one is needed the test skips with the reason, and on CI it fails. The second test
  (`TMOP_TEST_SECOND_KEYCHAIN=1`; meant for CI, as it changes your list of keychains for a moment) puts an entry made by another
  program into a second keychain: `set` leaves only the new one, `remove` none. TMOP does not use `SecItemUpdate`,
  which would keep the access rights that the other program gave its entry.

- **Rule 187, the variable is read once and does not stay.** The first thing `main` does is to take
  `TMOP_ASSISTANT_KEY` out of the environment, before there is a thread or a child process. So no program TMOP starts
  inherits it ("Run new task", docker, ssh, `xdg-open`, curl, `wsl.exe`). One program gets it: the new TMOP after an
  update. The command-line modes (`--mcp`, `--dump`, `--version` and the others) take it out and do not keep it; a test
  goes through the list of all options, so a new one has to be put on one side. The tests run in processes of their own
  with made-up keys: a real child shows its environment before and after, and the command that a finished install leads
  to is looked at. That `main` makes the call first is read in its source text. On Windows `tests/mcp.rs` also reads the
  environment of the built program in `--mcp` mode while it runs: another variable is there and this one is not. Not
  covered:
  - A variable that is saved in the user's settings of Windows. Windows gives it to every program whose environment it
    builds itself: one started with "Run as administrator", or by the Explorer that is already running, also when TMOP
    asked for it. TMOP cannot stop that. This comes from how Windows works and was not tested.
  - What TMOP was started with can still be read: on Linux in `/proc/<pid>/environ`, by the same user and root. On macOS
    the same user can usually read it too; this was not checked on a Mac.
  - A TMOP that restarts as administrator is started by Windows and does not get the key from this one. If it finds no
    variable, it can use a stored key in its place.
  - In tray mode, a second start with the variable hands over to the TMOP that runs and ends. The key is not passed on.

The properties in `src/assistant/keystore/props.rs` check rules 171 and 174 with generated hosts, bytes and codes. That
every checked address has the id of its scheme, host and port is among the properties of `address.rs`.

```sh
cargo test --locked --lib -- assistant::keystore
```

### The parts together (`src/assistant/connect.rs`)

- **Rule 185, a request exists only for a checked address.** `Endpoint::new` takes an `Address` (rule 162) and no
  text, and refuses a key where rule 164 does. Only an `Endpoint` makes an `Outgoing`; it has the address, the place and
  the key of that endpoint, and its fields cannot be set or changed from other modules. The compiler checks this. For
  the tests of what the network refuses there is one more constructor, which exists only in tests.
- **Rule 186, one way in.** `connect` takes the settings, a key store and a network. It gives a connection to the address
  of the settings, or the reason why there is none. With a network that counts, nothing is sent when the assistant is
  off, the address is refused or the mode does not fit it (the key store is not asked either), when there is a key that
  may not go to the address, and when the key store gives an error. That error is kept and never becomes "no key". Of the
  stored keys, an address gets only the one for its scheme, host and port. The key from the environment belongs to no
  address and goes to the one in the settings, within rule 164. So one that is meant for https also goes over plain http
  to `192.168.1.20` when that is the address. A connection with a key that others can read on the way says so
  (`key_warning`), whichever place the key is from, and a page has to show it. A question that is already made is still
  sent after a switch to "off": a page has to check again right before it sends. A model on this PC without a key is asked without an
  `Authorization` header. Not checked by the compiler: other code in TMOP could still make an endpoint and a network by
  itself and so pass by the settings. Only the measurement program below does, which is no part of TMOP. Its addresses
  are checked too, and it has no key.

### The settings page (`src/ui/assistant/`, `src/assistant/probe.rs`)

What the page says and offers is decided by the functions in `words.rs`, which draw nothing. `state.rs` has the threads
for the key store and the test. The tests use a key store and a network that count, and draw the page without a window
to click and type in it.

- **Rule 196, off asks nobody.** With the assistant off, a refused address or a mode that does not fit it, every action
  of the page leaves both counts at zero, also while the page is drawn. After switching on, the key store is asked once
  for each address, and only when the key row is in view.
- **Rule 197, a test is fixed text, and each step is told as it is.** The four steps are the list of models, a short
  answer, a tool that does nothing, and an answer in JSON. All texts are fixed. Each step ends as ok with what was found,
  failed with its reason, or not run. Only an answer says that the model cannot do something: no call or a wrong call
  of the tool (one wrong call among right ones is enough), an answer that is not the JSON, or a refusal with 400 or 422.
  After a time-out, another error or no connection it is not known (`null` and `not_known` in the settings), or stays as
  an earlier test of the same address and model found it. Then it has the time of that test (`toolsAt`, `structuredAt`),
  and the page says that it is from an earlier one. A schema that the service refuses now is not kept from an earlier
  test. For the simple question an empty answer, one cut off at the token limit and one the model declines count as
  "no answer" too. After anything else nothing is saved for it.
  A result is green only when one test found that the model can do all of it. A list that failed is "could not be read" and does not stop the test. Two addresses
  that are taken but do not work have a note of their own: one without `/v1`, and one with `/chat/completions`. The test
  also finds out whether the service takes the switch against thinking (`noThinking`) and which name it has for the limit
  of the answer (`tokenField`); both are saved with the result. A model that thinks although the service took the switch is
  told as that (`thinksAnyway`).
- **Rule 198, a result belongs to what was tested.** A test that was cancelled, or whose address or model was changed
  while it ran, is not saved. A key that was stored or removed, or may have been, drops the
  saved result for its scheme, host and port, also one in the file that another TMOP made.
- **Rule 199, the notice in the header.** It is there exactly while the assistant is on and its address is not this PC.
  The readouts of the machine go before the host is shortened. Its text has at least 4.5:1 contrast in each built-in theme. In a window of 900 px the search keeps its smallest
  width, and of a long host the end stays.
- **Rule 200, a typed key does not stay.** After each action the saved settings, the debug output of the page and the
  drawn texts are searched for a made-up key. The field is empty after storing, for another scheme, host or port, when
  the assistant is switched off or its address does not fit the mode, and when the page is left; undo brings nothing back. Not covered: copies in the memory of egui and of the system
  while the key is typed or pasted, and the clipboard.
- **Rule 201, an answer of the key store is told as it is.** For each error the tests check what is known afterwards.
  When it is not known whether there is a key, the page says so and *Test* waits. "Keep it until TMOP closes" is
  offered after a failure and never chosen by itself. After that choice the page also says when the store of the system
  may still have an earlier key for the address.
- **Rule 202, two windows.** A TMOP that did not change this section saves the one that is in the file, so it does not
  bring back an address or a mode that another one has changed. The result of a test is written at once
  into the file as it is, only `probe`, and only when the file still has the same address and model. When the file is
  missing, damaged or from a newer TMOP, the end of a test writes nothing and the result is only on the page. A
  later save of another setting writes the file as every save does. *Send* on Candidates or Findings looks at the file once
  more: when another window has saved that the assistant is off, or another address, model or level, nothing is sent and
  those settings hold here too. When the file cannot be read, or a change made here is still to be saved, this window goes
  by its own settings. The *Test* does not look; it sends only fixed text.

### The questions of the pages (`src/assistant/ask.rs`, `src/ui/assistant/asking.rs`, `panel.rs`, `panel_words.rs`)

*Explain with the assistant* on Candidates and *Diagnose with the assistant* on Findings. `ask.rs` goes the whole way of
one question without a window, `asking.rs` has its thread and state, `panel_words.rs` the sentences, and `panel.rs` draws
them. The tests use a key store, a network and a PC that are made up and count.

- **Rule 208, nothing is sent before *Send*, and what is sent was shown.** While the assistant is off there is no button,
  panel, marked finding, thread, look at the key store or request. Opening a panel prepares the request and sends nothing. The panel says
  where it goes, the model, the privacy level, how many entries are in it and what was left out, what TMOP could not read,
  and a warning when the key goes over plain http. *What is sent?* shows the first line, the headers with the key hidden,
  and the body. The buttons are in a row that is always in view, also where little of the panel is. The level that the panel names is taken from the data of the request, and tests read the bytes at each level. The same request is kept and sent; a test compares the body on the screen with the one the network got.
- **Rule 209, only a tested model is asked, with the measured size.** Without a test in which this model answered at this
  address, there is no *Send* and nothing of the PC is read. What the test could not find out does not stop a question. A
  request has at most 7,500 characters, as in the measurement below: Ollama has room for 4,096 tokens unless it is told
  otherwise, and cuts the rest without a word.
- **Rule 210, the pages and `--mcp` give the same.** The data of a question comes from the functions of the tools, behind the same
  privacy gate, and a test compares both at every level. At *Numbers* there is no list of candidates, so the panel says
  that nothing can be sent. Without the names to replace, only *Numbers* sends anything.
- **Rule 211, an answer changes nothing.** The question has a copy of the list, and the panel cannot reach the page's list,
  its ticks or its levels. TMOP's level stands with each explanation, and a suggestion that was set back says so. The
  panel counts the texts that are not shown, with the reasons. An answer that cannot be checked, is cut off or was
  stopped by a filter is one sentence of TMOP and no word of the model. The words of a refusal are not shown here. What a server
  wrote with an error is on a line of its own, cut to 200 characters, with a label that TMOP did not check it, here and in the test.
- **Rule 212, one question at a time, about what is there now.** The two panels and the test share one request; the others say
  what they wait for. A change of the settings, of the key or of the list before *Send* makes the prepared request worth
  nothing. Another address or model while it runs, switching off and closing TMOP cancel it, and an answer that comes later is
  dropped. Closing TMOP waits at most one second for all requests together. Closing the panel or leaving the page keeps a request and
  an answer. An answer about an earlier list says so.
- **Rule 213, what was not read is said by TMOP.** Folders, categories and sources that were not read in full, candidates that are gone and candidates TMOP could not look at stand in the
  panel before the question and with the answer, also when there is no answer. Under each statement is TMOP's own finding, and a click shows it in the
  list. No finding, or no statement that can be shown, is never told as "no problems".

Not covered by a test: the two pages as a whole (what they do with the button, the panel and what is pressed there is in functions with tests), and what a model on the internet answers.

`examples/assistant_panel` asks a model on this PC both questions about made-up data and prints the requests and what is
left of the answers. It has no key.

```sh
cargo test --locked --lib -- assistant::ask ui::assistant
cargo run --example assistant_panel -- http://127.0.0.1:11434/v1 <model>
```

`--assistant-test` is only for pictures: with `--screenshot=` it presses *Test* once. Such a run has an empty key store
in memory; it never asks the one of the system and does not use `TMOP_ASSISTANT_KEY`.

`examples/assistant_probe` runs the same test against a model on this PC and prints each step. It has no key.

```sh
cargo test --locked --lib -- ui::assistant assistant::probe
cargo run --example assistant_probe -- http://127.0.0.1:11434/v1 <model>
```

### The measurement program (`examples/assistant_eval`)

It asks a model on this PC about made-up cases and counts what comes back. How to run it:
[Measuring a model for the assistant](#measuring-a-model-for-the-assistant). Its parts are in
`examples/assistant_eval/eval/`, which the example and the test target `tests/assistant_eval.rs` both include,
so nothing of it is in the library or in TMOP. The tests send nothing: responses are queued, and the clock is made up.

- **Rule 178, only a model on this PC is asked, and never with a key.** An address that `Address::parse` does not
  place on this PC is refused before a request is made. There is no option for a key, and an unknown
  option is refused without its value.
- **Rule 179, a case holds only what TMOP could have read.** A file has events, devices, health figures and
  files of a scan, all made up. They go through TMOP's own decoders, rules and privacy gate. The test
  checks for all 30 that the key ids are sent and still mean the same finding or level, that the size
  holds, that only the two cases meant for it are trimmed, and that text of the PC is only in `pc_text`.
  A file with a mistake stops the run before anything is sent.
- **Rule 180, the measured path is TMOP's own.** Request, adapter, `exchange`, transport and check of the answer are
  those of the library; the program has no copy of a prompt or a check. The form of an answer is checked against the schema
  that was sent.
- **Rule 181, a failure is a failure.** An error, a cut-off answer (also one that can be read) and an answer that
  is not the JSON asked for have no statement, miss all their key findings and do not match the schema. In the
  median they count as slower than every answer. A case in which TMOP asks nothing is in no figure.
- **Rule 182, a bar is reached exactly or not at all.** Shares are compared as whole numbers and cut, not rounded, when
  shown. What was not measured (a share of nothing) is never a pass.
- **Rule 195, a broad statement does not reach the bar.** A statement is broad when it names more than three findings, or all
  of them when there are at least three. No case has more than three key findings, so a statement about the key ones only is not
  broad unless there is nothing else. Recall is counted with and without the broad ones, and the bar uses the count without.
  Two of two are not broad, as one cause for two findings is what a diagnosis is for; so "two problems were recorded" still
  counts in a case with two findings (so does "2 problems", rule 130).
- **Rule 183, the report says what it does not say.** Only a run of all cases to the end has a verdict. What was not
  measured is listed in every report.

```sh
cargo test --locked --test assistant_eval
```

Not covered: `main.rs` (reading the clock, writing the two files). The CI jobs for macOS and Linux aarch64 build only the
library's tests, so this target runs on Windows and Linux x86_64.

## Measuring a model for the assistant

This says how well a local model does the assistant's two tasks, explaining clean-up candidates and a
diagnosis (#342). Start the server first (for example Ollama) with the model already there; the program
downloads and changes nothing. Then, from the repository root:

```sh
cargo run --release --example assistant_eval -- --base http://127.0.0.1:11434/v1 --model NAME
cargo run --release --example assistant_eval -- --base http://127.0.0.1:11434/v1 --model NAME --only diagnose-service   # one case
```

It takes one case after the other and writes two files after each, by default in `target/assistant-eval/`:
the report (`NAME.md`) and the rows with the model's answers (`NAME.json`). `--help` lists the other options.

- **The bar:** at least 95 % of the answers match the schema, evidence precision is at least 90 %, recall of the
  key findings at least 70 %, and the median time is under 60 s. Each line passes or fails on its own; the model
  passes with all four.
- **Evidence precision** is about ids that exist, not about whether a sentence is right. A general sentence that
  names every id gets full marks here, so read some of the answers in the JSON file, above all of the cases with
  `hostile`, `unread` and `tempting` in their name.
- **Recall** counts a key finding only when TMOP would show the text about it. It is there twice: with all statements, and
  without broad ones (rule 195), which the bar uses. A large difference means that the model names everything in one sentence.
- **Dropped for a figure TMOP did not send** (rule 130) is how often the model wrote an amount of its own, also one it
  converted (days to months). The line below it is the same for numbers without a unit. These texts lower the recall too.
- **Summaries of a clean-up** are never shown (rule 205). The line says how many answers had one.
- **Suggestions set back** is how often the model wanted to be less careful than TMOP. TMOP stops each of them; a model
  that does it often is still a poor choice.
- **Thinking is off** (`reasoning_effort: "none"`), as it uses up the tokens of the answer. `--effort low` or another
  word measures with it, `--effort default` leaves the field out for a server that refuses it.
- **The context of the model** has to hold the question and the answer. Ollama gives 4,096 tokens unless it is told
  otherwise and cuts a longer question without a word, so a request has at most 7,500 characters here
  (`--max-chars`). The report names the longest question with its answer in tokens.

Results of two models can be compared only with the same cases, options and prompt version. All three are in the
JSON file or the report.

## Measuring coverage

CI measures it (`.github/workflows/coverage.yml`): the same tests as `cargo test --locked`, on
Windows and Linux, on pushes to main that touch code, and by hand for any branch. It is report only: it
has no target and never fails a pull request, not even when the coverage tooling itself fails (a
download error, say): the job stays green and its summary and a warning say that coverage was not
measured in that run. The job summary has line coverage per module, and
the lcov and HTML reports are attached as an artifact (`coverage-Windows`, `coverage-Linux`).
The tests that need root (see above) are not part of the coverage run.

Locally (needs `cargo install cargo-llvm-cov --locked` and `rustup component add llvm-tools-preview`):

```sh
cargo llvm-cov --locked --html --open                     # run the tests, open the HTML report
cargo llvm-cov --locked --lcov --output-path lcov.info    # lcov file
pwsh scripts/coverage-summary.ps1 -Lcov lcov.info         # the per-module table CI shows
```

Numbers are per OS and must not be added together: a line behind `#[cfg(windows)]` is only
counted on Windows.

## Baseline

There is no coverage target yet. These are the starting figures, line coverage from the first CI
run (2026-12-13, commit `4307061`).


| Module | Windows | Linux |
|---|--:|--:|
| src/docker/ | 56.2 % | 72.8 % |
| src/engine/ | 70.4 % | 89.0 % |
| src/fonts/ | 91.7 % | 97.8 % |
| src/metrics/ | 89.2 % | 92.8 % |
| src/platform/ | 85.0 % | 76.4 % |
| src/pro/ | 87.4 % | 86.9 % |
| src/process/ | 92.2 % | 92.4 % |
| src/terminal/ | 95.4 % | 95.4 % |
| src/tray/ | 79.7 % | 94.3 % |
| src/ui/ | 42.4 % | 42.6 % |
| src/alerts.rs | 95.3 % | 95.3 % |
| src/cli.rs | 86.8 % | 99.2 % |
| src/fonts.rs | 97.7 % | 99.4 % |
| src/icon.rs | 75.4 % | 75.4 % |
| src/launch.rs | 95.5 % | 98.4 % |
| src/lowpower.rs | 99.3 % | 99.3 % |
| src/main.rs | 13.6 % | 43.9 % |
| src/palette.rs | 94.9 % | 94.9 % |
| src/screensaver.rs | 100.0 % | 100.0 % |
| src/settings.rs | 92.0 % | 92.0 % |
| src/shot.rs | 70.5 % | 70.1 % |
| src/skin.rs | 87.9 % | 88.4 % |
| src/startup.rs | 67.8 % | 72.7 % |
| src/taskmgr.rs | 57.8 % | 47.3 % |
| src/update.rs | 75.8 % | 82.2 % |
| **Total** | **64.7 %** | **66.9 %** |

Lines are lines the compiler produced code for (`DA` records in the lcov file); `cargo llvm-cov`'s
own line total differs by a few tenths of a percent. Why the OSes differ: the Windows runner's
Docker engine runs Windows containers, so the live Docker tests skip there (`src/docker/`); on
Linux they really run, and the Linux figure for `src/docker/` counts them (checked for #264: the
18 Docker tests ran in every Linux run on main, and since then the coverage job requires them;
72.9 % on Linux and 56.5 % on Windows on 2026-12-14, commit `12e0a59`); `src/engine/`,
`src/tray/` and `src/taskmgr.rs` have large Windows-only or Linux-only parts; `src/ui/` is about
42 % on both. The three large modules with the lowest coverage are `src/ui/` (about 23,000
lines), `src/docker/` (4,100 lines; 56 % on Windows, 73 % on Linux) and, on Windows,
`src/engine/` (70 %).
