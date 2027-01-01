//! The last days by the hour, for the *Day history* page: what the rows of each local hour say
//! together. Pure: the rows, the conversion to local time and the time now are passed in.
//!
//! **Rule 312, an hour says only what its rows say.** An hour without a row is not there, which is not
//! the same as an hour of zeros; a figure no row of the hour has is no reading. An hour of the
//! clock that comes twice (the end of summer time) is one hour of 120 minutes.

use super::{civil, day_from_civil, Config, Day, Row};
use std::collections::{HashMap, HashSet};

/// The days shown, today among them.
pub const DAYS: u32 = 14;

/// A minute in local time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub day: Day,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
}

/// `unix` in the local time of this computer, with the summer time of that day.
pub fn local(unix: i64) -> Option<Local> {
    let (y, m, d, h, mi, _) = crate::platform::local_time_at(unix)?;
    Some(Local { day: day_from_civil(i64::from(y), u32::from(m), u32::from(d))?, hour: h as u8, minute: mi as u8 })
}

/// What one row gives the curves of its hour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Minute {
    /// Minutes since the start of the hour.
    pub at: u16,
    pub cpu_pct: Option<f32>,
    pub cpu_c: Option<f32>,
    pub gpu_c: Option<f32>,
}

/// A program, and in how many rows of the hour it was the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Top {
    pub name: String,
    pub minutes: u32,
}

/// An hour with at least one row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hour {
    /// Its rows, oldest first.
    pub minutes: Vec<Minute>,
    pub cpu_avg_pct: Option<f32>,
    /// The highest sample: nearly every hour has one near 100 %, so the grid shows [`Hour::cpu_busiest_pct`].
    pub cpu_max_pct: Option<f32>,
    /// The average of the busiest minute.
    pub cpu_busiest_pct: Option<f32>,
    pub mem_max: Option<u64>,
    pub mem_total: Option<u64>,
    /// The highest share of the memory in use.
    pub mem_max_pct: Option<f32>,
    pub cpu_max_c: Option<f32>,
    pub gpu_max_c: Option<f32>,
    pub gpu_avg_pct: Option<f32>,
    /// The minutes in which the system reported the CPU as held back, and those it told about.
    pub held: Option<(u32, u32)>,
    pub top_cpu: Option<Top>,
    pub top_mem: Option<Top>,
}

impl Hour {
    /// How long the hour is: 120 minutes when the clock went back in it.
    pub fn length(&self) -> u16 {
        if self.minutes.iter().any(|m| m.at >= 60) { 120 } else { 60 }
    }

    /// The hotter of the CPU and the GPU.
    pub fn max_c(&self) -> Option<f32> {
        highest([self.cpu_max_c, self.gpu_max_c])
    }
}

/// The days as the page shows them.
#[derive(Clone, Debug, PartialEq)]
pub struct Days {
    /// Now, when the rows were read.
    pub now: Local,
    /// A day per entry, oldest first, today last; the hours of each from 0 to 23.
    pub days: Vec<(Day, Vec<Option<Hour>>)>,
    /// The hours the local clock left out (the start of summer time).
    pub skipped: Vec<(Day, u8)>,
    /// Some of the files or lines could not be read.
    pub in_part: bool,
}

impl Days {
    pub fn hour(&self, day: Day, hour: u8) -> Option<&Hour> {
        self.days.iter().find(|(d, _)| *d == day)?.1.get(usize::from(hour))?.as_ref()
    }

    /// The newest hour with a row.
    pub fn newest(&self) -> Option<(Day, u8)> {
        self.days.iter().rev().find_map(|(d, hours)| hours.iter().rposition(Option::is_some).map(|h| (*d, h as u8)))
    }

    /// Whether an hour without rows says nothing: it has not ended yet (the first row of an hour is
    /// written a minute after it begins), or the clock left it out.
    pub fn is_blank(&self, day: Day, hour: u8) -> bool {
        self.hour(day, hour).is_none() && ((day, hour) >= (self.now.day, self.now.hour) || self.skipped.contains(&(day, hour)))
    }
}

fn highest(of: impl IntoIterator<Item = Option<f32>>) -> Option<f32> {
    of.into_iter().flatten().fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
}

/// The average of the figures that are there, each counted as often as it was sampled.
fn average(of: impl Iterator<Item = (Option<f32>, u32)>) -> Option<f32> {
    let (sum, n) = of.filter_map(|(v, n)| v.map(|v| (f64::from(v) * f64::from(n), f64::from(n)))).fold((0.0, 0.0), |(s, c), (v, n)| (s + v, c + n));
    (n > 0.0).then_some((sum / n) as f32)
}

