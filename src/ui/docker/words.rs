//! The words of the Docker page for what the Docker backend and TMOP's own engine say in English: their notices, errors and
//! steps, and why an engine cannot be reached. The backend, its logs and the CLI keep the English, only the page says it in the
//! language (#398, rule 251). What the engine, WSL or the system itself answers stays as it is.

use crate::docker::backend::{Alert, AlertKind};
use crate::docker::local::Kind;
use crate::docker::model::{ContainerState, EngineInfo};
use crate::docker::run::Restart;
use crate::i18n::{label, said_in_english, Id, Label, Lang, PROGRAMS};
use crate::tr;

/// What the backend and the engine say, a specific sentence before a general one.
const SENTENCES: &[Id] = &[
    Id::said_rollback, Id::said_runtime, Id::said_worker, Id::said_no_context, Id::said_unknown_context, Id::said_five_seconds,
    Id::said_context_read_only, Id::said_removed_image, Id::said_removed_volume, Id::said_removed_network, Id::said_already_running,
    Id::said_already_stopped, Id::said_no_remove_image, Id::said_no_remove_volume, Id::said_no_remove_network, Id::said_no_prune, Id::said_no_worker,
    Id::said_no_docker, Id::said_no_start, Id::said_no_stop, Id::said_no_restart, Id::said_no_kill, Id::said_no_pause, Id::said_no_resume,
    Id::said_no_remove, Id::said_nothing_to_prune, Id::said_none_removed, Id::said_pruned_size, Id::said_pruned, Id::said_started, Id::said_stopped,
    Id::said_restarted, Id::said_killed, Id::said_paused, Id::said_resumed, Id::said_removed, Id::said_no_tls, Id::said_no_pipes,
    Id::said_no_sockets, Id::said_no_ssh, Id::said_ssh_exited, Id::said_ssh_time, Id::said_no_port, Id::said_host_empty, Id::said_no_pipe_path,
    Id::said_no_socket_path, Id::said_host_unsupported, Id::said_ssh_port, Id::said_ssh_host, Id::said_ssh_user, Id::said_denied_group,
    Id::said_denied, Id::said_no_socket, Id::said_no_answer, Id::said_not_in_time, Id::said_no_shell, Id::said_shell_read_only, Id::said_closed,
    Id::said_not_attached, Id::said_exit_code, Id::said_connection_closed, Id::said_no_command, Id::said_local_path, Id::said_ls_killed,
    Id::said_ls_code, Id::said_folder_too_large, Id::said_no_handle, Id::said_archive_empty, Id::said_archive_escapes, Id::said_argument,
    Id::said_option, Id::said_option_no_value, Id::said_option_value, Id::said_restart_and_rm, Id::said_policy, Id::said_retries, Id::said_label,
    Id::said_memory, Id::said_cpus, Id::said_port, Id::said_volume, Id::said_name_twice, Id::said_image_not_local, Id::said_not_stopped,
    Id::said_compose_exit, Id::said_cannot_open, Id::said_cannot_read, Id::said_checksum, Id::said_url, Id::said_url_scheme, Id::said_http,
    Id::said_no_create, Id::said_no_move, Id::said_write_failed, Id::said_download_short, Id::said_too_large, Id::said_unsupported,
    Id::said_worker_stopped, Id::said_not_installed, Id::said_no_profile, Id::said_no_docker_folder, Id::said_folder_not_empty, Id::said_relay_stop,
    Id::said_context_taken, Id::said_no_downloads, Id::said_cannot_create, Id::said_cannot_write, Id::said_cannot_delete, Id::said_wsl_started,
    Id::said_no_exe, Id::said_firewall, Id::said_engine_tool, Id::said_no_relay, Id::said_relay_log, Id::said_not_confirmed, Id::said_wsl_old,
    Id::said_wsl_check, Id::said_step_download, Id::said_step_download_size, Id::said_step_verify, Id::said_step_unpack, Id::said_step_import,
    Id::said_step_wsl, Id::said_step_start, Id::said_step_context, Id::said_step_copy, Id::said_step_upgrade, Id::said_checksum_file,
    Id::said_no_unpack, Id::said_unsafe_folder, Id::said_set_up_here_warning, Id::said_distro_taken_warning, Id::said_setup_cancelled,
    Id::said_set_up, Id::said_refusing_delete, Id::said_nothing_to_remove, Id::said_distro_left, Id::said_engine_removed, Id::said_removal_failed,
    Id::said_update_state, Id::said_up_to_date, Id::said_update_cancelled, Id::said_updated, Id::said_no_copy, Id::said_no_copy_file,
    Id::said_not_json, Id::said_default_on, Id::said_default_off, Id::said_user_cancelled, Id::said_no_elevated, Id::said_no_wsl, Id::said_wsl_wait,
    Id::said_wsl_time, Id::said_wsl_tool, Id::said_wsl_output, Id::said_not_unicode, Id::said_no_backup, Id::said_no_replace,
    Id::said_no_output, Id::docker_not_connected, Id::docker_no_engine, Id::docker_image_missing, Id::docker_term_missing, Id::docker_task_lost, Id::engine_wsl_missing,
];

