//! The line format of the history's day files, and its pure encoder and decoder (rule 88).
//!
//! A day file is UTF-8 text. It starts with the line `# tmop-history 1`; every other line is one
//! [`Row`], written as 18 fields separated by a tab and ended by `\n`:
//!
//! | # | Field | Unit |
//! |--:|---|---|
//! | 0 | format version, `1` | |
//! | 1 | start of the interval | seconds since 1970, UTC |
//! | 2 | length of the interval | seconds |
//! | 3 | samples the row was made from | count |
//! | 4, 5 | CPU busy share, average and peak | %, one decimal |
//! | 6, 7 | memory in use, average and peak | bytes |
//! | 8 | memory size | bytes |
//! | 9 | hottest temperature (CPU, GPU core, board) | °C, one decimal |
//! | 10, 11 | CPU temperature, GPU core temperature, peaks | °C, one decimal |
//! | 12, 13 | busiest process by CPU: name, average share | %, one decimal |
//! | 14, 15 | busiest process by memory: name, peak private working set | bytes |
//! | 16 | the disks, `;` between disks | see below |
//! | 17 | check sum of the line before its last tab: FNV-1a 32, 8 lower-case hex digits | |
//!
//! A disk is `id|title|active average|active peak|read average|write average|temperature peak`
//! (%, %, bytes/s, bytes/s, °C). An empty field is no reading: never written as 0, and read back
//! as no reading. Names have tabs, line ends, `;`, `|` and control characters replaced by a
//! space and are cut to [`MAX_NAME`] characters.
//!
//! Lines starting with `#` are comments. A line that is not complete (no `\n` after it: the
//! write was cut short), longer than [`MAX_LINE`], not UTF-8, of another version, with a wrong
//! check sum or with a field that does not read (a count that is not one, NaN, an infinite or
//! negative figure, more than [`MAX_DISKS`] disks) is skipped; the lines around it still read.

use super::{DiskRow, Row, TopCpu, TopMem};
use std::fmt::Write as _;

/// The first line of a day file.
pub const HEADER: &str = "# tmop-history 1";
/// The longest line read; longer ones are skipped (a writer never writes one: [`encode`] keeps
/// to [`MAX_NAME`] and [`MAX_DISKS`]).
pub const MAX_LINE: usize = 16 * 1024;
/// Characters kept of a process or disk name.
pub const MAX_NAME: usize = 64;
/// Disks kept per row.
pub const MAX_DISKS: usize = 16;
/// The version in field 0.
const VERSION: &str = "1";
const FIELDS: usize = 18;

/// FNV-1a, 32 bits: finds a line changed or cut on disk. Not a defence against someone who
/// writes the files on purpose, which needs none: the history is the user's own.
pub fn checksum(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, b| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

/// A name as the format keeps it: separators and control characters as spaces, trimmed, at
/// most [`MAX_NAME`] characters. Empty when nothing is left.
pub fn clean_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || c == ';' || c == '|' { ' ' } else { c }).take(MAX_NAME).collect();
    s.trim().to_string()
}

fn opt<T>(v: Option<T>, f: impl Fn(T) -> String) -> String {
    v.map(f).unwrap_or_default()
}

/// A figure with one decimal; a value that is not finite is no reading.
fn dec1(v: Option<f32>) -> String {
    opt(v.filter(|v| v.is_finite()), |v| format!("{v:.1}"))
}

/// A rate in whole bytes per second; a value that is not finite or negative is no reading.
fn rate(v: Option<f64>) -> String {
    opt(v.filter(|v| v.is_finite() && *v >= 0.0), |v| format!("{v:.0}"))
}

