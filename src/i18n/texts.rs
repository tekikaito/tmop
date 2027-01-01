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
    section_modules = "Modules";
    section_assistant = "Assistant";
    section_files = "Skins and files";
    section_about = "About";

    // ---- Settings, Appearance ----------------------------------------------------------------------------------------

    language = "Language";
    language_hint = "What is not translated yet is shown in English. The command line, exported files and log lines are always English.";
    language_no_font = "No installed font has Chinese characters, so TMOP is shown in English. Install one, such as Noto Sans CJK, and start TMOP again.";
    language_back = "Back to English";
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
    palettes_plain = "Plain";
    palettes_drawings = "With drawings";
    palettes_own = "Your palettes";
    decorations = "Decorations";
    decorations_hint = "Small drawings of this theme in the free space of Summary and Performance.";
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
    hero_doing = "What is my PC doing?";
    hero_show_memory = "Show memory users";
    hero_show_cpu = "Show CPU users";
    hero_show_disk = "Show disk users";
    base_clock(clock) = "Base {clock}";
    gpu_asleep = "Asleep";
    @warning gpu_held = "Held";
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
    problems_hint_linux = "Problems the system journal recorded (disk, file system and hardware errors, crashes, failed units) and the health of the drives";
    problems_hint_macos = "Problems macOS recorded (crashes, disk errors), and how the drives and the temperature are";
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
    @warning clean_old_downloads_windows_detail = "Goes to the Recycle Bin; needs a scan that covers your Downloads folder";
    @warning clean_old_downloads_detail = "Goes to the Trash; needs a scan that covers your Downloads folder";
    @warning clean_dev_artifacts_windows_detail = "node_modules, Rust target, Gradle/npm/pip/Yarn caches; goes to the Recycle Bin; needs a scan";
    @warning clean_dev_artifacts_detail = "node_modules, Rust target, __pycache__, Gradle/npm/pip/Yarn caches; goes to the Trash; needs a scan";

    // ---- Header -----------------------------------------------------------------------------------------------------------

    @warning header_gpu_held = "The GPU is idle and read only now and then: this is its last reading.";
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
    @warning badge_leaves = "Data leaves this PC:";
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
    // How old a value is, and that there is none any more (rule 258).
    @warning old_seconds_warning(seconds) = "{seconds} s ago";
    @warning old_minutes_warning(minutes) = "{minutes} min ago";
    @warning gone_seconds_warning(seconds) = "No new readings for {seconds} s.";
    @warning gone_minutes_warning(minutes) = "No new readings for {minutes} min.";
    @warning gone_status_warning = "No new readings";
    @warning last_reading_warning(age) = "Last reading, {age}.";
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
    @warning popout_gpu_held(number) = "GPU {number} held";
    popout_gpu_unified(size) = "{size} GB unified";
    popout_disk_rates(read, write) = "R {read}  W {write}";
    popout_top(rows) = "TOP {rows} PROCESSES";
    @warning popout_top_old_warning(rows, age) = "TOP {rows} \u{b7} {age}";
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

    // ---- The compact mode ------------------------------------------------------------------------------------------------

    compact_mode = "Compact mode";
    full_view = "Full view";
    compact_memory = "Memory";
    compact_disk = "Disk";
    compact_tile_hint(view) = "Click to open {view} on Performance in the full view";
    compact_recording_hint = "The Flight Recorder is recording. Click to open it in the full view.";
    @warning last_readings_warning(age) = "Last readings {age}.";
    compact_sort_cpu = "Sort by CPU";
    compact_sort_memory = "Sort by memory";
    compact_pick = "Select an app to end it";
    compact_pick_first = "Select an app first.";
    compact_exited = "It has exited.";
    compact_of_system(app) = "{app} is part of the operating system. The Processes page in the full view lists its processes.";
    compact_no_file(app) = "Windows names no program file for {app}: it is part of the system or protected by it.";
    compact_is_tmop = "This is TMOP itself.";
    @warning compact_end_warning(name, pid) = "End {name} ({pid}). Asks first";
    @warning compact_end_tree_warning(name, pid)[n] = "End {name} ({pid}) alone or with all it started, {n} process. Asks first" | "End {name} ({pid}) alone or with all it started, {n} processes. Asks first";
    @warning compact_stays_warning[n] = "What it started stays: {n} process of that belongs to the operating system" | "What it started stays: {n} processes of that belong to the operating system";
    @warning compact_others_warning[n] = "{n} other process of this app was started on its own and goes on" | "{n} other processes of this app were started on their own and go on";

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

    // ---- Settings, Graphs: the colours of the measured values, then the rest ----------------------------------------------

    metric_thermals = "Thermals";
    metric_clock = "Clock";
    metric_power = "Power";
    metric_kernel = "Kernel";
    reset = "Reset";
    metric_reset_hint = "Back to the built-in colour";
    metric_colors_hint = "Colours that identify each metric in graphs, sparklines, meters and the popout.";
    metric_colors_unused = "Color Keyed Graphs is off: graphs and sparklines use a single blue and these colours aren't used.";
    graphs_color_keyed = "Color keyed graphs";
    graphs_dashed = "Use dashed lines on summary graphs";
    graphs_smooth = "Smooth graph curves";
    graphs_compress = "Compress older history";
    graphs_history_hint = "How much history is kept. With Compress older history on, the live part on the right of the Performance and Docker graphs tracks the grid 1:1 and older time is compressed progressively; with it off the Performance graphs fit the whole history.";
    graphs_history = "History multiplier";
    graphs_history_times(times) = "{times}\u{d7} history";
    graphs_pixels = "Pixels per update";
    graphs_pixels_hint = "With Compress older history on, each data update advances the Performance and Docker graphs by this many pixels; traces glide smoothly between updates.";

    // ---- Settings, General ------------------------------------------------------------------------------------------------

    update_speed = "Real-time update speed";
    speed_fast = "Fast \u{2014} 4/sec";
    speed_high = "High \u{2014} 2/sec";
    speed_normal = "Normal \u{2014} 1/sec";
    speed_slow = "Slow \u{2014} 0.5/sec";
    speed_paused = "Paused";
    low_power_mode = "Low-power mode";
    low_power_hint = "Uses less CPU and GPU: graphs without glide, glow or fill, updates at most once a second, fewer redraws in the background. Your other settings stay as they are.";
    low_power_battery = "Turn on automatically on battery";
    low_power_battery_hint = "Low-power mode also comes on by itself while this computer runs on its battery, and goes off again on mains power.";
    start_page = "Default start page";
    self_in_reports = "Show TMOP in reports";
    per_core_statistics = "Per core CPU statistics";
    highlight = "Highlight new and exited processes";
    highlight_hint = "Processes page: a process that starts shows in green, one that exits stays a moment in red.";
    highlight_duration = "Highlight duration";
    pawnio = "CPU temperature through PawnIO";
    pawnio_hint = "AMD Ryzen and Intel. Needs the PawnIO driver (pawnio.eu) and TMOP running as administrator. Some anti-cheat software objects to PawnIO; if a game does, switching this off may not be enough, as the driver stays installed.";

    // ---- Settings, Alerts -------------------------------------------------------------------------------------------------

    alerts_hint = "A desktop notification when a value stays above its limit for the time given, then not again until it has dropped well below the limit and at most every 10 minutes. TMOP checks in the background, also while its window is minimized.";
    alerts_paused = "Update speed is Paused, so no samples arrive and no alert can fire. Choose another speed under General.";
    alert_cpu_above = "CPU usage above";
    alert_memory_above = "Memory usage above";
    alert_temperature_above = "Temperature above";
    alert_for = "for";
    alerts_failed(error) = "No desktop notification could be shown: {error}";

    // ---- Settings, Window management and Other options --------------------------------------------------------------------

    show_uptime = "Show up time in the status bar";
    confirm_efficiency(mode) = "Ask before applying {mode}";
    efficiency_mode = "Efficiency mode";
    idle_priority = "Idle priority";
    background_priority = "Background priority";
    stop_scan_unasked = "Stop Disk Space scans without asking";
    full_account_name = "Show full account name";
    docker_hide = "Hide the Docker page";
    docker_show = "Show the Docker page";
    docker_show_hint = "No Docker was found. The page sets up TMOP's own Docker engine.";

    // ---- Settings, History ------------------------------------------------------------------------------------------------

    history_hint = "One line per minute on this PC: CPU, memory and GPU use, whether the system held the CPU back, each disk, temperatures and the names of the busiest program by CPU and by memory. TMOP sends it nowhere; an assistant you connect with TMOP --mcp can read it. Off: no new lines; what is there is still deleted after the days to keep, or now with Delete history. Off counts for every open TMOP; each of them then stays off until it is switched on there.";
    history_keep = "Keep a history of readings";
    history_days = "Days to keep";
    days[n] = "{n} day" | "{n} days";
    history_delete = "Delete history";
    @warning history_delete_question = "Delete the whole history?";
    history_folder(path) = "History folder: {path}";
    @warning keep_list_hint = "From the next scan on, saves what Disk Space, Candidates found, with the paths of the files, as cleanup-candidates.json in TMOP's data folder; only TMOP --mcp on this computer uses it. TMOP sends it nowhere; an assistant you connect that way can read the list. Off: nothing is saved, and a saved list is deleted.";
    keep_list = "Keep the list of clean-up candidates";
    history_disk_limited(size) = "On disk: {size} \u{b7} the size limit, not the days, decides what is kept";
    history_disk_off(size) = "On disk: {size} \u{b7} off, no new lines";
    history_disk_other(size) = "On disk: {size} \u{b7} another TMOP writes it";
    history_disk_failed(size, error) = "On disk: {size} \u{b7} not written: {error}";
    history_disk(size) = "On disk: {size}";
    history_no_thread = "the writer thread did not start";
    history_full = "the size limit is reached";
    history_on_not_saved(error) = "switching on could not be saved: {error}";
    history_off_not_saved(error) = "switching off could not be saved, it may be on again after a restart: {error}";
    history_not_emptied(error) = "could not delete every file: {error}";
    history_not_deleted(file, error) = "could not delete {file}: {error}";

    // ---- Settings, Skins and files, and About -----------------------------------------------------------------------------

    reload_skins = "Reload skins and palettes";
    import_tmog = "Import TMOG settings";
    open_settings_folder = "Open settings folder";
    files_loaded(skins, palettes) = "{skins} skins \u{b7} {palettes} palettes";
    files_settings(path) = "Settings file: {path}";
    files_skins(paths) = "Skin folders: {paths}";
    files_palettes(path) = "Palettes: {path}";
    files_recordings(path) = "Recordings: {path}";
    skin_error(path, error) = "Skin error: {path}: {error}";
    palette_error(path, error) = "Palette error: {path}: {error}";
    about_license = "Free and open source \u{b7} GPL-3.0 \u{b7} fonts: Inter, JetBrains Mono, Michroma (SIL OFL)";
    about_pawnio = "PawnIO modules: LGPL-2.1-or-later, licence and source in assets/pawnio at github.com/tekikaito/tmop";
    about_project = "Project on GitHub";
    about_report = "Report a problem";
    about_release_notes = "Release notes";
    about_star = "Star TMOP on GitHub";
    folder_not_opened(path, error) = "Could not open {path}: {error}";
    palettes_not_reloaded(error) = "{error}; palettes not reloaded";
    skins_reloaded(skins, palettes, errors) = "{skins} skins, {palettes} palettes, {errors} errors";
    tmog_imported(outcome) = "Imported TMOG settings ({outcome})";
    tmog_imported_in_part(outcome, keys) = "Imported TMOG settings ({outcome}); ignored unknown keys: {keys}";
    import_failed(error) = "Import failed: {error}";

    // ---- Updates: the rows in General and the dialog ----------------------------------------------------------------------

    updates_on_start = "Check for updates when TMOP starts";
    updates_on_start_hint = "Off by default. When TMOP starts, and while it keeps running (also in the notification area), at most once a day it asks GitHub for the newest release and shows what's new. Nothing else is sent.";
    updates_check_now = "Check now";
    updates_asking = "Asking GitHub\u{2026}";
    updates_available(version) = "TMOP {version} is available.";
    updates_newest(version) = "TMOP {version} is the newest version.";
    updates_failed(error) = "Update check failed: {error}";
    updates_source = "Update source";
    @warning updates_source_default(repo) = "The GitHub repository (owner/name) TMOP takes updates from. Empty: {repo}, which this copy was released from. Only enter a fork you trust: TMOP installs what it publishes.";
    @warning updates_source_fork(repo) = "Updates come from github.com/{repo}. Only enter a fork you trust: TMOP installs what it publishes.";
    updates_source_bad(repo) = "Not a GitHub repository (owner/name), so updates come from {repo}.";
    update_start_again(error) = "TMOP is updated; start it again to use the new version ({error})";
    update_skip = "Skip this version";
    update_later = "Later";
    try_again = "Try again";
    update_now = "Update now";
    copy_command = "Copy command";
    update_body(version) = "You have TMOP {version}. What's new:";
    update_title(version) = "TMOP *{version}* is available";
    update_no_notes = "This release has no notes.";
    update_page = "Open the release page";
    update_downloading_part(version, done, total) = "Downloading TMOP {version} ({done} of {total} MB)\u{2026}";
    update_downloading(version) = "Downloading TMOP {version}\u{2026}";
    update_failed(error) = "The update failed: {error}";
    update_copied = "Update command copied: paste it in a terminal";
    update_how_command = "Installed with the install command? Run it again in a terminal to update. Otherwise download the new version from the release page.";
    update_how_homebrew = "TMOP was installed with Homebrew. To update, run this in a terminal:";
    update_how_scoop = "TMOP was installed with Scoop. To update, run this in a terminal:";
    update_how_winget = "TMOP was installed with winget. It can take some days until winget has a new version. To update, exit TMOP and run this in a terminal:";
    update_how_package = "TMOP was installed from a .deb or .rpm package. To update, download the new .deb or .rpm from the release page and install it with your package manager. TMOP does not replace its own files here.";
    update_how_nix(repo) = "TMOP runs from the Nix store. To update, run `nix flake update tmop` if it is an input of your flake, or `nix run github:{repo} --refresh`. TMOP does not replace its own files here.";

    // ---- Settings, Task Manager: opening TMOP in its place ----------------------------------------------------------------

    taskmgr_replaced = "TMOP now opens in place of Windows Task Manager";
    taskmgr_restored = "Windows Task Manager is restored";
    taskmgr_not_changed(error) = "Task Manager setting not changed: {error}";
    admin_flag_removed = "TMOP no longer runs as administrator, so Ctrl+Shift+Esc and the taskbar can open it";
    admin_flag_not_removed(error) = "Run-as-administrator setting not removed: {error}";
    admin_flag_set = "TMOP is set to run as administrator (Properties \u{2192} Compatibility), so Windows refuses to open it from Ctrl+Shift+Esc or the taskbar (\u{201c}The requested operation requires elevation\u{201d}).";
    taskmgr_blocked = "Windows or your security software blocked or undid this change. Registering a program in place of Task Manager looks like malware behaviour to some security products. Allow the change in your security software (it may list a blocked registry change under Image File Execution Options\\taskmgr.exe) and try again, or leave this setting off.";
    taskmgr_not_ours = "another program replaces Task Manager, so TMOP left it alone";
    no_permission = "administrator permission was not given";
    taskmgr_not_started(error) = "Could not start Windows Task Manager: {error}";
    @warning taskmgr_risk_downloads = "This copy of TMOP is in your Downloads folder. If it is deleted, moved or unplugged, Ctrl+Shift+Esc opens nothing until Windows Task Manager is restored.";
    @warning taskmgr_risk_temporary = "This copy of TMOP is in a temporary folder. If it is deleted, moved or unplugged, Ctrl+Shift+Esc opens nothing until Windows Task Manager is restored.";
    @warning taskmgr_risk_removable = "This copy of TMOP is in a removable drive. If it is deleted, moved or unplugged, Ctrl+Shift+Esc opens nothing until Windows Task Manager is restored.";
    taskmgr_gone(path) = "Ctrl+Shift+Esc is set to open TMOP at {path}, which no longer exists, so no task manager opens.";
    @warning taskmgr_replace_question = "Open TMOP instead of *Windows Task Manager*?";
    fix_it = "Fix it";
    dismiss = "Dismiss";
    taskmgr_use_this_copy = "Use this copy";
    taskmgr_restore = "Restore Windows Task Manager";
    taskmgr_replace_hint = "Ctrl+Shift+Esc, the taskbar menu and taskmgr.exe open TMOP for every user on this PC. To undo it without TMOP, see the README or run TMOP.exe --restore-taskmgr.";
    taskmgr_replace = "Open TMOP instead of Windows Task Manager";
    waiting_for_permission = "Waiting for administrator permission\u{2026}";
    taskmgr_other_copy(path) = "Task Manager currently opens another copy of TMOP: {path}";
    taskmgr_other_gone(path) = "Task Manager is set to open {path}, which no longer exists.";
    taskmgr_foreign(command) = "Another program replaces Task Manager: {command}";
    admin_flag_remove = "Stop running TMOP as administrator";
    @warning taskmgr_confirm = "Ctrl+Shift+Esc, the taskbar menu and taskmgr.exe will open TMOP instead of Windows Task Manager, for every user on this PC. Windows will ask for administrator permission.";
    @warning taskmgr_confirm_copy(path) = "This copy is registered: {path}\nBefore moving or deleting it, turn this off again (or run TMOP.exe --restore-taskmgr).";
    @warning taskmgr_confirm_admin = "TMOP is set to run as administrator (Properties \u{2192} Compatibility). Windows cannot start such a program from Ctrl+Shift+Esc or the taskbar, so this setting is removed. You can still right-click TMOP and choose Run as administrator.";
    @warning taskmgr_confirm_foreign(command) = "This replaces the program that currently opens instead of Task Manager: {command}";
    @warning taskmgr_confirm_other(path) = "This replaces the other TMOP copy at {path}.";
    continue_ = "Continue";

    // ---- The notification of an alert -------------------------------------------------------------------------------------

    alert_cpu_high = "CPU usage high";
    alert_memory_high = "Memory usage high";
    alert_temperature_high = "Temperature high";
    alert_above(limit, time) = "Above {limit} for {time}.";
    alert_minutes(n_minutes) = "{n_minutes} min";
    alert_hottest(sensor, temperature, source) = "Hottest: {sensor} {temperature} ({source})";
    alert_busiest(name, value) = "Busiest: {name} ({value})";

    // ---- Settings, Assistant: the rows ------------------------------------------------------------------------------------

    assistant_intro = "Experimental. Asks a model of your choice. TMOP brings no model and no key, and sends nothing to a model while this is off. When it is on and tested, two pages have a button to ask it: Disk Space, Candidates (explain the clean-up candidates) and Findings (a diagnosis). Before a question is sent you see what is sent, and the model can change nothing.";
    @warning assistant_never_sent = "TMOP never sends the contents of files, command lines or window titles.";
    assistant_presets_hint = "Fills in the usual address of the program. Some set-ups of the llama.cpp server use the port 8080.";
    assistant_test_hint = "Asks the service for its models and then the model a few short, fixed, made-up questions, without a preview. Nothing about this PC is sent; a key, if there is one, goes with the questions. It can take minutes when the model has to be loaded first.";
    assistant_local = "A model on this PC";
    assistant_remote = "A model at another address";
    privacy_numbers = "Numbers";
    @warning privacy_numbers_what = "measurements, times and counts; no name of any kind";
    privacy_names = "Names";
    @warning privacy_names_what = "adds the names of programs, services, devices and drives, and of other files the ending; paths are left out";
    privacy_paths = "Paths";
    @warning privacy_paths_what = "adds paths. The profile folders of other people on this computer are replaced only in findings: elsewhere, such as in the path of a program they run, their names can show";

    // ---- Settings, Assistant: the address ---------------------------------------------------------------------------------

    @warning address_on_this_pc(host) = "{host} is on this PC. TMOP sends nothing beyond it. A program there can still pass it on, such as Ollama with a cloud model.";
    @warning address_in_your_network(host) = "{host} is in your network. What is sent there leaves this PC.";
    @warning address_on_the_internet(host) = "{host} is on the internet. What is sent there leaves this PC.";
    address_choose_mode(mode) = "Choose \u{201c}{mode}\u{201d} to use it.";
    address_use(address) = "For a model on this PC use {address}";
    address_query_services = "Services that need one, such as ?api-version= at Azure, do not work with TMOP yet";
    address_leave_out(ending, address) = "Leave out {ending} at the end, TMOP adds it itself: {address}";
    address_needs_v1(address) = "Most services need /v1 at the end: {address}/v1";
    address_enter = "Enter the address of the service, usually with /v1 at the end.";
    address_no_lookup = "TMOP does not look a name up, so it treats this one as the internet. If the computer is in your network, use its IP address.";
    bad_address_empty = "There is no address";
    bad_address_too_long = "The address is too long";
    bad_address_characters = "The address has a character in it that is not allowed, such as a space, a backslash or a letter outside A to Z";
    bad_address_white_space_around = "The address has a line break or other white space at its beginning or end";
    bad_address_no_scheme = "The address must begin with http:// or https://";
    bad_address_scheme = "The address must begin with exactly http:// or https://, not with something else";
    bad_address_user_info = "The address must not have a user name or a password in it";
    bad_address_query = "The address must not have a query (? and what follows) in it";
    bad_address_fragment = "The address must not have a fragment (# and what follows) in it";
    bad_address_host = "The name of the computer in the address is missing or not a plain name";
    bad_address_ipv4 = "An IPv4 address must be four numbers from 0 to 255 without leading zeros";
    bad_address_ipv6 = "An IPv6 address must be complete, in [ ] and without a zone";
    bad_address_ipv4_in_ipv6 = "Write the IPv4 address itself, not its IPv6 form";
    bad_address_unspecified = "0.0.0.0 and [::] are for a server to listen on, not to connect to";
    bad_address_not_one_computer = "The address does not belong to one computer";
    bad_address_port = "The port must be a number from 1 to 65535";
    bad_address_path = "The path in the address has a part or a character that is not allowed";
    key_error_no_store = "TMOP cannot reach a key store on this system now";
    key_error_refused = "The key store is locked or did not give TMOP access";
    key_error_from_environment = "The key comes from the environment variable TMOP_ASSISTANT_KEY and can only be changed there";
    key_error_bad_address = "No key can be kept for this address";
    key_error_bad_key = "This cannot be a key: it is empty, too long, or has a character that a key cannot have";
    key_error_unreadable = "What the key store has for this address is not a key";
    key_error_timed_out = "The key store did not answer in time";
    key_error_unconfirmed = "It is not known whether the key store made the change";
    key_error_old_key_gone = "The new key could not be stored, and an earlier one is already removed";
    key_error_failed(code) = "The key store reported an error (code {code})";
    endpoint_model = "No model is chosen";
    endpoint_key = "The key has a character in it that a key cannot have, such as a space or a line break";
    endpoint_key_not_allowed = "TMOP does not send a key over plain http to the internet. Use an address that begins with https://";
    net_error_cancelled = "Cancelled";
    net_error_not_sent = "TMOP did not send this request, as it does not accept how its address or a header is written";
    net_error_no_connection = "No connection to the model's address";
    net_error_timed_out = "The model did not answer in time";
    net_error_interrupted = "The connection ended before the answer was complete";
    net_error_not_http = "What is at the model's address does not answer in HTTP";
    net_error_no_curl = "TMOP needs the program curl (7.63 or newer) to ask a model, and could not use it";
    answer_too_large = "The answer is larger than TMOP reads (2 MB)";
    answer_status(status) = "The server reported an error ({status})";
    answer_not_json = "The answer is not JSON: something else may be at this address";
    answer_shape(what) = "The answer does not have the expected form: {what}";
    answer_cut_off = "Empty answer, cut off at the token limit";
    answer_empty = "The model gave an empty answer";
    assistant_is_off = "The assistant is off";
    address_not_this_pc = "The address is not on this PC, but the assistant is set to a model on this PC";

    // ---- Settings, Assistant: the key -------------------------------------------------------------------------------------

    key_earlier = "An earlier key for this address may still be in the key store of this system. TMOP would use it again after a restart, and it can be removed here then.";
    key_not_stored(error) = "The key was not stored. {error}.";
    key_not_removed(error) = "The key was not removed. {error}.";
    key_not_read(error) = "The key could not be read. {error}.";
    key_not_known(error) = "It is not known whether there is a key for this address. {error}.";
    @warning key_in_the_open = "The key goes over plain http, so others in your network can read it on the way. An address with https:// avoids that.";
    key_blocks_sending = "Nothing is sent there while there is a key.";
    key_asking = "Asking the key store. It may want you to unlock it.";
    key_storing = "Storing the key. The key store may want you to unlock it.";
    key_removing = "Removing the key. The key store may want you to unlock it.";
    key_not_asked = "The key store has not been asked yet.";
    key_from_environment = "The key comes from the environment variable TMOP_ASSISTANT_KEY and can only be changed there. It belongs to no address: TMOP uses it for the one above, but never over plain http to the internet.";
    key_environment_bad = "The environment variable TMOP_ASSISTANT_KEY is set, but what is in it cannot be a key. Correct it or take it away, then start TMOP again.";
    key_in_store = "A key for this address is in the key store of this system.";
    key_none = "No key is stored for this address. Many models on a PC need none.";
    key_in_memory_chosen = "As you chose, the key is only in memory, until TMOP closes.";
    key_in_memory = "TMOP cannot reach a key store now. The key is only in memory, until TMOP closes.";
    key_none_in_memory_chosen = "As you chose, a key you store is only kept in memory, until TMOP closes. There is none in memory for this address.";
    key_none_in_memory = "TMOP cannot reach a key store now, so it cannot tell whether one has a key. A key you store here is kept in memory, until TMOP closes.";
    key_elsewhere(address) = "The stored key belongs to {address} and is not used for the address above. If this one needs a key, store it here.";
    @warning key_would_be_open = "This address uses plain http. A key stored here would go over it, and others in your network could read it on the way.";

    // ---- Settings, Assistant: the test ------------------------------------------------------------------------------------

    key_store_busy = "The key store is still busy.";
    test_needs_key_known = "First TMOP has to know whether there is a key (see above).";
    still_asking_candidates = "The model is still answering the question of the page Candidates. TMOP asks it one thing at a time.";
    still_asking_findings = "The model is still answering the question of the page Findings. TMOP asks it one thing at a time.";
    still_ending = "A request that was cancelled is still ending.";
    test_lost = "The test ended without a result.";
    test_not_sent(reason) = "Nothing was sent. {reason}.";
    step_waiting = "waiting";
    step_running = "running\u{2026}";
    step_not_run_cancelled = "not run, cancelled";
    step_not_run_no_model = "not run, no model is chosen";
    step_not_run_no_connection = "not run, there was no connection";
    step_not_run_no_answer = "not run, the model gave no simple answer";
    step_ok = "ok";
    step_other_word = "ok, but the answer was not the word TMOP asked for";
    model_thinks = "The model thinks before it answers, which takes time and a part of its answer's length";
    model_thinks_anyway = "The service accepted the request not to think, and the model still did";
    step_not_read(reason) = "could not be read. {reason}";
    step_failed(reason) = "failed. {reason}";
    server_wrote(text) = "What the server wrote (TMOP did not check it): {text}";
    model_wrote(text) = "What the model wrote (TMOP did not check it): {text}";
    service_refuses_key = "The service may not accept the key";
    service_needs_key = "The service may need a key";
    answer_all_thinking = "The model used all of the token limit for thinking and gave no answer. The limit is maxTokens in the settings file";
    answer_refused = "The model refused to answer";
    test_part_earlier(part, when) = "{part} (from an earlier test, {when})";
    test_no_answer(when) = "Known from tests, last result {when}: the model gave no answer.";
    test_known(when, tools, json) = "Known from tests, last result {when}: the model answers, {tools}, and {json}.";
    step_models_not_chosen[n] = "{n} model, and the one you entered is not among them" | "{n} models, and the one you entered is not among them";
    step_models[n] = "ok, {n} model" | "ok, {n} models";
    minutes_ago[n] = "{n} minute ago" | "{n} minutes ago";
    hours_ago[n] = "{n} hour ago" | "{n} hours ago";
    days_ago[n] = "{n} day ago" | "{n} days ago";
    step_list = "List of models";
    step_answer = "Simple answer";
    step_tool = "Use of a tool";
    step_json = "Answer as JSON";
    step_no_models = "the service answered and names no model";
    step_json_schema = "ok, with a schema";
    step_json_plain = "ok, without a schema, which the service does not take";
    step_no_call = "failed. The model answered without using the tool";
    step_wrong_call = "failed. The model did not use the tool as it was told";
    step_not_the_json = "failed. The answer was not the JSON that was asked for";
    is_it_started = "Is the program that runs the model started, and is the port right?";
    test_none = "Nothing is known from a test yet.";
    test_of_another = "The last test result is for another address or model. Test this one before you use it.";
    can_use_tools = "it can use tools";
    cannot_use_tools = "it cannot use tools";
    tools_not_known = "it is not known whether it can use tools";
    json_schema = "it answers in JSON with a schema";
    json_plain = "it answers in JSON without a schema";
    json_unreliable = "it does not answer in JSON reliably";
    json_not_known = "it is not known whether it answers in JSON";
    time_not_known = "at a time that is not known";
    just_now = "just now";
    test_not_now(reason) = "Not possible now. {reason}";

    // ---- Settings, Assistant: labels --------------------------------------------------------------------------------------

    assistant_use = "Use";
    assistant_program = "Program";
    assistant_address = "Address";
    assistant_model = "Model";
    assistant_pick = "Pick from list";
    assistant_list_short(shown, left_out) = "The list has the first {shown} models; {left_out} more are left out. You can type any name.";
    assistant_no_name(longest) = "This is no name of a model: it is longer than {longest} characters or has one that cannot be seen.";
    assistant_name_hint = "The name as the service writes it. Without one, the test below reads the list of models to pick from.";
    assistant_key = "Key";
    read_again = "Read again";
    remove = "Remove";
    store = "Store";
    key_keep = "Keep it until TMOP closes";
    assistant_may_be_sent = "What may be sent";
    cancelling = "Cancelling\u{2026}";
    assistant_test = "Test";
    test = "Test";

    // ---- Processes: the page ----------------------------------------------------------------------------------------------

    view_system = "System";
    view_all = "All";
    view_apps = "Apps";
    view_background = "Background";
    view_suspended = "Suspended";
    power_of_package(power, package) = "{power} of {package} CPU package";
    background_processes = "Background processes";
    updates_paused = "paused";
    app_count[n] = "{n} app" | "{n} apps";
    more_processes[n] = "+ {n} more process" | "+ {n} more processes";
    sample_count[n] = "{n} sample" | "{n} samples";
    strip_network_lines = "\u{2193} solid \u{b7} \u{2191} dashed";
    axis_now = "now";
    live_every(interval) = "live \u{b7} {interval}";
    sorted_by(column) = "sorted by {column}";
    end_task = "End task";
    run_new_task = "Run new task";
    find_file_use = "Find what's using a file\u{2026}";
    refresh = "Refresh";
    group_by_app = "Group by app";
    tree_view = "Tree view";
    columns = "Columns";
    processes_none_match = "No matching processes";
    process_selected(name) = "{name} selected";
    selection_no_memory(none) = "memory {none}";
    estimated_power(power) = "{power} (est.)";
    suspend = "Suspend";
    resume = "Resume";

    // ---- Processes: the details of one ------------------------------------------------------------------------------------

    back_to_processes = "\u{2039} Processes";
    mode_is_on(mode) = "{mode}: off";
    open_file_location = "Open file location";
    end_task_tree = "End task tree\u{2026}";
    no_description = "No description";
    access_denied = "Access denied";
    resources_last(span) = "Resources \u{b7} last {span}";
    some_need_admin = "Some figures need administrator rights";
    some_need_root = "Some figures need root to read";
    network_connections = "Network connections";
    network_tab_link = "Network tab \u{2192}";
    conn_remote = "Remote";
    conn_port = "Port";
    conn_protocol = "Protocol";
    conn_state = "State";
    reading_connections = "Reading connection tables\u{2026}";
    no_connections_process = "No network connections for this process";
    no_connections = "No network connections";
    about_process = "About this process";
    path = "Path";
    command_line = "Command line";
    runs_as(kind, user) = "{kind} \u{b7} runs as {user}";
    threads_handles(threads, handles) = "{threads} \u{b7} {handles} handles";
    threads_files(threads, files) = "{threads} \u{b7} {files} open files";
    working_set_peak(now, peak) = "{now} (peak {peak})";
    fact_parent = "Parent";
    fact_started = "Started";
    fact_type = "Type";
    fact_working_set = "Working set";
    fact_commit = "Commit";
    conn_local_address = "Local address";
    conn_remote_address = "Remote address";
    conn_scope = "Scope";
    conn_open = "Open";
    conn_closed = "Closed";
    conn_listening = "Listening";
    conn_established = "Established";
    conn_unknown = "Unknown";
    scope_local = "Local";
    scope_link_local = "Link-local";
    status_running = "Running";
    status_not_responding = "Not responding";
    priority_low = "Low";
    priority_below_normal = "Below normal";
    priority_normal = "Normal";
    priority_above_normal = "Above normal";
    priority_high = "High";
    priority_realtime = "Realtime";
    ago_seconds(seconds) = "{seconds} s ago";
    ago_minutes(minutes) = "{minutes} min ago";
    ago_hours(hours, minutes) = "{hours} h {minutes} m ago";
    ago_days(days, hours) = "{days} d {hours} h ago";
    today = "Today";
    yesterday = "Yesterday";

    // ---- Processes: columns -----------------------------------------------------------------------------------------------

    col_memory_trend(span) = "Mem \u{b7} {span}";
    col_name = "Name";
    col_status = "Status";
    col_user = "User name";
    col_disk_read = "Disk read";
    col_disk_write = "Disk write";
    col_peak_memory = "Peak memory";
    col_page_faults = "Page faults";
    col_architecture = "Architecture";
    col_command = "Command";
    col_description = "Description";
    col_threads = "Threads";
    col_handles = "Handles";
    col_session = "Session";
    col_priority = "Priority";
    col_parent_pid = "Parent PID";
    col_cpu_time = "CPU time";
    col_commit = "Commit size";
    col_path = "Image path";
    col_power = "Power (est.)";
    eco_mark = "eco";
    status_exited = "Exited";

    // ---- Processes: the menu of a row -------------------------------------------------------------------------------------

    mode_turn_off(mode) = "{mode}: turn off";
    exited_no_actions = "Exited \u{b7} no actions";
    set_priority = "Set priority";
    set_affinity = "Set affinity\u{2026}";
    send_signal = "Send signal";
    view_details = "View details";
    properties = "Properties";
    search_online = "Search online";
    go_to_services = "Go to services";
    create_dump = "Create dump file";
    copy = "Copy";
    key_enter = "Enter";

    // ---- Processes: notes on network and power ----------------------------------------------------------------------------

    power_about = "Estimate: the CPU's own power figure above its idle level, split by CPU time. It leaves out the screen, graphics card and disks, so it is less than what a UPS or wall meter sees.";
    power_idle(watts) = "Idle level in use: {watts}, learned while TMOP runs. The higher it is, the fewer watts the same work shows.";
    power_idle_unknown(updates) = "The idle level is not known yet (TMOP needs {updates} updates): until then each program gets only its share of the CPU's capacity, which is less.";
    power_package_now(package, rest) = "CPU package now: {package} \u{b7} system idle / not attributed: {rest}";
    power_no_reading = "No CPU power reading in the newest sample.";
    net_unsupported = "This system reports no network use per process";
    net_needs_admin = "Network use per process needs TMOP running as administrator";
    net_starting = "Starting the network counters";
    net_elsewhere = "Network use per process is being measured by another TMOP window";
    net_stopped = "The network counters stopped; TMOP starts them again shortly";
    net_failed(error) = "The network counters could not start: {error}";
    net_lost(events, buffers) = "Events lost: {events}, buffers lost: {buffers} \u{2014} the figures may be a little low";

    // ---- Processes: what an action did ------------------------------------------------------------------------------------

    done_ended(name, pid) = "Ended {name} ({pid})";
    done_suspended(name) = "Suspended {name}";
    done_resumed(name) = "Resumed {name}";
    done_priority(name, priority) = "{name} priority: {priority}";
    done_mode_on(mode, name) = "{mode} on for {name}";
    done_mode_off(mode, name) = "{mode} off for {name}";
    done_signal(signal, name, pid) = "Sent {signal} to {name} ({pid})";
    root_ended(name, pid) = "Ended {name} ({pid}) as root";
    root_suspended(name) = "Suspended {name} as root";
    root_resumed(name) = "Resumed {name} as root";
    root_priority(name, priority) = "{name} priority: {priority} (as root)";
    root_mode_off(mode, name) = "{mode} off for {name} (as root)";
    root_signal(signal, name, pid) = "Sent {signal} to {name} ({pid}) as root";
    root_still_running(name, pid) = "Asked {name} ({pid}) to end as root; it is still running (stopped, or it ignores the request)";
    refused_not_available(system) = "not available on {system}";
    refused_ends_tmop = "refusing to terminate TMOP itself";
    refused_exited = "the process has already exited";
    refused_all_exited = "the processes have already exited";
    refused_signals_tmop(signal) = "refusing to send {signal} to TMOP itself";
    refused_no_path = "Image path unavailable";
    refused_system(error) = "{error}";
    elevated_waiting(who) = "Waiting for {who} authorization\u{2026}";
    elevated_not_started(error) = "could not start the elevated action: {error}";
    done_ended_tree[n] = "Ended {n} process(es)" | "Ended {n} process(es)";
    root_ended_tree[n] = "Ended {n} process(es) as root" | "Ended {n} process(es) as root";
    root_tree_still_running(left)[n] = "Asked {n} process(es) to end as root; {left} still running (stopped, or ignoring the request)" | "Asked {n} process(es) to end as root; {left} still running (stopped, or ignoring the request)";

    // ---- Processes: the questions before an action ------------------------------------------------------------------------

    rights_administrator = "administrator";
    rights_root = "root";
    @warning end_tree_question(app)[n] = "End {app} and all *{n} process*?" | "End {app} and all *{n} processes*?";
    @warning end_all[n] = "End all {n} process" | "End all {n} processes";
    @warning efficiency_mode_question(name) = "Turn on efficiency mode for {name}?";
    @warning idle_priority_question(name) = "Turn on idle priority for {name}?";
    @warning background_priority_question(name) = "Turn on background priority for {name}?";
    @warning efficiency_warning = "It lowers its priority and may make it less responsive.";
    @warning realtime_question = "Realtime priority can make the system unresponsive. Continue?";

    // ---- Processes: memory dump -------------------------------------------------------------------------------------------

    dump_already = "A memory dump is already being written";
    dump_writing(name) = "Writing a memory dump of {name}\u{2026}";
    dump_not_started(name, error) = "{name}: could not start the dump: {error}";
    dump_saved(name, path) = "Memory dump of {name} saved to {path}";
    dump_stopped(name) = "{name}: the dump stopped unexpectedly";
    dump_saved_title(name) = "Dump of *{name}* saved";
    @warning dump_private_warning = "It holds the whole memory of the process, so treat it as private.";
    show_in_folder = "Show in folder";

    // ---- Processes: the dialogs before a process ends ---------------------------------------------------------------------

    @warning end_tree_warning(app) = "Every {app} window closes at once. Unsaved data in those processes is lost.";
    none_affected = "None affected";
    frees_about = "Frees about";
    open_windows = "Open windows";
    system_processes = "System processes";
    @warning end_only(name, pid) = "End only {name} ({pid})";
    @warning send_signal_question(signal, name, pid) = "Send {signal} to *{name}* (PID {pid})?";
    @warning signal_term_warning = "It asks the program to end; the program may save first, or refuse.";
    @warning signal_kill_warning = "It ends at once and cannot save anything.";
    @warning signal_int_warning = "It interrupts the program like Ctrl+C in a terminal; it ends unless it handles or ignores this.";
    @warning signal_hup_warning = "It says that the terminal has closed; many programs end, some read their settings again instead.";
    @warning signal_quit_warning = "It tells the program to quit, by default with a core dump of its memory; it may handle or ignore this.";
    send_this_signal(signal) = "Send {signal}";
    nothing_at(path) = "There is no file or folder at {path}";
    recording_gone(path) = "This recording is no longer at {path}";
    @warning end_task_question(name) = "End *{name}*?";
    @warning end_task_warning(name, pid) = "{name} (PID {pid}) is closed at once. Unsaved data in it is lost.";
    @warning end_process(name) = "End {name}";
    retry_as(who) = "Retry as {who}";
    needs_rights(name, who) = "*{name}* needs {who} rights";
    retry_as_hint(reason, button) = "{reason}. {button} asks for a password (pkexec) and runs only this one action.";
    window_count[n] = "{n} window" | "{n} windows";

    // ---- Run new task -----------------------------------------------------------------------------------------------------

    launch_empty = "Type the program, file or address to open.";
    launch_not_found(name) = "\"{name}\" was not found. Check the spelling or the path.";
    launch_denied(name) = "Access to \"{name}\" was denied.";
    launch_not_for_windows(name) = "\"{name}\" is not a program this version of Windows can run.";
    launch_no_program_for(name) = "No program is set to open \"{name}\".";
    launch_needs_admin(name) = "\"{name}\" needs administrator rights. Tick Run as administrator.";
    launch_code(name, code) = "Could not start \"{name}\" (error {code}).";
    launch_single_quote = "A single quote is not closed.";
    launch_double_quote = "A double quote is not closed.";
    launch_backslash = "The line ends with a backslash.";
    launch_not_executable(name) = "\"{name}\" is not an executable file, or you may not run it.";
    launch_not_a_program(name) = "\"{name}\" is not a program the system can run.";
    launch_failed(name) = "Could not start \"{name}\".";
    launch_no_program = "Type the program to start.";
    launch_not_available = "Not available on this system.";
    run_task_lead_windows = "Type the name of a program, folder, document or Internet address, and Windows opens it for you.";
    run_task_lead = "Type a program and its arguments. It starts without a shell: quotes group words, but nothing is expanded.";
    program_or_file = "Program or file";
    browse = "Browse\u{2026}";
    run_as_administrator = "Run as administrator";
    task_starting = "Starting\u{2026}";
    ok = "OK";
    task_inherits(who) = "TMOP runs as {who}, so the new task will too.";
    task_started(name) = "Started {name}";
    browse_title = "Browse";
    all_files = "All files";
    launch_not_started = "The program could not be started.";

    // ---- Find what's using a file -----------------------------------------------------------------------------------------

    check_denied = "Access denied: run TMOP as administrator to check this file.";
    check_locked = "The file is locked by the system and cannot be checked.";
    check_failed(code) = "Windows could not check this file (error {code}).";
    file_not_open = "No program has this file open.";
    file_open_in(name)[n] = "{n} program has {name} open:" | "{n} programs have {name} open:";
    path_empty = "Type or pick the file to check.";
    path_missing = "That file does not exist.";
    path_is_folder = "That is a folder: only files can be checked.";
    find_file_use_title = "Find what's using a file";
    only_own_processes = "Only your own processes are checked.";
    check_not_run = "The check could not run.";
    find_file_use_lead = "Pick a file to see which programs have it open, for when a file cannot be moved, renamed or deleted.";
    path_of_file = "Path of a file";
    searching = "Searching\u{2026}";
    show_in_processes = "Show in Processes";
    holder_ended = "ended";
    search = "Search";
    check_not_started = "The check could not start.";
    process_gone = "That process has already ended.";

    // ---- Set affinity -----------------------------------------------------------------------------------------------------

    set_affinity_title = "Set affinity";
    affinity_all(name) = "{name} affinity: all processors";
    affinity_one(name, which) = "{name} affinity: processor {which}";
    affinity_some(name, which) = "{name} affinity: processors {which}";
    affinity_lead_windows(name, pid) = "Choose the logical processors {name} (PID {pid}) may run on. Programs it starts later inherit the choice.";
    affinity_lead(name, pid) = "Choose the logical processors {name} (PID {pid}) may run on. All its threads get the choice; programs it starts later inherit it.";
    all_processors = "All processors";
    one_processor = "At least one processor must stay selected.";
    strip_memory = "Memory";
    strip_disk = "Disk";

    // ---- Performance ------------------------------------------------------------------------------------------------------

    span_all = "history";
    previews_span(span) = "previews: last {span}";
    kernel_share(share) = "{share} kernel";
    base_and_boost(base, boost) = "base {base} \u{b7} boost {boost}";
    cores_title = "Cores";
    clock_speed = "Clock speed";
    cpu_speed = "Speed";
    sockets_title = "Sockets";
    cpu_total = "Total";
    kernel_time = "Kernel time";
    physical_memory(size) = "{size} total physical memory";
    bar_in_use(size) = "In use {size}";
    bar_cached(size) = "Cached {size}";
    bar_free(size) = "Free {size}";
    cached_note = "The cache as the system reports it. Part of it is memory in use, so it can be larger than the cached part of the bar.";
    in_use = "In use";
    usage = "Usage";
    cached = "Cached";
    committed = "Committed";
    available = "Available";
    memory_speed = "Speed";
    engines_count(count) = "{count} reported";
    busiest_engine_about = "Busiest engine of this GPU";
    utilization_about = "Utilization of this GPU";
    engines_reported = "Engines reported";
    engines = "Engines";
    utilization = "Utilization";
    busiest_engine = "Busiest engine";
    shared_memory = "Shared memory";
    unified_memory = "Unified memory";
    dedicated_memory = "Dedicated memory";
    hot_spot = "Hot spot";
    memory_temperature = "Memory temperature";
    memory_junction = "Memory junction";
    gpu_power = "Power";
    disks = "Disks";
    all_disks = "all physical disks";
    active_time = "Active time";
    read_speed = "Read speed";
    write_speed = "Write speed";
    disk_read = "Read";
    disk_write = "Write";
    firmware = "Firmware";
    storage_used = "Storage used";
    share_of_link(share) = "{share} of link";
    receive = "Receive";
    send_rate = "Send";
    link_speed = "Link speed";
    peak_at(temperature, time) = "{temperature} at {time}";
    thermal_zones[n] = "{n} thermal zone" | "{n} thermal zones";
    no_temperature(hint) = "No temperature source available. {hint}.";
    hottest_now = "Hottest now";
    peak_since_start = "Peak since start";
    zones = "Zones";
    hottest_sensor = "Hottest sensor";
    linked_latest = "Latest";
    linked_at_pointer = "At the pointer";
    linked_held = "Held";
    linked_hold = "click to hold";
    linked_let_go = "Esc lets go";
    linked_none = "Nothing measured";
    linked_not_recorded = "Not recorded for this moment";
    linked_no_comparison = "No earlier sample to compare with";
    linked_one_gpu = "Show the GPUs separately to see it";
    linked_open_activity = "Recorded while GPU activity is open";
    linked_show = "Show in Processes";
    linked_cpu = "CPU by process";
    linked_memory = "Memory by process";
    linked_memory_most = "Most in use";
    linked_memory_growth = "Grew the most since the sample before";
    linked_gpu = "GPU by process";
    linked_disk = "Transfers by process";
    linked_all_drives = "all drives";
    linked_network = "Network by process";
    linked_thermal = "Busy at the same time";
    not_available = "N/A";
    docker_host_engine(host, engine) = "Host {host} \u{b7} Engine {engine}";
    containers_running(running, all) = "{running} / {all} running";
    memory_scale(size) = "Memory (scale {size})";
    container_use(cpu, memory) = "CPU {cpu}   Mem {memory}";
    running_count(count) = "{count} running";
    containers = "Containers";
    docker_engine = "Engine";
    docker_runtime = "Runtime";
    docker_host = "Host";
    net_received = "Net rx";
    net_sent = "Net tx";
    no_containers = "No containers on this engine.";
    processors_span(span) = "Logical processors \u{b7} last {span}";
    top_cpu_span(span) = "Top CPU consumers \u{b7} {span}";
    cores_graphs = "graphs";
    cores_heatmap = "heatmap";
    cache_none = "None";
    cache_none_listed = "None listed";
    cores_hide = "Hide the processors";
    cores_show = "Show the processors";
    cpu_temp = "Temp";
    up_time = "Up time";
    sort_by_cpu = "Sort processes by CPU \u{2192}";
    yes = "Yes";
    no = "No";
    enabled = "Enabled";
    disabled = "Disabled";
    base_speed = "Base speed";
    boost_speed = "Boost speed";
    fastest_core = "Fastest core";
    performance_limit = "Performance limit";
    performance_limit_flags(limit, flags) = "{limit} \u{b7} flags {flags}";
    throttle_events_core = "Core throttle events";
    throttle_events_package = "Package throttle events";
    frequency_limit = "Frequency limit";
    physical_cores = "Physical cores";
    logical_processors = "Logical processors";
    virtual_machine = "Virtual machine";
    virtualization = "Virtualization";
    l1_cache = "L1 cache";
    l2_cache = "L2 cache";
    l3_cache = "L3 cache";
    fast_startup = "Fast Startup";
    cpu_details = "CPU details";
    cores_count[n] = "{n} core" | "{n} cores";
    threads_count[n] = "{n} thread" | "{n} threads";
    logical_processors_count[n] = "{n} logical processor" | "{n} logical processors";
    cpu_base_clock(clock) = "base {clock}";
    sockets_count[n] = "{n} socket" | "{n} sockets";
    pages_read = "Pages read";
    pages_read_about = "Pages Windows read back from disk per second to resolve hard faults (one disk read usually brings in several), the figure Performance Monitor shows as Memory\\Pages Input/sec.";
    hard_faults = "Hard faults";
    hard_faults_rate = "Hard faults per second";
    hard_faults_about_windows = "A hard fault is a page a program needed that was no longer in memory, so Windows read it back from disk (the page file or the program's own files). Many at once mean memory is short. Counted as disk reads per second (one read can bring in several pages), the figure Performance Monitor shows as Memory\\Page Reads/sec.";
    hard_faults_about_linux = "A hard fault is a page a program needed that was not in memory, so Linux had to read it back from disk (swap or the program's own files). Many at once mean memory is short. Major faults per second, from pgmajfault in /proc/vmstat.";
    page_ins = "Page-ins";
    page_ins_rate = "Page-ins per second";
    page_ins_about = "Pages macOS read back from disk into memory because a program needed them (memory that was paged out, or the program's own files). Many at once mean memory is short. Pages per second, from pageins in vm_statistics64 (vm_stat's Pageins).";

    // ---- Performance: where the figures come from (src/ui/performance/words.rs) -------------------------------------------

    source_disk_windows = "Active time (all physical disks)";
    source_disk_linux = "Active time (all physical disks, /proc/diskstats)";
    source_disk_mac = "Active time (all block storage drivers)";
    source_network_windows = "Throughput (GetIfTable2, all adapters)";
    source_network_linux = "Throughput (all adapters, sysfs)";
    source_network_mac = "Throughput (all interfaces)";
    source_gpu_windows = "Busiest engine of the busiest adapter (PDH GPU Engine counters)";
    source_gpu_linux = "Busiest engine of the busiest GPU (amdgpu sysfs, Intel DRM fdinfo, NVIDIA NVML)";
    source_gpu_mac = "GPU utilization (IOAccelerator)";
    no_gpu_windows = "No GPU Engine performance counters were reported.";
    no_gpu_linux = "No GPU utilization was reported (AMD, Intel and NVIDIA GPUs are supported).";
    no_gpu_reading = "No GPU utilization was reported.";
    source_thermal_windows = "ACPI thermal zones (firmware sensors, not the CPU package)";
    source_thermal_linux = "hwmon sensors and thermal zones";
    source_thermal_mac = "Temperatures are not available on macOS";
    thermal_hint_windows = "For CPU temperature, see PawnIO in Settings \u{2192} General, or HWiNFO's Shared Memory Support";
    thermal_hint_linux = "Load the k10temp or coretemp module (lm-sensors) for a CPU temperature";
    thermal_hint_mac = "macOS offers no public temperature sensors";
    acpi_zone = "ACPI zone";
    open_files = "Open files";
    page_file = "Page file";
    page_file_in_use = "Page file in use";
    swap = "Swap";
    swap_in_use = "Swap in use";
    power_plan = "Power plan";
    power_profile = "Power profile";
    energy_mode = "Energy mode";
    gpu_temps_held_note = "Idle, so its temperature is read only now and then: the temperature is its last reading.";
    @warning gpu_held_note = "Idle, so it is read only now and then and can power down: its figures are its last reading.";
    gpu_asleep_note = "Asleep: TMOP does not wake it to read it, so it has no reading now.";
    gpu_partial_note = "Intel GPU usage counts the programs TMOP may read. Programs of other users are not included.";
    container_unknown = "unknown";
    container_created = "created";
    container_running = "running";
    container_paused = "paused";
    container_restarting = "restarting";
    container_removing = "removing";
    container_exited = "exited";
    container_dead = "dead";

    // ---- Performance: the switch in the head of the GPU and the Disk card (src/ui/performance/view_switch.rs) -------------
    switch_grouped = "grouped";
    switch_separate = "separate";

    // ---- Performance: GPU activity ----------------------------------------------------------------------------------------

    gpu_col_power = "Power";
    process_title = "Process";
    gpu_col_dedicated = "Dedicated";
    gpu_col_shared = "Shared";
    gpu_col_load = "Util.";
    gpu_col_memory = "Memory";
    gpu_col_temp = "Temp";
    gpu_col_dedicated_short = "Ded.";
    gpu_col_shared_short = "Shared";
    gpu_no_processes = "This system reports no per-process GPU usage";
    gpu_waiting = "Waiting for GPU activity";
    process_number(pid) = "Process {pid}";
    gpu_activity = "GPU activity";
    gpu_col_unified = "Memory";
    active_time_about = "Active time of this disk";
    disk_max(share) = "max {share}";
    disk_number(number) = "Disk {number}";
    gpu_memory_kind = "Memory";
    gpu_col_unified_wide = "Unified memory";
    held = "held";

    // ---- Connections ------------------------------------------------------------------------------------------------------

    conns_filter = "Filter by process, address, port or state";
    conns_listening_about = "TCP ports accepting connections";
    conns_udp_about = "Open UDP endpoints";
    conns_processes_about = "With established connections";
    throughput = "Throughput";
    conns_inspect = "Inspect process \u{2192}";
    conns_tables = "TCP + UDP tables";
    conns_read(seconds)[n] = "TCP + UDP tables \u{b7} {n} endpoint \u{b7} refreshed {seconds} s ago" | "TCP + UDP tables \u{b7} {n} endpoints \u{b7} refreshed {seconds} s ago";
    conns_all = "All";
    conns_to_internet(count) = "{count} to the internet";
    conns_unusual = "Unusual:";
    conns_unusual_what(name, connections, endpoints) = "{name} holds {connections} connections to {endpoints} external endpoints \u{2014} most apps use 1\u{2013}3.";
    conn_badge(count) = "{count} CONN";
    read_failed(error) = "{error}";

    // ---- Power & Freq -----------------------------------------------------------------------------------------------------

    power_page_about_plan = "clocks, battery and the active power plan";
    power_page_about_profile = "clocks, battery and the active power profile";
    power_page_about_mode = "clocks, battery and the active energy mode";
    power_plans = "Power plans";
    power_profiles = "Power profiles";
    energy_modes = "Energy modes";
    no_plans_offered = "No plans offered";
    no_profiles_offered = "No profiles offered";
    no_modes_offered = "No modes offered";
    plans_installed[n] = "{n} plan installed" | "{n} plans installed";
    profiles_installed[n] = "{n} profile installed" | "{n} profiles installed";
    modes_installed[n] = "{n} mode installed" | "{n} modes installed";
    processor_policy = "Processor power policy";
    cpufreq_policy = "CPU frequency policy";
    power_settings = "Power settings";
    no_policy_linux = "Not reported by this system (no cpufreq driver)";
    not_reported = "Not reported by this system";
    reading_power_policy = "Reading power policy\u{2026}";
    profile_power_saver = "Power saver";
    profile_balanced = "Balanced";
    profile_performance = "Performance";
    profile_low_power = "Low power";
    profile_quiet = "Quiet";
    profile_cool = "Cool";
    profile_balanced_performance = "Balanced performance";
    mode_automatic = "Automatic";
    mode_low_power = "Low Power";
    min_processor_state = "Minimum processor state";
    max_processor_state = "Maximum processor state";
    energy_preference = "Energy performance preference";
    boost_mode = "Performance boost mode";
    cooling_policy = "System cooling policy";
    sleep_after = "Sleep after";
    scaling_driver = "Scaling driver";
    min_frequency = "Minimum frequency";
    max_frequency = "Maximum frequency";
    performance_boost = "Performance boost";
    display_sleep_after = "Display sleep after";
    disk_sleep_after = "Disk sleep after";
    mac_low_power_mode = "Low Power Mode";
    wake_for_network = "Wake for network access";
    boost_aggressive = "Aggressive";
    boost_efficient_enabled = "Efficient enabled";
    boost_efficient_aggressive = "Efficient aggressive";
    boost_aggressive_guaranteed = "Aggressive at guaranteed";
    boost_efficient_guaranteed = "Efficient aggressive at guaranteed";
    cooling_passive = "Passive";
    cooling_active = "Active";
    never = "Never";
    on = "On";
    preference_performance(value) = "{value} (performance)";
    preference_balanced(value) = "{value} (balanced)";
    preference_efficiency(value) = "{value} (efficiency)";
    power_note_windows = "The active plan is read from powercfg; switch plans in Windows settings.";
    power_note_daemon = "Profiles from power-profiles-daemon; switch them in the desktop's power settings or with powerprofilesctl.";
    power_note_acpi = "Profiles from the ACPI platform profile; switch them in the desktop's power settings or with powerprofilesctl.";
    power_note_no_profiles = "Read from sysfs. No power profiles are offered (power-profiles-daemon is not running).";
    power_note_pmset = "Read from pmset; change these in System Settings \u{2192} Battery (or Energy).";
    clock_average_about = "Average of all logical processors";
    per_core_clock = "Per-core clock";
    no_per_core_clocks = "This system does not report per-core clocks";
    setting = "Setting";
    scheme_active = "ACTIVE";
    clock_history = "Clock history";
    clock_history_over(span) = "Clock history \u{b7} {span}";
    collecting_samples = "Collecting samples\u{2026}";
    no_current_clock = "This system does not report the current clock";
    clock_limited = "Limited";
    clock_limited_to(limit) = "limited to {limit}";
    clock_throttled = "throttled by heat";
    clock_limit_about_windows = "Marked as limited: the times when Windows reported a performance limit below 100% for the CPU. Windows does not say in a documented way whether the power plan, heat or a power limit is behind it. A limit the processor sets by itself may not show here.";
    clock_limit_about_linux = "Marked as limited: the times when the Linux kernel counted a new thermal throttle event of the CPU. TMOP reads the count, which rises when throttling begins, so a longer stretch may be marked only at its start.";
    limit_mark(limit) = "CPU limited to {limit}";
    limit_mark_heat = "CPU throttled by heat";
    limit_mark_for(length, from, to) = "for {length}, from {from} to {to} ago";
    limit_mark_since(from) = "for the last {from}";
    limit_mark_several(from, to) = "several times, between {from} and {to} ago";
    limit_mark_counted(from, to) = "counted between {from} and {to} ago";
    limit_mark_at(at) = "reported {at} ago";
    clock_average = "Average";
    core_at(core, clock) = "Core {core}: {clock}";
    core_number(core) = "core {core}";
    package_power = "CPU package power";
    package_watts = "Package (W)";
    reading_source(source) = "Source: {source}";
    package_power_about_windows = "An estimate of the power the CPU package draws: the processor's own model (RAPL), as Windows' processor driver reports it. Not measured at the wall or the power supply.";
    package_power_about_linux = "An estimate of the power the CPU package draws: the processor's own model (RAPL), as the Linux kernel reports it (powercap). Not measured at the wall or the power supply.";
    package_power_about_hwinfo = "An estimate of the power the CPU package draws: the processor's own model (RAPL), as HWiNFO reports it. Not measured at the wall or the power supply.";
    package_power_about_system = "An estimate of the power the CPU package draws: the processor's own model (RAPL), as the system reports it. Not measured at the wall or the power supply.";
    cores_count_max(clock)[n] = "{n} core \u{b7} max {clock}" | "{n} cores \u{b7} max {clock}";
    plugged_in = "Plugged in";
    on_battery = "On battery";
    current_value = "Current";
    power_source = "Power source";
    mains_power = "AC";
    battery = "Battery";
    no_battery = "No battery reported";
    battery_health = "Battery health (est.)";
    charging = "Charging";
    charging_at(power) = "Charging {power}";
    discharging = "Discharging";
    discharging_at(power) = "Discharging {power}";
    battery_idle = "Idle";
    of_design(full, design) = "{full} of {design} Wh design";
    battery_cycles[n] = "{n} cycle" | "{n} cycles";
    battery_full_in(minutes) = "full in {minutes} min (est.)";
    battery_left(hours, minutes) = "{hours} h {minutes} min left (est.)";
    fully_charged = "Fully charged";

    // ---- Flight Recorder --------------------------------------------------------------------------------------------------

    recorder_recording(time, path)[n] = "REC {time} \u{b7} {n} sample \u{b7} Recording to {path}" | "REC {time} \u{b7} {n} samples \u{b7} Recording to {path}";
    recorder_error(error) = "{error}";
    recorder_saved(path) = "Saved {path}";
    recorder_idle[n] = "Not recording \u{b7} {n} sample in the flight ring" | "Not recording \u{b7} {n} samples in the flight ring";
    recorder_save(count) = "Save flight recorder ({count})";
    recorder_stop = "\u{25a0} Stop recording";
    recorder_start = "\u{25cf} Start recording";
    recorder_stop_after = "Stop after";
    open_folder = "Open folder";
    default_folder = "Default";
    folder = "Folder";
    recording_folder = "Recording folder";
    recording_folder_absolute = "The recording folder must be an absolute path";
    could_not_create(path, error) = "Could not create {path}: {error}";
    playback_failed(error) = "{error}";
    process_events = "Process events";
    process_events_none = "Process starts and exits appear here";
    event_start = "Start";
    event_exit = "Exit";
    event_note = "Note";
    recordings = "Recordings";
    recordings_count(count) = "{count} \u{b7} click to play back";
    recordings_none = "No recordings in this folder yet";
    recording_now(elapsed) = "recording \u{b7} {elapsed}";
    recording_loading = "loading\u{2026}";
    recording_click_hint(manager) = "Click to play back, right-click to show in {manager}";
    recordings_hint(manager) = "Right-click shows the file in {manager}.";
    playback_of(file) = "Playback {file}";
    playback = "Playback";
    playback_loading(file) = "Loading {file}\u{2026}";
    playback_close = "Close playback";
    recorder_heading = "Flight recorder";
    recorder_last(span) = "Flight recorder \u{b7} last {span}";
    recorder_last_each(span, interval) = "Flight recorder \u{b7} last {span} \u{b7} 1 sample / {interval}";
    process_event = "Process event";
    recorder_row(time, cpu, ram, disk) = "{time} \u{b7} CPU {cpu} \u{b7} RAM {ram} \u{b7} Disk {disk}";
    recorder_hint = "Hover for details \u{b7} click a recording to play it back";
    limit_none = "Until stopped";
    limit_minutes[n] = "{n} minute" | "{n} minutes";
    limit_hours[n] = "{n} hour" | "{n} hours";
    note_paused = "TMOP was hidden and paused; process starts and exits in that time are not listed";
    note_recording_started(path) = "Recording started: {path}";
    note_recording_saved(path, count) = "Recording saved: {path} ({count} samples)";
    file_manager = "file manager";

    // ---- Findings ---------------------------------------------------------------------------------------------------------

    findings_reading_sources = "Reading the sources\u{2026}";
    findings_could_not_read(error) = "Could not read: {error}";
    findings_unavailable = "Recorded problems are not available on this system yet";
    findings_subtitle(summary, time)[n] = "Last {n} day \u{b7} {summary} \u{b7} read at {time}" | "Last {n} days \u{b7} {summary} \u{b7} read at {time}";
    findings_not_read = "Not read yet";
    findings_no_sources = "No sources to read";
    findings_none_readable = "No source could be read";
    findings_none = "None of the problems TMOP looks for";
    read_devices[n] = "read {n} device" | "read {n} devices";
    read_drives[n] = "read {n} drive" | "read {n} drives";
    read_records[n] = "read {n} record" | "read {n} records";
    read_records_day[n] = "read {n} record of the last day" | "read {n} records of the last day";
    not_read_count(count) = "{count} could not be read";
    not_decoded_count(count) = "{count} could not be decoded";
    source_read = "read";
    source_not_readable(reason) = "not readable: {reason}";
    source_capped = "stopped at the limit, older records were not read";
    source_in_part = "read in part";
    severity_info = "Info";
    severity_warning_word = "Warning";
    severity_error = "Error";
    severity_critical = "Critical";
    findings_reading = "Reading\u{2026}";
    findings_failed(error) = "The sources could not be read: {error}\nTMOP cannot say whether there were problems.";
    findings_unavailable_here = "Recorded problems are not available on this system yet.";
    findings_press_refresh = "Not read yet. Press Refresh to read the sources.";
    findings_nothing_read = "No source could be read, so TMOP cannot say whether there were problems.";
    findings_none_found = "None of the problems TMOP looks for were found.";
    findings_none_found_in_part = "None of the problems TMOP looks for were found in what could be read.\nSome sources were read only in part or not at all (see above), so there may be more.";
    findings_unjudged[n] = "{n} other warning or error in the log was not judged." | "{n} other warnings and errors in the log were not judged.";
    month_1 = "Jan";
    month_2 = "Feb";
    month_3 = "Mar";
    month_4 = "Apr";
    month_5 = "May";
    month_6 = "Jun";
    month_7 = "Jul";
    month_8 = "Aug";
    month_9 = "Sep";
    month_10 = "Oct";
    month_11 = "Nov";
    month_12 = "Dec";
    day_and_time(day, month, time) = "{day} {month} {time}";
    finding_as_of(time) = "As of the read at {time}";
    finding_seen[n] = "Seen once" | "Seen {n} times";
    finding_next_start(when) = "recorded at the next start, {when}";
    finding_next_start_each(when) = "recorded at the next start each time, {when}";
    finding_forgeable = "any program can write such a record";
    findings_still_read = "The sources are still being read";
    findings_were_not_read = "The sources were not read";

    // ---- Findings ---------------------------------------------------------------------------------------------------------

    source_not_judged[n] = "{n} other warning or error not judged" | "{n} other warnings and errors not judged";

    // ---- Installed Apps ---------------------------------------------------------------------------------------------------

    apps_filter = "Filter by name, publisher or version";
    apps_largest = "Largest";
    apps_breakdown(user, narrow) = "{user} per-user, {narrow} 32-bit";
    apps = "Apps";
    apps_size = "Reported size";
    apps_sizing = "Calculating sizes\u{2026}";
    apps_size_windows = "Sum of EstimatedSize";
    apps_size_sum = "Sum of the reported sizes";
    publishers = "Publishers";
    publishers_about = "Distinct publishers";
    apps_publisher = "Publisher";
    apps_version = "Version";
    apps_installed = "Installed";
    size = "Size";
    apps_scope = "Scope";
    apps_source = "Source";
    apps_location = "Location";
    apps_none = "No installed apps were found";
    apps_reading_registry = "Reading the Uninstall registry keys\u{2026}";
    apps_reading_packages = "Reading installed packages\u{2026}";
    apps_from_registry = "from the Uninstall registry keys";
    apps_from(sources) = "from {sources}";
    apps_from_databases = "from the package databases";
    entries_count[n] = "{n} entry" | "{n} entries";
    list_and(names, last) = "{names} and {last}";
    scope_machine_64 = "Machine (64-bit)";
    scope_machine_32 = "Machine (32-bit)";
    scope_user = "User";
    scope_desktop_entry = "Desktop entry";
    scope_application = "Application";

    // ---- Benchmarks -------------------------------------------------------------------------------------------------------

    bench_cpu_single = "CPU single thread";
    bench_short_cpu_single = "CPU 1 thread";
    bench_about_cpu_single = "Integer and floating-point mix on one thread";
    bench_cpu_multi = "CPU all threads";
    bench_short_cpu_multi = "CPU all";
    bench_about_cpu_multi = "The same mix on every logical processor";
    bench_mem_bandwidth = "Memory bandwidth";
    bench_short_mem_bandwidth = "Mem bandwidth";
    bench_about_mem_bandwidth = "64 MiB block copies (read + write traffic)";
    bench_mem_latency = "Memory latency";
    bench_short_mem_latency = "Mem latency";
    bench_about_mem_latency = "Dependent random loads across 64 MiB";
    bench_disk_write = "Disk sequential write";
    bench_short_disk_write = "Disk write";
    bench_about_disk_write = "Unbuffered 4 MiB writes to a temporary file";
    bench_disk_read = "Disk sequential read";
    bench_short_disk_read = "Disk read";
    bench_about_disk_read = "Unbuffered 4 MiB reads of that file";
    bench_disk_random = "Disk random 4K read";
    bench_short_disk_random = "Disk 4K random";
    bench_about_disk_random = "Unbuffered 4 KiB reads at random offsets, queue depth 1";
    bench_group_memory = "memory";
    bench_group_disk = "disk";
    bench_run_all = "Run all";
    bench_clear = "Clear history";
    bench_folder = "Disk test folder";
    bench_folder_hint = "Folder for the disk test file";
    bench_no_results = "No results yet";
    bench_not_a_folder(path) = "{path} is not a folder";
    bench_idle = "Run all tests, or a single test from its card. Each test is time-bounded and can be cancelled.";
    bench_elapsed = "Elapsed";
    bench_remaining = "Remaining";
    bench_cpu_temp = "CPU temp";
    bench_test_of(index, total) = "test {index} of {total}";
    bench_so_far(value) = "{value} so far";
    bench_progress = "TEST PROGRESS";
    bench_queue = "QUEUE";
    bench_last_test = "Last test";
    bench_next(tests) = "Next: {tests}";
    bench_running = "running";
    bench_queued = "queued";
    bench_buffered = "buffered";
    bench_done = "done";
    bench_last_run(value, change) = "last run {value} \u{b7} {change}";
    bench_running_now = "Running\u{2026}";
    bench_run = "Run";
    bench_best(value) = "Best {value}";
    bench_latest_buffered = "Latest: buffered: this file system refuses direct I/O, so the OS cache may inflate the result";
    bench_running_of(index, total) = "running {index} of {total} \u{b7} Ctrl+9";
    bench_results[n] = "{n} result \u{b7} Ctrl+9" | "{n} results \u{b7} Ctrl+9";
    bench_starting = "Starting";
    bench_test_failed(test, error) = "{test}: {error}";
    bench_failed(error) = "{error}";
    bench_cancelled = "Cancelled";
    bench_run_finished = "Finished";

    // ---- Inventory pages: words of the readers ----------------------------------------------------------------------------

    svc_stopped = "Stopped";
    svc_starting = "Starting";
    svc_stopping = "Stopping";
    svc_continuing = "Continuing";
    svc_pausing = "Pausing";
    svc_paused = "Paused";
    svc_unknown = "Unknown";
    svc_exited = "Exited";
    svc_failed = "Failed";
    svc_reloading = "Reloading";
    svc_active = "Active";
    svc_maintenance = "Maintenance";
    svc_loaded = "Loaded";
    svc_loading = "Loading";
    svc_unloading = "Unloading";
    svc_not_loaded = "Not loaded";
    start_boot = "Boot";
    start_system = "System";
    start_automatic = "Automatic";
    start_manual = "Manual";
    start_static = "Static";
    start_masked = "Masked";
    start_indirect = "Indirect";
    start_generated = "Generated";
    start_transient = "Transient";
    start_alias = "Alias";
    start_linked = "Linked";
    start_at_load = "At load";
    start_on_demand = "On demand";
    use_unused = "Unused";
    kind_file_system = "File system";
    kind_own_process = "Own process";
    kind_shared_process = "Shared process";
    kind_other = "Other";
    kind_in_tree = "In tree";
    kind_out_of_tree = "Out of tree";
    kind_staging = "Staging";
    kind_proprietary = "Proprietary";
    kind_built_in = "Built in";
    kind_extension = "Extension";
    kind_daemon = "Daemon";
    kind_agent = "Agent";
    kind_job = "Job";

    // ---- System Info ------------------------------------------------------------------------------------------------------

    info_os = "Operating system";
    info_device = "Device";
    info_hardware = "Hardware";
    info_processor_memory = "Processor and memory";
    info_gpus = "Display adapters";
    info_edition = "Edition";
    info_build = "OS build";
    info_installed_on = "Installed on";
    info_owner = "Registered owner";
    info_firmware_version = "Firmware version";
    info_secure_boot = "Secure Boot";
    info_computer = "Computer name";
    info_domain = "Domain / workgroup";
    info_time_zone = "Time zone";
    info_system_root = "System root";
    info_desktop = "Desktop";
    info_manufacturer = "Manufacturer";
    info_model = "Model";
    info_motherboard = "Motherboard";
    info_bios_date = "BIOS date";
    info_processor = "Processor";
    info_identifier = "Identifier";
    info_rated_speed = "Rated speed";
    info_maximum_speed = "Maximum speed";
    info_installed_memory = "Installed memory";
    info_memory_speed = "Memory speed";
    info_driver(version) = "driver {version}";
    info_gpu_cores(count) = "{count} GPU cores";
    info_unsupported = "Unsupported";
    day_sunday = "Sun";
    day_monday = "Mon";
    day_tuesday = "Tue";
    day_wednesday = "Wed";
    day_thursday = "Thu";
    day_friday = "Fri";
    day_saturday = "Sat";
    info_read_at(time) = "read {time}";
    info_copy_report = "Copy report";
    info_reading = "Reading system information\u{2026}";
    info_kernel(release) = "kernel {release}";
    info_os_build(number) = "build {number}";
    last_boot(time) = "last boot {time}";

    // ---- Games (History and Summary) --------------------------------------------------------------------------------------

    games_title = "Games";
    games_subtitle = "reports from the readings of each minute \u{b7} stays on this PC";
    games_played = "Played";
    games_about = "Found by a program that fills the screen and uses the graphics card, from 10 minutes on.";
    games_found_by = "Found by its full screen and GPU use.";
    games_left_out[n] = "{n} program left out" | "{n} programs left out";
    games_take_back = "Click what is a game after all";
    games_history_off = "No evening of play is recorded. The reports come from the history of readings, which is switched off in Settings, History.";
    games_none = "No evening of play is recorded yet. After at least 10 minutes in a game that fills the screen, its report is here.";
    games_reading = "Reading the history\u{2026}";
    game_day(weekday, month, day) = "{weekday} {month}-{day}";
    game_at(day, time) = "{day}, {time}";
    game_from_to(day, from, to) = "{day}, {from} to {to}";
    game_since(day, from) = "{day}, since {from}, still running";
    game_hours(hours, minutes) = "{hours} h {minutes} min";
    game_minutes(minutes) = "{minutes} min";
    game_peak(average) = "Peak \u{b7} average {average}";
    game_highest(time) = "Highest, at {time}";
    game_most_of(total) = "At most, of {total}";
    game_most = "At most";
    game_cpu_temp = "CPU temp.";
    game_gpu_temp = "GPU temp.";
    game_load = "Use";
    game_heat = "Temperatures";
    game_held(minutes)[n] = "CPU limited: once, {minutes} min" | "CPU limited: {n} times, {minutes} min in all";
    game_not_held = "CPU not limited";
    game_held_now = "CPU limited";
    game_last(name) = "Last played: {name}";
    game_open = "Open the report";
    game_in_days = "Show in Day history";
    game_hide = "Hide";
    game_is_none = "Not a game";
    game_is_none_ask = "Not a game?";
    game_is_none_hint = "Leaves this program out of the reports. It can be taken back at the bottom of the list.";
    games_keep = "Reports about games";
    games_keep_hint = "After a game: a report with peaks, temperatures and when the CPU was limited, on the Summary page and under History. To notice a game, TMOP looks at the window in front; it does not open the game. The name of the game is kept in the history on this PC. Off: nothing is looked for and nothing is noted.";

    // ---- App history ------------------------------------------------------------------------------------------------------

    history_about = "resource use since TMOP started";
    history_filter = "Filter by name";
    history_observed = "Observed";
    history_since = "since TMOP started";
    history_applications[n] = "{n} application" | "{n} applications";
    busiest = "Busiest";
    history_io = "I/O";
    history_io_about = "read + written by apps";
    history_share = "Share of CPU time";
    history_total(time) = "{time} total";
    history_others(share) = "others {share}";
    history_peak = "Peak memory";
    history_launches = "Launches";
    history_running = "Running";
    history_collecting = "Collecting\u{2026}";

    // ---- Day history ------------------------------------------------------------------------------------------------------

    nav_day_history = "Day history";
    days_about = "one line per minute";
    days_stay = "stays on this PC";
    days_off = "switched off";
    days_in_part = "part of it could not be read";
    days_reading = "Reading the history\u{2026}";
    days_none = "No history yet.\nTMOP writes one line per minute while it runs, and the first hour appears here after a minute or two.";
    days_none_off = "The history is switched off.\nIt can be switched on in the settings: Keep a history of readings.";
    days_cpu = "CPU \u{b7} busiest minute of each hour";
    days_memory = "Memory \u{b7} highest in each hour";
    days_temperature = "Temperature \u{b7} highest in each hour";
    days_up_to(value) = "up to {value}";
    days_over(value) = "over {value}";
    days_not_running = "TMOP was not running";
    days_row(weekday, day) = "{weekday} {day}";
    days_date(weekday, day, month) = "{weekday}, {day} {month}";
    days_hour(from, to) = "{from}:00 to {to}:00";
    days_empty_hour = "There are no lines for this hour: TMOP was not running, or the history was switched off.";
    days_unread_hour = "There are no readable lines for this hour. Some lines or files of the history could not be read; or TMOP was not running, or the history was switched off.";
    days_no_lines = "No readable lines";
    days_avg_peak(avg, peak) = "avg {avg} \u{b7} peak {peak}";
    days_top_cpu = "Busiest program by CPU";
    days_top_memory = "Busiest program by memory";
    days_minutes(n, of) = "{n} of {of} min";
    days_memory_most(used, total) = "at most {used} / {total}";
    days_gpu = "GPU use";
    days_average(value) = "avg {value}";
    days_held = "CPU held back";
    days_held_about = "Minutes in which the system reported at least once that it held the CPU back. TMOP does not record a reason.";

    // ---- Startup apps -----------------------------------------------------------------------------------------------------

    startup_switch = "Enable / Disable";
    startup_select = "Select an entry first";
    startup_enable = "Enable";
    startup_disable = "Disable";
    startup_rereading = "Reading the startup entries\u{2026}";
    startup_reading = "Reading startup entries\u{2026}";
    startup_filter = "Filter by name or command";
    startup_total[n] = "of {n} startup entry" | "of {n} startup entries";
    startup_registry_user = "Registry: current user";
    startup_registry_all = "Registry: all users";
    startup_registry_narrow = "Registry: all users (32-bit)";
    startup_folder_user = "Startup folder: current user";
    startup_folder_all = "Startup folder: all users";
    startup_autostart_user = "Autostart: current user";
    startup_autostart_all = "Autostart: all users";
    startup_systemd_user = "systemd: current user";
    startup_agent_user = "Launch agent: current user";
    startup_agent_all = "Launch agent: all users";
    startup_daemon = "Launch daemon: system";
    startup_autostart = "Autostart";
    startup_autostart_about = "XDG .desktop entries";
    startup_systemd_about = "Enabled user services";
    startup_agents = "Launch agents";
    startup_agents_about = "Run when a user logs in";
    startup_daemons = "Launch daemons";
    startup_daemons_about = "Run at boot, system-wide";
    startup_registry = "Registry";
    startup_registry_about = "Run keys";
    startup_folders = "Startup folders";
    startup_folders_about = "Shortcuts in Startup";
    startup_disabled_linux = "Hidden or autostart turned off";
    startup_disabled_mac = "Disabled in launchd";
    startup_disabled_windows = "Turned off in Windows settings";
    startup_enabled_sign_in(name) = "{name} enabled, from the next sign-in";
    startup_disabled_sign_in(name) = "{name} disabled, from the next sign-in";
    startup_enabled_login(name) = "{name} enabled, from the next login";
    startup_disabled_login(name) = "{name} disabled, from the next login";
    startup_still_enabled(name) = "{name} still reads as enabled";
    startup_still_disabled(name) = "{name} still reads as disabled";
    no_longer_listed(name) = "{name} is no longer listed";
    startup_enable_failed(name) = "Could not enable *{name}*";
    startup_disable_failed(name) = "Could not disable *{name}*";
    startup_switch_failed = "Could not switch the entry";

    // ---- Why an action on a service or a startup entry is not offered -----------------------------------------------------

    why_needs_admin = "Needs administrator";
    why_needs_root = "Needs root";
    why_pending = "Wait until it has finished starting or stopping";
    why_not_running = "Not running";
    why_disabled = "Its start type is Disabled";
    why_disabled_restart = "Its start type is Disabled: it could not start again";
    why_already_running = "Already running";
    why_no_stop = "The service does not accept Stop";
    why_unknown_state = "The system reports an unknown state";
    why_already_active = "Already active";
    why_not_active = "Not active";
    why_systemd_unknown = "systemd reports an unknown state";
    why_masked = "Masked: systemd refuses to start it";
    why_no_manual_start = "The unit refuses to be started by hand";
    why_no_manual_stop = "The unit refuses to be stopped by hand";
    why_not_loaded = "Not loaded in launchd; TMOP does not load jobs";
    why_launchd_unknown = "launchd does not show its state to TMOP";
    why_keep_alive = "launchd starts it again at once (KeepAlive); TMOP does not unload jobs";
    why_no_job_file = "No job file: TMOP does not know which launchd domain it is in";
    why_select_service = "Select a service first";
    why_action_running = "Another service action is running";
    why_no_switch = "TMOP cannot switch this kind of entry";
    why_off_itself = "The all-users file turns itself off; TMOP does not override it";
    why_systemctl = "systemd user units are switched with systemctl, not by TMOP";

    // ---- Users ------------------------------------------------------------------------------------------------------------

    users_sessions[n] = "{n} session" | "{n} sessions";
    users_accounts[n] = "{n} account" | "{n} accounts";
    users_accounts_title = "Accounts";
    users_pairs = "Distinct account / session pairs";
    users_with_processes = "Accounts with processes";
    users_signed_in = "Signed in";
    users_sessions_windows = "Sessions with app windows";
    users_accounts_windows = "Accounts with app windows";
    users_windows(count) = "{count} with windows";
    users_trend = "CPU \u{b7} 60s";
    users_active = "Active \u{b7} console";
    users_services = "Services \u{b7} no window";
    users_background = "Background \u{b7} no window";
    users_session_apps(session, user) = "Session {session} \u{b7} {user} \u{b7} top apps";
    users_account_apps(user) = "{user} \u{b7} top apps";
    users_no_processes = "No processes in this session.";

    // ---- Services ---------------------------------------------------------------------------------------------------------

    svc_count[n] = "{n} service" | "{n} services";
    svc_start = "Start";
    svc_stop = "Stop";
    svc_restart = "Restart";
    svc_filter = "Filter by name or path";
    svc_only_pid = "Showing the services of this process; click to show all";
    svc_user_unit(name) = "{name} (user)";
    svc_acting_start(name) = "Starting {name}\u{2026}";
    svc_acting_stop(name) = "Stopping {name}\u{2026}";
    svc_acting_restart(name) = "Restarting {name}\u{2026}";
    svc_start_failed(name) = "Could not start *{name}*";
    svc_stop_failed(name) = "Could not stop *{name}*";
    svc_restart_failed(name) = "Could not restart *{name}*";
    svc_action_failed = "The service action failed";
    svc_reads_as(name, state) = "{name} now reads as {state}";
    svc_after_action(action, note, state) = "{action}: {note}; {state}";
    @warning svc_stop_question(name) = "Stop *{name}*?";
    @warning svc_restart_question(name) = "Restart *{name}*?";
    @warning svc_stop_warning(name) = "{name} is stopped. Programs that use it lose it until it is started again.";
    @warning svc_restart_warning(name) = "{name} is stopped and started again.";
    @warning svc_dependent_stop_warning(names) = "This running service depends on it and stops first: {names}.";
    @warning svc_dependents_stop_warning(names) = "These running services depend on it and stop first: {names}.";
    @warning svc_dependent_restart_warning(names) = "This running service depends on it and stops first: {names}. It is started again afterwards.";
    @warning svc_dependents_restart_warning(names) = "These running services depend on it and stop first: {names}. They are started again afterwards.";
    @warning svc_systemd_warning = "systemd also stops the units that require this one.";
    @warning svc_launchd_stop_warning = "launchd sends it SIGTERM. launchd may start it again when something asks for it.";
    @warning svc_launchd_restart_warning = "launchd kills the running process and starts it again.";
    @warning svc_stop_button = "Stop service";
    @warning svc_restart_button = "Restart service";
    svc_dependents_reading = "Looking for the services that depend on it\u{2026}";
    svc_dependents_unknown(error) = "The system did not say which services depend on it: {error}";

    // ---- Drivers and Services ---------------------------------------------------------------------------------------------

    drivers_filter = "Filter by name, company or path";
    svc_disabled_count(count) = "{count} disabled";
    svc_at_boot = "Start at boot";
    svc_at_boot_about = "Boot, system or automatic";
    third_party = "Third party";
    third_party_about = "Not signed by Microsoft (company name)";
    svc_shared_hosts = "Shared hosts";
    svc_shared_hosts_about = "Running in svchost groups";
    use_in_use_about = "Referenced by the kernel or other modules";
    use_unused_about = "Loaded, reference count zero";
    third_party_mac = "Bundle id outside com.apple";
    third_party_linux = "Out of tree or proprietary";
    svc_at_boot_mac = "Run at load or kept alive";
    svc_at_boot_linux = "Enabled units";
    svc_failed_about = "Last run ended with an error";
    of_services(count) = "of {count} services";
    of_modules(count) = "of {count} modules";
    of_extensions(count) = "of {count} extensions";
    of_drivers(count) = "of {count} drivers";
    modules_source = "loaded kernel modules from /proc/modules";
    extensions_source = "loaded kernel extensions from kmutil";
    drivers_source = "kernel drivers from the Service Control Manager";
    services_source = "Service Control Manager";
    reading_modules = "Reading /proc/modules\u{2026}";
    asking_kmutil = "Asking kmutil\u{2026}";
    asking_systemd = "Asking systemd\u{2026}";
    asking_launchd = "Asking launchd\u{2026}";
    reading_scm = "Reading the Service Control Manager\u{2026}";
    select_driver = "Select a driver to see its file.";
    select_module = "Select a module to see its file.";
    select_extension = "Select an extension to see its file.";
    driver_start(mode) = "{mode} start";
    copy_path = "Copy path";
    copy_name = "Copy name";
    svc_about = "What does this service do?";
    svc_select = "Select a service in the list.";
    svc_no_description = "No description provided by the service.";
    svc_not_running = "Not running";
    svc_memory_none(none) = "memory {none}";
    svc_disk_none(none) = "disk {none}";
    svc_resources = "Resources";
    unit_file(file) = "Unit file: {file}.";
    unit_documentation(links) = "Documentation: {links}.";
    col_use = "Use";
    col_author = "Author";
    col_file = "File";
    col_bundle_id = "Bundle id";
    info_manufacturer_vendor = "Vendor";
    col_bundle = "Bundle";
    col_unit = "Unit";
    col_start = "Start";
    col_program = "Program";
    col_label = "Label";
    col_program_path = "Program path";
    col_company = "Company";
    col_display_name = "Display name";
    apps_scope_col = "Scope";

    // ---- Disk Space -------------------------------------------------------------------------------------------------------

    disk_analyze = "Analyze";
    disk_clean_up = "Clean up";
    disk_candidates = "Candidates";
    disk_recent = "Recent";
    scan = "Scan";
    scan_stop = "Stop scan";
    scan_keep = "Keep scanning";
    scan_what = "Folder or drive to scan";
    scan_drive(drive) = "Scan {drive}";
    scan_first = "Pick a drive above or enter a folder, then Scan";
    @warning scan_stop_question = "Stop the *Disk Space scan*?";
    scan_stop_about = "The results found so far are kept.";
    dont_ask_again = "Don't ask again";
    not_a_folder(path) = "{path} is not a folder";
    scan_partial = "partial (scan stopped)";
    scan_parallel = "parallel";
    scan_running(files, folders, size, secs) = "Scanning\u{2026} {files} \u{b7} {folders} \u{b7} {size} \u{b7} {secs} s";
    scan_done(root, files, folders, size, secs) = "Scanned {root} \u{b7} {files} \u{b7} {folders} \u{b7} {size} \u{b7} {secs} s";
    scan_file = "1 file";
    scan_files(count) = "{count} files";
    scan_folder = "1 folder";
    scan_folders(count) = "{count} folders";
    folder_map = "Folder map";
    folder_map_of(name) = "Folder map \u{b7} {name}";
    scan_reading_mft(percent) = "Reading MFT {percent}%";
    scan_building_tree = "Building the folder tree\u{2026}";
    scan_ended_itself = "The scan stopped unexpectedly";
    folder_map_building = "Building the folder map\u{2026}";
    folder_map_hint = "Click a folder to zoom in \u{b7} right-click for the folder menu";
    space_freed(size) = "{size} freed";
    mft_unavailable(error) = "MFT unavailable: {error}, used the parallel walker";
    folder_empty = "This folder is empty";
    more_folders = "More folders";
    files_here = "Files here";
    more_folders_hint(size) = "{size} in smaller folders not drawn here\nSee the Folders tab";
    files_here_hint(size) = "{size} in files directly in this folder\nClick to list them";
    tab_folders = "Folders";
    tab_files = "Files";
    tab_largest = "Largest files";
    tab_types = "File types";
    largest_about = "Up to the 100 largest files in this folder and below";
    no_subfolders = "No sub-folders";
    include_subfolders = "Include subfolders";
    col_modified = "Modified";
    no_files_below = "No files in this folder or below";
    no_files_directly = "No files directly in this folder";
    no_files_here = "No files in this folder";
    folder_reading = "Reading folder\u{2026}";
    file_modified(time) = "Modified {time}";
    volume_almost_full(free) = "\u{25a0} {free} free \u{b7} almost full";
    volume_free(free) = "{free} free";
    volume_click(free) = "{free} free \u{b7} click to scan";
    volume_fixed = "Fixed";
    volume_removable = "Removable";
    volume_removable_short = "Removable";
    volume_network = "Network";
    volume_optical = "Optical";
    volume_ram = "RAM disk";
    age_now = "just now";
    folders_denied_macos = "macOS protects some folders (Mail, Messages, Safari, Trash). Give TMOP Full Disk Access in System Settings \u{203a} Privacy & Security to include them (after an update, remove TMOP there and add it again).";
    folders_denied_unix = "Folders of other users and of the system need root. Run TMOP as root (sudo) to include them.";
    folders_unreadable[n] = "{n} folder unreadable" | "{n} folders unreadable";
    files_count[n] = "{n} file" | "{n} files";
    files_sorting[n] = "Sorting {n} file\u{2026}" | "Sorting {n} files\u{2026}";
    age_minutes[n] = "{n} min ago" | "{n} min ago";
    age_hours[n] = "{n} hr ago" | "{n} hrs ago";
    age_days[n] = "{n} day ago" | "{n} days ago";
    age_months[n] = "{n} mo ago" | "{n} mo ago";
    age_years[n] = "{n} yr ago" | "{n} yrs ago";

    // ---- Disk Space: deleting ---------------------------------------------------------------------------------------------

    bin_windows = "Recycle Bin";
    bin_trash = "Trash";
    show_in_app(app) = "Show in {app}";
    show_in_file_manager = "Show in file manager";
    delete_off(system) = "Deleting is not available on {system} yet";
    delete_off_long(system) = "Deleting is not available on {system} yet: the safety checks that protect system and personal folders are still being built.";
    @warning goes_to_bin(bin) = "Items go to the {bin} and can be restored.";
    @warning goes_to_bin_later(bin) = "Items go to the {bin} and can be restored. Space is freed when the bin is emptied.";
    @warning goes_to_bin_large_warning(bin, system) = "Items go to the {bin}, but large items may be deleted permanently by {system}.";
    @warning goes_without_bin_warning(bin) = "Items with no {bin} on their volume are skipped and left where they are; nothing is deleted permanently.";
    @warning goes_for_good_warning = "Items are deleted permanently. This cannot be undone.";
    @warning goes_unsure_warning(bin) = "Items the {bin} may not keep are skipped and left where they are.";
    bin_checking(bin) = "Checking what can go to the {bin}\u{2026}";
    @warning delete_permanently_warning = "Delete permanently";
    @warning delete_permanently_more_warning = "Delete permanently\u{2026}";
    move_to_bin(bin) = "Move to {bin}";
    @warning deleted_for_good_warning = "Deleted for good";
    nothing_moved = "Nothing was moved";
    moved_and_skipped(moved, skipped) = "{moved}. {skipped} skipped";
    deleted_and_skipped(deleted, skipped, size) = "{deleted} deleted, {skipped} skipped ({size} freed)";
    more_warnings(count) = "+{count} more with warnings";
    more_items(count) = "+{count} more";
    will_be_skipped = "Will be skipped";
    rows_selected(count, size) = "{count} selected \u{2022} {size}";
    disk_not_admin = "Not running as administrator: slower scan, some folders unreadable, protected files can't be deleted.";
    restart_as_admin = "Restart as administrator";
    delete_failed = "delete failed";
    delete_running = "A delete is already running; try again when it has finished";
    warnings_checking = "Checking\u{2026}";
    warnings_none = "None";
    fact_items = "Items";
    fact_goes_to = "Goes to";
    fact_warnings = "Warnings";
    checking_safety = "Checking safety\u{2026}";
    @warning i_know_warning = "I know what I'm doing";
    @warning only_for_good_warning(bin) = "Items without a {bin} can only be deleted for good.";
    @warning delete_all_instead_warning = "Delete all permanently instead\u{2026}";
    items_skipped = "Some items were *skipped*";
    @warning items_moved(size, bin)[n] = "{n} item ({size}) moved to the {bin}; space is freed when the bin is emptied" | "{n} items ({size}) moved to the {bin}; space is freed when the bin is emptied";

    // ---- Disk Space: Clean up ---------------------------------------------------------------------------------------------

    windows_disk_cleanup = "Windows Disk Cleanup";
    @warning dest_emptied_windows_warning = "emptied by Windows, permanent";
    @warning dest_emptied_warning = "emptied, permanent";
    @warning dest_bin_large_warning(bin, system) = "moved to the {bin}; large items may be deleted permanently by {system}";
    @warning dest_bin(bin) = "moved to the {bin}";
    @warning dest_deleted_warning = "deleted permanently";
    @warning dest_disk_cleanup_warning = "removed by Windows Disk Cleanup (not recoverable)";
    clean_measuring = "Measuring\u{2026}";
    clean_needs(who) = "needs {who}";
    clean_selected = "Selected";
    clean_none_selected = "Nothing selected";
    clean_found = "Found in total";
    clean_not_available(error) = "Not available: {error}";
    clean_nothing = "Nothing to clean";
    clean_own_instead(error) = "{error}\nTMOP's own categories are shown instead.";
    clean_only_by(who) = "Only {who} can clean this up; TMOP shows its size and leaves it alone";
    clean_scan_first = "Run a scan first";
    clean_scanning = "Scanning\u{2026}";
    clean_items_need(items, count, who) = "{items} \u{2022} {count} need {who}";
    clean_checked = "Everything is checked against the same safety rules as manual deletes";
    clean_locations_checked = "These locations are checked against the same safety rules as manual deletes.";
    clean_go = "Clean up selected\u{2026}";
    clean_categories[n] = "{n} category" | "{n} categories";
    clean_across[n] = "across {n} category" | "across {n} categories";
    items_count[n] = "{n} item" | "{n} items";
    @warning in_use_unchecked_warning(cap)[n] = "In-use check skipped for {n} file (more than {cap} selected)" | "In-use check skipped for {n} files (more than {cap} selected)";

    // ---- Disk Space: what was removed, and back with it -------------------------------------------------------------------

    recent_card = "Recently cleaned up";
    @warning recent_restorable = "Can be restored";
    recent_in_bin(bin) = "still in the {bin}";
    recent_lost = "Not recoverable";
    recent_days(days) = "in the last {days} days";
    recent_day(day, month) = "{month}-{day}";
    recent_by_hand = "By hand";
    @warning recent_part(size, total) = "{size} of {total} can be restored";
    recent_back(done)[n] = "{done} of {n} item put back" | "{done} of {n} items put back";
    recent_restore = "Restore";
    recent_restoring = "Restoring\u{2026}";
    recent_put_back = "put back";
    @warning recent_for_good = "for good";
    recent_gone(bin) = "no longer in the {bin}";
    recent_unread(bin) = "{bin} not readable";
    recent_finder = "see the Finder";
    recent_emptied(bin) = "{bin} emptied";
    recent_nothing(days) = "Nothing was removed in the last {days} days";
    recent_no_list(error) = "The list could not be read: {error}";
    recent_foot = "Everything goes back to its old place. Nothing is overwritten.";
    recent_foot_finder = "TMOP cannot look into the Trash here. In the Finder, open the Trash, right-click the item and choose Put Back.";

    // ---- Disk Space: why an item is not deleted, or what to think of before -----------------------------------------------

    del_system_temp = "system temp/cache folder itself; delete its contents instead";
    del_windows_folder = "Windows system folder";
    del_drive_root = "drive root";
    del_program_files = "Program Files root";
    del_program_data = "ProgramData root";
    del_store_apps = "protected Windows Store apps folder";
    del_users = "Users folder";
    del_profile = "user profile root";
    del_appdata = "user AppData folder";
    del_hive = "registry hive of a user profile";
    del_dpapi = "Windows credential / DPAPI store";
    del_holds_dpapi = "contains the Windows credential / DPAPI store";
    del_temp = "Temp folder itself; delete its contents instead";
    del_holds_windows = "contains the Windows folder";
    del_holds_program_data = "contains ProgramData";
    del_holds_users = "contains the Users folder";
    del_holds_program_files = "contains Program Files";
    del_holds_profile = "contains a user profile";
    del_holds_appdata = "contains a user AppData folder";
    del_holds_onedrive = "contains your OneDrive folder";
    del_volume_info = "System Volume Information";
    del_recycle_store = "Recycle Bin storage";
    del_recovery = "Windows recovery data";
    del_system_file = "Windows system file";
    del_wsl_disk = "virtual machine / WSL disk";
    del_vm_disk = "virtual machine disk";
    del_password_db = "password database";
    del_mail_store = "mail store";
    del_git = "Git repository data";
    del_keys = "credentials / keys";
    del_saves = "game saves";
    del_onedrive = "OneDrive root";
    del_windows_old = "previous Windows installation (use Disk Cleanup to remove it safely)";
    del_package_cache = "installer Package Cache (uninstall or repair may need it)";
    del_profile_data = "browser / mail profile (passwords, history, mail)";
    del_not_utf = "the path is not valid UTF-8; rename it first";
    del_not_absolute = "not an absolute path";
    del_dots = "the path contains '..'";
    del_fs_root = "file system root";
    del_meta_store = "Trash or file system metadata store";
    del_holds_trash = "contains your Trash";
    del_mount = "mount point";
    del_home = "your home folder";
    del_holds_home = "contains your home folder";
    del_other_home = "another user's home folder";
    del_holds_other_home = "contains another user's home folder";
    del_unix_temp = "temporary folder itself; delete its contents instead";
    del_root_owned = "owned by root";
    del_other_owned = "owned by another user";
    del_essential = "essential folder of your home folder";
    del_hidden = "hidden settings or data in your home folder";
    del_hidden_below = "settings or data in a hidden folder of your home folder";
    del_library_data = "application data in your Library folder";
    del_shared = "folder shared by all users; delete its contents instead";
    del_top_level = "top-level system folder";
    del_app = "installed application";
    del_app_inside = "inside an application bundle";
    del_media = "media library";
    del_alias = "a protected folder under another name";
    del_files_of_user = "contains files of another user";
    del_too_large = "too large to check fully for other users' files";
    del_settings = "application settings";
    del_data = "application data";
    del_state = "application state";
    del_flatpak = "Flatpak application data";
    del_snap = "Snap application data";
    del_messages = "Messages history";
    @warning del_icloud = "iCloud Drive: deleting removes it from all your devices";
    @warning del_cloud = "cloud-synced files: deleting removes them everywhere";
    del_browser = "browser profile (passwords, history)";
    del_mail_profile = "mail profile";
    del_changed_folder = "it is now a folder (changed since the scan); scan again";
    del_changed_file = "it is now a file (changed since the scan); scan again";
    del_changed_link = "it is now a file or link (changed since the scan); scan again";
    del_changed = "changed since the scan; scan again";
    del_gone = "no longer exists";
    del_denied = "access denied";
    del_bin_failed = "could not be moved to the Recycle Bin";
    del_bin_off = "the Recycle Bin is turned off for this drive";
    @warning del_bin_off_advice = "the Recycle Bin is turned off for this drive; use permanent delete";
    @warning del_bin_large_advice = "too large for the Recycle Bin; use permanent delete";
    del_refused_root = "refusing to delete a drive root";
    del_refused_unix_root = "refusing to delete the root, a relative path or a path with '..'";
    del_update_cache = "Windows Update download cache; Windows re-downloads what it needs";
    del_in_use_other = "in use by another process";
    del_bad_end = "the name ends with a dot or space";
    @warning del_bad_end_advice = "the name ends with a dot or space; use permanent delete";
    del_no_bin_drive = "this drive has no Recycle Bin (network or removable drive, or the bin is turned off)";
    del_path_changed = "the path changed while it was checked; nothing was moved";
    del_bin_policy = "a policy sets the size of the Recycle Bin";
    del_bin_own = "this folder has Recycle Bin settings of its own";
    del_no_name = "the path has no file name";
    del_relative = "the path is relative";
    del_no_parent = "the path has no parent";
    del_name_not_utf = "the name is not valid UTF-8";
    del_refused_relative = "refusing a relative path or a path with '..'";
    del_many_links = "too many links in the path";
    del_timed_out = "timed out";
    del_not_run = "not run";
    del_needs_admin = "needs administrator";
    del_no_system_bin(bin) = "there is no {bin} on this system";
    del_place_file(bin) = "a file with this name is already at the old place; this one stays in the {bin}";
    del_place_folder(bin) = "a folder with this name is already at the old place; this one stays in the {bin}";
    del_bin_unreached(bin) = "could not reach the {bin}";
    del_bin_finder(bin) = "TMOP does not empty the {bin}; use the Finder";
    del_no_home_bin(bin) = "no home folder of this account, so no {bin}";
    del_mount_bin(bin) = "it is a mount point, which cannot go to the {bin}";
    del_is_bin(bin) = "that is the {bin} itself or holds it";
    del_other_system(bin) = "it is on another file system than its {bin}; nothing was moved";
    del_no_free_name(bin) = "no free name in the {bin}";
    del_bin_not_emptied(bin, system) = "emptying the {bin} is not available on {system} yet";
    del_not_on_system(system) = "deleting is not available on {system} yet";
    del_bin_unwritten(bin, error) = "could not write to the {bin}: {error}";
    del_foreign_bin(path, bin) = "{path} is not a folder of yours, so this volume has no {bin} you can use";
    del_volume_unwritable(path, bin) = "{path} is read-only or not writable, so this volume has no {bin}";
    del_volume_network(path, bin) = "{path} is a network volume, which has no {bin}";
    del_volume_read_only(path, bin) = "{path} is read-only, so it has no {bin}";
    del_not_folder_kept(path) = "{path} is not a folder; nothing was removed";
    del_not_folder(path) = "{path} is not a folder";
    del_not_created(path, error) = "could not create {path}: {error}";
    del_link_owner(path) = "the path goes through a link owned by another user ({path}); nothing was changed";
    del_link_changed(path) = "the link {path} changed while it was read; nothing was changed";
    del_partly(count, why) = "partly deleted ({count} items removed): {why}";
    del_one_left(why) = "1 item could not be removed: {why}";
    del_some_left(count, why) = "{count} items could not be removed, e.g. {why}";
    del_nothing_deleted(why) = "{why}; nothing was deleted";
    del_is_mount(path) = "it is a mount point ({path})";
    del_other_mount(path) = "{path} is another file system or mount";
    del_in_other_home(path, home) = "{path} is in another user's home folder ({home})";
    del_deep_open(count) = "folders are nested more than {count} levels deep, more than the limit on open files allows";
    del_deep(count) = "folders are nested more than {count} levels deep";
    del_bin_settings = "this drive's Recycle Bin settings could not be read";
    del_bin_limit = "the size limit of this drive's Recycle Bin is not known";
    del_bin_volume = "it is on a volume without a drive letter of its own, whose Recycle Bin limit is not known";
    del_bin_contents = "the contents of this drive's Recycle Bin could not be read";
    del_temp_elsewhere = "The temp folder is set to a system or personal folder; TMOP does not clean it";
    del_no_home = "no home folder";
    del_no_downloads = "Downloads folder not found";
    del_downloads_outside = "Downloads is not inside the scanned folder";
    del_bin_unread = "could not read the Recycle Bin";
    del_trash_unread = "could not read the Trash";
    del_no_journal = "No journal on disk";
    del_no_packages = "No apt, dnf or pacman cache";
    del_not_found = "Not found";
    del_ssh_keys = "SSH keys";
    del_gnupg_keys = "GnuPG keys";
    del_certificates = "certificate store";
    del_passwords = "password store";
    del_keyring = "keyring";
    del_keychain = "keychain";
    del_accounts = "account store";
    del_trash_store = "Trash storage; empty the Trash instead";
    del_windows_drive(why, drive) = "{why} (Windows drive {drive}:)";
    del_blocked(why) = "blocked ({why})";
    del_your_folder(name) = "your {name} folder";
    del_your_folder_itself(name) = "your {name} folder; delete its contents instead";
    del_holds_your_folder(name) = "contains your {name} folder";
    del_holds(what) = "contains your {what}";
    del_holds_mount(path) = "contains a mount point ({path})";
    del_holds_other_home_at(path) = "contains another user's home folder ({path})";
    del_other_home_at(path) = "another user's home folder ({path})";
    del_system_folder_at(path) = "system folder ({path})";
    del_files_of_users(count) = "contains files of {count} other users";
    del_in_use(who) = "in use by {who}";
    del_in_use_unix(who) = "in use by {who}; the space is freed once it closes the file";
    del_many_running_here(count, example) = "{count} running processes live here, e.g. {example}";
    del_running_here(who) = "a running process lives here: {who}";
    del_running(who) = "running program {who}";
    del_no_bin(bin, why) = "can't go to the {bin}: {why}";
    @warning del_bin_unsure_warning(why) = "{why}, so it could be deleted for good; nothing was removed";
    del_no_room(bin) = "would not fit into the {bin}; nothing was removed";
    skipped_handler(name) = "Windows Disk Cleanup: {name}";
    del_holds_install_folder(app) = "contains the install folder of {app}";
    del_install_folder(app) = "install folder of {app}";
    del_service_image(name) = "image of service/driver {name}";
    del_service_program(name) = "program of service {name}";
    del_startup_entry(name) = "startup entry {name}";
    del_holds_temp(path) = "contains the temporary folder {path}";
    del_resolves(path) = "resolves to {path}";
    del_link(path) = "link to {path}";
    del_bind_mount(path) = "bind mount of {path}";

    // ---- Disk Space: Windows Disk Cleanup ---------------------------------------------------------------------------------

    vol_setup_active = "Active Setup temporary files";
    vol_setup_active_detail = "Files left behind by component setup that are no longer needed.";
    vol_branch_cache = "BranchCache";
    vol_branch_cache_detail = "Content cached by BranchCache from other computers on the network.";
    vol_indexer = "Old search index files";
    vol_indexer_detail = "Leftover files from previous search indexing.";
    vol_shaders = "DirectX Shader Cache";
    vol_shaders_detail = "Graphics shaders created by the system; they are rebuilt when needed.";
    vol_delivery = "Delivery Optimization Files";
    vol_delivery_detail = "Update files shared with or downloaded from other PCs; no longer needed.";
    vol_driver_packages = "Device driver packages";
    vol_driver_packages_detail = "Older versions of drivers that have since been updated.";
    vol_diagnostic = "Diagnostic data viewer database";
    vol_diagnostic_detail = "Diagnostic data collected for the Diagnostic Data Viewer.";
    vol_downloaded_programs = "Downloaded Program Files";
    vol_downloaded_programs_detail = "ActiveX controls and Java applets downloaded by web pages.";
    vol_feedback = "Feedback Hub archive logs";
    vol_feedback_detail = "Logs saved by the Feedback Hub for past feedback.";
    vol_internet = "Temporary Internet Files";
    vol_internet_detail = "Cached web pages from Internet Explorer and apps that use it.";
    vol_language = "Language resource files";
    vol_language_detail = "Unused language resources and keyboard layouts.";
    vol_offline_pages = "Offline webpages";
    vol_offline_pages_detail = "Web pages stored for offline reading.";
    vol_chkdsk = "Old Check Disk files";
    vol_chkdsk_detail = "File fragments saved by Check Disk from damaged areas of the disk.";
    vol_previous = "Previous Windows installation(s)";
    @warning vol_previous_warning = "Files from an earlier Windows version; removing them prevents rolling back.";
    vol_bin = "Recycle Bin";
    @warning vol_bin_warning = "Files you deleted earlier; emptying it removes them permanently.";
    vol_retail = "Retail demo offline content";
    vol_retail_detail = "Content for the store demo mode.";
    vol_setup_logs = "Setup log files";
    vol_setup_logs_detail = "Log files written by Windows setup.";
    vol_memory_dumps = "System error memory dump files";
    vol_memory_dumps_detail = "Full memory dump written when Windows crashed.";
    vol_minidumps = "System error minidump files";
    vol_minidumps_detail = "Small memory dumps written when Windows crashed.";
    vol_temporary = "Temporary files";
    vol_temporary_detail = "Files apps stored in temporary folders that are older than 7 days.";
    vol_temporary_setup = "Temporary setup files";
    vol_temporary_setup_detail = "Files left behind by app installers.";
    vol_temporary_sync = "Temporary sync files";
    vol_temporary_sync_detail = "Temporary files from file synchronisation.";
    vol_thumbnails = "Thumbnails";
    vol_thumbnails_detail = "Cached thumbnails of pictures, videos and documents; rebuilt when needed.";
    vol_update = "Windows Update Cleanup";
    @warning vol_update_warning = "Old versions of updates that are no longer needed; removing them prevents uninstalling updates.";
    vol_discarded = "Discarded upgrade files";
    vol_discarded_detail = "Files from a Windows upgrade that were not migrated.";
    vol_versions = "User file versions";
    vol_versions_detail = "File History versions of your files that are no longer needed.";
    vol_defender = "Microsoft Defender Antivirus";
    vol_defender_detail = "Non-critical files used by Microsoft Defender Antivirus.";
    vol_reports = "Windows error reports and feedback diagnostics";
    vol_reports_detail = "Error reports and diagnostics collected by Windows.";
    vol_esd = "Windows ESD installation files";
    @warning vol_esd_warning = "Files needed to reset Windows; removing them requires installation media to reset.";
    vol_reset_logs = "Windows reset log files";
    vol_reset_logs_detail = "Log files from resetting Windows.";
    vol_upgrade_logs = "Windows upgrade log files";
    vol_upgrade_logs_detail = "Log files from Windows upgrades.";

    // ---- Disk Space: Candidates -------------------------------------------------------------------------------------------

    @warning cand_safe = "Safe to remove";
    cand_check = "Check first";
    cand_decide = "Your decision";
    cand_leftovers = "Possible leftovers";
    cand_installers = "Old installers and archives";
    cand_large = "Large files not changed for a year";
    cand_duplicates = "Duplicate files";
    @warning cand_leftovers_warning = "App data folders that no installed app points to, unchanged for 6 months; they may still hold data";
    cand_installers_detail = "Setup files, archives and disk images in Downloads and on the Desktop";
    cand_large_detail = "Files of 256 MB or more outside program and app data folders";
    @warning cand_duplicates_warning = "Same content; one copy always stays. Freed space can be less on file systems that share blocks";
    cand_no_scan = "The candidates come from a scan. Pick a drive above or Scan";
    cand_scan_running = "Scanning\u{2026} The candidates come from the finished scan";
    cand_scan_stopped = "The scan was stopped. Candidates need a complete scan";
    cand_nothing_to_offer = "Nothing to offer";
    cand_nothing_found = "Nothing found";
    cand_none_looked_at = "None in what was looked at";
    cand_compare = "Compare";
    cand_compare_again = "Compare again";
    cand_not_compared_yet = "Not compared yet";
    cand_compare_about = "Reads the files on this PC; nothing of their contents is stored or sent";
    cand_comparing = "Comparing\u{2026}";
    cand_cancelled = "Cancelled";
    cand_cancelled_about = "Nothing was kept from the partial run";
    cand_nothing_ticked = "Nothing is ticked for you. Tick what you want to remove";
    cand_still_working = "The candidates are still being worked out";
    cand_none_to_ask = "There is no candidate to ask about";
    cand_card = "Clean-up candidates";
    cand_working = "Working out\u{2026}";
    cand_found = "Found";
    cand_move(bin) = "Move selected to {bin}\u{2026}";
    @warning cand_delete_check_warning(reason, warnings) = "{reason}. The delete check warns: {warnings}";
    @warning cand_leftover_warning(age) = "TMOP found no installed app, service, startup entry or running program for this folder. It does not check scheduled tasks, Store apps or other users' apps. The folder may still hold an app's data (saves, mail, keys). Nothing in it changed for {age}";
    cand_setup_same(app, version) = "Setup file for {app}, version {version}. The same version is installed already (compared by name and version, not by publisher)";
    cand_setup_older(app, version, installed) = "Setup file for {app}, version {version}. Version {installed} is installed already (compared by name and version, not by publisher)";
    cand_setup_old(age) = "Setup file not changed for {age}";
    cand_archive_old(age) = "Archive not changed for {age}; check that you have what you need from it";
    cand_image_old(age) = "Disk image not changed for {age}";
    cand_several_apps = "Several installed apps have this name";
    @warning cand_only_copy_warning(app) = "{app} is listed as installed, but its files were not found: this may be the only copy";
    cand_other_processor(app) = "{app} is installed, but not known to be for the same processor type";
    cand_version_unclear(app) = "{app} is installed, but TMOP can't tell whether this is the same version";
    cand_other_line(version, app, installed) = "It is version {version}, the installed {app} is version {installed}: TMOP can't tell whether this setup is still needed";
    cand_newer(version, app, installed) = "It is version {version}, newer than the installed {app} (version {installed})";
    @warning cand_use_unrecorded_warning(age) = "Not changed for {age}; this PC does not record when files are opened, so it may still be in use";
    cand_use_unknown(age) = "Not changed for {age}; when it was last opened is not known";
    cand_not_opened(age, opened) = "Not changed for {age}; not opened for {opened} either";
    @warning cand_last_opened_warning(age, opened) = "Not changed for {age}; last opened {opened} ago as far as the system records it, which may be out of date";
    cand_same_content(path, why) = "Same content as {path} (kept: {why})";
    cand_kept_only = "the only copy";
    cand_kept_place = "it is outside Downloads and temp folders";
    cand_kept_oldest = "it is the oldest copy";
    cand_kept_shortest = "it has the shortest path";
    cand_kept_first = "it comes first in alphabetical order";
    cand_one_mark = "Only one of the two carries the mark Windows puts on downloads";
    cand_not_available = "Not available on this system yet";
    cand_no_app_data = "The app data folders are not inside the scanned folder";
    cand_no_downloads = "Downloads and the Desktop are not inside the scanned folder";
    cand_search_stopped = "the duplicate search stopped";
    cand_search_failed = "the duplicate search stopped unexpectedly";
    cand_apps_unread(error) = "The installed apps could not be read: {error}";
    cand_not_started(error) = "could not start: {error}";
    cand_lists_unread(lists) = "Could not read: {lists}. Without it TMOP can't tell what is left over";
    cand_only_biggest(count) = "Only the biggest {count} are listed";
    cand_not_compared(what) = "Not compared: {what}";
    cand_not_looked_at(what) = "Not looked at: {what}";
    cand_skip_cloud = "cloud or offline files";
    cand_skip_hidden = "hidden files";
    cand_skip_programs = "programs and files in program folders";
    cand_skip_in_programs = "files in program folders";
    cand_skip_sensitive = "keys, wallets, password databases and mail stores";
    cand_skip_unread = "files that could not be read";
    cand_skip_changed = "files changed since the scan";
    cand_skip_protected = "protected files";
    cand_skip_streams = "files with extra data streams";
    cand_skip_links = "other names of the same file";
    cand_skip_folders = "folders that could not be read";
    cand_skip_small = "files under 1 MB";
    cand_app_changed = "the installed app it belongs to changed since the scan; scan again";
    cand_part_unread = "part of it could not be read";
    cand_unknown_size = "not known from the scan; scan again";
    cand_changed_because(why) = "changed since the scan; scan again ({why})";
    cand_kept_gone(path) = "the copy to keep is gone ({path}), so this one stays";
    cand_kept_changed(path) = "the copy to keep changed since the comparison ({path}), so this one stays";
    cand_changed_compared = "changed since the comparison, so it stays";
    cand_shared_name = "a shared or generic folder name";
    cand_base_folder = "an app data base folder";
    cand_keeps_data = "it holds keys, mail, saves, licences or documents";
    cand_no_date = "no file with a date";
    cand_no_creation = "its creation time is not known";
    cand_recent = "created or changed recently";
    cand_small = "too small to list";
    cand_used_by(what) = "used by {what}";
    cand_belongs_to(app) = "may belong to {app}";
    cand_age_days[n] = "{n} day" | "{n} days";
    cand_age_months[n] = "{n} month" | "{n} months";
    cand_age_years[n] = "{n} year" | "{n} years";
    cand_folders_unread[n] = "{n} folder could not be read" | "{n} folders could not be read";
    cand_protected[n] = "{n} item found, but protected" | "{n} items found, but protected";
    cand_progress(done, total, read)[n] = "Comparing {done} of {total} files \u{2022} {read} read \u{2022} {n} set so far" | "Comparing {done} of {total} files \u{2022} {read} read \u{2022} {n} sets so far";
    cand_selected(size)[n] = "{n} item selected \u{2022} {size}" | "{n} items selected \u{2022} {size}";
    cand_kept_out[n] = "{n} item left out: the kept copy of a duplicate is in it" | "{n} items left out: the kept copy of a duplicate is in them";

    // ---- The assistant's panels on Candidates and Findings ---------------------------------------------------------------

    panel_explain = "Explain these candidates";
    panel_diagnose = "Diagnose these findings";
    panel_button_explain = "Explain with the assistant";
    panel_button_diagnose = "Diagnose with the assistant";
    panel_button_asking = "Assistant is answering\u{2026}";
    panel_button_answer = "Show the model's answer";
    @warning panel_button_warning = "Shows what would be sent to the model you set up. Nothing is sent before you press Send.";
    panel_back = "Back to the list";
    panel_send = "Send";
    panel_ask_again = "Ask again";
    panel_open_settings = "Open the settings";
    panel_prepare_again = "Prepare again";
    @warning panel_what_is_sent_question = "What is sent?";
    @warning panel_what_was_sent_question = "What was sent?";
    // Why the question cannot be sent now.
    panel_page_reads = "The page is reading its sources again.";
    panel_nothing_ready = "There is nothing ready to be sent.";
    panel_still_testing = "The test in Settings, Assistant is still running. TMOP asks the model one thing at a time.";
    // Before anything is sent.
    @warning panel_preparing_warning = "Preparing the question. Nothing is sent yet. The key store may want you to unlock it.";
    @warning panel_nothing_sent_warning = "Nothing has been sent yet.";
    panel_last_day = "Last 24 hours";
    panel_last_week = "Last 7 days";
    panel_range_day(time) = "What was recorded in the 24 hours before the read at {time}, and how this computer was at that read.";
    panel_range_week(time) = "What was recorded in the 7 days before the read at {time}, and how this computer was at that read.";
    panel_model(model) = "Model: {model}";
    @warning panel_may_be_sent_warning(level, what) = "What may be sent: {level} ({what}).";
    panel_all_candidates[n] = "The one candidate is in the request." | "All {n} candidates are in the request.";
    panel_all_findings[n] = "The one finding is in the request." | "All {n} findings are in the request.";
    panel_some_candidates(sent, all) = "{sent} of {all} candidates are in the request, the largest first.";
    panel_one_candidate(all) = "1 of {all} candidates is in the request, the largest first.";
    panel_some_findings(sent, all) = "{sent} of {all} findings are in the request, the worst first.";
    panel_one_finding(all) = "1 of {all} findings is in the request, the worst first.";
    panel_left_out(limit)[n] = "{n} is left out: TMOP keeps a request below {limit} characters, because many models on a PC cannot read more." | "{n} are left out: TMOP keeps a request below {limit} characters, because many models on a PC cannot read more.";
    panel_shortened[n] = "{n} of them is sent without the longest texts, for the same reason." | "{n} of them are sent without the longest texts, for the same reason.";
    panel_sources_shortened[n] = "Why {n} source could not be read in full is too long and not in the request." | "Why {n} sources could not be read in full is too long and not in the request.";
    @warning panel_key_goes_warning = "Your key for this address goes with it. In what is shown here it is hidden.";
    panel_thinks(tokens) = "In its test this model thought before it answered, although TMOP asked it not to. Thinking counts towards the {tokens} tokens an answer may have, so there may be none left for the answer.";
    panel_no_room(limit) = "Nothing can be sent: not even one entry fits below the {limit} characters of a request.";
    panel_only_numbers = "Nothing can be sent: at the level Numbers the list of candidates is left out. Another level can be chosen in Settings, Assistant.";
    panel_no_candidate = "There is no candidate to ask about.";
    panel_no_finding = "There is no finding to ask about.";
    panel_patience(time) = "An answer can take minutes. TMOP waits at most {time}.";
    panel_waiting(model, time) = "Waiting for the answer of {model}: {time}";
    panel_may_leave = "You can leave this page meanwhile.";
    elapsed_seconds(seconds) = "{seconds} s";
    elapsed_minutes(minutes) = "{minutes} min";
    elapsed_both(minutes, seconds) = "{minutes} min {seconds} s";
    // What a read of the findings allows to say when there is none: the sentences of tools::findings.
    read_nothing = "No source could be read, so nothing is known about problems of this computer.";
    read_none_found = "None of the problems TMOP looks for was found in this time range; it does not look for every problem.";
    read_none_in_part = "Nothing was found in what was read, which does not mean that there are no problems.";
    read_after_range[n] = "{n} problem is dated after the end of this range and left out." | "{n} problems are dated after the end of this range and left out.";
    read_not_read(all)[n] = "{n} of {all} sources was not read." | "{n} of {all} sources were not read.";
    read_in_part(all)[n] = "{n} of {all} sources was read only in part." | "{n} of {all} sources were read only in part.";
    read_short(all)[n] = "{n} of {all} sources does not cover the whole range." | "{n} of {all} sources do not cover the whole range.";
    // What TMOP could not read or did not look at.
    @warning panel_not_all_candidates_warning(what) = "TMOP did not look at everything, so there can be more candidates than these. {what}.";
    @warning panel_not_all_findings_warning = "TMOP could not read everything, so there can be problems that are not listed here:";
    gap_folders[n] = "{n} folder could not be read in this scan" | "{n} folders could not be read in this scan";
    gap_scan_unknown = "nothing is known of the scan";
    gap_not_compared = "not compared";
    gap_comparison_stopped = "comparison stopped";
    gap_comparison_failed = "comparison failed";
    gap_not_available = "not available on this system";
    gap_in_part = "not everything was looked at";
    gap_in_part_because(what) = "not everything was looked at ({what})";
    gap_gone[n] = "{n} candidate of the list on this page is not there any more, so TMOP left it out." | "{n} candidates of the list on this page are not there any more, so TMOP left them out.";
    gap_not_checked[n] = "Of {n} candidate TMOP could not find out whether it is still there." | "Of {n} candidates TMOP could not find out whether they are still there.";
    gap_range = "does not cover the whole time range";
    // The answer.
    @warning panel_from_a_model_warning = "Answer from a model. It can be wrong.";
    @warning panel_look_yourself_warning = "It ticked nothing and changed no level. Look at each file yourself before you remove it.";
    @warning panel_recorded_under_warning = "What TMOP recorded stands under each statement. The model changed nothing on this PC.";
    @warning panel_from_warning(model, host, time, level) = "From {model} at {host}, after {time}. What could be sent: {level}.";
    panel_older_candidates = "The list of candidates has changed since. This answer is about the list as it was.";
    panel_older_findings = "The sources were read again since. This answer is about the earlier read.";
    panel_own_summary(size, levels)[n] = "TMOP's own count of what was asked about: {n} candidate, {size} in all (a file in two groups counts twice). By TMOP's level: {levels}." | "TMOP's own count of what was asked about: {n} candidates, {size} in all (a file in two groups counts twice). By TMOP's level: {levels}.";
    panel_level_count(count, level) = "{count} \u{201c}{level}\u{201d}";
    @warning panel_check_warns_warning = "TMOP's delete check warns about it";
    panel_remove_it = "remove it";
    panel_check_it = "check it first";
    panel_keep_it = "keep it";
    panel_suggests(word) = "The model suggests: {word}.";
    @warning panel_set_back_warning(word) = "The model's suggestion was not one that TMOP allows here. TMOP set it back, and this holds: {word}.";
    panel_explanation_dropped = "Its explanation is not shown, because it goes with that suggestion.";
    panel_no_explanation = "There is no explanation that TMOP can show.";
    panel_sure_low = "How sure the model says it is: low, or it did not say";
    panel_sure_medium = "How sure the model says it is: medium";
    panel_sure_high = "How sure the model says it is: high";
    panel_recorded = "TMOP recorded:";
    panel_show_finding = "Show it in the list";
    panel_can_mean = "What the findings can mean";
    panel_can_do = "What you can do next";
    panel_not_measured = "What the model says was not measured";
    @warning panel_general_warning = "General advice, not based on a reading.";
    @warning panel_models_words_warning = "The model's own words, not a reading of TMOP:";
    // Which texts of the answer are not shown; {count} stands for texts.
    panel_not_shown(why)[n] = "{n} text of the answer is not shown: {why}." | "{n} texts of the answer are not shown: {why}.";
    dropped_not_sent(count) = "{count} about a candidate that was not sent, or about one for the second time";
    dropped_not_allowed(count) = "{count} with a suggestion that TMOP does not allow";
    dropped_figure(count) = "{count} with a figure that TMOP did not send for it";
    dropped_number(count) = "{count} with a number that TMOP did not send for it";
    dropped_summary(count) = "{count} the model's summary, in place of which TMOP writes its own line";
    dropped_no_evidence(count) = "{count} without a finding that was sent as evidence";
    dropped_no_words(count) = "{count} without words, or more than TMOP shows";
    dropped_others(count) = "{count} next steps or notes that name something TMOP did not send, or have no words";
    dropped_too_many(count) = "{count} next steps or notes more than TMOP asks for";
    panel_not_explained[n] = "The answer says nothing usable about {n} candidate of the request." | "The answer says nothing usable about {n} candidates of the request.";
    @warning panel_no_statement_warning = "There is no statement about the findings that TMOP can show. That does not mean that all is well.";
    // No answer.
    panel_settings_changed = "The settings of the assistant or its key were changed, so what was prepared here is out of date.";
    panel_list_changed = "The list on this page has changed, so what was prepared here is out of date.";
    panel_moved = "Another address or model was set while the request ran. TMOP cancelled it and shows nothing of its answer.";
    panel_cancelled = "Cancelled.";
    panel_lost = "It ended without a result.";
    @warning panel_sent_nothing_warning = "Nothing was sent.";
    @warning panel_not_sent_warning = "The question was not sent.";
    @warning panel_maybe_sent_warning = "The question may have reached the model already.";
    @warning panel_was_sent_warning = "The question had been sent.";
    panel_cut_off(tokens) = "The answer reached the limit of {tokens} tokens before its end, so TMOP shows nothing of it.";
    panel_cut_off_thought = "The model thought before it answered, and that counts too.";
    panel_token_limit = "The limit is maxTokens in the settings file. A model that does not think needs less.";
    panel_not_tested = "This model has not been tested at this address. Run the test first: Settings, Assistant, Test.";
    panel_test_failed = "In its last test this model gave no answer. Run the test again: Settings, Assistant, Test.";
    panel_no_identity = "TMOP could not read the name of the user or of this PC, so it cannot leave them out of the texts. At the level Numbers, in Settings, Assistant, no names are sent.";
    panel_no_list = "TMOP could not put the list together in the form it passes on.";
    panel_nothing_to_send = "There was nothing to send.";
    panel_wait(time) = "The service asks to wait {time} before the next try.";
    panel_filtered = "The service ended the answer with its content filter, so TMOP shows nothing of it.";
    panel_not_checkable = "The model gave no answer that TMOP can check, so TMOP shows nothing of it. Another try, or another model, can help.";

    // ---- The Docker page -------------------------------------------------------------------------------------------------

    docker_stacks = "Stacks";
    docker_images = "Images";
    docker_volumes = "Volumes";
    docker_networks = "Networks";
    docker_local = "Local Docker";
    docker_add_host_button = "Add host\u{2026}";
    docker_run_container = "Run container\u{2026}";
    docker_filter = "Filter";
    docker_notifications = "Notifications";
    docker_read_only = "Read-only";
    docker_connected(version, os, arch, host) = "Connected \u{b7} Docker {version} ({os}/{arch}) \u{b7} host {host}";
    docker_connected_to(host) = "Connected \u{b7} host {host}";
    docker_unreachable = "Engine not reachable";
    docker_unreachable_why(error) = "Engine not reachable \u{b7} {error}";
    docker_connecting = "Connecting\u{2026}";
    docker_connecting_dots = "Connecting...";
    docker_no_notification(error) = "No desktop notification: {error}";
    docker_alert(title, text) = "{title}: {text}";
    docker_alert_exited = "Container exited unexpectedly";
    docker_alert_exited_text(name, code) = "{name} exited with code {code}";
    docker_alert_memory = "Container ran out of memory";
    docker_alert_memory_text(name) = "{name} was killed by the OOM killer";
    docker_alert_loop = "Container is restarting repeatedly";
    docker_alert_loop_text(name) = "{name} keeps restarting";
    docker_more_alerts[n] = "{n} more container alert" | "{n} more container alerts";
    docker_more_alerts_text = "Open TMOP's Docker page to see the containers.";
    // The tables.
    docker_col_image = "Image";
    docker_col_cpu = "CPU %";
    docker_col_net = "Net rx / tx";
    docker_col_ports = "Ports";
    docker_col_age = "Age";
    docker_col_stack = "Stack";
    docker_col_services = "Services";
    docker_col_running = "Running";
    docker_col_compose = "Compose file";
    docker_col_working_dir = "Working dir";
    docker_col_repository = "Repository:tag";
    docker_col_id = "Id";
    docker_col_driver = "Driver";
    docker_col_mountpoint = "Mountpoint";
    docker_col_used_by = "Used by";
    docker_col_scope = "Scope";
    docker_col_subnets = "Subnets";
    docker_just_now = "just now";
    docker_minutes_ago[n] = "{n} minute ago" | "{n} minutes ago";
    docker_hours_ago[n] = "{n} hour ago" | "{n} hours ago";
    docker_days_ago[n] = "{n} day ago" | "{n} days ago";
    docker_busy(name, what) = "{name} ({what}...)";
    docker_starting = "Starting";
    docker_stopping = "Stopping";
    docker_restarting = "Restarting";
    docker_killing = "Killing";
    docker_pausing = "Pausing";
    docker_resuming = "Resuming";
    docker_removing = "Removing";
    docker_pruning = "Pruning";
    docker_none_containers = "No containers";
    docker_none_stacks = "No Compose stacks";
    docker_none_images = "No images";
    docker_none_volumes = "No volumes";
    docker_none_networks = "No networks";
    docker_no_match = "No matches for the filter";
    docker_empty_unreachable = "Engine not reachable\nStart Docker Desktop or pick another host.";
    // What a button or a menu line does.
    docker_pause = "Pause";
    docker_unpause = "Unpause";
    @warning docker_remove_dots = "Remove...";
    @warning docker_down_dots = "Down...";
    docker_run_image_dots = "Run image...";
    docker_run_dots = "Run...";
    docker_pull_dots = "Pull image...";
    docker_compose_up_dots = "Up from compose file...";
    docker_open_compose = "Open compose file";
    docker_export_dots = "Export...";
    docker_import_dots = "Import...";
    @warning docker_prune_stopped_dots = "Prune stopped...";
    @warning docker_prune_dangling_dots = "Prune dangling...";
    @warning docker_prune_unused_dots = "Prune unused...";
    @warning docker_prune_dots = "Prune...";
    // Why it cannot be used now.
    docker_why_busy = "This object is busy";
    docker_why_no_row = "Select a row first";
    docker_why_read_only = "This host is read-only";
    docker_why_running = "Already running";
    docker_why_not_running = "Not running";
    docker_why_none_running = "Nothing is running";
    docker_why_no_compose = "No compose file on this machine";
    docker_why_builtin = "Built-in networks cannot be removed";
    docker_why_container = "Container is not running";
    docker_why_context = "Context is read-only";
    // The selected object.
    docker_tab_logs = "Logs";
    docker_tab_inspect = "Inspect";
    docker_tab_stats = "Stats";
    docker_tab_terminal = "Terminal";
    docker_exec = "Exec";
    docker_hint_containers = "Select a container for logs, inspect, stats and files.";
    docker_hint_stacks = "Select a stack for its merged logs.";
    docker_hint_volumes = "Select a volume to browse its files.";
    docker_hint_images = "Select an image to run or remove it.";
    docker_hint_networks = "Select a network to see its details.";
    docker_no_terminal_container(name) = "Container {name} not found for the terminal request";
    docker_a_stack(services, running, all) = "stack \u{b7} {services} \u{b7} {running}/{all} running";
    docker_stack_only = "stack";
    docker_stack_services[n] = "{n} service" | "{n} services";
    docker_a_volume(driver) = "volume \u{b7} {driver}";
    docker_fact_tags = "Tags";
    docker_fact_created = "Created";
    docker_fact_dangling = "Dangling";
    docker_fact_gateways = "Gateways";
    docker_fact_internal = "Internal";
    docker_fact_attachable = "Attachable";
    docker_fact_yes = "yes";
    docker_fact_no = "no";
    docker_log_times = "Timestamps";
    docker_log_resume = "Resume";
    docker_log_clear = "Clear";
    docker_save_as = "Save as...";
    docker_log_file = "Log";
    docker_log_saved(path)[n] = "Saved {n} line to {path}" | "Saved {n} lines to {path}";
    docker_save_failed(error) = "Save failed: {error}";
    docker_log_lines(all, dropped, shown) = "{all} lines ({dropped} dropped), {shown} shown";
    docker_inspect_copied = "Copied the inspect output";
    docker_loading = "Loading...";
    docker_working = "Working...";
    docker_stats_waiting = "Waiting for the first sample.";
    docker_stats_stopped = "Stats are shown for running containers.";
    docker_memory_percent = "Memory %";
    docker_net_rx = "Net rx";
    docker_net_tx = "Net tx";
    docker_block_read = "Block read";
    docker_block_write = "Block write";
    docker_graph_net = "Network rx / tx";
    docker_graph_block = "Block read / write";
    docker_file_mode = "Mode";
    docker_file_link = "Link";
    docker_upload = "Upload...";
    docker_download = "Download...";
    docker_folder_up = "Up";
    docker_folder_empty = "Empty directory";
    docker_downloaded(path) = "Downloaded to {path}";
    docker_uploaded(name, path) = "Uploaded {name} to {path}";
    // Terminal.
    docker_new_session = "New session";
    docker_session_command = "Command (empty = bash, then sh)";
    docker_session_user = "User (optional)";
    docker_session_shell(shell) = "shell: {shell}";
    docker_session_none = "No terminal session - click New session to open a shell in the container";
    docker_session_failed(name, error) = "{name}: {error}";
    session_ended(why) = "Session ended \u{2014} {why}";
    // Questions before something is removed.
    docker_on_host(host) = "Host: {host}";
    @warning docker_remove_container_question(name) = "Remove container {name}?";
    @warning docker_running_killed_warning = "The container is running and will be killed.";
    @warning docker_remove_anonymous = "Also remove anonymous volumes";
    @warning docker_force = "Force";
    @warning docker_remove_container = "Remove container";
    @warning docker_remove_image_question(name) = "Remove image {name}?";
    @warning docker_remove_image = "Remove image";
    @warning docker_remove_volume_question(name) = "Remove volume {name}?";
    @warning docker_data_lost_warning = "Its data is lost.";
    @warning docker_remove_volume = "Remove volume";
    @warning docker_remove_network_question(name) = "Remove network {name}?";
    @warning docker_remove_network = "Remove network";
    @warning docker_down_question(name) = "Stop and remove the containers and networks of stack {name}?";
    @warning docker_down_stack = "Down stack";
    @warning docker_remove_volumes = "Also remove volumes";
    docker_confirm = "Confirm";
    @warning docker_type_volume_warning = "Type the volume name to confirm";
    @warning docker_prune_containers = "Prune containers";
    @warning docker_prune_dangling = "Prune dangling images";
    @warning docker_prune_images = "Prune unused images";
    @warning docker_prune_volumes = "Prune volumes";
    @warning docker_prune_networks = "Prune networks";
    @warning docker_prune_cache = "Prune build cache";
    @warning docker_prune_containers_warning(host) = "Removes all stopped containers on {host}.";
    @warning docker_prune_dangling_warning(host) = "Removes dangling images (untagged and unused) on {host}.";
    @warning docker_prune_images_warning(host) = "Removes all images not used by a container on {host}.";
    @warning docker_prune_volumes_warning(host) = "Removes all volumes not used by a container on {host}. Their data is lost.";
    @warning docker_prune_networks_warning(host) = "Removes all networks not used by a container on {host}.";
    @warning docker_prune_cache_warning(host) = "Removes the build cache on {host}.";
    @warning docker_prune = "Prune";
    @warning docker_down = "Down";
    docker_stack_gone(name) = "Stack {name} is gone";
    docker_not_connected = "Not connected to Docker";
    // Dialogs for images, hosts, compose files and volumes.
    docker_no_engine = "Not connected to a Docker engine";
    docker_pull_image = "Pull image";
    docker_pull_lead = "Pull an image by name, or search the registry through the engine.";
    docker_run_image = "Run image";
    docker_run_lead = "Create and start a container from an image.";
    docker_host_title = "Add Docker host";
    docker_host_lead = "Connect to another Docker engine over SSH or TCP.";
    docker_compose_title = "Compose up";
    docker_compose_lead = "Start the services of a compose file on the active host.";
    docker_export_title = "Export volume";
    docker_export_lead = "Save the contents of a volume as a .tar archive.";
    docker_import_title = "Import volume";
    docker_import_lead = "Unpack a .tar archive into a volume.";
    docker_task_lost = "The task ended without a result";
    docker_pulled(image) = "Pulled {image}";
    docker_pull_failed(error) = "Pull failed: {error}";
    docker_run_failed(error) = "Run failed: {error}";
    docker_compose_done = "Compose up finished";
    docker_compose_failed = "Compose up failed";
    docker_exported(name, size) = "Exported {name} ({size})";
    docker_export_failed(error) = "Export failed: {error}";
    docker_imported(name) = "Imported into {name}";
    docker_import_failed(error) = "Import failed: {error}";
    docker_layers(done, all) = "Layers {done} of {all}";
    docker_pull = "Pull";
    docker_term = "Term";
    docker_no_hits = "No images found.";
    docker_stars = "Stars";
    docker_official = "Official";
    docker_image_missing = "Image is required";
    docker_term_missing = "Search term is empty";
    docker_optional = "optional";
    docker_ports_hint = "8080:80 per line";
    docker_environment = "Environment";
    docker_environment_hint = "KEY=VALUE per line";
    docker_volumes_hint = "name-or-path:/container/path[:ro] per line";
    docker_restart_policy = "Restart policy";
    docker_always = "Always";
    docker_unless_stopped = "Unless stopped";
    docker_on_failure = "On failure";
    docker_command_hint = "optional, e.g. sleep 60";
    docker_extra = "Extra options";
    docker_extra_hint = "docker run style flags, e.g. --network host";
    docker_pull_missing = "Pull image if missing";
    docker_run = "Run";
    docker_name_missing = "Name is required";
    docker_name_taken(name) = "A Docker context named {name} exists";
    docker_host_missing = "Host is required";
    docker_host_tcp = "TCP hosts take server:port; use SSH for user@server";
    docker_port_wrong = "Port must be a number from 1 to 65535";
    docker_port_twice = "Give the port in Host or in Port, not both";
    docker_host_keys = "SSH uses your ssh keys or agent; passwords are never stored. TLS for TCP hosts is not supported in this build.";
    docker_own_hosts = "TMOP hosts";
    docker_own_hosts_none = "No hosts added yet. Hosts added here are kept in TMOP's settings, not in the Docker CLI configuration.";
    docker_add_host = "Add host";
    docker_host_added(name) = "Added host {name}";
    docker_host_removed(name) = "Removed host {name}";
    docker_browse = "Browse...";
    docker_project = "Project";
    docker_project_hint = "folder name";
    docker_host_none = "not connected";
    docker_no_compose = "The docker CLI with the compose plugin was not found.";
    docker_compose_own_host = "TMOP hosts are not Docker CLI contexts, so compose up cannot target them.";
    docker_compose_running = "Running...";
    docker_up_done = "Up finished.";
    docker_open_editor = "Open in editor";
    docker_up = "Up";
    docker_volume = "Volume";
    docker_export_note = "The contents of the volume are saved to a .tar archive.";
    docker_exporting = "Exporting...";
    docker_export_choose = "Choose file and export...";
    docker_tar = "Tar archive";
    docker_archive = "Archive";
    docker_no_file = "no file chosen";
    docker_choose_file = "Choose file...";
    docker_volume_name = "volume name";
    @warning docker_import_warning = "Files in the archive overwrite files with the same name in the volume.";
    docker_importing = "Importing...";

    // ---- The Engine tab of the Docker page, and Local Docker on Linux and macOS ------------------------------------------

    engine_server_version = "Server version";
    engine_api_version = "API version";
    engine_os = "OS";
    engine_cpus = "CPUs";
    engine_storage_driver = "Storage driver";
    engine_root = "Docker root";
    engine_cgroup = "Cgroup version";
    engine_swarm = "Swarm";
    engine_running(count) = "{count} running";
    engine_paused(count) = "{count} paused";
    engine_stopped(count) = "{count} stopped";
    engine_running_of(count, all) = "{count} running of {all}";
    engine_in_all(all) = "{all} in all";
    engine_events = "Recent events";
    engine_no_events = "No events yet";
    engine_no_info = "No engine information";
    engine_seconds_ago(seconds) = "{seconds} s ago";
    engine_minutes_ago(minutes) = "{minutes} min ago";
    engine_hours_ago(hours) = "{hours} h ago";
    engine_tmop = "TMOP engine";
    engine_windows_only = "TMOP's own engine is available on Windows only.";
    engine_about = "Run Docker without Docker Desktop. TMOP downloads a small Linux system (about 140 MB) from GitHub and runs it in WSL 2.";
    engine_set_up_dots = "Set up engine...";
    engine_install_wsl = "Install WSL...";
    engine_wsl_restart = "Windows asks for permission; restart your PC when it finishes.";
    engine_megabytes(done, all) = "{done} / {all} MB";
    engine_line_running(version, context) = "Engine {version} - running - relay running - context `{context}`";
    engine_line_running_alone(version, context) = "Engine {version} - running - relay not running - context `{context}`";
    engine_line_stopped(version, context) = "Engine {version} - stopped - relay running - context `{context}`";
    engine_line_stopped_alone(version, context) = "Engine {version} - stopped - relay not running - context `{context}`";
    engine_update_to(version) = "Update to {version}";
    engine_open_folder = "Open data folder";
    @warning engine_remove_dots = "Remove engine...";
    @warning engine_remove_warning(context) = "This removes the engine, its data folder and all containers, images and volumes stored in it. The `{context}` Docker context, the PATH entry and the autostart entry are removed too.";
    engine_keep = "Keep";
    engine_at_login = "Start engine at login";
    engine_local_ports = "Publish ports on this PC only";
    @warning engine_ports_warning = "Off: containers' published ports are reachable from your network. Windows asks once for permission to allow them through the firewall.";
    engine_firewall = "Allow in firewall...";
    engine_default = "Use TMOP as default Docker";
    engine_default_hint(folder, context) = "Installs the docker command into {folder} and makes `{context}` the current context. Can be switched off again.";
    engine_check_updates = "Check for engine updates on start";
    engine_unlimited = "0 = unlimited";
    engine_memory_gb = "Memory (GB)";
    engine_apply = "Apply";
    engine_advanced = "Advanced";
    @warning engine_wslconfig_warning = "Applies to ALL WSL distributions on this PC, not only the TMOP engine. Your existing .wslconfig is backed up first. Takes effect after the WSL VM restarts.";
    engine_wslconfig_memory = ".wslconfig memory (GB)";
    engine_processors = "Processors";
    engine_wsl_default = "0 = WSL default";
    engine_wslconfig_apply = "Apply to .wslconfig";
    engine_wslconfig_backup(path) = "Saved .wslconfig (backup: {path})";
    engine_wslconfig_saved = "Saved .wslconfig";
    engine_wsl_checking = "Checking WSL...";
    engine_wsl_found(version) = "WSL {version} found";
    engine_wsl_missing = "WSL is not installed";
    engine_installing = "Installing...";
    engine_updating = "Updating...";
    engine_removing = "Removing...";
    engine_starting = "Starting...";
    engine_stopping = "Stopping...";
    engine_wizard = "Set up TMOP engine";
    engine_wizard_lead(place) = "Installs a small Linux system with Docker, run by WSL 2. About 140 MB is downloaded from {place}.";
    engine_folder_hint = "Containers, images and volumes are stored in the data folder below, which must be empty or a previous engine folder. Choose another drive if C: is small.";
    engine_folder = "Data folder";
    engine_set_up = "Set up";
    // Local Docker.
    local_version(version, api) = "{version} (API {api})";
    local_platform = "Platform";
    local_context = "Context";
    local_endpoint = "Endpoint";
    local_kind = "Kind";
    local_remote = "Remote host";
    local_not_reachable = "Not reachable";
    local_connected = "Connected";
    local_default_env = "default (DOCKER_HOST)";
    local_default_socket = "default (first socket found)";
    local_later = "Engine facts appear once it answers";
    local_sockets = "Sockets on this machine";
    local_looking = "Looking\u{2026}";
    local_no_sockets = "None of the usual Docker sockets exists";
    local_what_to_do = "What to do";
    local_answers = "answers";
    local_denied = "permission denied";
    local_absent = "absent";
    local_ok = "The engine answers. Containers, stacks, images, volumes and networks are in the other tabs.";
    local_is_remote = "The host in use is remote; check that its engine runs and that it can be reached from here. The sockets below are this machine's.";
    local_other_answers(kind, path) = "{kind} answers on {path}. Pick a host that uses it in the Host list, or start TMOP with this variable set:";
    local_stopped(kind) = "{kind} is installed but not running. Start it:";
    local_none_mac = "No Docker engine was found. Docker on macOS runs in a VM: install and start Docker Desktop, OrbStack or Colima. With Homebrew, Colima is:";
    local_none_linux = "No Docker engine was found. Install Docker Engine (docs.docker.com/engine/install) or Podman with your package manager, then start it:";
    @warning local_group_warning(path) = "Your user may not open {path}. Add it to the docker group, then log out and back in (or run `newgrp docker`). Members of that group have root-equivalent access to this machine.";
    local_not_allowed(path) = "Your user may not open {path}. Check the socket's owner and permissions.";

    // ---- What the Docker backend and TMOP's engine say: they stay English there (ui::docker::words finds them again) -----

    said_runtime(error) = "could not start the Docker runtime: {error}";
    said_worker = "Could not start the Docker worker thread";
    said_no_context = "no Docker context is configured";
    said_unknown_context(name) = "unknown Docker context {name}";
    said_five_seconds = "the engine did not answer within 5 seconds";
    said_context_read_only(name) = "Context {name} is read-only";
    said_removed_image(name) = "Removed image {name}";
    said_removed_volume(name) = "Removed volume {name}";
    said_removed_network(name) = "Removed network {name}";
    said_already_running(name) = "{name} is already running";
    said_already_stopped(name) = "{name} is already stopped";
    said_no_remove_image(name, error) = "Could not remove image {name}: {error}";
    said_no_remove_volume(name, error) = "Could not remove volume {name}: {error}";
    said_no_remove_network(name, error) = "Could not remove network {name}: {error}";
    said_no_prune(objects, error) = "Could not prune {objects}: {error}";
    said_no_worker = "Could not start the engine worker thread";
    said_no_docker(error) = "Could not start docker: {error}";
    said_no_start(name, error) = "Could not start {name}: {error}";
    said_no_stop(name, error) = "Could not stop {name}: {error}";
    said_no_restart(name, error) = "Could not restart {name}: {error}";
    said_no_kill(name, error) = "Could not kill {name}: {error}";
    said_no_pause(name, error) = "Could not pause {name}: {error}";
    said_no_resume(name, error) = "Could not resume {name}: {error}";
    said_no_remove(name, error) = "Could not remove {name}: {error}";
    said_nothing_to_prune(objects) = "No {objects} to prune";
    said_none_removed(objects, size) = "No {objects} removed, reclaimed {size}";
    said_pruned_size(count, objects, size) = "Pruned {count} {objects}, reclaimed {size}";
    said_pruned(count, objects) = "Pruned {count} {objects}";
    said_started(what) = "Started {what}";
    said_stopped(what) = "Stopped {what}";
    said_restarted(what) = "Restarted {what}";
    said_killed(what) = "Killed {what}";
    said_paused(what) = "Paused {what}";
    said_resumed(what) = "Resumed {what}";
    said_removed(what) = "Removed {what}";
    // What was pruned, and how many of a stack.
    said_what_containers = "containers";
    said_what_images = "images";
    said_what_volumes = "volumes";
    said_what_networks = "networks";
    said_what_cache_entries = "build cache entries";
    said_what_cache = "build cache";
    said_containers[n] = "{n} container" | "{n} containers";
    said_networks[n] = "{n} network" | "{n} networks";
    said_volumes[n] = "{n} volume" | "{n} volumes";
    // The connection.
    said_no_tls = "TLS hosts are not supported in this build";
    said_no_pipes = "named pipes are only available on Windows";
    said_no_sockets = "unix sockets are not available on this platform";
    said_no_ssh(error) = "could not start ssh: {error}";
    said_ssh_exited(status) = "ssh exited before the tunnel opened ({status}); key or agent authentication is required";
    said_ssh_time = "timed out waiting for the ssh tunnel";
    said_no_port(error) = "no free local port: {error}";
    said_host_empty = "empty docker host";
    said_no_pipe_path(host) = "missing pipe path in {host}";
    said_no_socket_path(host) = "missing socket path in {host}";
    said_host_unsupported(host) = "unsupported docker host: {host}";
    said_ssh_port(host) = "invalid ssh port in {host}";
    said_ssh_host(host) = "invalid ssh host in {host}";
    said_ssh_user(host) = "invalid ssh user in {host}";
    said_denied_group(path) = "permission denied on {path}: your user is not in the docker group";
    said_denied(path) = "permission denied on {path}";
    said_no_socket(path) = "no Docker socket at {path}: is Docker running?";
    said_no_answer(path) = "nothing answers on {path}: is Docker running?";
    said_start_docker_mac = "Start Docker Desktop (its default socket links /var/run/docker.sock)";
    said_start_docker = "Start Docker Desktop";
    // A terminal and files.
    said_not_in_time = "The engine did not answer in time";
    said_no_shell = "No shell found in the container (neither bash nor sh)";
    said_shell_read_only = "The engine is read-only; interactive shells are not available";
    said_closed = "Closed";
    said_not_attached = "The engine did not attach the session";
    said_exit_code(code) = "Process exited with code {code}";
    said_connection_closed = "Connection closed";
    said_no_command(command) = "Command not found: {command}";
    said_local_path(path) = "Invalid local path: {path}";
    said_ls_killed(code, signal) = "Cannot list directory: ls was killed (exit code {code}, signal {signal}), most likely because the container was stopped or removed";
    said_ls_code(code) = "Cannot list directory: ls ended with exit code {code} and no message";
    said_folder_too_large = "Directory too large to list while the container is stopped";
    said_no_handle = "Internal error: missing file handle";
    said_archive_empty = "The archive is empty";
    said_archive_escapes(path) = "Archive entry escapes the destination: {path}";
    // Running and pulling an image.
    said_argument(what) = "Unexpected argument: {what}";
    said_option(what) = "Unsupported option: {what}";
    said_option_no_value(what) = "Option {what} takes no value";
    said_option_value(what) = "Missing value for {what}";
    said_restart_and_rm = "Conflicting options: --restart and --rm";
    said_policy(what) = "Invalid restart policy: {what}";
    said_retries(what) = "Invalid restart retry count: {what}";
    said_label(what) = "Invalid label: {what}";
    said_memory(what) = "Invalid memory limit: {what}";
    said_cpus(what) = "Invalid CPU count: {what}";
    said_port(what) = "Invalid port mapping: {what}";
    said_volume(what) = "Invalid volume: {what}";
    said_name_twice = "Container name given twice";
    said_pulling(name) = "Pulling {name}";
    said_pulled(name) = "Pulled {name}";
    said_image_not_local(name) = "Image not found locally: {name}";
    said_not_stopped(name) = "Container {name} did not stop in time";
    said_compose_exit(status) = "docker compose exited with {status}";
    // TMOP's engine: files and downloads.
    said_cannot_open(path, error) = "cannot open {path}: {error}";
    said_cannot_read(path, error) = "cannot read {path}: {error}";
    said_checksum(path, expected, actual) = "checksum mismatch for {path}: expected {expected}, got {actual}";
    said_request_failed(what, error) = "{what} failed: {error}";
    said_url(url, error) = "invalid URL {url}: {error}";
    said_url_scheme(url) = "unsupported URL scheme: {url}";
    said_http(status, url) = "HTTP {status} for {url}";
    said_no_create(path, error) = "could not create {path}: {error}";
    said_no_move(path, error) = "could not move download to {path}: {error}";
    said_write_failed(error) = "write failed: {error}";
    said_download_short(done, all) = "download ended after {done} of {all} bytes";
    said_too_large(url, limit) = "response from {url} is larger than {limit} bytes";
    // TMOP's engine: set-up, start and removal.
    said_unsupported = "TMOP engine is available on Windows only";
    said_worker_stopped = "the engine worker has stopped";
    said_not_installed = "TMOP engine is not installed";
    said_no_profile = "USERPROFILE is not set";
    said_no_docker_folder = "cannot find the Docker config folder";
    said_folder_not_empty = "Choose an empty folder or the previous engine folder";
    said_relay_stop = "relay did not stop";
    said_context_taken(name) = "a Docker context named {name} already exists";
    said_no_downloads(error) = "cannot create the downloads folder: {error}";
    said_cannot_create(path, error) = "cannot create {path}: {error}";
    said_cannot_write(path, error) = "cannot write {path}: {error}";
    said_cannot_delete(path, error) = "cannot delete {path}: {error}";
    said_wsl_started = "WSL installation started; restart Windows when it finishes, then set up the engine again";
    said_no_exe(error) = "cannot find TMOP.exe: {error}";
    said_firewall = "Approve the Windows prompt to add the firewall rule";
    said_engine_tool(what, code, error) = "tmop-engine {what} failed (exit code {code}): {error}";
    said_no_relay(error) = "could not start the relay: {error}";
    said_relay_log = "the relay did not start; see relay.log in the engine data folder";
    said_not_confirmed(what) = "the engine did not confirm the start: {what}";
    said_wsl_old = "WSL is too old; update it from Windows Update or the Microsoft Store";
    said_wsl_check(error) = "WSL check failed: {error}";
    said_step_download = "Downloading engine";
    said_step_download_size(done, all) = "Downloading engine ({done} of {all} MB)";
    said_step_verify = "Verifying download";
    said_step_unpack = "Unpacking";
    said_step_import = "Importing into WSL";
    said_step_wsl = "Checking WSL";
    said_step_start = "Starting engine";
    said_step_context = "Creating Docker context";
    said_step_copy = "Copying into WSL";
    said_step_upgrade = "Upgrading engine";
    said_checksum_file = "the checksum file is malformed";
    said_no_unpack(error) = "could not unpack the engine: {error}";
    said_unsafe_folder(path) = "refusing to use {path} as the engine folder";
    @warning said_set_up_here_warning = "TMOP engine is already set up here; remove it first";
    @warning said_distro_taken_warning(name) = "a WSL distro named {name} already exists; remove it first";
    said_setup_cancelled = "Engine setup cancelled";
    said_rollback(error, second) = "{error} (rollback also failed: {second})";
    said_set_up = "TMOP engine is set up and running";
    said_refusing_delete(path) = "refusing to delete {path}";
    said_nothing_to_remove = "nothing to remove";
    said_distro_left(name) = "the WSL distro {name} is still registered; its files were kept";
    said_engine_removed = "TMOP engine removed";
    said_removal_failed(error) = "TMOP engine removal did not finish: {error}";
    said_update_state = "the engine must be running or stopped to update";
    said_up_to_date = "Engine is already up to date";
    said_update_cancelled = "Engine update cancelled";
    said_updated(version) = "TMOP engine updated to {version}";
    said_no_copy(error) = "could not copy the engine into WSL: {error}";
    said_no_copy_file(name, error) = "could not copy {name} from the engine: {error}";
    said_not_json(path) = "{path} is not a JSON object; not changing it";
    said_default_on = "TMOP is now the default docker command; open new terminals to use it";
    said_default_off = "TMOP is no longer the default docker command";
    // TMOP's engine: Windows and WSL.
    said_registry(what, code) = "{what} failed with error {code}";
    said_user_cancelled = "cancelled by the user";
    said_no_elevated(name, code) = "could not start {name} elevated (ShellExecute code {code})";
    said_no_wsl(error) = "could not start wsl.exe: {error}";
    said_wsl_wait(error) = "waiting for wsl.exe failed: {error}";
    said_wsl_time(seconds) = "wsl.exe timed out after {seconds} s";
    said_wsl_tool(what, code, error) = "wsl {what} failed (exit code {code}): {error}";
    said_wsl_output(what) = "unexpected output from wsl --version: {what}";
    said_not_unicode(path) = "path is not valid Unicode: {path}";
    said_no_backup(path, error) = "cannot back up {path}: {error}";
    said_no_replace(path, error) = "cannot replace {path}: {error}";
    said_no_output = "no output";

    // ---- What a finding says ---------------------------------------------------------------------------------------------

    // The rules of src/findings, as their texts are for programs ("twice" is "2 times" here, and is never shown in English from this table).
    found_power_button[n] = "Windows was turned off by holding the power button once" | "Windows was turned off by holding the power button {n} times";
    found_blue_screen[n] = "Windows stopped with a blue screen and restarted once" | "Windows stopped with a blue screen and restarted {n} times";
    found_blue_screen_code(code)[n] = "Windows stopped with a blue screen (stop code {code}) and restarted once" | "Windows stopped with a blue screen (stop code {code}) and restarted {n} times";
    found_unclean_restart[n] = "Windows restarted without shutting down cleanly once" | "Windows restarted without shutting down cleanly {n} times";
    found_bad_block(disk)[n] = "{disk} reported a bad block once" | "{disk} reported a bad block {n} times";
    found_a_bad_block[n] = "A disk reported a bad block once" | "A disk reported a bad block {n} times";
    found_controller(disk)[n] = "The driver of {disk} detected a controller error once" | "The driver of {disk} detected a controller error {n} times";
    found_a_controller[n] = "The driver of a disk detected a controller error once" | "The driver of a disk detected a controller error {n} times";
    found_paging(disk)[n] = "An error was detected on {disk} during a paging operation once" | "An error was detected on {disk} during a paging operation {n} times";
    found_a_paging[n] = "An error was detected on a disk during a paging operation once" | "An error was detected on a disk during a paging operation {n} times";
    found_retried(disk)[n] = "A request to {disk} failed and was retried once" | "A request to {disk} failed and was retried {n} times";
    found_a_retried[n] = "A request to a disk failed and was retried once" | "A request to a disk failed and was retried {n} times";
    found_disk_removed(disk)[n] = "{disk} was removed unexpectedly once" | "{disk} was removed unexpectedly {n} times";
    found_a_disk_removed[n] = "A disk was removed unexpectedly once" | "A disk was removed unexpectedly {n} times";
    found_file_system(name)[n] = "NTFS reported a problem with \u{201c}{name}\u{201d} once" | "NTFS reported a problem with \u{201c}{name}\u{201d} {n} times";
    found_a_file_system[n] = "NTFS reported a problem with a volume once" | "NTFS reported a problem with a volume {n} times";
    found_hardware[n] = "Windows logged a hardware error once" | "Windows logged a hardware error {n} times";
    found_hardware_corrected[n] = "Windows logged a corrected hardware error once" | "Windows logged a corrected hardware error {n} times";
    found_app_crash(name)[n] = "The Application log records a crash of \u{201c}{name}\u{201d} once" | "The Application log records a crash of \u{201c}{name}\u{201d} {n} times";
    found_an_app_crash[n] = "The Application log records a crash of an unnamed app once" | "The Application log records a crash of an unnamed app {n} times";
    found_user_service_crash(name)[n] = "An instance of the per-user service \u{201c}{name}\u{201d} stopped unexpectedly once" | "An instance of the per-user service \u{201c}{name}\u{201d} stopped unexpectedly {n} times";
    found_service_crash(name)[n] = "The service \u{201c}{name}\u{201d} stopped unexpectedly once" | "The service \u{201c}{name}\u{201d} stopped unexpectedly {n} times";
    found_a_service_crash[n] = "The service without a name stopped unexpectedly once" | "The service without a name stopped unexpectedly {n} times";
    found_service_start(name)[n] = "The service \u{201c}{name}\u{201d} failed to start or hung while starting once" | "The service \u{201c}{name}\u{201d} failed to start or hung while starting {n} times";
    found_a_service_start[n] = "The service without a name failed to start or hung while starting once" | "The service without a name failed to start or hung while starting {n} times";
    found_service_failed(name)[n] = "The service \u{201c}{name}\u{201d} stopped with an error once" | "The service \u{201c}{name}\u{201d} stopped with an error {n} times";
    found_a_service_failed[n] = "The service without a name stopped with an error once" | "The service without a name stopped with an error {n} times";
    found_device(name, class, code)[n] = "Device \u{201c}{name}\u{201d} (class \u{201c}{class}\u{201d}), problem code {code}" | "{n} devices \u{201c}{name}\u{201d} (class \u{201c}{class}\u{201d}), problem code {code}";
    found_device_no_class(name, code)[n] = "Device \u{201c}{name}\u{201d}, problem code {code}" | "{n} devices \u{201c}{name}\u{201d}, problem code {code}";
    found_device_no_name(class, code)[n] = "Device without a name (class \u{201c}{class}\u{201d}), problem code {code}" | "{n} devices without a name (class \u{201c}{class}\u{201d}), problem code {code}";
    found_device_only_code(code)[n] = "Device without a name, problem code {code}" | "{n} devices without a name, problem code {code}";
    found_drive_critical(disk) = "{disk} reports a critical warning";
    found_drive_spare(disk) = "{disk} has too little spare left";
    found_drive_media(disk) = "{disk} could not recover data at times";
    found_drive_worn(disk) = "{disk} is near the end of its rated life";
    found_drive_worn_out(disk) = "{disk} has used up its rated life";
    found_drive_failing(disk) = "{disk} says that it is about to fail";
    found_drive_at_limit(disk) = "{disk} has health values at the limit its maker set";
    found_drive_bad_sectors(disk) = "{disk} has bad sectors";
    found_cpu_held[n] = "The CPU ran below its base clock while it was busy once" | "The CPU ran below its base clock while it was busy {n} times";
    found_cpu_held_battery[n] = "The CPU ran below its base clock while it was busy on battery once" | "The CPU ran below its base clock while it was busy on battery {n} times";
    found_kernel_io(name)[n] = "The kernel logged an error while reading or writing the disk \u{201c}{name}\u{201d} once" | "The kernel logged an error while reading or writing the disk \u{201c}{name}\u{201d} {n} times";
    found_kernel_file_system(name)[n] = "The file system on \u{201c}{name}\u{201d} reported an error once" | "The file system on \u{201c}{name}\u{201d} reported an error {n} times";
    found_kernel_hardware[n] = "The kernel logged a hardware error once" | "The kernel logged a hardware error {n} times";
    found_kernel_corrected[n] = "The kernel logged a corrected hardware error once" | "The kernel logged a corrected hardware error {n} times";
    found_out_of_memory(name)[n] = "The computer ran out of memory and the kernel ended \u{201c}{name}\u{201d} once" | "The computer ran out of memory and the kernel ended \u{201c}{name}\u{201d} {n} times";
    found_journal_unclean[n] = "The system journal was found damaged or not closed once, as after a power cut or a crash" | "The system journal was found damaged or not closed {n} times, as after a power cut or a crash";
    found_unit_failed(name)[n] = "The system unit \u{201c}{name}\u{201d} failed once" | "The system unit \u{201c}{name}\u{201d} failed {n} times";
    found_program_crash(name)[n] = "The journal records a crash of \u{201c}{name}\u{201d} once" | "The journal records a crash of \u{201c}{name}\u{201d} {n} times";
    found_mac_crash(name)[n] = "macOS wrote a crash report for \u{201c}{name}\u{201d} once" | "macOS wrote a crash report for \u{201c}{name}\u{201d} {n} times";
    found_mac_panic[n] = "macOS itself crashed (kernel panic) once" | "macOS itself crashed (kernel panic) {n} times";
    found_mac_hot = "The Mac is hot, and macOS may slow it down";
    found_mac_very_hot = "The Mac is much too hot and has to cool down";
    found_disk(number) = "Disk {number}";
    found_disk_model(number, model) = "Disk {number} (\u{201c}{model}\u{201d})";
    found_with_detail(finding, detail) = "{finding}: {detail}";
    // What was measured.
    measured_plan_state(limit, clock, time) = "the power plan's maximum processor state is {limit} %, and the clock was {clock} % of the base clock on average for {time}. TMOP cannot tell whether that setting explains it";
    measured_plan_clock(limit, clock, time) = "the power plan allows at most {limit} % and the clock stayed there, at {clock} % on average for {time}";
    measured_system_limit(limit, clock, time) = "Windows reports a limit of {limit} % and the clock stayed there, at {clock} % on average for {time}. TMOP does not know whether heat, power or a setting is behind the limit";
    measured_no_cause(clock, time) = "at {clock} % on average for {time}. TMOP does not know why: a power mode, an efficiency mode, heat or a power limit can do this";
    measured_seconds[n] = "{n} second" | "{n} seconds";
    measured_minutes[n] = "{n} minute" | "{n} minutes";
    measured_spare(spare, limit) = "{spare} %, and the drive's own limit is {limit} %";
    measured_spare_bit = "the drive says it is below its own limit";
    measured_media[n] = "{n} media error so far, over the drive's life" | "{n} media errors so far, over the drive's life";
    measured_used_up(used) = "{used} % used by the maker's estimate; it may go on working";
    measured_used_up_more = "255 % or more used by the maker's estimate; it may go on working";
    measured_used(used) = "{used} % used by the maker's estimate";
    measured_at_limit[n] = "{n} value now" | "{n} values now";
    measured_bad_sectors[n] = "{n} sector replaced or waiting to be replaced" | "{n} sectors replaced or waiting to be replaced";
    measured_temperature = "its temperature is outside its limits";
    measured_reliability = "its reliability is degraded";
    measured_read_only = "it is read-only now";
    measured_backup = "the backup of its volatile memory failed";
    measured_persistent = "its persistent memory is read-only or unreliable";
    measured_unknown_bit = "an unknown warning bit is set";
    // Microsoft's problem codes of a device.
    device_code_1 = "the device is not configured correctly";
    device_code_3 = "its driver may be damaged, or Windows is short of memory or other resources";
    device_code_9 = "Windows cannot identify it, because it gives no valid hardware id";
    device_code_10 = "the device cannot start";
    device_code_12 = "it cannot find enough free resources to use";
    device_code_14 = "it works again only after a restart of the computer";
    device_code_16 = "Windows cannot identify all the resources it uses";
    device_code_18 = "its drivers need to be installed again";
    device_code_19 = "its settings in the registry are incomplete or damaged";
    device_code_21 = "Windows is removing the device";
    device_code_22 = "the device is disabled in Device Manager";
    device_code_24 = "it is not there, does not work properly or lacks a driver";
    device_code_28 = "no driver is installed for it";
    device_code_29 = "it is disabled, because its firmware did not give it the resources it needs";
    device_code_31 = "Windows cannot load the drivers it needs";
    device_code_32 = "its driver is switched off; another driver may do its work";
    device_code_33 = "Windows cannot determine which resources it needs";
    device_code_34 = "Windows cannot determine its settings; they have to be set by hand";
    device_code_35 = "the computer's firmware does not give enough information to use it";
    device_code_36 = "it asks for another kind of interrupt than the one it is set up for";
    device_code_37 = "Windows cannot initialize its driver";
    device_code_38 = "its driver cannot load, because an earlier copy is still in memory";
    device_code_39 = "Windows cannot load its driver, which may be damaged or missing";
    device_code_40 = "its driver's entry in the registry is missing or wrong";
    device_code_41 = "its driver is loaded, but Windows cannot find the device";
    device_code_42 = "its driver cannot load, because the same device is already running";
    device_code_43 = "Windows stopped the device because it reported problems";
    device_code_44 = "an app or a service shut the device down";
    device_code_46 = "it is not available while Windows is shutting down";
    device_code_47 = "it was prepared for safe removal and is still plugged in";
    device_code_48 = "Windows blocks its driver, which is known to cause problems";
    device_code_49 = "Windows cannot start new devices, because the system part of the registry is too large";
    device_code_50 = "Windows cannot apply all of its properties";
    device_code_51 = "it is waiting for another device to start";
    device_code_52 = "Windows cannot verify the digital signature of its driver";
    device_code_53 = "it is reserved for the Windows kernel debugger";
    device_code_54 = "it failed and Windows is resetting it; if it stays like this, restart the computer";
    device_code_55 = "a policy blocks it until a user signs in";
    device_code_56 = "Windows is still setting it up";
    device_code_57 = "it could not be assigned to a virtual machine";
    // The sources, and why one was not read or only in part.
    finds_log_system = "Windows Event Log (System)";
    finds_log_application = "Windows Event Log (Application)";
    finds_devices = "Devices (Device Manager)";
    finds_cpu = "CPU clock under load (while TMOP runs)";
    finds_drives = "Drive health";
    finds_journal = "System journal (systemd)";
    finds_mac_reports = "Crash reports (macOS)";
    finds_mac_log = "System log (macOS)";
    finds_mac_thermal = "Temperature of the Mac";
    unread_windows_still = "Windows still has not answered an earlier read, so nothing was asked again";
    unread_drive_still = "one drive still has not answered an earlier read, so nothing was asked again";
    unread_windows_time(seconds) = "Windows did not answer in {seconds} s";
    unread_drive_time(seconds) = "one drive did not answer in {seconds} s, and the others were not read because of it";
    unread_thread(error) = "could not start a thread: {error}";
    unread_failed = "the read failed";
    unread_log_denied = "access denied (this account may not read this log)";
    unread_denied = "access denied";
    unread_log_time = "no answer from the Event Log service";
    unread_log_missing = "this log does not exist on this PC";
    unread_log_query = "Windows did not accept the query";
    unread_code(code) = "Windows error {code}";
    unread_after(what)[n] = "{what}, after {n} record had been read" | "{what}, after {n} records had been read";
    unread_limit(seconds)[n] = "stopped after {seconds} seconds, when {n} record had been read" | "stopped after {seconds} seconds, when {n} records had been read";
    unread_ended(why) = "the list ended early, {why}";
    unread_no_devices = "Windows listed no devices";
    unread_no_state = "Windows gave no device's state";
    unread_no_drive = "Windows listed no drive";
    unread_drives(why) = "the drives could not be listed, {why}";
    unread_disk(number, why) = "Disk {number}: {why}";
    unread_disks(numbers, why) = "Disks {numbers}: {why}";
    unread_no_health = "the drive or its driver does not give its health";
    unread_reply = "the reply could not be decoded";
    unread_sata = "TMOP does not read the health of SATA drives yet";
    unread_kind = "TMOP cannot read the health of this kind of drive";
    unread_not_asked = "the drive was not asked";
    unread_implausible = "no reading (the drive's answer is not plausible)";
    unread_spare = "its available spare could not be read";
    unread_media = "its media errors could not be read";
    unread_cores = "Windows did not say which kinds of cores the CPU has";
    unread_too_many = "more than 64 processors";
    unread_no_load = "TMOP has no reading of each processor's load and clock";
    unread_too_short(time, seconds) = "TMOP has watched the CPU for {time} so far and needs {seconds} s; press Refresh later";
    unread_too_short_quiet(time, seconds, why) = "TMOP has watched the CPU for {time} so far and needs {seconds} s; {why}; press Refresh later";
    unread_silent(time) = "no reading of each processor for the last {time}";
    unread_paused(time) = "nothing watched for the last {time} (TMOP was paused or the PC asleep)";
    unread_gap(time) = "not watched for {time} in between (pauses, sleep or samples without a reading)";
    unread_never_busy(seconds) = "the CPU was never busy for {seconds} s without a break, which is not long enough to judge";
    unread_own_only = "only the entries of this account could be read; members of the group systemd-journal can read all";
    unread_in_memory = "this system keeps its journal only until the next restart";
    unread_ignored = "some journal files could not be read";
    unread_no_journal = "this system keeps no journal";
    unread_journal_time(seconds) = "journalctl did not answer in {seconds} s";
    unread_journal_code(code) = "journalctl ended with error {code}";
    unread_journal_start(error) = "could not start journalctl: {error}";
    unread_udisks_none = "it needs the service UDisks2, which is not running";
    unread_udisks_time(seconds) = "UDisks2 did not answer in {seconds} s";
    unread_udisks_never = "UDisks2 has not read the health yet";
    unread_udisks_old = "reading an NVMe drive needs UDisks2 2.10 or newer";
    unread_udisks_empty = "UDisks2 listed no drive";
    unread_bus = "the system bus (D-Bus) could not be reached";
    unread_busctl_code(code) = "busctl ended with error {code}";
    unread_busctl_start(error) = "could not start busctl: {error}";
    unread_smart_off = "the health check of the drive (SMART) is switched off";
    unread_udisks_stale = "the figures are more than a day old (the drive sleeps or does not answer)";
    unread_busctl_old = "the busctl of this system is too old (systemd 240 or newer is needed)";
    unread_reports_own = "not all reports of your own programs could be read";
    unread_reports_all = "not all reports of the system and of other accounts could be read; administrators can read them";
    unread_log_time_mac(seconds) = "log did not answer in {seconds} s";
    unread_log_code(code) = "log ended with error {code}";
    unread_log_start(error) = "could not start log: {error}";
    unread_log_more = "there were more entries than TMOP reads, and the newest are missing";
    unread_log_none = "log showed this account no entry at all; administrators can read it";
    unread_diskutil_time(seconds) = "diskutil did not answer in {seconds} s";
    unread_diskutil_code(code) = "diskutil ended with error {code}";
    unread_diskutil_start(error) = "could not start diskutil: {error}";
    unread_mac_no_drive = "macOS listed no drive";
    unread_some_values = "some health values could not be read";
    watched_cpu(time, busy) = "watched {time}, busy {busy}";
    heat_normal = "macOS reports no heat problem";
    heat_raised = "macOS reports that the Mac is a little warm";
    heat_high = "macOS reports that the Mac is hot";
    heat_critical = "macOS reports that the Mac is much too hot";
    watched_seconds(seconds) = "{seconds} s";
    watched_minutes(minutes) = "{minutes} min";
    watched_hours(hours) = "{hours} h";
    watched_hours_minutes(hours, minutes) = "{hours} h {minutes} min";
}