/// The name that is there most often; of equals the one seen first.
fn top<'a>(names: impl Iterator<Item = &'a str>) -> Option<Top> {
    let mut seen: HashMap<&str, (u32, usize)> = HashMap::new();
    for (i, name) in names.enumerate() {
        seen.entry(name).or_insert((0, i)).0 += 1;
    }
    seen.into_iter().max_by_key(|(_, (n, first))| (*n, std::cmp::Reverse(*first))).map(|(name, (minutes, _))| Top { name: name.to_string(), minutes })
}

fn hour(rows: &[(Row, Local)]) -> Hour {
    let of = |f: fn(&Row) -> Option<f32>| rows.iter().map(move |(r, _)| f(r));
    let weighed = |f: fn(&Row) -> Option<f32>| average(rows.iter().map(|(r, _)| (f(r), r.samples)));
    // The start of the hour as its first row knows it: in an hour that comes twice, that of the first time.
    let start = rows.iter().map(|(r, l)| r.start.div_euclid(60) - i64::from(l.minute)).min().unwrap_or(0);
    let told: Vec<u32> = rows.iter().filter_map(|(r, _)| r.cpu_held_samples).collect();
    Hour {
        minutes: rows.iter().map(|(r, _)| Minute { at: (r.start.div_euclid(60) - start).clamp(0, 119) as u16, cpu_pct: r.cpu_avg_pct, cpu_c: r.cpu_temp_max_c, gpu_c: r.gpu_temp_max_c }).collect(),
        cpu_avg_pct: weighed(|r| r.cpu_avg_pct),
        cpu_max_pct: highest(of(|r| r.cpu_max_pct)),
        cpu_busiest_pct: highest(of(|r| r.cpu_avg_pct)),
        mem_max: rows.iter().filter_map(|(r, _)| r.mem_used_max).max(),
        mem_total: rows.iter().rev().find_map(|(r, _)| r.mem_total),
        mem_max_pct: highest(of(|r| Some((r.mem_used_max? as f64 * 100.0 / r.mem_total.filter(|t| *t > 0)? as f64) as f32))),
        cpu_max_c: highest(of(|r| r.cpu_temp_max_c)),
        gpu_max_c: highest(of(|r| r.gpu_temp_max_c)),
        gpu_avg_pct: weighed(|r| r.gpu_avg_pct),
        held: (!told.is_empty()).then(|| (told.iter().filter(|n| **n > 0).count() as u32, told.len() as u32)),
        top_cpu: top(rows.iter().filter_map(|(r, _)| Some(r.top_cpu.as_ref()?.name.as_str()))),
        top_mem: top(rows.iter().filter_map(|(r, _)| Some(r.top_mem.as_ref()?.name.as_str()))),
    }
}

/// The last `days` days up to `now` from `rows` (oldest first, as the range read gives them). A row
/// whose time has no local time, or is not in these days, is left out.
pub fn by_hour(rows: Vec<Row>, now: Local, days: u32, local: impl Fn(i64) -> Option<Local>) -> Days {
    let first = now.day - i64::from(days.max(1)) + 1;
    let mut of: HashMap<(Day, u8), Vec<(Row, Local)>> = HashMap::new();
    for mut r in rows {
        if let Some(l) = local(r.start).filter(|l| l.day >= first && l.day <= now.day && l.hour < 24) {
            r.disks = Vec::new();
            of.entry((l.day, l.hour)).or_default().push((r, l));
        }
    }
    let days = (first..=now.day).map(|d| (d, (0..24).map(|h| of.get(&(d, h)).map(|rows| hour(rows))).collect())).collect();
    // Clocks are changed by half an hour or more, so each hour there was has one of these times.
    let there: HashSet<(Day, u8)> = ((first - 1) * 48..(now.day + 2) * 48).filter_map(|n| local(n * 1800)).map(|l| (l.day, l.hour)).collect();
    let skipped = (first..=now.day).flat_map(|d| (0..24).map(move |h| (d, h))).filter(|h| !there.contains(h)).collect();
    Days { now, days, skipped, in_part: false }
}

/// How many days there are to show: [`DAYS`], or fewer where the settings keep fewer. The files are of days
/// in UTC: of the local day before the last one to keep, a part may be deleted already.
pub fn shown(config: &Config) -> u32 {
    config.keep_days.clamp(1, DAYS)
}