/// One line of a day file for `row`, with its check sum and the `\n`.
pub fn encode(row: &Row) -> String {
    let mut s = String::with_capacity(256);
    let (cpu_name, cpu_pct) = match &row.top_cpu {
        Some(t) => (clean_name(&t.name), dec1(Some(t.avg_pct))),
        None => (String::new(), String::new()),
    };
    let (mem_name, mem_bytes) = match &row.top_mem {
        Some(t) => (clean_name(&t.name), t.max_bytes.to_string()),
        None => (String::new(), String::new()),
    };
    // A top process whose name cleans to nothing, or whose figure is not finite, is left out
    // whole: the decoder takes a name without a figure (or the reverse) for a damaged line.
    let (cpu_name, cpu_pct) = if cpu_name.is_empty() || cpu_pct.is_empty() { (String::new(), String::new()) } else { (cpu_name, cpu_pct) };
    let (mem_name, mem_bytes) = if mem_name.is_empty() { (String::new(), String::new()) } else { (mem_name, mem_bytes) };
    let disks: Vec<String> = row
        .disks
        .iter()
        .filter_map(|d| {
            let id = clean_name(&d.id);
            (!id.is_empty()).then(|| {
                format!("{id}|{}|{}|{}|{}|{}|{}", clean_name(&d.title), dec1(d.active_avg_pct), dec1(d.active_max_pct), rate(d.read_avg_bps), rate(d.write_avg_bps), dec1(d.temp_max_c))
            })
        })
        .take(MAX_DISKS)
        .collect();
    let _ = write!(
        s,
        "{VERSION}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{cpu_name}\t{cpu_pct}\t{mem_name}\t{mem_bytes}\t{}",
        row.start,
        row.span_secs,
        row.samples,
        dec1(row.cpu_avg_pct),
        dec1(row.cpu_max_pct),
        opt(row.mem_used_avg, |v| v.to_string()),
        opt(row.mem_used_max, |v| v.to_string()),
        opt(row.mem_total, |v| v.to_string()),
        dec1(row.temp_max_c),
        dec1(row.cpu_temp_max_c),
        dec1(row.gpu_temp_max_c),
        disks.join(";"),
    );
    let sum = checksum(s.as_bytes());
    let _ = writeln!(s, "\t{sum:08x}");
    s
}

/// An optional cell: empty is `Some(None)`, a value that reads is `Some(Some(v))`, anything else
/// `None` (the line is damaged).
fn cell<T: std::str::FromStr>(s: &str) -> Option<Option<T>> {
    if s.is_empty() {
        Some(None)
    } else {
        s.parse().ok().map(Some)
    }
}

/// A figure that may be negative (a temperature) but is finite.
fn finite(s: &str) -> Option<Option<f32>> {
    match cell::<f32>(s)? {
        Some(v) if !v.is_finite() => None,
        v => Some(v),
    }
}

/// A share or rate: finite and not negative.
fn amount<T: std::str::FromStr + Into<f64> + Copy>(s: &str) -> Option<Option<T>> {
    match cell::<T>(s)? {
        Some(v) if !v.into().is_finite() || v.into() < 0.0 => None,
        v => Some(v),
    }
}

fn decode_disk(s: &str) -> Option<DiskRow> {
    let f: Vec<&str> = s.split('|').collect();
    if f.len() != 7 || f[0].is_empty() {
        return None;
    }
    Some(DiskRow {
        id: f[0].to_string(),
        title: f[1].to_string(),
        active_avg_pct: amount(f[2])?,
        active_max_pct: amount(f[3])?,
        read_avg_bps: amount(f[4])?,
        write_avg_bps: amount(f[5])?,
        temp_max_c: finite(f[6])?,
    })
}

/// The row of one complete line (without its `\n`; a trailing `\r` is allowed). `None` for a
/// comment, an empty line and anything rule 88 skips. Never panics.
pub fn decode_line(line: &str) -> Option<Row> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() > MAX_LINE || line.starts_with('#') {
        return None;
    }
    let (body, sum) = line.rsplit_once('\t')?;
    // Lower-case only: "A" for "a" is a changed byte, not the same line.
    if sum.len() != 8 || !sum.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) || u32::from_str_radix(sum, 16).ok()? != checksum(body.as_bytes()) {
        return None;
    }
    let f: Vec<&str> = body.split('\t').collect();
    if f.len() != FIELDS - 1 || f[0] != VERSION {
        return None;
    }
    let span_secs: u32 = f[2].parse().ok()?;
    let samples: u32 = f[3].parse().ok()?;
    if span_secs == 0 || samples == 0 {
        return None;
    }
    let top_cpu = match (f[12], amount::<f32>(f[13])?) {
        ("", None) => None,
        (name, Some(avg_pct)) if !name.is_empty() => Some(TopCpu { name: name.to_string(), avg_pct }),
        _ => return None,
    };
    let top_mem = match (f[14], cell::<u64>(f[15])?) {
        ("", None) => None,
        (name, Some(max_bytes)) if !name.is_empty() => Some(TopMem { name: name.to_string(), max_bytes }),
        _ => return None,
    };
    let disks = if f[16].is_empty() {
        Vec::new()
    } else {
        let parts: Vec<&str> = f[16].split(';').collect();
        if parts.len() > MAX_DISKS {
            return None;
        }
        parts.into_iter().map(decode_disk).collect::<Option<Vec<_>>>()?
    };
    Some(Row {
        start: f[1].parse().ok()?,
        span_secs,
        samples,
        cpu_avg_pct: amount(f[4])?,
        cpu_max_pct: amount(f[5])?,
        mem_used_avg: cell(f[6])?,
        mem_used_max: cell(f[7])?,
        mem_total: cell(f[8])?,
        temp_max_c: finite(f[9])?,
        cpu_temp_max_c: finite(f[10])?,
        gpu_temp_max_c: finite(f[11])?,
        top_cpu,
        top_mem,
        disks,
    })
}

