//! The words of the pages System Info, App history, Startup apps, Users, Services and Drivers for what the readers in
//! [`crate::pro::inventory`] and [`crate::pro::drivers`] say in English: they and the files keep the English word, only the
//! page says it in the language (#398, rule 264).

use super::table::Cell;
use super::{theme, widgets};
use crate::i18n::{Lang, Piece};
use crate::platform::Os;
use crate::pro::drivers::control::{Action, Done};
use crate::pro::drivers::{Kind, Service};
use crate::pro::inventory::{keys, StartupApp};
use crate::{tr, tr_pieces};
use eframe::egui;

/// The state, the start mode, the type or the scope of a service or a driver. A word of the system itself (the `Type=` of a
/// unit) stays as it is.
pub(super) fn word(lang: Lang, english: &str) -> &str {
    match english {
        "Running" => tr!(lang, status_running),
        "Stopped" => tr!(lang, svc_stopped),
        "Starting" => tr!(lang, svc_starting),
        "Stopping" => tr!(lang, svc_stopping),
        "Continuing" => tr!(lang, svc_continuing),
        "Pausing" => tr!(lang, svc_pausing),
        "Paused" => tr!(lang, svc_paused),
        "Unknown" => tr!(lang, svc_unknown),
        "Exited" => tr!(lang, svc_exited),
        "Failed" => tr!(lang, svc_failed),
        "Reloading" => tr!(lang, svc_reloading),
        "Active" => tr!(lang, svc_active),
        "Maintenance" => tr!(lang, svc_maintenance),
        "Loaded" => tr!(lang, svc_loaded),
        "Loading" => tr!(lang, svc_loading),
        "Unloading" => tr!(lang, svc_unloading),
        "Not loaded" => tr!(lang, svc_not_loaded),
        "Boot" => tr!(lang, start_boot),
        "System" => tr!(lang, start_system),
        "Automatic" => tr!(lang, start_automatic),
        "Manual" => tr!(lang, start_manual),
        "Enabled" => tr!(lang, enabled),
        "Disabled" => tr!(lang, disabled),
        "Static" => tr!(lang, start_static),
        "Masked" => tr!(lang, start_masked),
        "Indirect" => tr!(lang, start_indirect),
        "Generated" => tr!(lang, start_generated),
        "Transient" => tr!(lang, start_transient),
        "Alias" => tr!(lang, start_alias),
        "Linked" => tr!(lang, start_linked),
        "At load" => tr!(lang, start_at_load),
        "On demand" => tr!(lang, start_on_demand),
        "In use" => tr!(lang, in_use),
        "Unused" => tr!(lang, use_unused),
        "Kernel" => tr!(lang, metric_kernel),
        "File system" => tr!(lang, kind_file_system),
        "Own process" => tr!(lang, kind_own_process),
        "Shared process" => tr!(lang, kind_shared_process),
        "Other" => tr!(lang, kind_other),
        "In tree" => tr!(lang, kind_in_tree),
        "Out of tree" => tr!(lang, kind_out_of_tree),
        "Staging" => tr!(lang, kind_staging),
        "Proprietary" => tr!(lang, kind_proprietary),
        "Built in" => tr!(lang, kind_built_in),
        "Extension" => tr!(lang, kind_extension),
        "Daemon" => tr!(lang, kind_daemon),
        "Agent" => tr!(lang, kind_agent),
        "Job" => tr!(lang, kind_job),
        "User" => tr!(lang, scope_user),
        other => other,
    }
}

/// [`word`] in a table, with the English in its CSV.
pub(super) fn word_cell(lang: Lang, english: &str) -> Cell {
    Cell::new(word(lang, english)).csv(english.to_string())
}