/// Reads the days from the history folder `dir`; not on the UI thread. The error is that of the folder.
pub fn read(dir: &std::path::Path, config: &Config) -> Result<Days, String> {
    let unix = crate::findings::now_secs();
    let now = local(unix).ok_or("the local time could not be read")?;
    let days = shown(config);
    let from = unix - (i64::from(days) + 1) * 86_400;
    let report = super::read_report_in(dir, from, unix + 1).map_err(|e| e.to_string())?;
    let in_part = report.files_not_read > 0 || report.damaged_lines > 0;
    Ok(Days { in_part, ..by_hour(report.rows, now, days, local) })
}

/// The day of the week, 0 for Sunday.
pub fn weekday(day: Day) -> usize {
    (day + 4).rem_euclid(7) as usize
}

/// The month and the day of the month.
pub fn month_and_day(day: Day) -> (u32, u32) {
    let (_, m, d) = civil(day);
    (m, d)
}

#[cfg(test)]
mod tests {
    use super::super::{TopCpu, TopMem};
    use super::*;

    const DAY: Day = 20_447; // 2025-12-25, a Thursday
    const T0: i64 = DAY * 86_400;

    fn utc(t: i64) -> Option<Local> {
        Some(Local { day: t.div_euclid(86_400), hour: (t.rem_euclid(86_400) / 3600) as u8, minute: (t.rem_euclid(3600) / 60) as u8 })
    }

    fn row(start: i64, cpu: Option<f32>) -> Row {
        Row { start, span_secs: 60, samples: 60, cpu_avg_pct: cpu, cpu_max_pct: cpu.map(|c| c + 10.0), ..Default::default() }
    }

    fn cpu(name: &str) -> Option<TopCpu> {
        Some(TopCpu { name: name.into(), avg_pct: 1.0 })
    }

    /// Rule 312: an hour without rows is not there; a figure nobody had is none; a measured 0 stays 0.
    #[test]
    fn hours_hold_only_what_their_rows_say() {
        let now = utc(T0 + 5 * 3600).unwrap();
        let rows = vec![row(T0 - 86_400 * 2, Some(9.0)), row(T0 - 60, Some(0.0)), row(T0 + 3600, None), row(T0 + 3660, Some(20.0)), row(T0 + 7140, Some(60.0))];
        let d = by_hour(rows, now, 2, utc);
        assert_eq!(d.days.iter().map(|(d, h)| (*d, h.len())).collect::<Vec<_>>(), [(DAY - 1, 24), (DAY, 24)]);
        assert_eq!(d.days.iter().flat_map(|(_, h)| h).flatten().count(), 2, "the row from two days before is left out");
        let quiet = d.hour(DAY - 1, 23).unwrap();
        assert_eq!((quiet.cpu_avg_pct, quiet.cpu_busiest_pct), (Some(0.0), Some(0.0)));
        let h = d.hour(DAY, 1).unwrap();
        assert_eq!((h.cpu_avg_pct, h.cpu_busiest_pct, h.cpu_max_pct), (Some(40.0), Some(60.0), Some(70.0)));
        assert_eq!(h.minutes.iter().map(|m| (m.at, m.cpu_pct)).collect::<Vec<_>>(), [(0, None), (1, Some(20.0)), (59, Some(60.0))]);
        assert_eq!((h.mem_max_pct, h.max_c(), h.gpu_avg_pct, h.held, &h.top_cpu, h.length()), (None, None, None, None, &None, 60));
        assert_eq!(d.newest(), Some((DAY, 1)));
        assert!(d.hour(DAY, 2).is_none() && d.hour(DAY + 1, 0).is_none() && d.hour(DAY, 99).is_none());
        assert!(!d.is_blank(DAY, 4) && d.is_blank(DAY, 5) && d.is_blank(DAY, 6) && !d.is_blank(DAY - 1, 22) && d.skipped.is_empty());
        assert_eq!(by_hour(Vec::new(), now, 14, utc).newest(), None);
    }