/// Every state a container can have.
pub(super) const STATES: [ContainerState; 8] = [ContainerState::Unknown, ContainerState::Created, ContainerState::Running, ContainerState::Paused, ContainerState::Restarting, ContainerState::Removing, ContainerState::Exited, ContainerState::Dead];

/// A notice, an error or a step in the language. One that is not known stays English as a whole.
pub(super) fn said(lang: Lang, english: &str) -> String {
    if lang == PROGRAMS {
        return english.into();
    }
    // An error that stays on the page is asked for again in every frame, and to find its text takes a look at each sentence.
    thread_local!(static LAST: std::cell::RefCell<Option<(Lang, String, String)>> = const { std::cell::RefCell::new(None) });
    let last = LAST.with_borrow(|last| last.as_ref().filter(|(l, e, _)| *l == lang && e == english).map(|(_, _, text)| text.clone()));
    last.unwrap_or_else(|| {
        let text = known(lang, english).unwrap_or_else(|| english.into());
        LAST.set(Some((lang, english.into(), text.clone())));
        text
    })
}

fn known(lang: Lang, english: &str) -> Option<String> {
    if lang == PROGRAMS {
        return Some(english.into());
    }
    let arg = |name: &str, value: &str| match name {
        "error" | "second" => said(lang, value),
        // The backend's own words, not a name.
        "objects" => objects(lang, value),
        "what" => counts(lang, value).unwrap_or_else(|| value.into()),
        _ => value.into(),
    };
    if let Some(text) = said_in_english(lang, english, SENTENCES, arg) {
        return Some(text);
    }
    // "CreateEventW failed: …": a function of Windows. The engine writes "… failed: …" as well, and that is its own text.
    let function = english.split(' ').next().filter(|w| w.starts_with(|c: char| c.is_ascii_uppercase()) && w.chars().all(|c| c.is_ascii_alphanumeric()));
    if function.is_some_and(|w| english[w.len()..].starts_with(" failed")) {
        if let Some(text) = said_in_english(lang, english, &[Id::said_request_failed, Id::said_registry], arg) {
            return Some(text);
        }
    }
    // What went wrong in several steps of one action.
    let parts: Vec<&str> = english.split("; ").collect();
    (parts.len() > 1).then(|| parts.into_iter().map(|p| known(lang, p)).collect::<Option<Vec<_>>>()).flatten().map(|all| all.join("; "))
}

/// "3 containers, 1 network" of a stack. A container's name is not one of these: it has no space.
fn counts(lang: Lang, english: &str) -> Option<String> {
    let one = |part| said_in_english(lang, part, &[Id::said_containers, Id::said_networks, Id::said_volumes], |_, v| v.into());
    english.split(", ").map(one).collect::<Option<Vec<_>>>().map(|all| all.join(", "))
}

/// What was pruned.
fn objects(lang: Lang, english: &str) -> String {
    match english {
        "containers" => tr!(lang, said_what_containers),
        "images" => tr!(lang, said_what_images),
        "volumes" => tr!(lang, said_what_volumes),
        "networks" => tr!(lang, said_what_networks),
        "build cache entries" => tr!(lang, said_what_cache_entries),
        "build cache" => tr!(lang, said_what_cache),
        other => other,
    }
    .into()
}