/// Why an action on a service or a startup entry is greyed out.
pub(super) fn reason(lang: Lang, english: &'static str) -> &'static str {
    match english {
        "Needs administrator" => tr!(lang, why_needs_admin),
        "Needs root" => tr!(lang, why_needs_root),
        "Wait until it has finished starting or stopping" => tr!(lang, why_pending),
        "Not running" => tr!(lang, why_not_running),
        "Its start type is Disabled" => tr!(lang, why_disabled),
        "Its start type is Disabled: it could not start again" => tr!(lang, why_disabled_restart),
        "Already running" => tr!(lang, why_already_running),
        "The service does not accept Stop" => tr!(lang, why_no_stop),
        "The system reports an unknown state" => tr!(lang, why_unknown_state),
        "Already active" => tr!(lang, why_already_active),
        "Not active" => tr!(lang, why_not_active),
        "systemd reports an unknown state" => tr!(lang, why_systemd_unknown),
        "Masked: systemd refuses to start it" => tr!(lang, why_masked),
        "The unit refuses to be started by hand" => tr!(lang, why_no_manual_start),
        "The unit refuses to be stopped by hand" => tr!(lang, why_no_manual_stop),
        "Not loaded in launchd; TMOP does not load jobs" => tr!(lang, why_not_loaded),
        "launchd does not show its state to TMOP" => tr!(lang, why_launchd_unknown),
        "launchd starts it again at once (KeepAlive); TMOP does not unload jobs" => tr!(lang, why_keep_alive),
        "No job file: TMOP does not know which launchd domain it is in" => tr!(lang, why_no_job_file),
        "Select a service first" => tr!(lang, why_select_service),
        "Another service action is running" => tr!(lang, why_action_running),
        "TMOP cannot switch this kind of entry" => tr!(lang, why_no_switch),
        "The all-users file turns itself off; TMOP does not override it" => tr!(lang, why_off_itself),
        "systemd user units are switched with systemctl, not by TMOP" => tr!(lang, why_systemctl),
        other => other,
    }
}

/// Where a startup entry comes from.
pub(super) fn location(lang: Lang, english: &str) -> &str {
    match english {
        "Registry: current user" => tr!(lang, startup_registry_user),
        "Registry: all users" => tr!(lang, startup_registry_all),
        "Registry: all users (32-bit)" => tr!(lang, startup_registry_narrow),
        "Startup folder: current user" => tr!(lang, startup_folder_user),
        "Startup folder: all users" => tr!(lang, startup_folder_all),
        "Autostart: current user" => tr!(lang, startup_autostart_user),
        "Autostart: all users" => tr!(lang, startup_autostart_all),
        "systemd: current user" => tr!(lang, startup_systemd_user),
        "Launch agent: current user" => tr!(lang, startup_agent_user),
        "Launch agent: all users" => tr!(lang, startup_agent_all),
        "Launch daemon: system" => tr!(lang, startup_daemon),
        other => other,
    }
}

/// The two tiles of the startup sources: what the locations of each begin with, the title and the line below.
pub(super) fn startup_groups(lang: Lang, os: Os) -> [(&'static str, &'static str, &'static str); 2] {
    match os {
        Os::Linux => [("Autostart", tr!(lang, startup_autostart), tr!(lang, startup_autostart_about)), ("systemd", "systemd", tr!(lang, startup_systemd_about))],
        Os::MacOs => [("Launch agent", tr!(lang, startup_agents), tr!(lang, startup_agents_about)), ("Launch daemon", tr!(lang, startup_daemons), tr!(lang, startup_daemons_about))],
        _ => [("Registry", tr!(lang, startup_registry), tr!(lang, startup_registry_about)), ("Startup folder", tr!(lang, startup_folders), tr!(lang, startup_folders_about))],
    }
}

/// Where a disabled startup entry was turned off.
pub(super) fn startup_disabled(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, startup_disabled_linux),
        Os::MacOs => tr!(lang, startup_disabled_mac),
        _ => tr!(lang, startup_disabled_windows),
    }
}

/// The title of a System Info card.
pub(super) fn section(lang: Lang, english: &'static str) -> &'static str {
    match english {
        keys::OS => tr!(lang, info_os),
        keys::DEVICE => tr!(lang, info_device),
        "Hardware" => tr!(lang, info_hardware),
        keys::CPU_MEM => tr!(lang, info_processor_memory),
        keys::GPUS => tr!(lang, info_gpus),
        other => other,
    }
}

/// The name of a row on a System Info card; the name of a display adapter stays.
pub(super) fn info_label<'a>(lang: Lang, section: &str, english: &'a str) -> &'a str {
    if section == keys::GPUS {
        return english;
    }
    match english {
        "Edition" => tr!(lang, info_edition),
        "Version" => tr!(lang, apps_version),
        "OS build" => tr!(lang, info_build),
        "Kernel" => tr!(lang, metric_kernel),
        "Architecture" => tr!(lang, col_architecture),
        "Installed on" => tr!(lang, info_installed_on),
        "Registered owner" => tr!(lang, info_owner),
        "Up time" => tr!(lang, up_time),
        "Firmware" => tr!(lang, firmware),
        "Firmware version" => tr!(lang, info_firmware_version),
        "Secure Boot" => tr!(lang, info_secure_boot),
        "Computer name" => tr!(lang, info_computer),
        "Domain / workgroup" => tr!(lang, info_domain),
        "User" => tr!(lang, scope_user),
        "Time zone" => tr!(lang, info_time_zone),
        "System root" => tr!(lang, info_system_root),
        "Desktop" => tr!(lang, info_desktop),
        "Manufacturer" => tr!(lang, info_manufacturer),
        "Model" => tr!(lang, info_model),
        "Motherboard" => tr!(lang, info_motherboard),
        "BIOS date" => tr!(lang, info_bios_date),
        "Processor" => tr!(lang, info_processor),
        "Identifier" => tr!(lang, info_identifier),
        "Rated speed" => tr!(lang, info_rated_speed),
        "Maximum speed" => tr!(lang, info_maximum_speed),
        "Physical cores" => tr!(lang, physical_cores),
        "Logical processors" => tr!(lang, logical_processors),
        "Installed memory" => tr!(lang, info_installed_memory),
        "Memory speed" => tr!(lang, info_memory_speed),
        other => other,
    }
}

