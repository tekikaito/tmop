//! The English texts, and with them the table every language file is read against.
//!
//! `name = "text";` is a text. `name(app, size) = "…{app}…{size}…";` has arguments, which are text. `name[n] = "{n} thing" |
//! "{n} things";` depends on a count: the first text is for 1, the second for any other count. `@warning` in front marks a
//! question before something is deleted, or a warning; its name ends in `_question` or `_warning`.
//!
//! `*…*` highlights a part, at most one per text; an asterisk to be shown goes in as an argument. `{{` and `}}` are a brace.
//! The text for 1 can leave `{n}` out ("Move this item?").
//!
//! A text is a whole sentence or a whole label, never a piece to be put together with others: other languages order their
//! words differently. Where a word means two things, each has its own text. The same words for the same thing are one text.

use super::Entry;

/// Checks at compile time that the placeholders of an English text are exactly its arguments: `format_args!` refuses an
/// argument that is not used and a name that is not there. A text with a count needs its two forms.
macro_rules! check {
    ([$($arg:ident)*] [] $text:literal) => {
        format_args!($text, $($arg = "",)*)
    };
    ([$($arg:ident)*] [$n:ident] $one:literal $other:literal) => {
        (format_args!(concat!($one, "{", stringify!($n), "}"), $($arg = "",)* $n = 0u64), format_args!($other, $($arg = "",)* $n = 0u64))
    };
}

macro_rules! mark {
    () => {
        false
    };
    (warning) => {
        true
    };
}

/// What `tr!` gives for a text: with arguments a new `String`, without the text itself.
macro_rules! shown {
    ([] [] $key:ident) => {
        type Shown = &'static str;

        fn show(self, lang: $crate::i18n::Lang) -> &'static str {
            super::label::$key.show(lang)
        }
    };
    ([$($arg:ident)*] [$($n:ident)?] $key:ident) => {
        type Shown = String;

        fn show(self, lang: $crate::i18n::Lang) -> String {
            $crate::i18n::joined(self.pieces(lang))
        }
    };
}

/// The constant of a text without arguments, and nothing for the others.
macro_rules! label {
    ([] [] $key:ident $text:literal) => {
        #[doc = $text]
        pub const $key: $crate::i18n::Label = $crate::i18n::Label(super::Id::$key);
    };
    ([$($arg:ident)*] [$($n:ident)?] $key:ident $text:literal) => {};
}

macro_rules! texts {
    ($($(@$mark:ident)? $key:ident $(($($arg:ident),+))? $([$n:ident])? = $text:literal $(| $other:literal)?;)*) => {
        /// The place of each text in [`TABLE`].
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Id {
            $($key),*
        }

        /// One type per text, for [`tr!`](crate::tr) to fill in.
        #[allow(non_camel_case_types)]
        pub mod text {
            $(
                #[doc = $text]
                pub struct $key {
                    $($(pub $arg: String,)+)?
                    $(pub $n: u64,)?
                }

                impl $crate::i18n::Text for $key {
                    const ID: super::Id = super::Id::$key;

                    shown!([$($($arg)+)?] [$($n)?] $key);

                    fn args(self) -> Vec<(&'static str, String)> {
                        vec![$($((stringify!($arg), self.$arg),)+)? $((stringify!($n), self.$n.to_string()),)?]
                    }

                    fn count(&self) -> Option<u64> {
                        [$(self.$n)?].first().copied()
                    }
                }
            )*
        }

        /// The texts without arguments as constants.
        #[allow(non_upper_case_globals)]
        pub mod label {
            $(label!([$($($arg)+)?] [$($n)?] $key $text);)*
        }

        /// Every text, in the order of [`Id`].
        pub const TABLE: &[Entry] = &[
            $(Entry {
                key: stringify!($key),
                args: &[$($(stringify!($arg),)+)? $(stringify!($n),)?],
                english: &[$text $(, $other)?],
                warning: mark!($($mark)?),
            }),*
        ];

        #[allow(dead_code)]
        fn check() {
            $(let _ = check!([$($($arg)+)?] [$($n)?] $text $($other)?);)*
        }
    };
}

