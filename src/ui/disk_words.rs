//! The words of Disk Space for what [`crate::pro::diskdelete`] and [`crate::pro::cleanup`] say in English: why an item is not
//! deleted or what to think of before it is. The rules and their log keep the English, only the page says it in the language
//! (#398, rule 264). What the system itself answers stays as it is.

use super::{theme, widgets};
use crate::i18n::Lang;
use crate::platform::{Os, OS};
use crate::tr;
use eframe::egui;

/// Where deleted files go: "Recycle Bin" or "Trash".
pub(super) fn bin(lang: Lang) -> &'static str {
    match OS {
        Os::Windows => tr!(lang, bin_windows),
        _ => tr!(lang, bin_trash),
    }
}

/// Shows a file in the file manager of the system.
pub(super) fn show_in(lang: Lang, os: Os) -> String {
    match os {
        Os::Windows => tr!(lang, show_in_app, app = "Explorer"),
        Os::MacOs => tr!(lang, show_in_app, app = "Finder"),
        _ => tr!(lang, show_in_file_manager).into(),
    }
}

/// What the pointer shows on a row: a description that the row cuts in `width`, and `more`.
pub(super) fn hover(p: &egui::Painter, description: &str, width: f32, more: &str) -> Option<String> {
    let cut = widgets::text_width(p, description, theme::ui(12.0)) > width;
    match (cut, more.is_empty()) {
        (true, true) => Some(description.into()),
        (true, false) => Some(format!("{description}\n{more}")),
        (false, true) => None,
        (false, false) => Some(more.into()),
    }
}

/// "3 days ago", as [`crate::pro::diskspace::relative_time`] says it in English.
pub(super) fn ago(lang: Lang, now: std::time::SystemTime, then: std::time::SystemTime) -> String {
    const DAY: u64 = 86_400;
    let s = now.duration_since(then).map(|d| d.as_secs()).unwrap_or(0); // future -> just now
    match s {
        0..=59 => tr!(lang, age_now).into(),
        60..=3599 => tr!(lang, age_minutes, n = s / 60),
        3600..=86_399 => tr!(lang, age_hours, n = s / 3600),
        86_400..=2_591_999 => tr!(lang, age_days, n = s / DAY), // < 30 days
        2_592_000..=31_103_999 => tr!(lang, age_months, n = s / (30 * DAY)), // < 12 months
        _ => tr!(lang, age_years, n = s / (360 * DAY)),
    }
}

