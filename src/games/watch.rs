//! Whether a minute was one of play (rule 305). Pure: which window is in front is passed in
//! ([`crate::platform::fullscreen_app`]).

use crate::history::GameRow;
use crate::process::ProcessRow;

/// The least GPU use (%), the minute's average, that counts as play. My choice, not a measured border: a film or a slide show
/// stays below it on a PC with a graphics card, a game that is held to a low frame rate on a fast card can too, and is then missed.
pub const MIN_GPU: f64 = 30.0;

/// Programs that fill the screen and use the GPU without being a game: browsers, players, calls, remote screens, recorders.
/// Lower case, without `.exe`.
pub const NOT_GAMES: &[&str] = &[
    "chrome", "msedge", "firefox", "brave", "opera", "opera_gx", "vivaldi", "comet", "iexplore", "msedgewebview2", // browsers
    "vlc", "mpc-hc", "mpc-hc64", "mpc-be64", "mpv", "potplayer", "potplayermini64", "wmplayer", "microsoft.media.player", "video.ui", "kodi", "plex", "netflix", "spotify", // players
    "discord", "teams", "ms-teams", "zoom", "mstsc", "msrdc", "teamviewer", "anydesk", // calls and remote screens
    "obs64", "powerpnt", "photos", "microsoft.photos", "wallpaper32", "wallpaper64", "explorer", "dwm", "lockapp", "applicationframehost", "tmop",
];

/// Whether `exe` is in [`NOT_GAMES`].
pub fn known_not_a_game(exe: &str) -> bool {
    let name = exe.to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    NOT_GAMES.contains(&name)
}

/// The name a game's file gives ([`ProcessRow::description`]); empty where it gives none, or only that of the engine it was made with.
fn title_of(description: Option<&str>) -> String {
    const ENGINES: [&str; 3] = ["bootstrappackagedgame", "unrealgame", "unreal engine"];
    description.map(str::trim).filter(|d| !ENGINES.contains(&d.to_lowercase().as_str())).unwrap_or_default().to_string()
}

#[derive(Clone, Debug)]
struct Seen {
    pid: u32,
    created: i64,
    game: GameRow,
    samples: u32,
    gpu_sum: f64,
    gpu_n: u32,
}

/// Follows the samples of one minute after the other.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    samples: u32,
    seen: Vec<Seen>,
    /// The process of the last minute of play, by pid and start time.
    playing: Option<(u32, i64)>,
}

impl Watch {
    /// Adds a sample: `front` is the process whose window fills the screen in front, if any.
    pub fn add(&mut self, front: Option<u32>, procs: &[ProcessRow]) {
        self.samples += 1;
        let front = front.and_then(|pid| procs.iter().find(|p| p.pid == pid)).filter(|p| !known_not_a_game(&p.name));
        let Some(p) = front.or_else(|| self.playing.and_then(|key| procs.iter().find(|p| (p.pid, p.create_time) == key))) else { return };
        let i = match self.seen.iter().position(|s| (s.pid, s.created) == (p.pid, p.create_time)) {
            Some(i) => i,
            None => {
                let game = GameRow { exe: p.name.clone(), title: title_of(p.description.as_deref()) };
                self.seen.push(Seen { pid: p.pid, created: p.create_time, game, samples: 0, gpu_sum: 0.0, gpu_n: 0 });
                self.seen.len() - 1
            }
        };
        let s = &mut self.seen[i];
        s.samples += 1;
        if let Some(g) = p.gpu().value().filter(|g| g.is_finite()) {
            s.gpu_sum += f64::from(g);
            s.gpu_n += 1;
        }
    }

    /// Ends the minute: the game that was played in it, if one was. The next sample starts the next minute.
    pub fn take(&mut self) -> Option<GameRow> {
        let samples = std::mem::take(&mut self.samples);
        let most = std::mem::take(&mut self.seen).into_iter().reduce(|a, b| if b.samples > a.samples { b } else { a });
        let played = most.filter(|s| s.samples * 2 >= samples && s.gpu_n > 0 && s.gpu_sum / f64::from(s.gpu_n) >= MIN_GPU);
        // One quiet minute (a loading screen) does not make TMOP forget what is playing; another program in front does.
        if let Some(s) = &played {
            self.playing = Some((s.pid, s.created));
        }
        played.map(|s| s.game)
    }

