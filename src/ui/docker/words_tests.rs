use super::*;
use std::time::Instant;

fn marked(text: &str) -> bool {
    text.starts_with('\u{ab}')
}

/// The code of a source file without its tests.
fn code(source: &str) -> &str {
    source.split("\nmod tests").next().unwrap()
}

/// The strings with a space in a source file, with "x" at the places that are filled in.
fn sentences(source: &str) -> Vec<(&str, String)> {
    let lines = code(source).lines().filter(|l| !l.trim_start().starts_with("//"));
    let texts = lines.flat_map(|l| l.split('"').skip(1).step_by(2)).filter(|t| t.trim().contains(' '));
    texts
        .map(|t| {
            let filled = t.split('{').enumerate().fold(String::new(), |all, (i, p)| if i == 0 { p.into() } else { format!("{all}7{}", p.split_once('}').map_or(p, |(_, rest)| rest)) });
            (t, filled)
        })
        .collect()
}

/// Every sentence in the code that talks to an engine, to WSL or to Docker is one the page has words for, or is written down here
/// as something else. So a new one is found.
#[test]
fn no_sentence_of_the_backend_is_without_words() {
    const OTHER: &[&str] = &[
        // Parts of a sentence that is in the other tests here.
        "remove image", "remove network", "build cache entries", "build cache", "{done} {name}", "{name} is already {state}", "Could not {verb} {name}: {}", "{verb} {}", ", {}", "1 {noun}", "{n} {noun}s",
        // Labels with a function of their own ([`restart`], [`start_hint`]) and names.
        "Unless stopped", "On failure", "Start Docker Desktop (its default socket links /var/run/docker.sock)", "Start Docker Desktop", "Docker (rootless)", "Docker Desktop",
        // Commands, scripts and what programs write for TMOP to read.
        "sudo systemctl start docker", "systemctl --user start docker", "systemctl --user start podman.socket", "colima start", "orb start", "sudo usermod -aG docker $USER",
        "command -v grep >/dev/null || exit 127", "$leaves $p", "$sent${leaves# } ", "if command -v bash >/dev/null 2>&1; then exit 0; else exit 1; fi", "LC_ALL=C ls -la -- ", "advfirewall firewall delete rule name=", "{exe} {args}", "--install --no-distribution",
        "executable file not found", "no such file or directory", "os error 13", "os error 2)", "os error 111", "os error 61", "Download complete", "Pull complete", "Already exists",
        "{first} {day} {third}", "{first} {time}", "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        // Written into the terminal, the registry and Docker's own files.
        r"\r\n[session ended: {text}]\r\n", "TMOP engine relay", "TMOP engine", "Current DOCKER_HOST based configuration",
        // The action of a menu nobody draws, and mistakes in the code.
        "Down (with volumes)", "not a plain action", "not a Docker action", "json object serializes", "invalid SDDL {sddl}: {e}", "not started in a test",
        // The error of a file that is no engine, after "could not unpack the engine".
        "archive expands beyond {limit} bytes",
        // Rust between two characters in quotes.
        "' => {", "' => break,", r"' | '\\' | '$' | '`') => {", "' => quote = None,", r"') | Some('\\')) => {",
    ];
    let sources = [
        ("backend", include_str!("../../docker/backend.rs")),
        ("client", include_str!("../../docker/client.rs")),
        ("context", include_str!("../../docker/context.rs")),
        ("exec", include_str!("../../docker/exec.rs")),
        ("files", include_str!("../../docker/files.rs")),
        ("local", include_str!("../../docker/local.rs")),
        ("logs", include_str!("../../docker/logs.rs")),
        ("run", include_str!("../../docker/run.rs")),
        ("stack", include_str!("../../docker/stack.rs")),
        ("asset", include_str!("../../engine/asset.rs")),
        ("http", include_str!("../../engine/http.rs")),
        ("manager", include_str!("../../engine/manager.rs")),
        ("winreg", include_str!("../../engine/winreg.rs")),
        ("wsl", include_str!("../../engine/wsl.rs")),
        ("wslconfig", include_str!("../../engine/wslconfig.rs")),
    ];
    let (mut seen, mut other, mut without) = (0, std::collections::BTreeSet::new(), Vec::new());
    for (file, source) in sources {
        for (text, filled) in sentences(source) {
            if OTHER.contains(&text) {
                other.insert(text);
                continue;
            }
            // A sentence whose first word is filled in ("{what} failed") is said by a function of Windows.
            let ways = [filled.clone(), filled.replacen('7', "CreateEventW", 1)];
            let known = |t: &String| marked(&said(Lang::Marked, t)) || marked(&pull_status(Lang::Marked, t)) || counts(Lang::Marked, t).is_some();
            if ways.iter().any(known) {
                assert_eq!(said(Lang::En, &filled), filled);
                seen += 1;
            } else {
                without.push(format!("{file}: {text}"));
            }
        }
    }
    assert!(without.is_empty(), "no words for {without:#?}");
    assert!(seen > 130, "only {seen} sentences were found");
    assert_eq!(other.len(), OTHER.len(), "one is not in the sources any more");
}