/// The value of a row on a System Info card: an answer of TMOP is said in the language, a name or a figure stays.
pub(super) fn info_value(lang: Lang, section: &str, label: &str, english: &str) -> String {
    if section == keys::GPUS {
        // "8.0 GB, driver 1.2", or "10 GPU cores" on a Mac.
        return english.split(", ").map(|part| match part.strip_prefix("driver ") {
            Some(version) => tr!(lang, info_driver, version = version),
            None => match part.strip_suffix(" GPU cores") {
                Some(count) => tr!(lang, info_gpu_cores, count = count),
                None => part.to_string(),
            },
        }).collect::<Vec<_>>().join(", ");
    }
    match (label, english) {
        ("Secure Boot", "On") => tr!(lang, on).into(),
        ("Secure Boot", "Off") => tr!(lang, off).into(),
        ("Secure Boot", "Unsupported") => tr!(lang, info_unsupported).into(),
        ("Firmware", "Unknown") => tr!(lang, svc_unknown).into(),
        _ => english.into(),
    }
}

/// "Thu", 0 for Sunday.
pub(super) fn weekday(lang: Lang, day: usize) -> &'static str {
    match day {
        0 => tr!(lang, day_sunday),
        1 => tr!(lang, day_monday),
        2 => tr!(lang, day_tuesday),
        3 => tr!(lang, day_wednesday),
        4 => tr!(lang, day_thursday),
        5 => tr!(lang, day_friday),
        _ => tr!(lang, day_saturday),
    }
}

// ---- Startup apps ----

/// What the list read after a change says about the changed entry.
#[derive(Clone, Debug, PartialEq)]
pub enum StartupNote {
    /// It is as asked for, from the next sign-in on.
    Switched { name: String, enabled: bool },
    /// It still reads as before.
    Unchanged { name: String, enabled: bool },
    Gone { name: String },
}

impl StartupNote {
    pub(super) fn of(before: &StartupApp, list: &[StartupApp]) -> Self {
        let name = before.name.clone();
        // On Linux turning off an all-users entry makes it a user entry: found by name then.
        let now = list.iter().find(|a| a.switch == before.switch).or_else(|| list.iter().find(|a| a.name == before.name));
        match now {
            Some(a) if a.enabled != before.enabled => StartupNote::Switched { name, enabled: a.enabled },
            Some(a) => StartupNote::Unchanged { name, enabled: a.enabled },
            None => StartupNote::Gone { name },
        }
    }

    pub(super) fn text(&self, lang: Lang, os: Os) -> String {
        match self {
            StartupNote::Switched { name, enabled: true } if os == Os::MacOs => tr!(lang, startup_enabled_login, name = name.as_str()),
            StartupNote::Switched { name, enabled: false } if os == Os::MacOs => tr!(lang, startup_disabled_login, name = name.as_str()),
            StartupNote::Switched { name, enabled: true } => tr!(lang, startup_enabled_sign_in, name = name.as_str()),
            StartupNote::Switched { name, enabled: false } => tr!(lang, startup_disabled_sign_in, name = name.as_str()),
            StartupNote::Unchanged { name, enabled: true } => tr!(lang, startup_still_enabled, name = name.as_str()),
            StartupNote::Unchanged { name, enabled: false } => tr!(lang, startup_still_disabled, name = name.as_str()),
            StartupNote::Gone { name } => tr!(lang, no_longer_listed, name = name.as_str()),
        }
    }
}