texts! {
    // ---- General words -----------------------------------------------------------------------------------------------

    cancel = "Cancel";
    delete = "Delete";
    off = "Off";
    no_reading = "No reading";
    at_least(value) = "at least {value}";
    processes[n] = "{n} process" | "{n} processes";
    device_memory = "Memory";
    device_disk = "Disk";
    device_network = "Network";

    // ---- Navigation: the titles, and the short names under the icons of the sidebar -----------------------------------

    nav_summary = "Summary";
    nav_performance = "Performance";
    nav_processes = "Processes";
    nav_docker = "Docker";
    nav_system_info = "System Info";
    nav_app_history = "App history";
    nav_startup_apps = "Startup apps";
    nav_users = "Users";
    nav_services = "Services";
    nav_power = "Power & Freq";
    nav_flight_recorder = "Flight Recorder";
    nav_connections = "Connections";
    nav_installed_apps = "Installed Apps";
    nav_drivers = "Drivers";
    nav_kernel_modules = "Kernel modules";
    nav_kernel_extensions = "Kernel extensions";
    nav_disk_space = "Disk Space";
    nav_benchmarks = "Benchmarks";
    nav_findings = "Findings";
    nav_settings = "Settings";
    rail_summary = "Summary";
    rail_performance = "Perform.";
    rail_processes = "Processes";
    rail_docker = "Docker";
    rail_system_info = "System";
    rail_app_history = "History";
    rail_startup_apps = "Startup";
    rail_users = "Users";
    rail_services = "Services";
    rail_power = "Power";
    rail_flight_recorder = "Recorder";
    rail_connections = "Connect.";
    rail_installed_apps = "Apps";
    rail_drivers = "Drivers";
    rail_kernel_modules = "Modules";
    rail_kernel_extensions = "Kexts";
    rail_disk_space = "Disk";
    rail_benchmarks = "Bench";
    rail_findings = "Findings";
    rail_settings = "Settings";
    rail_popout = "Popout";
    rail_popout_open = "Open the popout";
    rail_popout_close = "Close the popout";

    // ---- Settings: the sections --------------------------------------------------------------------------------------

    settings_subtitle(path, shortcut) = "saved automatically \u{b7} {path} \u{b7} {shortcut}";
    section_appearance = "Appearance";
    section_graphs = "Graphs";
    section_general = "General";
    section_alerts = "Alerts";
    section_window = "Window management";
    section_other = "Other options";
    section_tray = "Notification area";
    section_task_manager = "Task Manager";
    section_history = "History";
    section_assistant = "Assistant";
    section_files = "Skins and files";
    section_about = "About";

    // ---- Settings, Appearance ----------------------------------------------------------------------------------------

    language = "Language";
    language_hint = "What is not translated yet is shown in English. The command line, exported files and log lines are always English.";
    language_system(name) = "System ({name})";
    theme = "Theme";
    theme_system = "System";
    theme_dark = "Dark";
    theme_light = "Light";
    palette = "Palette";
    palette_of_system(name) = "{name} (system)";
    not_installed(name) = "{name} (not installed)";
    palette_export = "Export";
    palette_export_hint(name, extension) = "Save {name} as a .{extension} file";
    palette_export_title = "Export palette";
    palette_import = "Import";
    palette_import_title = "Import palette";
    palette_file_type = "TMOP palette";
    palette_edit = "Edit";
    palette_edit_done = "Done";
    palette_read_only = "Built-in palettes are read-only; duplicate one to edit it.";
    palette_duplicate = "Duplicate";
    palette_duplicate_hint(name) = "Make an editable copy of {name}";
    palette_this = "This palette";
    palette_rename = "Rename";
    palette_new_name = "New name";
    @warning palette_delete_question(name) = "Delete {name}?";
    palette_save_failed(name, error) = "Could not save palette {name}: {error}";
    palette_duplicate_failed(error) = "Duplicate failed: {error}";
    palette_rename_failed(error) = "Rename failed: {error}";
    palette_delete_failed(error) = "Delete failed: {error}";
    palette_export_failed(error) = "Export failed: {error}";
    palette_import_failed(path, error) = "Import failed: {path}: {error}";
    palette_exported(name, path) = "Exported {name} to {path}";
    palette_imported(name, id) = "Imported palette {name} ({id})";
    palette_editing(name) = "Editing {name}";
    palette_is_dark = "Dark palette";
    palette_core_hint = "Changing a core colour recomputes the other roles from the core ones. Changes apply at once and are saved automatically.";
    palette_low_contrast(ratio) = "Text contrast is below {ratio}:1 (WCAG AA). The palette is still saved.";
    palette_low_contrast_hidden(ratio, roles) = "\u{26a0} Text contrast below {ratio}:1 on {roles}. Turn on Advanced to adjust these roles.";
    palette_advanced = "Advanced: all 22 roles";
    palette_revert = "Revert to file on disk";
    palette_revert_hint = "Undo every change made since the editor was opened";
    color_hex_hint = "Hex colour, such as #5EEAD4 or 5eead4";
    role_chrome = "Title and status bars";
    role_body = "Background";
    role_sidebar = "Sidebar";
    role_sidebar_rule = "Sidebar rule";
    role_card = "Surface";
    role_card_stroke = "Surface border";
    role_panel = "Panel";
    role_panel_stroke = "Panel border";
    role_hover = "Hover";
    role_selection = "Selection";
    role_accent = "Accent";
    role_text = "Text";
    role_text_dim = "Secondary text";
    role_text_faint = "Hint text";
    role_grid = "Grid";
    role_led_bg = "LED background";
    role_led_dim = "LED unlit";
    role_led_lit = "LED lit";
    role_ok = "OK";
    role_warn = "Warning";
    role_control = "Control";
    role_control_stroke = "Control border";
    accent = "Accent colour";
    accent_default = "Palette default";
    accent_teal = "Teal";
    accent_indigo = "Indigo";
    accent_pink = "Pink";
    accent_amber = "Amber";
    display_font = "Display font";
    display_font_hint = "Headings, names and large values: page titles, device and process names, and the Classic popout's title. Other text stays Inter.";
    display_font_default(name) = "{name} (default)";
    display_font_built_in(name) = "{name} (built-in)";
    display_font_listing = "Listing installed fonts\u{2026}";
    flat_icons = "Front-facing sidebar and summary icons";
    background_switch = "Background transparency (experimental)";
    background_switch_hint = "Lets the desktop show through the window's background: turn this on, then lower Background opacity below 100 %. Experimental on Windows: it may not work with every graphics driver.";
    background_way_out_running = "If the window becomes unusable, run tmop --opaque: a running TMOP turns opaque at once.";
    background_way_out_start = "If the window becomes unusable, close TMOP, then start it with tmop --opaque.";
    background_opacity = "Background opacity";
    background_restart = "Takes effect the next time TMOP starts.";
    background_failed = "Background transparency could not be used on this system, so TMOP switched it off.";
    background_no_compositor = "No compositor was found when TMOP started, so the background stays opaque.";
    background_no_format = "The X server offers no transparent window format, so the background stays opaque.";
    background_unsupported = "Not available on this windowing system; the background stays opaque.";
    background_software_gl = "Not available with software OpenGL; the background stays opaque.";
    background_cannot_save = "The settings folder cannot be written, so the background stays opaque.";
    temperature_unit = "Temperature";
    popout = "Popout";
    popout_desktop = "Desktop";
    popout_normal = "Normal";
    popout_topmost = "TopMost";
    popout_skin = "Popout skin";
    popout_opacity = "Popout opacity";
    popout_full_on_hover = "Full strength on mouse over";
    popout_full_on_hover_hint = "A faded popout stays out of the way of the desktop behind it, and comes back to full strength while the pointer is over it.";
    high_frequency = "High frequency visuals";
    high_frequency_hint = "Smooth graph motion and meters between data updates. Turn off to redraw only when new data arrives, minimizing CPU use.";
    high_frequency_software = "Off: this window is drawn on the CPU (software OpenGL, no graphics driver), where every frame costs tens of milliseconds of CPU time. TMOP redraws when new data arrives.";
    frames_per_second(rate) = "{rate} fps";
    bloom = "Visual bloom";
    bloom_level = "Bloom level";

    // ---- The verdict on the Summary page. The part between asterisks is highlighted ------------------------------------

    health_good = "Everything looks *good*.";
    health_good_memory = "Memory looks *good*.";
    health_good_cpu = "CPU looks *good*.";
    health_good_disk = "disk looks *good*.";
    health_good_memory_cpu = "Memory and CPU look *good*.";
    health_good_memory_disk = "Memory and disk look *good*.";
    health_good_cpu_disk = "CPU and disk look *good*.";
    health_first = "Taking the first readings.";
    health_nothing_read = "Nothing could be read.";
    health_memory_filling = "Memory is *getting full*.";
    health_memory_full = "Memory is *almost full*.";
    health_cpu_busy = "CPU is *busy*.";
    health_cpu_loaded = "CPU is *under heavy load*.";
    health_disk_busy = "Disk is *busy*.";
    health_disk_loaded = "Disk is *saturated*.";
    note_no_pressure = "No resource is under pressure.";
    note_none_memory = "The memory has no reading.";
    note_none_cpu = "The CPU has no reading.";
    note_none_disk = "The disk has no reading.";
    note_none_memory_cpu = "The memory and the CPU have no reading.";
    note_none_memory_disk = "The memory and the disk have no reading.";
    note_none_cpu_disk = "The CPU and the disk have no reading.";
    note_none_all = "The memory, the CPU and the disk have no reading.";
    note_next_memory = "The memory is measured from the next sample on.";
    note_next_cpu = "The CPU is measured from the next sample on.";
    note_next_disk = "The disk is measured from the next sample on.";
    note_next_memory_cpu = "The memory and the CPU are measured from the next sample on.";
    note_next_memory_disk = "The memory and the disk are measured from the next sample on.";
    note_next_cpu_disk = "The CPU and the disk are measured from the next sample on.";
    note_next_all = "The memory, the CPU and the disk are measured from the next sample on.";
    detail_memory(share) = "{share} of memory is in use.";
    detail_memory_full_windows(share) = "{share} of memory is in use, so Windows moves data to disk to free some, which makes apps feel slow.";
    detail_memory_full(share) = "{share} of memory is in use, so the system moves data to disk to free some, which makes apps feel slow.";
    detail_cpu(share) = "The processor is at {share}.";
    detail_disk(share) = "The disk is active {share} of the time.";
    detail_disk_loaded(share) = "The disk is active {share} of the time, so anything waiting for it feels slow.";
    detail_busiest(app, share) = "{app} is the busiest app right now ({share} CPU).";
    lasted_minutes(time) = "This has lasted {time} min.";
    lasted_seconds(time) = "This has lasted {time} s.";

    // ---- Summary: the first card and the cards of the resources --------------------------------------------------------

    hero_title = "System health";
    hero_title_pressure = "System health \u{b7} pressure";
    hero_doing = "What is my PC doing? \u{2192}";
    hero_show_memory = "Show memory users \u{2192}";
    hero_show_cpu = "Show CPU users \u{2192}";
    hero_show_disk = "Show disk users \u{2192}";
    base_clock(clock) = "Base {clock}";
    gpu_asleep = "Asleep";
    gpu_held = "Held";
    gpu_unified(size) = "Unified {size}";
    memory_in_use(size) = "{size} in use";
    memory_total(size) = "{size} total";
    disk_rates(read, write) = "R {read} \u{b7} W {write}";
    menu_disks_grouped = "Show disks grouped";
    menu_disks_separate = "Show disks separately";
    menu_gpus_grouped = "Show GPUs grouped";
    menu_gpus_separate = "Show GPUs separately";
    menu_one_gpu = "TMOP found only one GPU";
    menu_gpu_activity = "View GPU activity";
    menu_gpu_activity_hide = "Hide GPU activity";

    // ---- Summary: the link to the recorded problems --------------------------------------------------------------------

    // A heading and entries that each stand for themselves, divided by dots.
    problems_heading = "Recorded problems:";
    problems_reading = "reading\u{2026}";
    problems_failed = "could not be read";
    problems_unavailable = "not available on this system yet";
    problems_not_read = "not read yet";
    problems_not_readable = "not readable";
    problems_found[n] = "{n} finding" | "{n} findings";
    problems_none = "none of those TMOP looks for";
    problems_none_in_part = "none found in what was read";
    problems_sources_part[n] = "{n} source read in part" | "{n} sources read in part";
    problems_sources_unread[n] = "{n} source not read" | "{n} sources not read";
    problems_not_judged[n] = "{n} other warning or error not judged" | "{n} other warnings and errors not judged";
    problems_age_hours(hours) = "read {hours} h ago";
    problems_age_days[n] = "read {n} day ago" | "read {n} days ago";
    problems_hint = "Problems Windows recorded (disk and file system errors, crashes, unexpected shutdowns), devices with a problem, a CPU held below its limit and drive health";
    problems_hint_unavailable = "Problems the system recorded: not available on this system yet";
    problems_read_at(time) = "Read at {time}";

    // ---- Summary: the apps and the timeline ----------------------------------------------------------------------------

    consumers = "Top consumers";
    consumers_all = "All processes \u{2192}";
    consumers_app = "App";
    // Column headings, 80 points wide: they may be broken with \n.
    consumers_memory = "Memory";
    consumers_disk = "Disk";
    consumers_none = "No processes";
    reading_processes = "Reading the processes\u{2026}";
    timeline = "Timeline";
    timeline_empty = "Process starts and exits appear here";
    timeline_started(name) = "{name} started";
    timeline_exited(name) = "{name} exited";

    // ---- Summary: "What is my PC doing?" -------------------------------------------------------------------------------

    doing = "What is my PC doing?";
    doing_memory(app, size) = "{app} is holding {size} of memory.";
    doing_memory_across(app, size)[n] = "{app} is holding {size} of memory across {n} process." | "{app} is holding {size} of memory across {n} processes.";
    doing_cpu(app, share) = "{app} is using {share} of the processor.";
    doing_cpu_across(app, share)[n] = "{app} is using {share} of the processor across {n} process." | "{app} is using {share} of the processor across {n} processes.";
    doing_disk(app, rate) = "{app} is reading and writing {rate}.";
    doing_disk_across(app, rate)[n] = "{app} is reading and writing {rate} across {n} process." | "{app} is reading and writing {rate} across {n} processes.";
    doing_calm(app, share, size) = "{app} is the busiest app, using {share} of the processor and {size} of memory.";
    doing_none_memory = "No app is holding a noticeable amount of memory right now.";
    doing_none_memory_readable = "No app TMOP can read is holding a noticeable amount of memory right now.";
    doing_none_memory_yet = "No app has a memory reading yet.";
    doing_none_memory_unread = "No app's memory could be read.";
    doing_none_disk = "No app is reading or writing a noticeable amount right now.";
    doing_none_disk_readable = "No app TMOP can read is reading or writing a noticeable amount right now.";
    doing_none_disk_yet = "No app has a disk reading yet.";
    doing_none_disk_unread = "No app's disk use could be read.";
    doing_none_cpu = "No app is using noticeable processor time right now.";
    doing_none_cpu_readable = "No app TMOP can read is using noticeable processor time right now.";
    doing_none_cpu_yet = "No app has a processor reading yet.";
    doing_none_cpu_unread = "No app's processor use could be read.";
    doing_disk_too_windows(share) = "Disk activity is also high ({share}); with memory this full, Windows may be paging.";
    doing_disk_too(share) = "Disk activity is also high ({share}); with memory this full, the system may be swapping.";
    doing_see(app) = "See {app}'s processes";
    doing_end(app) = "End {app}\u{2026}";
    doing_expected = "This is expected";
    doing_hide = "Hide";
    memory_card = "Where the memory went";
    memory_installed(size) = "{size} installed";
    memory_largest = "Largest app";
    memory_other_apps = "Other apps";
    memory_cache = "Cache";
    memory_free = "Free";
    memory_free_size(size) = "{size} free";
    tile_normal = "Normal";
    tile_elevated(time) = "Elevated \u{b7} {time}";
    tile_critical(state) = "Critical \u{b7} {state}";

    // ---- Benchmarks: the columns of the results ------------------------------------------------------------------------

    bench_finished = "Finished";
    bench_test = "Test";
    bench_result = "Result";
    bench_details = "Details";

    // ---- Disk Space: the questions before something is deleted. The page itself is not translated yet --------------------

    @warning delete_permanently_question[n] = "Delete *{n} item* permanently?" | "Delete *{n} items* permanently?";
    @warning move_to_bin_question(bin)[n] = "Move *{n} item* to the {bin}?" | "Move *{n} items* to the {bin}?";
    move_to_bin_impossible(bin) = "Can't move these items to the {bin}";
    moving_to_bin(bin) = "*Moving* to the {bin}\u{2026}";
    deleting = "*Deleting*\u{2026}";
    @warning clean_up_question(size)[n] = "Clean up *{size}* in {n} category?" | "Clean up *{size}* in {n} categories?";

    // The categories of Clean up: a title and a line of detail.
    clean_user_cache = "User caches";
    clean_user_logs = "User logs";
    clean_xcode_derived_data = "Xcode DerivedData";
    clean_system_journal = "System journal";
    clean_package_cache = "Package manager cache";
    clean_system_caches = "System caches";
    clean_user_temp = "User temp files older than 24 h";
    clean_windows_temp = "Windows temp";
    clean_browser_caches = "Browser caches";
    clean_crash_dumps = "Crash dumps";
    clean_wer_reports = "Windows Error Reporting";
    clean_thumbnail_cache = "Thumbnail cache";
    clean_update_downloads = "Windows Update downloads";
    clean_delivery_optimization = "Delivery Optimization cache";
    clean_recycle_bin_windows = "Empty Recycle Bin";
    clean_recycle_bin = "Empty Trash";
    clean_old_downloads = "Downloads older than 90 days";
    clean_dev_artifacts = "Developer artifacts";
    clean_user_cache_macos_detail = "Everything in ~/Library/Caches; apps fill it again as needed";
    clean_user_cache_detail = "Everything in ~/.cache, browser caches included; apps fill it again as needed";
    clean_user_logs_detail = "Everything in ~/Library/Logs, crash and diagnostic reports included";
    clean_xcode_derived_data_detail = "Build products and indexes; Xcode makes them again on the next build";
    clean_system_journal_detail = "Logs in /var/log/journal; shrink them with journalctl --vacuum-time as root";
    clean_package_cache_detail = "Downloaded apt, dnf or pacman packages; clear them with apt clean, dnf clean packages or paccache -r";
    clean_system_caches_detail = "/Library/Caches, shared by every user of this Mac";
    clean_thumbnail_cache_unix_detail = "Thumbnails file managers and image viewers made; they are made again when needed";
    clean_user_temp_detail = "Files and folders in your temp folder that were not touched for a day";
    clean_windows_temp_detail = "The system temp folder";
    clean_browser_caches_detail = "Edge, Chrome and Firefox cache folders only; never profiles, passwords or history";
    clean_crash_dumps_detail = "Crash dumps, minidumps and MEMORY.DMP";
    clean_wer_reports_detail = "Archived and queued error reports";
    clean_thumbnail_cache_detail = "Explorer thumbnail and icon caches; files Explorer is using are skipped";
    clean_update_downloads_detail = "Downloaded update files Windows can fetch again; locked files are skipped";
    clean_delivery_optimization_detail = "Update files cached for sharing with other PCs; Windows fetches them again";
    @warning clean_recycle_bin_windows_warning = "Permanently removes everything in the Recycle Bin (handled by Windows)";
    @warning clean_recycle_bin_warning = "Permanently removes everything in your Trash; Trash folders on other drives are left alone";
    clean_old_downloads_windows_detail = "Goes to the Recycle Bin; needs a scan that covers your Downloads folder";
    clean_old_downloads_detail = "Goes to the Trash; needs a scan that covers your Downloads folder";
    clean_dev_artifacts_windows_detail = "node_modules, Rust target, Gradle/npm/pip/Yarn caches; goes to the Recycle Bin; needs a scan";
    clean_dev_artifacts_detail = "node_modules, Rust target, __pycache__, Gradle/npm/pip/Yarn caches; goes to the Trash; needs a scan";

    // ---- Header -----------------------------------------------------------------------------------------------------------

    header_gpu_held = "The GPU is idle and read only now and then: this is its last reading.";
    header_disk = "DISK";
    header_search = "Search processes by name, PID, user, description";
    header_on_top_on = "Always on top: on";
    header_on_top = "Always on top";
    header_theme_light = "Switch to light theme";
    header_theme_dark = "Switch to dark theme";
    header_theme_built_in_light = "Switch to the built-in light theme (your palette stays available in Settings)";
    header_theme_built_in_dark = "Switch to the built-in dark theme (your palette stays available in Settings)";
    header_more = "More";
    menu_refresh = "Refresh now";
    menu_file_in_use = "Find what's using a file\u{2026}";
    menu_windows_task_manager = "Open Windows Task Manager";
    menu_popout_on = "Popout: On";
    menu_popout_off = "Popout: Off";
    menu_about(system) = "A skinnable system monitor for {system}.";
    about_privacy = "No telemetry, no licensing. TMOP sends data to a model only when you switch on the assistant and press Send (or Test).";
    exit = "Exit";
    badge_leaves = "Data leaves this PC:";
    place_this_pc = "on this PC";
    place_your_network = "in your network";
    place_internet = "on the internet";
    badge_hint = "This stays while the assistant uses this address. Click to change it.";

    // ---- Status bar -------------------------------------------------------------------------------------------------------

    low_power = "Low power";
    low_power_on = "Low-power mode is on (Settings > General).";
    low_power_on_battery = "Low-power mode is on because this computer runs on its battery (Settings > General).";
    low_power_recording = "Graphs: no glide, glow or fill; sampling at the set rate while recording; fewer redraws while the window is in the background. Readings stay exact.";
    low_power_paused = "Graphs: no glide, glow or fill; sampling paused; fewer redraws while the window is in the background. Readings stay exact.";
    low_power_every(seconds) = "Graphs: no glide, glow or fill; sampling every {seconds} s; fewer redraws while the window is in the background. Readings stay exact.";
    low_power_every_instead(seconds, set) = "Graphs: no glide, glow or fill; sampling every {seconds} s instead of {set} s; fewer redraws while the window is in the background. Readings stay exact.";
    status_healthy = "Native providers healthy";
    processes_unknown = "\u{2014} processes";
    status_generation(number) = "Generation {number}";
    status_uptime(time) = "Up {time}";
    recording_failed(error) = "Recording: {error}";
    recording_saved(path) = "Recording saved to {path}";
    recording_runs = "Recording";
    recording_start = "Start recording to the recordings folder";
    recording_stop = "Stop recording";

    // ---- Context menu of a table header -----------------------------------------------------------------------------------

    table_move_left = "Move left";
    table_move_right = "Move right";
    table_reset_order = "Reset column order";
    table_copy_csv = "Copy table as CSV";
    table_save_csv = "Save table as CSV\u{2026}";

    // ---- Popout -----------------------------------------------------------------------------------------------------------

    popout_held = "held";
    popout_gpu_held(number) = "GPU {number} held";
    popout_gpu_unified(size) = "{size} GB unified";
    popout_disk_rates(read, write) = "R {read}  W {write}";
    popout_top(rows) = "TOP {rows} PROCESSES";
    popout_name_opacity(percent) = "popout \u{b7} {percent}%";
    popout_health_unknown = "Health *\u{2014}*";
    popout_health_good = "Health *good*";
    popout_health_elevated = "Health *elevated*";
    popout_health_critical = "Health *critical*";
    popout_busiest(app) = "{app} busiest";
    popout_skins = "Skin";
    popout_close = "Close popout";

    // ---- Messages of the status bar ---------------------------------------------------------------------------------------

    skins_failed[n] = "{n} skin failed to load" | "{n} skins failed to load";
    palettes_failed[n] = "{n} palette failed to load" | "{n} palettes failed to load";
    settings_not_saved(error) = "Could not save settings: {error}";

    // ---- Window buttons, and the icon in the notification area ------------------------------------------------------------

    window_minimize = "Minimize";
    window_restore = "Restore";
    window_maximize = "Maximize";
    close = "Close";
    tray_open = "Open TMOP";

    // ---- Settings, Notification area --------------------------------------------------------------------------------------

    tray_other_copy_icon = "Another TMOP is already running in this Windows session, possibly an older version. The notification area icon and the shortcut are not set up in this window. Close the other TMOP and start this one again to use these settings here.";
    tray_other_copy = "Another TMOP is already running in this Windows session, possibly an older version. Close it and start this TMOP again to use these settings here.";
    tray_icon_failed(error) = "The notification area icon could not be added: {error}";
    tray_icon_hint = "Windows may place the icon in the hidden icons (^) next to the clock. Drag it onto the taskbar to keep it visible.";
    tray_keep_running = "Keep TMOP running in the notification area";
    tray_keep_running_hint = "Closing or minimizing the window hides it in the notification area, next to the clock, instead of ending TMOP. Click the icon to show the window again; right-click it for Exit.";
    tray_shortcut = "Shortcut to open TMOP";
    tray_shortcut_hint = "Brings TMOP to the front from any program. Click the field, then hold Ctrl, Alt or the Windows key and press a key.";
    tray_shortcut_press = "Press the keys\u{2026}";
    tray_shortcut_choose = "Choose a shortcut";
    shortcut_not_usable(shortcut) = "{shortcut} cannot be used as a shortcut.";
    shortcut_taken(shortcut) = "{shortcut} is taken: another program or Windows itself uses it. Choose another combination.";
    shortcut_failed(error) = "The shortcut could not be registered: {error}";
    shortcut_needs_modifier(key) = "{key} alone is not a shortcut: hold Ctrl, Alt or the Windows key with it.";
    shortcut_unsupported(key) = "{key} cannot be used. Use a letter, a digit, a function key or a key such as Home or Page Up.";
    autostart = "Start with Windows";
    autostart_hint = "Starts TMOP hidden in the notification area when you sign in to Windows, for your user only.";
    autostart_this_copy = "Start this copy instead";
    autostart_switched_off = "The entry is switched off in Startup apps (Windows Settings \u{2192} Apps \u{2192} Startup), so Windows does not start TMOP.";
    autostart_other_copy(path) = "Windows starts another copy of TMOP: {path}";
    autostart_gone(path) = "Windows is set to start {path}, which no longer exists. Was TMOP moved?";
    autostart_not_kept = "Windows or your security software did not keep the start-up entry.";
    autostart_not_removed = "The start-up entry could not be removed.";
    autostart_failed(error) = "Start with Windows not changed: {error}";
    autostart_on = "TMOP starts with Windows, hidden in the notification area";
    autostart_off = "TMOP no longer starts with Windows";

    // ---- Labels of the popout's tiles, as short as the skins need them ----------------------------------------------------

    tile_disk = "DISK";
    tile_network = "NET";
    tile_memory = "MEM";
    tile_temperature = "TEMP";
    tile_power = "POWER";

    // ---- Names of keys ----------------------------------------------------------------------------------------------------

    key_ctrl = "Ctrl";
    key_shift = "Shift";
    key_delete = "Del";
}
