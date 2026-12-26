//! Helpers for tests that need a reachable Docker engine.
//!
//! These tests create containers on a real engine, so they only run when asked for, with
//! `TMOP_DOCKER_TESTS=1` (#349). Otherwise, or when no local engine answers, they return early
//! (skip, with a line on the terminal), so a plain `cargo test` never touches an engine; with
//! `TMOP_TEST_REQUIRE_DOCKER` set they fail instead (see `tmop::testenv`). Test objects are
//! named `tmop-test-*` and removed afterwards; one that cannot be removed fails the test.

#![allow(dead_code)]

use bollard::errors::Error;
use bollard::query_parameters::{CreateImageOptionsBuilder, InspectContainerOptions, InspectImageOptions, RemoveContainerOptionsBuilder};
use bollard::Docker;
use futures_util::StreamExt;
use std::io::Write as _;
use std::time::Duration;
use tmop::docker::{client, context};

/// Image used for throwaway test containers.
pub const TEST_IMAGE: &str = "busybox:stable";

/// The variable that switches the Docker tests on. Only the value `1` does.
pub const ENABLE: &str = "TMOP_DOCKER_TESTS";

/// Connects to the first reachable local context running Linux containers ([`TEST_IMAGE`]
/// is a Linux image) the way TMOP does (connect, negotiate the API version), or returns `None`:
/// the test skips, and says why on the terminal. Without [`ENABLE`] set to `1` it skips before
/// it looks for any engine. With `TMOP_TEST_REQUIRE_DOCKER` set (the Linux
/// CI job) it fails instead, naming what each context answered.
pub fn engine() -> Option<(tokio::runtime::Runtime, Docker)> {
    if !std::env::var_os(ENABLE).is_some_and(|v| v == "1") {
        let why = format!("Docker tests are off; set {ENABLE}=1 to run them (they create containers on the local engine)");
        tmop::testenv::skipped(tmop::testenv::DOCKER, &why);
        return None;
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    let mut tried = Vec::new();
    for ctx in context::default_contexts() {
        if ctx.is_remote() {
            tried.push(format!("{}: remote, not used", ctx.name));
            continue;
        }
        let conn = match client::connect(&ctx.endpoint) {
            Ok(c) => c,
            Err(e) => {
                tried.push(format!("{} ({}): {e}", ctx.name, ctx.host_label()));
                continue;
            }
        };
        let answer = rt.block_on(async {
            let docker = tokio::time::timeout(Duration::from_secs(5), client::negotiate(conn.docker.clone()))
                .await
                .map_err(|_| "no answer within 5 s".to_string())?
                .map_err(|e| client::connect_error(&ctx.endpoint, &e))?;
            let info = tokio::time::timeout(Duration::from_secs(5), docker.info())
                .await
                .map_err(|_| "info: no answer within 5 s".to_string())?
                .map_err(|e| format!("info: {e}"))?;
            Ok::<_, String>((docker, info.os_type))
        });
        match answer {
            Ok((docker, os)) if os.as_deref() == Some("linux") => {
                tmop::testenv::ran(tmop::testenv::DOCKER);
                return Some((rt, docker));
            }
            Ok((_, os)) => tried.push(format!("{} ({}): engine runs {} containers", ctx.name, ctx.host_label(), os.unwrap_or_default())),
            Err(e) => tried.push(format!("{} ({}): {e}", ctx.name, ctx.host_label())),
        }
    }
    let why = format!("no Docker engine with Linux containers reachable [{}]", tried.join("; "));
    tmop::testenv::skipped(tmop::testenv::DOCKER, &why);
    None
}

/// Pulls `TEST_IMAGE` through the engine when it is missing.
pub async fn ensure_image(docker: &Docker) -> Result<(), String> {
    if docker.inspect_image(TEST_IMAGE, None::<InspectImageOptions>).await.is_ok() {
        return Ok(());
    }
    let opts = CreateImageOptionsBuilder::default().from_image(TEST_IMAGE).build();
    let mut stream = docker.create_image(Some(opts), None, None);
    while let Some(item) = stream.next().await {
        item.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Unique suffix for test object names. The counter keeps tests that start in the same
/// millisecond (they run in parallel) from getting the same name.
pub fn suffix() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{}-{n}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0))
}

/// Removes a container (force) and checks that it is gone. When it is not, says so on stderr,
/// with the command that removes it by hand, and returns false: pass the outcome of all
/// removals to [`assert_removed`].
#[must_use]
pub async fn remove_container(docker: &Docker, name: &str) -> bool {
    let opts = RemoveContainerOptionsBuilder::default().force(true).v(true).build();
    let removed = docker.remove_container(name, Some(opts)).await;
    // A removal another caller started may take a moment to finish.
    let mut left = String::new();
    for _ in 0..20 {
        match docker.inspect_container(name, None::<InspectContainerOptions>).await {
            Err(Error::DockerResponseServerError { status_code: 404, .. }) => return true,
            Ok(_) => left = "it still exists".into(),
            Err(e) => left = format!("cannot tell whether it still exists: {e}"),
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if let Err(e) = removed {
        left = format!("{left}; remove: {e}");
    }
    // Straight to stderr, so the line shows even when the test's output is captured.
    let _ = writeln!(std::io::stderr(), "LEFT BEHIND: test container {name} was not removed ({left}). Remove it by hand: docker rm -f {name}");
    false
}

/// Fails the test when a container was left behind. Meant for the end of a `Drop`: it does not
/// panic while the test is already panicking, which would abort the whole test run.
pub fn assert_removed(all_removed: bool) {
    if !all_removed && !std::thread::panicking() {
        panic!("a test container was left behind, see the LEFT BEHIND line above");
    }
}
