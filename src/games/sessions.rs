//! Evenings of play out of the history's minutes, and the figures of a report (rules 306 and 307). Pure.

use super::same_exe;
use crate::history::{GameRow, Row, ROW_SECS};

/// The longest break (seconds) within one evening of play.
pub const GAP_SECS: i64 = 300;
/// The fewest minutes of play that make a report.
pub const MIN_MINUTES: u32 = 10;

/// One minute of the history, as far as a report needs it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Minute {
    /// Seconds since 1970, UTC.
    pub start: i64,
    pub samples: u32,
    pub game: Option<GameRow>,
    pub cpu_avg: Option<f32>,
    pub cpu_max: Option<f32>,
    pub gpu_avg: Option<f32>,
    pub gpu_max: Option<f32>,
    /// Peaks of the minute (°C).
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    /// Memory in use, peak, and the memory size (bytes).
    pub mem_max: Option<u64>,
    pub mem_total: Option<u64>,
    /// Whether the system reported the CPU as held back in this minute; `None`: it did not tell.
    pub held: Option<bool>,
}

impl From<Row> for Minute {
    fn from(r: Row) -> Self {
        Minute {
            start: r.start,
            samples: r.samples,
            game: r.game,
            cpu_avg: r.cpu_avg_pct,
            cpu_max: r.cpu_max_pct,
            gpu_avg: r.gpu_avg_pct,
            gpu_max: r.gpu_max_pct,
            cpu_temp: r.cpu_temp_max_c,
            gpu_temp: r.gpu_temp_max_c,
            mem_max: r.mem_used_max,
            mem_total: r.mem_total,
            held: r.cpu_held_samples.map(|n| n > 0),
        }
    }
}

/// A figure over a session: its highest value, when that was (the minute's start), and the average.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub max: f32,
    pub at: i64,
    pub avg: f32,
}

/// How often and for how many minutes the system reported the CPU as held back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub times: u32,
    pub minutes: u32,
}

/// One evening of play.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub game: GameRow,
    /// The start of its first and the end of its last minute of play.
    pub start: i64,
    pub end: i64,
    /// Every minute of the history between them, oldest first; a minute TMOP did not run is not there.
    pub minutes: Vec<Minute>,
}

impl Session {
    pub fn secs(&self) -> i64 {
        self.end - self.start
    }

    /// Whether it can still go on at `now`: a further minute would belong to it. The history writes a minute once it is over,
    /// so one more is waited for.
    pub fn running(&self, now: i64) -> bool {
        (self.start..=self.end + GAP_SECS + ROW_SECS).contains(&now)
    }

    /// The highest of `max` and the average of `avg`.
    fn peak(&self, max: impl Fn(&Minute) -> Option<f32>, avg: impl Fn(&Minute) -> Option<f32>) -> Option<Peak> {
        let (mut best, mut sum, mut n) = (None::<(f32, i64)>, 0.0f64, 0.0f64);
        for m in &self.minutes {
            if let Some(v) = max(m).filter(|v| best.is_none_or(|(b, _)| *v > b)) {
                best = Some((v, m.start));
            }
            if let Some(v) = avg(m) {
                let w = f64::from(m.samples.max(1));
                sum += f64::from(v) * w;
                n += w;
            }
        }
        let (max, at) = best?;
        Some(Peak { max, at, avg: if n > 0.0 { (sum / n) as f32 } else { max } })
    }

    pub fn cpu(&self) -> Option<Peak> {
        self.peak(|m| m.cpu_max, |m| m.cpu_avg)
    }

    pub fn gpu(&self) -> Option<Peak> {
        self.peak(|m| m.gpu_max, |m| m.gpu_avg)
    }

    pub fn cpu_temp(&self) -> Option<Peak> {
        self.peak(|m| m.cpu_temp, |m| m.cpu_temp)
    }

    pub fn gpu_temp(&self) -> Option<Peak> {
        self.peak(|m| m.gpu_temp, |m| m.gpu_temp)
    }

    /// The most memory in use, and the memory size then.
    pub fn memory(&self) -> Option<(u64, Option<u64>)> {
        self.minutes.iter().filter_map(|m| m.mem_max.map(|u| (u, m.mem_total))).max_by_key(|(u, _)| *u)
    }

    /// The stretches (start, end) in which the CPU was reported as held back. Minutes next to each other are one stretch; one
    /// that is missing or did not tell ends it.
    pub fn held_spans(&self) -> Vec<(i64, i64)> {
        let mut out: Vec<(i64, i64)> = Vec::new();
        for m in self.minutes.iter().filter(|m| m.held == Some(true)) {
            match out.last_mut() {
                Some(s) if s.1 == m.start => s.1 += ROW_SECS,
                _ => out.push((m.start, m.start + ROW_SECS)),
            }
        }
        out
    }

    /// `None` when no minute told.
    pub fn held(&self) -> Option<Held> {
        self.minutes.iter().any(|m| m.held.is_some()).then(|| {
            let spans = self.held_spans();
            Held { times: spans.len() as u32, minutes: spans.iter().map(|(a, b)| ((b - a) / ROW_SECS) as u32).sum() }
        })
    }
}