/// Every row of a day file's bytes, in file order. Only lines ended by `\n` count: the text after
/// the last one is a write that was cut short (or is still going on) and is left out. A damaged
/// line is skipped and the others are read (rule 88).
pub fn decode_file(bytes: &[u8]) -> Vec<Row> {
    decode_counted(bytes).0
}

/// [`decode_file`], and how many lines were skipped as damaged (or of another version): comments,
/// empty lines and the unfinished text after the last `\n` are not counted.
pub fn decode_counted(bytes: &[u8]) -> (Vec<Row>, u32) {
    let complete = match bytes.iter().rposition(|b| *b == b'\n') {
        Some(end) => &bytes[..end],
        None => return (Vec::new(), 0),
    };
    let (mut rows, mut damaged) = (Vec::new(), 0u32);
    for line in complete.split(|b| *b == b'\n') {
        let row = if line.len() <= MAX_LINE + 1 { std::str::from_utf8(line).ok().and_then(decode_line) } else { None };
        match row {
            Some(r) => rows.push(r),
            None if line.is_empty() || line == b"\r" || line.starts_with(b"#") => {}
            None => damaged = damaged.saturating_add(1),
        }
    }
    (rows, damaged)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up row with every field read.
    pub(crate) fn full() -> Row {
        Row {
            start: 1_766_620_800,
            span_secs: 60,
            samples: 60,
            cpu_avg_pct: Some(12.3),
            cpu_max_pct: Some(87.5),
            mem_used_avg: Some(8_000_000_000),
            mem_used_max: Some(8_100_000_000),
            mem_total: Some(16_000_000_000),
            temp_max_c: Some(61.0),
            cpu_temp_max_c: Some(61.0),
            gpu_temp_max_c: Some(48.5),
            top_cpu: Some(TopCpu { name: "builder.exe".into(), avg_pct: 9.5 }),
            top_mem: Some(TopMem { name: "editor.exe".into(), max_bytes: 1_200_000_000 }),
            disks: vec![
                DiskRow { id: "0".into(), title: "Disk 0 (C:)".into(), active_avg_pct: Some(3.2), active_max_pct: Some(40.0), read_avg_bps: Some(1_048_576.0), write_avg_bps: Some(524_288.0), temp_max_c: Some(41.0) },
                DiskRow { id: "1".into(), title: "Disk 1 (D:)".into(), active_avg_pct: Some(0.0), active_max_pct: Some(0.5), read_avg_bps: Some(0.0), write_avg_bps: Some(4096.0), temp_max_c: None },
            ],
        }
    }

    /// A made-up row with no reading anywhere.
    fn empty() -> Row {
        Row { start: 1_766_620_860, span_secs: 60, samples: 1, ..Default::default() }
    }

    #[test]
    fn a_row_reads_back_as_written() {
        for row in [full(), empty()] {
            let line = encode(&row);
            assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
            assert_eq!(decode_line(line.trim_end_matches('\n')), Some(row));
        }
    }

    /// No reading is an empty field, never a 0, and reads back as no reading.
    #[test]
    fn no_reading_is_an_empty_field() {
        let line = encode(&empty());
        let fields: Vec<&str> = line.trim_end().split('\t').collect();
        assert_eq!(fields.len(), FIELDS);
        assert!(fields[4..17].iter().all(|f| f.is_empty()), "{fields:?}");
        let mut row = full();
        row.disks[0].read_avg_bps = None;
        let back = decode_line(encode(&row).trim_end()).unwrap();
        assert_eq!(back.disks[0].read_avg_bps, None);
        assert_eq!(back.disks[1].read_avg_bps, Some(0.0), "a measured 0 stays 0");
    }

    /// The line of a typical row: two disks, every figure read. Kept here so a change of the
    /// format shows what it costs per day (1440 rows).
    #[test]
    fn a_typical_line_is_small() {
        let line = encode(&full());
        assert!(line.len() < 260, "{} bytes: {line}", line.len());
        assert!(line.len() * 1440 < 400_000);
    }

    #[test]
    fn names_lose_separators_and_are_cut() {
        assert_eq!(clean_name("a\tb;c|d\ne\u{7}"), "a b c d e");
        assert_eq!(clean_name("  x  "), "x");
        assert_eq!(clean_name(&"\u{e9}".repeat(100)).chars().count(), MAX_NAME);
        let mut row = full();
        row.top_cpu = Some(TopCpu { name: "evil\t1\t2\n3".into(), avg_pct: 1.0 });
        row.disks[0].title = "x|y;z".into();
        let back = decode_line(encode(&row).trim_end()).unwrap();
        assert_eq!(back.top_cpu.unwrap().name, "evil 1 2 3");
        assert_eq!(back.disks[0].title, "x y z");
        // A name with nothing left drops the entry, never the line.
        row.top_mem = Some(TopMem { name: "\t\n".into(), max_bytes: 5 });
        row.disks[1].id = ";".into();
        let back = decode_line(encode(&row).trim_end()).unwrap();
        assert_eq!(back.top_mem, None);
        assert_eq!(back.disks.len(), 1);
    }

    /// Non-finite figures are no reading when written, and a line carrying one is skipped.
    #[test]
    fn a_figure_that_is_not_finite_is_never_a_number() {
        let mut row = full();
        row.cpu_avg_pct = Some(f32::NAN);
        row.temp_max_c = Some(f32::INFINITY);
        row.disks[0].read_avg_bps = Some(-1.0);
        let back = decode_line(encode(&row).trim_end()).unwrap();
        assert_eq!((back.cpu_avg_pct, back.temp_max_c, back.disks[0].read_avg_bps), (None, None, None));
        for bad in ["NaN", "inf", "-1.0", "1e999"] {
            let line = encode(&full());
            let mut f: Vec<String> = line.trim_end().split('\t').map(str::to_string).collect();
            f[4] = bad.to_string();
            let body = f[..FIELDS - 1].join("\t");
            let forged = format!("{body}\t{:08x}", checksum(body.as_bytes()));
            assert_eq!(decode_line(&forged), None, "{bad}");
        }
    }

    /// Rule 88 on damaged lines: a changed byte, a cut, a wrong version, a missing field, junk.
    #[test]
    fn damaged_lines_are_skipped() {
        let good = encode(&full());
        let good = good.trim_end();
        let flipped = good.replacen("12.3", "12.4", 1);
        let cut = &good[..good.len() / 2];
        let v2 = {
            let body = good.rsplit_once('\t').unwrap().0.replacen('1', "2", 1);
            format!("{body}\t{:08x}", checksum(body.as_bytes()))
        };
        let short = {
            let body = good.rsplit_once('\t').unwrap().0.rsplit_once('\t').unwrap().0.to_string();
            format!("{body}\t{:08x}", checksum(body.as_bytes()))
        };
        let zero_span = encode(&Row { span_secs: 0, ..full() });
        let half_top = {
            let mut f: Vec<String> = good.split('\t').map(str::to_string).collect();
            f[13].clear();
            let body = f[..FIELDS - 1].join("\t");
            format!("{body}\t{:08x}", checksum(body.as_bytes()))
        };
        let many_disks = {
            let mut row = full();
            let d = row.disks[0].clone();
            row.disks = vec![d; MAX_DISKS];
            let line = encode(&row);
            let (body, _) = line.trim_end().rsplit_once('\t').unwrap();
            let body = format!("{body};9|t||||||");
            format!("{body}\t{:08x}", checksum(body.as_bytes()))
        };
        for bad in ["", "#", "# tmop-history 1", "garbage", "\t", "1\t\t\t\t", &flipped, cut, &v2, &short, zero_span.trim_end(), &half_top, &many_disks] {
            assert_eq!(decode_line(bad), None, "{bad:?}");
        }
        assert_eq!(decode_line(&"x".repeat(MAX_LINE * 4)), None);
        assert!(decode_line(&format!("{good}\r")).is_some(), "a CRLF line end reads");
    }

    /// Rule 88 on files: a half-written last line, junk, a damaged line in the middle and bytes
    /// that are not UTF-8 lose only themselves.
    #[test]
    fn a_damaged_file_loses_only_the_damaged_lines() {
        let a = encode(&full());
        let b = encode(&empty());
        let mut bytes = format!("{HEADER}\n{a}").into_bytes();
        bytes.extend_from_slice(b"\xff\xfe junk \x00\n");
        bytes.extend_from_slice(a.replacen("87.5", "88.5", 1).as_bytes());
        bytes.extend_from_slice(b.as_bytes());
        bytes.extend_from_slice(&a.as_bytes()[..a.len() - 3]);
        assert_eq!(decode_file(&bytes), vec![full(), empty()]);
        // The same half line, completed by a later write after a crash (the writer starts a new
        // line first), is still skipped.
        bytes.push(b'\n');
        bytes.extend_from_slice(b.as_bytes());
        assert_eq!(decode_file(&bytes), vec![full(), empty(), empty()]);
        assert!(decode_file(b"").is_empty());
        assert!(decode_file(a.trim_end().as_bytes()).is_empty(), "no line end: still being written");
        assert!(decode_file(&[0xff; 10_000]).is_empty());
        assert!(decode_file(&vec![b'\n'; 10_000]).is_empty());
    }
}