/// What the notices of the backend look like once their names are in them.
#[test]
fn sentences_in_german() {
    let de = |english: &str| said(Lang::De, english);
    for (english, german) in [
        ("Removed image nginx:latest", "Image nginx:latest entfernt"),
        ("Removed web", "Entfernt: web"),
        ("Removed 1 container, 2 networks, 1 volume", "Entfernt: 1 Container, 2 Netzwerke, 1 Volume"),
        ("Started 3 containers", "Gestartet: 3 Container"),
        ("web is already running", "web wird bereits ausgef\u{fc}hrt"),
        ("Pruned 3 images, reclaimed 1.5 MB", "Images: 3 entfernt, 1.5 MB freigegeben"),
        ("Pruned 2 build cache entries", "Eintr\u{e4}ge im Build-Cache: 2 entfernt"),
        ("No volumes to prune", "Volumes: nichts zu entfernen"),
        ("Could not remove image nginx: conflict", "Image nginx konnte nicht entfernt werden: conflict"),
        ("could not start wsl.exe: gone (rollback also failed: relay did not stop)", "wsl.exe konnte nicht gestartet werden: gone (R\u{fc}ckg\u{e4}ngigmachen ebenfalls fehlgeschlagen: Das Relay wurde nicht beendet)"),
        ("WSL check failed: wsl.exe timed out after 15 s", "Pr\u{fc}fung von WSL fehlgeschlagen: wsl.exe hat nach 15 s nicht geantwortet"),
        ("ResetEvent failed: x (0x80070005)", "ResetEvent fehlgeschlagen: x (0x80070005)"),
        ("relay did not stop; cannot delete C:\\a b: x", "Das Relay wurde nicht beendet; C:\\a b l\u{e4}sst sich nicht l\u{f6}schen: x"),
    ] {
        assert_eq!(de(english), german);
        assert_eq!(said(Lang::En, english), english);
    }
    // What the engine itself says is shown as it is, and never in part.
    for engine in ["OCI runtime exec failed: exec failed: unable to start", "driver failed programming external connectivity", "relay did not stop; and something else", "No such container: web"] {
        assert_eq!(de(engine), engine);
    }
    assert_eq!([pull_status(Lang::De, "Pulling nginx:latest"), pull_status(Lang::De, "Pulled nginx:latest")], ["nginx:latest wird heruntergeladen", "nginx:latest heruntergeladen"]);
    for engine in ["Pulling from library/nginx", "Pulling fs layer", "Status: Downloaded newer image for nginx:latest"] {
        assert_eq!(pull_status(Lang::De, engine), engine);
    }
}

/// The labels the page has a function for say in English what the backend says.
#[test]
fn labels_are_the_ones_of_the_backend() {
    let backend = code(include_str!("../../docker/backend.rs"));
    let labels = backend.split("fn progress_label").nth(1).unwrap().split("\n}\n").next().unwrap();
    let dialogs = include_str!("dialogs.rs").split("fn stack_progress").nth(1).unwrap().split("\n}\n").next().unwrap();
    let mut seen = 0;
    for what in [labels, dialogs].into_iter().flat_map(|c| c.split('"').skip(1).step_by(2)) {
        assert_eq!(busy(Lang::En, what), what);
        assert!(marked(busy(Lang::Marked, what)), "{what}");
        seen += 1;
    }
    assert!(seen >= 13, "{seen}");
    for what in ["containers", "images", "volumes", "networks", "build cache entries", "build cache"] {
        assert!(backend.contains(&format!("\"{what}\"")), "{what}");
        assert_eq!(objects(Lang::En, what), what);
        assert!(marked(&objects(Lang::Marked, what)));
    }
    for r in Restart::ALL {
        assert_eq!(restart(r).show(Lang::En), r.label());
    }
    for k in [Kind::Docker, Kind::Rootless, Kind::Podman, Kind::DockerDesktop, Kind::Colima, Kind::OrbStack] {
        assert_eq!(start_hint(Lang::En, k), k.start_hint());
        // A command is not translated.
        assert_eq!(marked(&start_hint(Lang::Marked, k)), k.start_hint().starts_with("Start "));
    }
}

#[test]
fn ages_counts_and_alerts_are_the_ones_of_the_backend() {
    let now = 1_800_000_000;
    for s in [-5, 0, 59, 60, 119, 120, 3599, 3600, 7200, 86_399, 86_400, 172_800, 90_000_000] {
        assert_eq!(age(Lang::En, now - s, now), crate::docker::model::format_age(now - s, now));
    }
    assert_eq!([age(Lang::De, now - 86_400, now), age(Lang::De, now - 200, now)], ["vor 1 Tag", "vor 3 Minuten"]);
    let some = [None, Some(0), Some(3)];
    for running in some {
        for paused in some {
            for all in some {
                let info = EngineInfo { containers: all, containers_running: running, containers_paused: paused, containers_stopped: all, ..Default::default() };
                assert_eq!(by_state(Lang::En, &info), info.containers_by_state());
                assert_eq!(running_of_all(Lang::En, &info), info.containers_running_of_all());
            }
        }
    }
    for kind in [AlertKind::UnexpectedExit { code: 137 }, AlertKind::OomKilled, AlertKind::RestartLoop] {
        let a = Alert { kind, container: "web".into(), context: "made".into(), at: Instant::now() };
        assert_eq!(alert(Lang::En, &a), crate::docker::notify::alert_text(&a));
        let (title, text) = alert(Lang::De, &a);
        assert!(text.contains("web (made)") && title != alert(Lang::En, &a).0);
    }
}