/// The sessions in `minutes` (oldest first, one per minute, as the history's range read gives them), the newest first.
pub fn sessions(minutes: &[Minute]) -> Vec<Session> {
    struct Run {
        first: usize,
        last: usize,
        played: u32,
    }
    let mut runs: Vec<Run> = Vec::new();
    for (i, m) in minutes.iter().enumerate() {
        let Some(game) = &m.game else { continue };
        let of = |i: usize| minutes[i].game.as_ref().is_some_and(|g| same_exe(&g.exe, &game.exe));
        match runs.iter_mut().rev().find(|r| m.start - (minutes[r.last].start + ROW_SECS) <= GAP_SECS && of(r.last)) {
            Some(r) => {
                r.last = i;
                r.played += 1;
            }
            None => runs.push(Run { first: i, last: i, played: 1 }),
        }
    }
    let mut out: Vec<Session> = runs
        .into_iter()
        .filter(|r| r.played >= MIN_MINUTES)
        .filter_map(|r| {
            let game = minutes[r.last].game.clone()?;
            Some(Session { game, start: minutes[r.first].start, end: minutes[r.last].start + ROW_SECS, minutes: minutes[r.first..=r.last].to_vec() })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse((s.end, s.start)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(exe: &str) -> Option<GameRow> {
        Some(GameRow { exe: exe.into(), title: exe.trim_end_matches(".exe").into() })
    }

    /// One minute per letter from minute 0 on: a letter is the game, `.` no game, a space no row.
    fn plan(s: &str) -> Vec<Minute> {
        s.chars().enumerate().filter(|(_, c)| *c != ' ').map(|(i, c)| Minute { start: i as i64 * 60, samples: 30, game: if c == '.' { None } else { game(&format!("{c}.exe")) }, ..Default::default() }).collect()
    }

    /// (game, first minute, minute after the last, rows) of each session.
    fn found(s: &str) -> Vec<(String, i64, i64, usize)> {
        sessions(&plan(s)).into_iter().map(|s| (s.game.title.clone(), s.start / 60, s.end / 60, s.minutes.len())).collect()
    }

    #[test]
    fn minutes_make_an_evening() {
        assert_eq!(found(""), []);
        assert_eq!(found("aaaaaaaaa"), [], "nine minutes are too few");
        assert_eq!(found("..aaaaaaaaaa.."), [("a".into(), 2, 12, 10)]);
        assert_eq!(found("aaaaa.....aaaaa"), [("a".into(), 0, 15, 15)], "five minutes of a menu belong to it");
        assert_eq!(found("aaaaa     aaaaa"), [("a".into(), 0, 15, 10)], "so does a short time without TMOP");
        assert_eq!(found("aaaaa......aaaaa"), [], "six do not");
        assert_eq!(found("aaaaaaaaaa......aaaaaaaaaaa"), [("a".into(), 16, 27, 11), ("a".into(), 0, 10, 10)], "the newest first");
        assert_eq!(found("aaaaaaaaaabbbbbbbbbb"), [("b".into(), 10, 20, 10), ("a".into(), 0, 10, 10)]);
        assert_eq!(found("aaaaabbaaaaa"), [("a".into(), 0, 12, 12)], "another game for two minutes");
        assert_eq!(found("aaaaabbaaaaaaaaaaaaaaa"), [("a".into(), 0, 22, 22)], "and it goes on for long after");
        assert_eq!(found("aaaaaAAAAA").len(), 1, "upper and lower case are the same program");
    }

    #[test]
    fn a_session_runs_until_nothing_can_follow() {
        let s = &sessions(&plan("aaaaaaaaaa"))[0];
        assert_eq!((s.end, s.secs()), (600, 600));
        assert!(s.running(600) && s.running(960) && !s.running(961) && !s.running(-1));
    }

    fn with(edit: impl Fn(i64, &mut Minute)) -> Session {
        let mut m = plan("aaaaaaaaaa");
        m.iter_mut().for_each(|m| edit(m.start / 60, m));
        sessions(&m).remove(0)
    }

    #[test]
    fn the_report_says_only_what_was_read() {
        let s = with(|_, _| {});
        assert_eq!((s.cpu(), s.gpu(), s.cpu_temp(), s.gpu_temp(), s.memory(), s.held()), (None, None, None, None, None, None));
        let s = with(|i, m| {
            if i < 2 {
                (m.cpu_avg, m.cpu_max) = (Some(20.0 + 40.0 * i as f32), Some(50.0 + i as f32));
                m.samples = if i == 0 { 30 } else { 10 };
            }
            m.cpu_temp = (i == 3 || i == 4).then_some(84.0);
            (m.mem_max, m.mem_total) = (Some(i as u64), Some(100));
        });
        assert_eq!(s.cpu(), Some(Peak { max: 51.0, at: 60, avg: 30.0 }), "a minute weighs as much as its samples");
        assert_eq!(s.cpu_temp().map(|p| (p.max, p.at)), Some((84.0, 180)), "the first time it was reached");
        assert_eq!(s.memory(), Some((9, Some(100))));
    }

    #[test]
    fn held_back_is_counted_in_stretches() {
        let told = |held: &'static str| with(move |i, m| m.held = match held.as_bytes()[i as usize] { b'x' => Some(true), b'-' => Some(false), _ => None }).held();
        assert_eq!(told("          "), None);
        assert_eq!(told("-         "), Some(Held::default()));
        assert_eq!(told("-xx--xxx--"), Some(Held { times: 2, minutes: 5 }));
        assert_eq!(told("x x-------"), Some(Held { times: 2, minutes: 2 }), "a minute that does not tell is not held");
        let mut s = with(|_, m| m.held = Some(true));
        s.minutes.remove(4);
        assert_eq!(s.held_spans(), [(0, 240), (300, 600)], "nor is one that is missing");
    }
}