    /// The averages count each sample once, and the other figures are those of the rows that have them.
    #[test]
    fn the_figures_of_an_hour() {
        let mut a = Row { samples: 30, gpu_avg_pct: Some(90.0), cpu_held_samples: Some(3), cpu_temp_max_c: Some(70.0), gpu_temp_max_c: Some(81.0), mem_used_max: Some(50), mem_total: Some(100), top_cpu: cpu("a"), ..row(T0, Some(10.0)) };
        a.top_mem = Some(TopMem { name: "m".into(), max_bytes: 5 });
        let b = Row { samples: 10, gpu_avg_pct: Some(50.0), cpu_held_samples: Some(0), cpu_temp_max_c: Some(75.0), mem_used_max: Some(60), mem_total: Some(200), top_cpu: cpu("b"), ..row(T0 + 60, Some(50.0)) };
        let c = Row { top_cpu: cpu("b"), ..row(T0 + 120, None) };
        let h = by_hour(vec![a, b, c], utc(T0).unwrap(), 1, utc).hour(DAY, 0).unwrap().clone();
        assert_eq!((h.cpu_avg_pct, h.gpu_avg_pct), (Some(20.0), Some(80.0)));
        assert_eq!((h.mem_max, h.mem_total, h.mem_max_pct), (Some(60), Some(200), Some(50.0)), "the share is of the memory there was then");
        assert_eq!((h.cpu_max_c, h.gpu_max_c, h.max_c()), (Some(75.0), Some(81.0), Some(81.0)));
        assert_eq!(h.held, Some((1, 2)), "the third row does not tell");
        assert_eq!(h.top_cpu, Some(Top { name: "b".into(), minutes: 2 }));
        assert_eq!(h.top_mem, Some(Top { name: "m".into(), minutes: 1 }));
        assert_eq!(top(["x", "y", "y", "x"].into_iter()), Some(Top { name: "x".into(), minutes: 2 }), "the first of equals");
    }

    /// The end of summer time: 02:00 to 03:00 comes twice and is one hour with both. A zone that is
    /// half an hour off starts its hours at the half hour.
    #[test]
    fn hours_of_the_local_clock() {
        let back = T0 + 3 * 3600;
        let local = |t: i64| utc(if t < back { t } else { t - 3600 });
        let d = by_hour(vec![row(T0 + 2 * 3600, Some(1.0)), row(back + 1800, Some(2.0)), row(back + 3600, Some(3.0))], utc(T0 + 3600 * 4).unwrap(), 1, local);
        let h = d.hour(DAY, 2).unwrap();
        assert_eq!((h.minutes.iter().map(|m| m.at).collect::<Vec<_>>(), h.length()), (vec![0, 90], 120));
        assert_eq!(d.hour(DAY, 3).unwrap().minutes[0].at, 0);
        // The start of summer time: 02:00 to 03:00 is not there.
        let on = T0 + 2 * 3600;
        let d = by_hour(vec![row(on, Some(1.0))], utc(T0 + 3600 * 9).unwrap(), 2, |t| utc(if t < on { t } else { t + 3600 }));
        assert_eq!((d.skipped.as_slice(), d.newest()), (&[(DAY, 2)][..], Some((DAY, 3))));
        assert!(d.is_blank(DAY, 2) && !d.is_blank(DAY, 1));
        let half = by_hour(vec![row(T0 + 1800, Some(1.0))], utc(T0 + 3600).unwrap(), 1, |t| utc(t + 1800));
        assert_eq!(half.hour(DAY, 1).unwrap().minutes[0].at, 0);
        assert!(by_hour(vec![row(T0, Some(1.0))], utc(T0).unwrap(), 1, |_| None).newest().is_none());
    }

    #[test]
    fn days_and_their_names() {
        assert_eq!([weekday(DAY), weekday(DAY + 3), weekday(0), weekday(-4)], [4, 0, 4, 0]);
        assert_eq!(month_and_day(DAY), (12, 25));
        let keep = |keep_days| shown(&Config { enabled: true, keep_days });
        assert_eq!([keep(1), keep(7), keep(13), keep(14), keep(90)], [1, 7, 13, 14, 14]);
    }

    /// The real conversion agrees with the clock of this computer.
    #[test]
    fn local_time_of_now() {
        // The two clocks may be a tick apart where a second begins.
        let now = crate::findings::now_secs();
        let shown = crate::platform::local_time();
        let near: Vec<_> = (now - 2..now + 30).filter_map(crate::platform::local_time_at).collect();
        assert!(near.contains(&shown), "{shown:?} {near:?}");
        assert!(local(T0).is_some_and(|l| (l.day - DAY).abs() <= 1));
    }

    /// From files to hours, and what could not be read is said.
    #[test]
    fn the_days_are_read_from_the_folder() {
        let dir = crate::testenv::TempDir::new("day-history");
        let keep = Config::default();
        assert_eq!(read(&dir.join("none"), &keep).unwrap().newest(), None);
        let start = (crate::findings::now_secs() - 120).div_euclid(60) * 60;
        let line = super::super::format::encode(&row(start, Some(5.0)));
        let file = dir.join(super::super::file_name(super::super::day_of(start)));
        std::fs::write(&file, &line).unwrap();
        let d = read(dir.path(), &keep).unwrap();
        let l = local(start).unwrap();
        assert_eq!((d.newest(), d.in_part, d.days.len()), (Some((l.day, l.hour)), false, 14));
        std::fs::write(&file, format!("{line}damaged\n")).unwrap();
        assert!(read(dir.path(), &keep).unwrap().in_part);
    }
}