/// The title of the dialog about a failed change of `entry` (the entry as it was before).
pub(super) fn switch_failed(lang: Lang, entry: Option<&StartupApp>) -> Vec<Piece> {
    match entry {
        Some(e) if e.enabled => tr_pieces!(lang, startup_disable_failed, name = e.name.as_str()),
        Some(e) => tr_pieces!(lang, startup_enable_failed, name = e.name.as_str()),
        None => tr_pieces!(lang, startup_switch_failed),
    }
}

// ---- Services ----

pub(super) fn action_label(lang: Lang, action: Action) -> &'static str {
    match action {
        Action::Start => tr!(lang, svc_start),
        Action::Stop => tr!(lang, svc_stop),
        Action::Restart => tr!(lang, svc_restart),
    }
}

/// The name of a service in a sentence: `dbus`, or `dbus (user)` for a unit of the user's own manager.
pub(super) fn service_name(lang: Lang, svc: &Service) -> String {
    if svc.is_user_unit() {
        tr!(lang, svc_user_unit, name = svc.name.as_str())
    } else {
        svc.name.clone()
    }
}

/// What the page says while `action` runs.
pub(super) fn acting(lang: Lang, action: Action, svc: &Service) -> String {
    let name = service_name(lang, svc);
    match action {
        Action::Start => tr!(lang, svc_acting_start, name = name),
        Action::Stop => tr!(lang, svc_acting_stop, name = name),
        Action::Restart => tr!(lang, svc_acting_restart, name = name),
    }
}

/// The title of the dialog about a failed action.
pub(super) fn action_failed(lang: Lang, what: Option<&(Service, Action)>) -> Vec<Piece> {
    let Some((svc, action)) = what else { return tr_pieces!(lang, svc_action_failed) };
    let name = service_name(lang, svc);
    match action {
        Action::Start => tr_pieces!(lang, svc_start_failed, name = name),
        Action::Stop => tr_pieces!(lang, svc_stop_failed, name = name),
        Action::Restart => tr_pieces!(lang, svc_restart_failed, name = name),
    }
}

/// What an action on `service` left behind, from the list read after it (the same row: the same name and, on Linux, the same
/// system or user manager).
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceNote {
    service: Service,
    action: Action,
    done: Done,
    /// The state the list has for it; none when it is gone.
    state: Option<&'static str>,
}

impl ServiceNote {
    pub fn of(service: Service, action: Action, done: Done, list: &[Service]) -> Self {
        let state = list.iter().find(|s| s.key() == service.key()).map(|s| s.state);
        Self { service, action, done, state }
    }

    pub(super) fn text(&self, lang: Lang) -> String {
        let name = service_name(lang, &self.service);
        let state = match self.state {
            Some(s) => {
                // German puts the word in quotes as the list writes it, English into the sentence.
                let state = word(lang, s);
                tr!(lang, svc_reads_as, name = name, state = if lang == Lang::De { state.to_string() } else { state.to_lowercase() })
            }
            None => tr!(lang, no_longer_listed, name = name),
        };
        match &self.done.note {
            Some(note) => tr!(lang, svc_after_action, action = action_label(lang, self.action), note = note.as_str(), state = state),
            None => state,
        }
    }
}

/// Title, paragraph and button label of the Stop / Restart confirmation. `dependents` are the running services the system says
/// stop with it (display names; Windows only).
pub(super) fn confirm_text(lang: Lang, action: Action, svc: &Service, dependents: &[String], os: Os) -> (Vec<Piece>, String, &'static str) {
    let title = if svc.display.is_empty() || os != Os::Windows { service_name(lang, svc) } else { svc.display.clone() };
    let name = svc.name.as_str();
    let restart = action == Action::Restart;
    let (title, body, button) = if restart {
        (tr_pieces!(lang, svc_restart_question, name = title), tr!(lang, svc_restart_warning, name = name), tr!(lang, svc_restart_button))
    } else {
        (tr_pieces!(lang, svc_stop_question, name = title), tr!(lang, svc_stop_warning, name = name), tr!(lang, svc_stop_button))
    };
    let names = dependents.join(", ");
    let more = match os {
        // The sentences name the services instead of counting them, so one and several are texts of their own.
        Os::Windows => match (dependents.len(), restart) {
            (0, _) => return (title, body, button),
            (1, false) => tr!(lang, svc_dependent_stop_warning, names = names),
            (1, true) => tr!(lang, svc_dependent_restart_warning, names = names),
            (_, false) => tr!(lang, svc_dependents_stop_warning, names = names),
            (_, true) => tr!(lang, svc_dependents_restart_warning, names = names),
        },
        Os::Linux => tr!(lang, svc_systemd_warning).into(),
        Os::MacOs if restart => tr!(lang, svc_launchd_restart_warning).into(),
        Os::MacOs => tr!(lang, svc_launchd_stop_warning).into(),
        _ => return (title, body, button),
    };
    (title, format!("{body} {more}"), button)
}