/// The status line of a pull: TMOP's own first and last one. The lines between ("Pulling from library/nginx") are the engine's.
pub(super) fn pull_status(lang: Lang, english: &str) -> String {
    let own = english.split_once(' ').is_some_and(|(_, image)| !image.contains(' '));
    own.then(|| said_in_english(lang, english, &[Id::said_pulling, Id::said_pulled], |_, v| v.into())).flatten().unwrap_or_else(|| english.into())
}

/// What is being done to an object: the backend's label of the action.
pub(super) fn busy(lang: Lang, english: &str) -> &str {
    match english {
        "Starting" => tr!(lang, docker_starting),
        "Stopping" => tr!(lang, docker_stopping),
        "Restarting" => tr!(lang, docker_restarting),
        "Killing" => tr!(lang, docker_killing),
        "Pausing" => tr!(lang, docker_pausing),
        "Resuming" => tr!(lang, docker_resuming),
        "Removing" => tr!(lang, docker_removing),
        "Pruning" => tr!(lang, docker_pruning),
        other => other,
    }
}

pub(super) fn state(lang: Lang, state: ContainerState) -> &'static str {
    crate::ui::performance::words::container_state(lang, state)
}

/// "3 days ago", as [`crate::docker::model::format_age`] says it in English.
pub(super) fn age(lang: Lang, created: i64, now: i64) -> String {
    let minutes = now.saturating_sub(created) / 60;
    match u64::try_from(minutes).unwrap_or(0) {
        0 => tr!(lang, docker_just_now).into(),
        n @ 1..=59 => tr!(lang, docker_minutes_ago, n = n),
        n @ 60..=1439 => tr!(lang, docker_hours_ago, n = n / 60),
        n => tr!(lang, docker_days_ago, n = n / 1440),
    }
}

/// The containers of the engine by state, as [`EngineInfo::containers_by_state`] in English.
pub(super) fn by_state(lang: Lang, info: &EngineInfo) -> Option<String> {
    let parts: Vec<String> = [
        info.containers_running.map(|n| tr!(lang, engine_running, count = n.to_string())),
        info.containers_paused.map(|n| tr!(lang, engine_paused, count = n.to_string())),
        info.containers_stopped.map(|n| tr!(lang, engine_stopped, count = n.to_string())),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// How many containers run, as [`EngineInfo::containers_running_of_all`] in English.
pub(super) fn running_of_all(lang: Lang, info: &EngineInfo) -> Option<String> {
    match (info.containers_running, info.containers) {
        (Some(r), Some(all)) => Some(tr!(lang, engine_running_of, count = r.to_string(), all = all.to_string())),
        (Some(r), None) => Some(tr!(lang, engine_running, count = r.to_string())),
        (None, Some(all)) => Some(tr!(lang, engine_in_all, all = all.to_string())),
        (None, None) => None,
    }
}

/// Title and text of an alert, as [`crate::docker::notify::alert_text`] in English.
pub(super) fn alert(lang: Lang, alert: &Alert) -> (String, String) {
    let who = format!("{} ({})", alert.container, alert.context);
    match alert.kind {
        AlertKind::UnexpectedExit { code } => (tr!(lang, docker_alert_exited).into(), tr!(lang, docker_alert_exited_text, name = who, code = code.to_string())),
        AlertKind::OomKilled => (tr!(lang, docker_alert_memory).into(), tr!(lang, docker_alert_memory_text, name = who)),
        AlertKind::RestartLoop => (tr!(lang, docker_alert_loop).into(), tr!(lang, docker_alert_loop_text, name = who)),
    }
}

pub(super) fn restart(policy: Restart) -> Label {
    match policy {
        Restart::No => label::never,
        Restart::Always => label::docker_always,
        Restart::UnlessStopped => label::docker_unless_stopped,
        Restart::OnFailure => label::docker_on_failure,
    }
}

/// How to start an engine: a command as it is, or what to do.
pub(super) fn start_hint(lang: Lang, kind: Kind) -> String {
    let hint = kind.start_hint();
    said_in_english(lang, hint, &[Id::said_start_docker_mac, Id::said_start_docker], |_, v| v.into()).unwrap_or_else(|| hint.into())
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