/// What a drive is, on the card of one without a name. `short` where the whole word has no room.
pub(super) fn volume_kind(lang: Lang, english: &'static str, short: bool) -> &'static str {
    match english {
        "Fixed" => tr!(lang, volume_fixed),
        "Removable" if short => tr!(lang, volume_removable_short),
        "Removable" => tr!(lang, volume_removable),
        "Network" => tr!(lang, volume_network),
        "Optical" => tr!(lang, volume_optical),
        "RAM disk" => tr!(lang, volume_ram),
        other => other,
    }
}

/// Why the rules block an item, warn about one or skipped one.
pub(super) fn reason(lang: Lang, english: &str) -> String {
    if let Some(known) = fixed(lang, english) {
        return known.into();
    }
    // "… (resolves to C:\x)": the rule for where a path really leads, and that path.
    for (open, how) in [(" (resolves to ", "resolves to "), (" (link to ", "link to "), (" (bind mount of ", "bind mount of ")] {
        if let Some((why, path)) = english.strip_suffix(')').and_then(|t| t.split_once(open)) {
            return format!("{} ({})", reason(lang, why), reason(lang, &format!("{how}{path}")));
        }
    }
    if let Some((why, drive)) = english.strip_suffix(":)").and_then(|t| t.split_once(" (Windows drive ")) {
        return tr!(lang, del_windows_drive, why = reason(lang, why), drive = drive);
    }
    let inner = |before: &str, after: &str| english.strip_prefix(before).and_then(|t| t.strip_suffix(after));
    if let Some(why) = inner("blocked (", ")") {
        return tr!(lang, del_blocked, why = reason(lang, why));
    }
    if let Some(name) = inner("your ", " folder; delete its contents instead") {
        return tr!(lang, del_your_folder_itself, name = name);
    }
    if let Some(name) = inner("contains your ", " folder") {
        return tr!(lang, del_holds_your_folder, name = name);
    }
    if let Some(name) = inner("your ", " folder") {
        return tr!(lang, del_your_folder, name = name);
    }
    if let Some(path) = inner("contains a mount point (", ")") {
        return tr!(lang, del_holds_mount, path = path);
    }
    if let Some(path) = inner("contains another user's home folder (", ")") {
        return tr!(lang, del_holds_other_home_at, path = path);
    }
    if let Some(path) = inner("another user's home folder (", ")") {
        return tr!(lang, del_other_home_at, path = path);
    }
    if let Some(path) = inner("system folder (", ")") {
        return tr!(lang, del_system_folder_at, path = path);
    }
    if let Some(count) = inner("contains files of ", " other users") {
        return tr!(lang, del_files_of_users, count = count);
    }
    if let Some(who) = inner("in use by ", "; the space is freed once it closes the file") {
        return tr!(lang, del_in_use_unix, who = who);
    }
    if let Some((count, example)) = english.split_once(" running processes live here, e.g. ") {
        return tr!(lang, del_many_running_here, count = count, example = example);
    }
    if let Some(rest) = english.strip_prefix("can't go to the ").and_then(|t| t.strip_prefix(crate::platform::trash_word())).and_then(|t| t.strip_prefix(": ")) {
        return tr!(lang, del_no_bin, bin = bin(lang), why = reason(lang, rest));
    }
    if let Some(why) = inner("", ", so it could be deleted for good; nothing was removed") {
        return tr!(lang, del_bin_unsure_warning, why = reason(lang, why));
    }
    if let Some(rest) = inner("would not fit into the ", "; nothing was removed").filter(|r| *r == crate::platform::trash_word()) {
        debug_assert!(!rest.is_empty());
        return tr!(lang, del_no_room, bin = bin(lang));
    }
    if let Some(tree) = english.strip_prefix("contains your ").and_then(|t| home_tree(lang, t)) {
        return tr!(lang, del_holds, what = tree);
    }
    let after = |before: &str| english.strip_prefix(before);
    if let Some(app) = after("contains the install folder of ") {
        return tr!(lang, del_holds_install_folder, app = app);
    }
    if let Some(app) = after("install folder of ") {
        return tr!(lang, del_install_folder, app = app);
    }
    if let Some(name) = after("image of service/driver ") {
        return tr!(lang, del_service_image, name = name);
    }
    if let Some(name) = after("program of service ") {
        return tr!(lang, del_service_program, name = name);
    }
    if let Some(name) = after("startup entry ") {
        return tr!(lang, del_startup_entry, name = name);
    }
    if let Some(who) = after("a running process lives here: ") {
        return tr!(lang, del_running_here, who = who);
    }
    if let Some(who) = after("running program ") {
        return tr!(lang, del_running, who = who);
    }
    if let Some(who) = after("in use by ") {
        return tr!(lang, del_in_use, who = who);
    }
    if let Some(path) = after("contains the temporary folder ") {
        return tr!(lang, del_holds_temp, path = path);
    }
    if let Some(path) = after("resolves to ") {
        return tr!(lang, del_resolves, path = path);
    }
    if let Some(path) = after("link to ") {
        return tr!(lang, del_link, path = path);
    }
    if let Some(path) = after("bind mount of ") {
        return tr!(lang, del_bind_mount, path = path);
    }
    // What the last look at a candidate says, or an answer of the system.
    super::candidate_words::last_look(lang, english).or_else(|| failure(lang, english)).unwrap_or_else(|| english.into())
}

/// Why deleting an item, or emptying the bin, did not work: what TMOP itself says. An answer of the system in it stays.
fn failure(lang: Lang, english: &str) -> Option<String> {
    let word = crate::platform::trash_word();
    let between = |before: &str, after: &str| english.strip_prefix(before).and_then(|t| t.strip_suffix(after));
    if english == format!("there is no {word} on this system") {
        return Some(tr!(lang, del_no_system_bin, bin = bin(lang)));
    }
    if english == format!("no longer in the {word}") {
        return Some(tr!(lang, recent_gone, bin = bin(lang)));
    }
    if english == format!("a file with this name is already at the old place; this one stays in the {word}") {
        return Some(tr!(lang, del_place_file, bin = bin(lang)));
    }
    if english == format!("a folder with this name is already at the old place; this one stays in the {word}") {
        return Some(tr!(lang, del_place_folder, bin = bin(lang)));
    }
    if english == format!("could not reach the {word}") {
        return Some(tr!(lang, del_bin_unreached, bin = bin(lang)));
    }
    if english == format!("TMOP does not empty the {word}; use the Finder") {
        return Some(tr!(lang, del_bin_finder, bin = bin(lang)));
    }
    if english == format!("no home folder of this account, so no {word}") {
        return Some(tr!(lang, del_no_home_bin, bin = bin(lang)));
    }
    if english == format!("it is a mount point, which cannot go to the {word}") {
        return Some(tr!(lang, del_mount_bin, bin = bin(lang)));
    }
    if english == format!("that is the {word} itself or holds it") {
        return Some(tr!(lang, del_is_bin, bin = bin(lang)));
    }
    if english == format!("it is on another file system than its {word}; nothing was moved") {
        return Some(tr!(lang, del_other_system, bin = bin(lang)));
    }
    if english == format!("no free name in the {word}") {
        return Some(tr!(lang, del_no_free_name, bin = bin(lang)));
    }
    if let Some(system) = between(&format!("emptying the {word} is not available on "), " yet") {
        return Some(tr!(lang, del_bin_not_emptied, bin = bin(lang), system = system));
    }
    if let Some(system) = between("deleting is not available on ", " yet") {
        return Some(tr!(lang, del_not_on_system, system = system));
    }
    if let Some(error) = between(&format!("could not write to the {word}: "), "") {
        return Some(tr!(lang, del_bin_unwritten, bin = bin(lang), error = reason(lang, error)));
    }
    if let Some(path) = between("", &format!(" is not a folder of yours, so this volume has no {word} you can use")) {
        return Some(tr!(lang, del_foreign_bin, path = path, bin = bin(lang)));
    }
    if let Some(path) = between("", &format!(" is read-only or not writable, so this volume has no {word}")) {
        return Some(tr!(lang, del_volume_unwritable, path = path, bin = bin(lang)));
    }
    if let Some(path) = between("", &format!(" is a network volume, which has no {word}")) {
        return Some(tr!(lang, del_volume_network, path = path, bin = bin(lang)));
    }
    if let Some(path) = between("", &format!(" is read-only, so it has no {word}")) {
        return Some(tr!(lang, del_volume_read_only, path = path, bin = bin(lang)));
    }
    if let Some(path) = between("", " is not a folder; nothing was removed") {
        return Some(tr!(lang, del_not_folder_kept, path = path));
    }
    if let Some(path) = between("", " is not a folder") {
        return Some(tr!(lang, del_not_folder, path = path));
    }
    if let Some((path, error)) = between("could not create ", "").and_then(|t| t.split_once(": ")) {
        return Some(tr!(lang, del_not_created, path = path, error = reason(lang, error)));
    }
    if let Some(path) = between("the path goes through a link owned by another user (", "); nothing was changed") {
        return Some(tr!(lang, del_link_owner, path = path));
    }
    if let Some(path) = between("the link ", " changed while it was read; nothing was changed") {
        return Some(tr!(lang, del_link_changed, path = path));
    }
    if let Some((count, why)) = between("partly deleted (", "").and_then(|t| t.split_once(" items removed): ")) {
        return Some(tr!(lang, del_partly, count = count, why = reason(lang, why)));
    }
    if let Some(why) = between("1 item could not be removed: ", "") {
        return Some(tr!(lang, del_one_left, why = reason(lang, why)));
    }
    if let Some((count, why)) = between("", "").and_then(|t| t.split_once(" items could not be removed, e.g. ")) {
        return Some(tr!(lang, del_some_left, count = count, why = reason(lang, why)));
    }
    if let Some(why) = between("", "; nothing was deleted") {
        return Some(tr!(lang, del_nothing_deleted, why = reason(lang, why)));
    }
    if let Some(path) = between("it is a mount point (", ")") {
        return Some(tr!(lang, del_is_mount, path = path));
    }
    if let Some(path) = between("", " is another file system or mount") {
        return Some(tr!(lang, del_other_mount, path = path));
    }
    if let Some((path, home)) = between("", ")").and_then(|t| t.split_once(" is in another user's home folder (")) {
        return Some(tr!(lang, del_in_other_home, path = path, home = home));
    }
    if let Some(count) = between("folders are nested more than ", " levels deep, more than the limit on open files allows") {
        return Some(tr!(lang, del_deep_open, count = count));
    }
    if let Some(count) = between("folders are nested more than ", " levels deep") {
        return Some(tr!(lang, del_deep, count = count));
    }
    None
}

/// What the scan does now: a step it names in English, or the folder it reads.
pub(super) fn scan_step(lang: Lang, current: &str) -> String {
    if let Some(percent) = current.strip_prefix("Reading MFT ").and_then(|p| p.strip_suffix('%')) {
        return tr!(lang, scan_reading_mft, percent = percent);
    }
    match current {
        "Building the folder tree\u{2026}" => tr!(lang, scan_building_tree).into(),
        "The scan stopped unexpectedly" => tr!(lang, scan_ended_itself).into(),
        folder => folder.into(),
    }
}

/// The name of an entry in the list of what was skipped: a path, the bin, or an entry of Windows Disk Cleanup.
pub(super) fn skipped_name(lang: Lang, path: &std::path::Path) -> String {
    let shown = path.display().to_string();
    match shown.strip_prefix(HANDLER) {
        Some(name) => tr!(lang, skipped_handler, name = handler(lang, name)),
        None if shown == crate::platform::trash_word() => bin(lang).into(),
        None => shown,
    }
}

/// Before the name of an entry of Windows Disk Cleanup, where a path is expected.
pub(super) const HANDLER: &str = "Windows Disk Cleanup: ";

/// The name or the description of a handler of Windows Disk Cleanup ([`crate::pro::volcache::english`]). Windows names the others itself.
pub(super) fn handler(lang: Lang, english: &str) -> &str {
    match english {
        "Active Setup temporary files" => tr!(lang, vol_setup_active),
        "Files left behind by component setup that are no longer needed." => tr!(lang, vol_setup_active_detail),
        "BranchCache" => tr!(lang, vol_branch_cache),
        "Content cached by BranchCache from other computers on the network." => tr!(lang, vol_branch_cache_detail),
        "Old search index files" => tr!(lang, vol_indexer),
        "Leftover files from previous search indexing." => tr!(lang, vol_indexer_detail),
        "DirectX Shader Cache" => tr!(lang, vol_shaders),
        "Graphics shaders created by the system; they are rebuilt when needed." => tr!(lang, vol_shaders_detail),
        "Delivery Optimization Files" => tr!(lang, vol_delivery),
        "Update files shared with or downloaded from other PCs; no longer needed." => tr!(lang, vol_delivery_detail),
        "Device driver packages" => tr!(lang, vol_driver_packages),
        "Older versions of drivers that have since been updated." => tr!(lang, vol_driver_packages_detail),
        "Diagnostic data viewer database" => tr!(lang, vol_diagnostic),
        "Diagnostic data collected for the Diagnostic Data Viewer." => tr!(lang, vol_diagnostic_detail),
        "Downloaded Program Files" => tr!(lang, vol_downloaded_programs),
        "ActiveX controls and Java applets downloaded by web pages." => tr!(lang, vol_downloaded_programs_detail),
        "Feedback Hub archive logs" => tr!(lang, vol_feedback),
        "Logs saved by the Feedback Hub for past feedback." => tr!(lang, vol_feedback_detail),
        "Temporary Internet Files" => tr!(lang, vol_internet),
        "Cached web pages from Internet Explorer and apps that use it." => tr!(lang, vol_internet_detail),
        "Language resource files" => tr!(lang, vol_language),
        "Unused language resources and keyboard layouts." => tr!(lang, vol_language_detail),
        "Offline webpages" => tr!(lang, vol_offline_pages),
        "Web pages stored for offline reading." => tr!(lang, vol_offline_pages_detail),
        "Old Check Disk files" => tr!(lang, vol_chkdsk),
        "File fragments saved by Check Disk from damaged areas of the disk." => tr!(lang, vol_chkdsk_detail),
        "Previous Windows installation(s)" => tr!(lang, vol_previous),
        "Files from an earlier Windows version; removing them prevents rolling back." => tr!(lang, vol_previous_warning),
        "Recycle Bin" => tr!(lang, vol_bin),
        "Files you deleted earlier; emptying it removes them permanently." => tr!(lang, vol_bin_warning),
        "Retail demo offline content" => tr!(lang, vol_retail),
        "Content for the store demo mode." => tr!(lang, vol_retail_detail),
        "Setup log files" => tr!(lang, vol_setup_logs),
        "Log files written by Windows setup." => tr!(lang, vol_setup_logs_detail),
        "System error memory dump files" => tr!(lang, vol_memory_dumps),
        "Full memory dump written when Windows crashed." => tr!(lang, vol_memory_dumps_detail),
        "System error minidump files" => tr!(lang, vol_minidumps),
        "Small memory dumps written when Windows crashed." => tr!(lang, vol_minidumps_detail),
        "Temporary files" => tr!(lang, vol_temporary),
        "Files apps stored in temporary folders that are older than 7 days." => tr!(lang, vol_temporary_detail),
        "Temporary setup files" => tr!(lang, vol_temporary_setup),
        "Files left behind by app installers." => tr!(lang, vol_temporary_setup_detail),
        "Temporary sync files" => tr!(lang, vol_temporary_sync),
        "Temporary files from file synchronisation." => tr!(lang, vol_temporary_sync_detail),
        "Thumbnails" => tr!(lang, vol_thumbnails),
        "Cached thumbnails of pictures, videos and documents; rebuilt when needed." => tr!(lang, vol_thumbnails_detail),
        "Windows Update Cleanup" => tr!(lang, vol_update),
        "Old versions of updates that are no longer needed; removing them prevents uninstalling updates." => tr!(lang, vol_update_warning),
        "Discarded upgrade files" => tr!(lang, vol_discarded),
        "Files from a Windows upgrade that were not migrated." => tr!(lang, vol_discarded_detail),
        "User file versions" => tr!(lang, vol_versions),
        "File History versions of your files that are no longer needed." => tr!(lang, vol_versions_detail),
        "Microsoft Defender Antivirus" => tr!(lang, vol_defender),
        "Non-critical files used by Microsoft Defender Antivirus." => tr!(lang, vol_defender_detail),
        "Windows error reports and feedback diagnostics" => tr!(lang, vol_reports),
        "Error reports and diagnostics collected by Windows." => tr!(lang, vol_reports_detail),
        "Windows ESD installation files" => tr!(lang, vol_esd),
        "Files needed to reset Windows; removing them requires installation media to reset." => tr!(lang, vol_esd_warning),
        "Windows reset log files" => tr!(lang, vol_reset_logs),
        "Log files from resetting Windows." => tr!(lang, vol_reset_logs_detail),
        "Windows upgrade log files" => tr!(lang, vol_upgrade_logs),
        "Log files from Windows upgrades." => tr!(lang, vol_upgrade_logs_detail),
        other => other,
    }
}

/// A store in the home folder, also as the end of "contains your ...".
fn home_tree(lang: Lang, english: &str) -> Option<&'static str> {
    Some(match english {
        "SSH keys" => tr!(lang, del_ssh_keys),
        "GnuPG keys" => tr!(lang, del_gnupg_keys),
        "certificate store" => tr!(lang, del_certificates),
        "password store" => tr!(lang, del_passwords),
        "keyring" => tr!(lang, del_keyring),
        "keychain" => tr!(lang, del_keychain),
        "account store" => tr!(lang, del_accounts),
        "Trash storage; empty the Trash instead" => tr!(lang, del_trash_store),
        _ => return None,
    })
}