// ---- Drivers and Services ----

/// Where a list comes from, for the page subtitle.
pub(super) fn source(lang: Lang, kind: Kind, os: Os) -> &'static str {
    match (kind, os) {
        (Kind::Drivers, Os::Linux) => tr!(lang, modules_source),
        (Kind::Drivers, Os::MacOs) => tr!(lang, extensions_source),
        (Kind::Drivers, _) => tr!(lang, drivers_source),
        (Kind::Services, Os::Linux) => "systemd",
        (Kind::Services, Os::MacOs) => "launchd",
        (Kind::Services, _) => tr!(lang, services_source),
    }
}

/// What the page says while the list loads.
pub(super) fn reading(lang: Lang, kind: Kind, os: Os) -> &'static str {
    match (kind, os) {
        (Kind::Drivers, Os::Linux) => tr!(lang, reading_modules),
        (Kind::Drivers, Os::MacOs) => tr!(lang, asking_kmutil),
        (Kind::Services, Os::Linux) => tr!(lang, asking_systemd),
        (Kind::Services, Os::MacOs) => tr!(lang, asking_launchd),
        _ => tr!(lang, reading_scm),
    }
}

/// "of 120 services": the line below the count of those that run.
pub(super) fn of_all(lang: Lang, kind: Kind, os: Os, count: usize) -> String {
    let count = count.to_string();
    match (kind, os) {
        (Kind::Services, _) => tr!(lang, of_services, count = count),
        (Kind::Drivers, Os::Linux) => tr!(lang, of_modules, count = count),
        (Kind::Drivers, Os::MacOs) => tr!(lang, of_extensions, count = count),
        (Kind::Drivers, _) => tr!(lang, of_drivers, count = count),
    }
}

/// The bar below the Drivers table while nothing is selected.
pub(super) fn select_driver(lang: Lang, os: Os) -> &'static str {
    match os {
        Os::Linux => tr!(lang, select_module),
        Os::MacOs => tr!(lang, select_extension),
        _ => tr!(lang, select_driver),
    }
}

/// "Unit file: {file}. Documentation: {links}." as the reader of systemd's units writes it; any other description stays.
pub(super) fn unit_text(lang: Lang, svc: &Service) -> String {
    let text = svc.description.as_str();
    if !matches!(svc.control, crate::pro::drivers::control::Control::Systemd { .. }) {
        return text.into();
    }
    let (file, docs) = match text.split_once("Documentation: ") {
        Some((file, docs)) => (file.trim_end(), Some(docs)),
        None => (text, None),
    };
    let file = file.strip_prefix("Unit file: ").and_then(|f| f.strip_suffix('.')).map(|f| tr!(lang, unit_file, file = f));
    let docs = docs.and_then(|d| d.strip_suffix('.')).map(|d| tr!(lang, unit_documentation, links = d));
    let parts: Vec<String> = file.into_iter().chain(docs).collect();
    if parts.is_empty() { text.into() } else { crate::i18n::in_a_row(parts) }
}

/// What the toolbar of a page needs beside its texts: the buttons, the gaps and the filter box. In English each toolbar goes
/// beside the title from the width it always did.
pub(super) const INFO_FRAME: f32 = 109.0;
pub(super) const HISTORY_FRAME: f32 = 256.0;
pub(super) const STARTUP_FRAME: f32 = 304.0;
pub(super) const USERS_FRAME: f32 = 63.0;
pub(super) const SERVICES_FRAME: f32 = 381.0;
pub(super) const DRIVERS_FRAME: f32 = 313.0;

/// Room a toolbar needs beside the title: its texts, and `frame` for everything around them.
pub(super) fn toolbar_width(p: &egui::Painter, frame: f32, texts: &[&str]) -> f32 {
    frame + texts.iter().map(|t| widgets::text_width(p, t, theme::ui(13.0))).sum::<f32>()
}

#[cfg(test)]
mod tests;