    /// Forgets everything (the history or the reports were switched off).
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, name: &str, gpu: Option<f32>) -> ProcessRow {
        ProcessRow { pid, name: name.into(), gpu_pct: gpu, create_time: i64::from(pid) * 10, ..Default::default() }
    }

    /// A minute of `n` samples of which the first `front` have `pid` in front.
    fn minute(w: &mut Watch, n: u32, front: u32, pid: u32, procs: &[ProcessRow]) -> Option<String> {
        for i in 0..n {
            w.add((i < front).then_some(pid), procs);
        }
        w.take().map(|g| g.exe)
    }

    #[test]
    fn a_minute_of_play_needs_the_screen_and_the_gpu() {
        let game = [proc(7, "Star.exe", Some(80.0))];
        let run = |n, front, procs: &[ProcessRow]| minute(&mut Watch::default(), n, front, 7, procs);
        assert_eq!(run(60, 60, &game).as_deref(), Some("Star.exe"));
        assert_eq!(run(60, 30, &game).as_deref(), Some("Star.exe"), "half of the minute is enough");
        assert_eq!(run(60, 29, &game), None);
        assert_eq!(run(60, 0, &game), None, "busy, but never in front");
        assert_eq!(run(60, 60, &[proc(7, "Star.exe", Some(30.0))]).as_deref(), Some("Star.exe"));
        assert_eq!(run(60, 60, &[proc(7, "Star.exe", Some(29.9))]), None);
        assert_eq!(run(60, 60, &[proc(7, "Star.exe", None)]), None, "no reading decides nothing");
        assert_eq!(run(60, 60, &[]), None, "gone from the list");
        assert_eq!(Watch::default().take(), None, "a minute without a sample");
    }

    #[test]
    fn films_and_talks_are_no_games() {
        for name in ["chrome.exe", "Firefox.EXE", "vlc.exe", "Discord.exe", "TMOP.exe"] {
            assert_eq!(minute(&mut Watch::default(), 10, 10, 7, &[proc(7, name, Some(90.0))]), None, "{name}");
        }
        assert!(NOT_GAMES.iter().all(|n| *n == n.to_lowercase() && !n.ends_with(".exe")));
    }

    #[test]
    fn a_look_at_the_other_monitor_is_no_break() {
        let mut w = Watch::default();
        let all = [proc(7, "Star.exe", Some(80.0)), proc(8, "chrome.exe", Some(5.0))];
        assert!(minute(&mut w, 10, 10, 7, &all).is_some());
        assert!(minute(&mut w, 10, 0, 7, &all).is_some(), "still running and busy");
        assert!(minute(&mut w, 10, 10, 8, &all).is_some(), "a browser over the screen in front of it");
        // Put away, its GPU use falls; picked up again, it is found at once.
        assert!(minute(&mut w, 10, 0, 7, &[proc(7, "Star.exe", Some(1.0))]).is_none());
        assert!(minute(&mut w, 10, 0, 7, &all).is_some());
        // Another process with the same number is another program.
        let other = ProcessRow { create_time: 1, ..proc(7, "Render.exe", Some(99.0)) };
        assert!(minute(&mut w, 10, 0, 7, &[other]).is_none());
        w.clear();
        assert!(minute(&mut w, 10, 0, 7, &all).is_none());
    }

    #[test]
    fn the_name_of_an_engine_is_none() {
        assert_eq!(title_of(Some(" Grand Theft Auto V ")), "Grand Theft Auto V");
        assert_eq!((title_of(None), title_of(Some("")), title_of(Some("BootstrapPackagedGame"))), (String::new(), String::new(), String::new()));
    }
}