fn fixed(lang: Lang, english: &str) -> Option<&'static str> {
    if let Some(tree) = home_tree(lang, english) {
        return Some(tree);
    }
    Some(match english {
        "system temp/cache folder itself; delete its contents instead" => tr!(lang, del_system_temp),
        "Windows system folder" => tr!(lang, del_windows_folder),
        "drive root" => tr!(lang, del_drive_root),
        "Program Files root" => tr!(lang, del_program_files),
        "ProgramData root" => tr!(lang, del_program_data),
        "protected Windows Store apps folder" => tr!(lang, del_store_apps),
        "Users folder" => tr!(lang, del_users),
        "user profile root" => tr!(lang, del_profile),
        "user AppData folder" => tr!(lang, del_appdata),
        "registry hive of a user profile" => tr!(lang, del_hive),
        "Windows credential / DPAPI store" => tr!(lang, del_dpapi),
        "contains the Windows credential / DPAPI store" => tr!(lang, del_holds_dpapi),
        "Temp folder itself; delete its contents instead" => tr!(lang, del_temp),
        "contains the Windows folder" => tr!(lang, del_holds_windows),
        "contains ProgramData" => tr!(lang, del_holds_program_data),
        "contains the Users folder" => tr!(lang, del_holds_users),
        "contains Program Files" => tr!(lang, del_holds_program_files),
        "contains a user profile" => tr!(lang, del_holds_profile),
        "contains a user AppData folder" => tr!(lang, del_holds_appdata),
        "contains your OneDrive folder" => tr!(lang, del_holds_onedrive),
        "System Volume Information" => tr!(lang, del_volume_info),
        "Recycle Bin storage" => tr!(lang, del_recycle_store),
        "Windows recovery data" => tr!(lang, del_recovery),
        "Windows system file" => tr!(lang, del_system_file),
        "virtual machine / WSL disk" => tr!(lang, del_wsl_disk),
        "virtual machine disk" => tr!(lang, del_vm_disk),
        "password database" => tr!(lang, del_password_db),
        "mail store" => tr!(lang, del_mail_store),
        "Git repository data" => tr!(lang, del_git),
        "credentials / keys" => tr!(lang, del_keys),
        "game saves" => tr!(lang, del_saves),
        "OneDrive root" => tr!(lang, del_onedrive),
        "previous Windows installation (use Disk Cleanup to remove it safely)" => tr!(lang, del_windows_old),
        "installer Package Cache (uninstall or repair may need it)" => tr!(lang, del_package_cache),
        "browser / mail profile (passwords, history, mail)" => tr!(lang, del_profile_data),
        "the path is not valid UTF-8; rename it first" => tr!(lang, del_not_utf),
        "not an absolute path" => tr!(lang, del_not_absolute),
        "the path contains '..'" => tr!(lang, del_dots),
        "file system root" => tr!(lang, del_fs_root),
        "Trash or file system metadata store" => tr!(lang, del_meta_store),
        "contains your Trash" => tr!(lang, del_holds_trash),
        "mount point" => tr!(lang, del_mount),
        "your home folder" => tr!(lang, del_home),
        "contains your home folder" => tr!(lang, del_holds_home),
        "another user's home folder" => tr!(lang, del_other_home),
        "contains another user's home folder" => tr!(lang, del_holds_other_home),
        "temporary folder itself; delete its contents instead" => tr!(lang, del_unix_temp),
        "owned by root" => tr!(lang, del_root_owned),
        "owned by another user" => tr!(lang, del_other_owned),
        "essential folder of your home folder" => tr!(lang, del_essential),
        "hidden settings or data in your home folder" => tr!(lang, del_hidden),
        "settings or data in a hidden folder of your home folder" => tr!(lang, del_hidden_below),
        "application data in your Library folder" => tr!(lang, del_library_data),
        "folder shared by all users; delete its contents instead" => tr!(lang, del_shared),
        "top-level system folder" => tr!(lang, del_top_level),
        "installed application" => tr!(lang, del_app),
        "inside an application bundle" => tr!(lang, del_app_inside),
        "media library" => tr!(lang, del_media),
        "a protected folder under another name" => tr!(lang, del_alias),
        "contains files of another user" => tr!(lang, del_files_of_user),
        "too large to check fully for other users' files" => tr!(lang, del_too_large),
        "application settings" => tr!(lang, del_settings),
        "application data" => tr!(lang, del_data),
        "application state" => tr!(lang, del_state),
        "Flatpak application data" => tr!(lang, del_flatpak),
        "Snap application data" => tr!(lang, del_snap),
        "Messages history" => tr!(lang, del_messages),
        "iCloud Drive: deleting removes it from all your devices" => tr!(lang, del_icloud),
        "cloud-synced files: deleting removes them everywhere" => tr!(lang, del_cloud),
        "browser profile (passwords, history)" => tr!(lang, del_browser),
        "mail profile" => tr!(lang, del_mail_profile),
        "it is now a folder (changed since the scan); scan again" => tr!(lang, del_changed_folder),
        "it is now a file (changed since the scan); scan again" => tr!(lang, del_changed_file),
        "it is now a file or link (changed since the scan); scan again" => tr!(lang, del_changed_link),
        "changed since the scan; scan again" => tr!(lang, del_changed),
        "no longer exists" => tr!(lang, del_gone),
        "access denied" => tr!(lang, del_denied),
        "could not be moved to the Recycle Bin" => tr!(lang, del_bin_failed),
        "the Recycle Bin is turned off for this drive" => tr!(lang, del_bin_off),
        "the Recycle Bin is turned off for this drive; use permanent delete" => tr!(lang, del_bin_off_advice),
        "Windows Update download cache; Windows re-downloads what it needs" => tr!(lang, del_update_cache),
        "in use by another process" => tr!(lang, del_in_use_other),
        "the name ends with a dot or space" => tr!(lang, del_bad_end),
        "the name ends with a dot or space; use permanent delete" => tr!(lang, del_bad_end_advice),
        "this drive has no Recycle Bin (network or removable drive, or the bin is turned off)" => tr!(lang, del_no_bin_drive),
        "the path changed while it was checked; nothing was moved" => tr!(lang, del_path_changed),
        "a policy sets the size of the Recycle Bin" => tr!(lang, del_bin_policy),
        "this folder has Recycle Bin settings of its own" => tr!(lang, del_bin_own),
        "the path has no file name" => tr!(lang, del_no_name),
        "the path is relative" => tr!(lang, del_relative),
        "the path has no parent" => tr!(lang, del_no_parent),
        "the name is not valid UTF-8" => tr!(lang, del_name_not_utf),
        "refusing a relative path or a path with '..'" => tr!(lang, del_refused_relative),
        "too many links in the path" => tr!(lang, del_many_links),
        "timed out" => tr!(lang, del_timed_out),
        "not run" => tr!(lang, del_not_run),
        "needs administrator" => tr!(lang, del_needs_admin),
        "refusing to delete a drive root" => tr!(lang, del_refused_root),
        "refusing to delete the root, a relative path or a path with '..'" => tr!(lang, del_refused_unix_root),
        "too large for the Recycle Bin; use permanent delete" => tr!(lang, del_bin_large_advice),
        "this drive's Recycle Bin settings could not be read" => tr!(lang, del_bin_settings),
        "the size limit of this drive's Recycle Bin is not known" => tr!(lang, del_bin_limit),
        "it is on a volume without a drive letter of its own, whose Recycle Bin limit is not known" => tr!(lang, del_bin_volume),
        "the contents of this drive's Recycle Bin could not be read" => tr!(lang, del_bin_contents),
        "The temp folder is set to a system or personal folder; TMOP does not clean it" => tr!(lang, del_temp_elsewhere),
        "no home folder" => tr!(lang, del_no_home),
        "Downloads folder not found" => tr!(lang, del_no_downloads),
        "Downloads is not inside the scanned folder" => tr!(lang, del_downloads_outside),
        "could not read the Recycle Bin" => tr!(lang, del_bin_unread),
        "could not read the Trash" => tr!(lang, del_trash_unread),
        "No journal on disk" => tr!(lang, del_no_journal),
        "No apt, dnf or pacman cache" => tr!(lang, del_no_packages),
        "Not found" => tr!(lang, del_not_found),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each step the scan names in its source files has a text, and a folder is shown as it is.
    #[test]
    fn the_steps_of_a_scan_have_texts() {
        let mut steps = 0;
        for source in [include_str!("../pro/mft.rs"), include_str!("../pro/diskspace.rs")] {
            for rest in source.split("p.current = ").skip(1) {
                let Some(step) = rest.trim_start_matches("format!(").strip_prefix('"').and_then(|r| r.split('"').next()) else { continue };
                let step = step.replace("{pct}", "7").replace("\\u{2026}", "\u{2026}");
                assert_eq!(scan_step(Lang::En, &step), step);
                assert!(marked(&scan_step(Lang::Marked, &step)), "no text for {step:?}");
                steps += 1;
            }
        }
        assert_eq!(steps, 4);
        assert_eq!(scan_step(Lang::Marked, "C:\\made"), "C:\\made");
    }

    fn marked(text: &str) -> bool {
        text.starts_with('\u{ab}')
    }

    /// Each reason the rules of the three systems can give has a text, whose English is the reason. The rules are read from their
    /// source, so a new one without a text is found here.
    #[test]
    fn every_reason_of_the_rules_has_a_text() {
        let sources = [include_str!("../pro/diskdelete.rs"), include_str!("../pro/diskdelete/unix.rs"), include_str!("../pro/trash.rs"), include_str!("../pro/cleanup.rs")];
        let mut seen = 0;
        for source in sources {
            let code = source.split("\n#[cfg(test)]\nmod tests").next().unwrap();
            for start in ["blocked(\"", "warn.push(\"", "more.push(\"", "unknown(\"", "Measured::failed(cat, \"", "Measured::failed(c, \""] {
                for rest in code.split(start).skip(1) {
                    let why = rest.split('"').next().unwrap();
                    assert_eq!(reason(Lang::En, why), why);
                    assert!(marked(&reason(Lang::Marked, why)), "{why:?} has no text");
                    seen += 1;
                }
            }
        }
        assert!(seen > 60, "only {seen} reasons were found in the sources");
        // The stores and folders in the lists of a home folder.
        let lists = include_str!("../pro/diskdelete/unix.rs").split("const HOME_TREES").nth(1).unwrap().split("\nfn ").next().unwrap();
        let mut listed = 0;
        for line in lists.lines().filter(|l| l.starts_with("    (\"")) {
            let why = line.split('"').nth(3).unwrap();
            assert_eq!(reason(Lang::En, why), why);
            assert!(marked(&reason(Lang::Marked, why)), "{why:?} has no text");
            listed += 1;
        }
        assert!(listed > 30, "only {listed} entries were found");
    }

    /// Every sentence in the code that decides and deletes is a reason with a text, or written down here as something else, so a new
    /// one is found however it is made.
    #[test]
    fn no_sentence_of_the_rules_is_without_a_text() {
        const NO_REASON: &[&str] = &[
            // Where Windows and programs keep things.
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList", "Saved Games", "saved games", "my games", "package cache", "guest profile", "profile ", "user data", "program files", "program files (x86)", "system volume information", "Google Drive",
            "Library/Application Support", "Library/Group Containers", "Library/Mobile Documents", "Library/Saved Application State", "Library/Application Support/Google/Chrome", "Library/Application Support/Firefox",
            // Parts of a reason that is put together; the whole ones are in the tests around this one.
            "the Windows folder", "the Users folder", "Program Files", "a user profile", "a user AppData folder", "contains {what}", "contains your {why}", "{name} (PID {pid})", ", ", "file or link", "resolves to", "link to", "bind mount of", "{r} ({how} {p})", "{how} {p}", "{r} (resolves to {})",
            "it is now a {} (changed since the scan); scan again", "it is a", "contains a", "; use permanent delete", "{}: {why}", "{what} ({e})",
            // Which lists of the system could not be read, which stands in a text of the page.
            "the configuration of {unread} service{s} or driver{s}", "startup entries ({e})", "startup entries",
            // The log, the start of another TMOP and the record of an item in the Trash.
            "failed: {}", " ", "{origin}{cat} {}", "{} {}", "restore {}", "{:04}-{:02}-{:02} {:02}:{:02}:{:02}", "Recycle Bin", r"{} --page=disk-space --disk-root=\", "only available on Windows", "[Trash Info]", r"[Trash Info]\nPath={}\nDeletionDate={y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}\n",
        ];
        let word = crate::platform::trash_word();
        let sources = [
            include_str!("../pro/diskdelete.rs"),
            include_str!("../pro/diskdelete/unix.rs"),
            include_str!("../pro/diskdelete/anchored.rs"),
            include_str!("../pro/trash.rs"),
            include_str!("../pro/recent.rs"),
        ];
        let (mut seen, mut other, mut without) = (0, std::collections::BTreeSet::new(), Vec::new());
        for source in sources {
            let code = source.split("mod tests").next().unwrap();
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for text in line.split('"').skip(1).step_by(2).filter(|t| t.contains(' ')) {
                    if NO_REASON.contains(&text) {
                        other.insert(text);
                        continue;
                    }
                    // The places filled in: names, or the word for the bin at one of them.
                    let pieces: Vec<&str> = text.split('{').enumerate().map(|(i, p)| if i == 0 { p } else { p.split_once('}').map_or(p, |(_, rest)| rest) }).collect();
                    let filled = |at: Option<usize>| pieces.iter().enumerate().fold(String::new(), |all, (i, p)| if i == 0 { p.to_string() } else { format!("{all}{}{p}", if at == Some(i) { word } else { "x" }) });
                    let said = |why: String| marked(&reason(Lang::Marked, &why)) && reason(Lang::En, &why) == why;
                    if (0..pieces.len()).any(|at| said(filled((at > 0).then_some(at)))) {
                        seen += 1;
                    } else {
                        without.push(text);
                    }
                }
            }
        }
        assert!(without.is_empty(), "no text for {without:#?}");
        assert!(seen > 120, "only {seen} reasons were found");
        assert_eq!(other.len(), NO_REASON.len(), "one is not in the sources any more");
    }

    /// The entries that are no paths have their name in the language.
    #[test]
    fn what_was_skipped_has_a_name() {
        let name = |lang, path: &str| skipped_name(lang, std::path::Path::new(path));
        let known = format!("{HANDLER}Thumbnails");
        assert_eq!([name(Lang::En, &known), name(Lang::De, &known)], ["Windows Disk Cleanup: Thumbnails", "Datentr\u{e4}gerbereinigung: Miniaturansichten"]);
        assert_eq!([name(Lang::En, crate::platform::trash_word()), name(Lang::De, crate::platform::trash_word())], [crate::platform::trash_word(), "Papierkorb"]);
        assert_eq!(name(Lang::De, "a.made"), "a.made");
    }

    /// The reasons that name a program, a folder or another reason.
    #[test]
    fn reasons_with_a_name() {
        let bin = crate::platform::trash_word();
        let all = [
            "contains the Windows folder", "contains Program Files", "contains a user profile", "contains the Users folder", "contains a user AppData folder", "contains ProgramData",
            "your Downloads folder", "contains your Pictures folder", "contains your keychain", "your Music folder; delete its contents instead", "install folder of App (1)", "contains the install folder of App", "image of service/driver Spooler",
            "program of service cron", "startup entry App", "a running process lives here: app.exe (PID 5), b.exe (PID 6)", "running program app.exe (PID 5)", "7 running processes live here, e.g. app.exe (PID 5)",
            "in use by app.exe", "in use by app; the space is freed once it closes the file", "Windows system folder (resolves to C:\\Windows\\x (y))", "resolves to C:\\Users\\x", "drive root (Windows drive C:)",
            "contains a mount point (/mnt/x)", "contains another user's home folder (/home/b)", "another user's home folder (/home/b)", "system folder (/usr)", "contains files of 3 other users", "contains the temporary folder /tmp/x",
            "link to /x", "bind mount of /x", "blocked (drive root)", "it is now a folder (changed since the scan); scan again", "it is now a file (changed since the scan); scan again", "it is now a file or link (changed since the scan); scan again",
            "the Recycle Bin is turned off for this drive, so it could be deleted for good; nothing was removed",
        ];
        for why in all.into_iter().map(String::from).chain([format!("would not fit into the {bin}; nothing was removed"), format!("can't go to the {bin}: the Recycle Bin is turned off for this drive; use permanent delete")]) {
            assert_eq!(reason(Lang::En, &why), why);
            assert!(marked(&reason(Lang::Marked, &why)), "{why:?} has no text: {}", reason(Lang::Marked, &why));
        }
        assert_eq!(reason(Lang::De, "Windows system folder (resolves to C:\\Windows)"), "Systemordner von Windows (f\u{fc}hrt zu C:\\Windows)");
        // What the system answers stays.
        assert_eq!(reason(Lang::Marked, "The process cannot access the file (os error 32)"), "The process cannot access the file (os error 32)");
    }

    /// Each handler TMOP has English words for, by its source.
    #[test]
    fn handlers_have_words() {
        let table = include_str!("../pro/volcache.rs").split("const TABLE").nth(1).unwrap().split("\n    ];").next().unwrap();
        let mut seen = 0;
        for line in table.lines().filter(|l| l.starts_with("        (\"")) {
            let (name, about) = crate::pro::volcache::english(line.split('"').nth(1).unwrap()).unwrap();
            for text in [name, about] {
                assert_eq!(handler(Lang::En, text), text);
                assert!(marked(handler(Lang::Marked, text)), "{text:?} has no text");
            }
            seen += 1;
        }
        assert!(seen > 25, "{seen}");
        assert_eq!(handler(Lang::De, "Name of another program"), "Name of another program");
    }

    /// A warning in a description that has no room is in the tooltip as a whole.
    #[test]
    fn what_a_row_cuts_is_in_its_tooltip() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let about = "Everything in it goes for good";
            let say = |width, more| hover(ui.painter(), about, width, more);
            assert_eq!([say(20.0, ""), say(2000.0, ""), say(2000.0, "3 items"), say(20.0, "3 items")], [Some(about.into()), None, Some("3 items".into()), Some(format!("{about}\n3 items"))]);
        });
        out.textures_delta.clear();
    }

    /// The age in a list, in English as before.
    #[test]
    fn ages() {
        let t0 = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1 << 31);
        for s in [0, 59, 60, 300, 3599, 3600, 10_800, 86_399, 86_400, 259_200, 2_591_999, 2_592_000, 31_103_999, 31_104_000, 90_000_000] {
            let then = t0 - std::time::Duration::from_secs(s);
            assert_eq!(ago(Lang::En, t0, then), crate::pro::diskspace::relative_time(t0, then), "{s} s");
        }
        assert_eq!(ago(Lang::De, t0, t0 - std::time::Duration::from_secs(86_400)), "vor 1 Tag");
        assert_eq!([Os::Windows, Os::MacOs, Os::Linux].map(|os| show_in(Lang::En, os)), ["Show in Explorer", "Show in Finder", "Show in file manager"]);
        assert_eq!(bin(Lang::En), crate::platform::trash_word());
        for kind in ["Fixed", "Removable", "Network", "Optical", "RAM disk"] {
            assert_eq!([false, true].map(|short| volume_kind(Lang::En, kind, short)), [kind; 2]);
            assert!(marked(volume_kind(Lang::Marked, kind, false)));
        }
    }
}
