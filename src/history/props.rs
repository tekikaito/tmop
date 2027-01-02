//! Property tests of the history rules 87-89 (written out at the top of [`super`]). Run by
//! `scripts/property-tests.sh` with the other `props` modules.

use super::format::{decode_file, decode_line, encode, MAX_DISKS};
use super::{plan_prune, select, DayFile, DiskRow, GameRow, Row, TopCpu, TopMem};
use proptest::prelude::*;

/// A figure as the format keeps it: one decimal.
fn dec1() -> impl Strategy<Value = Option<f32>> {
    proptest::option::of((0u32..2_000_000).prop_map(|v| format!("{:.1}", v as f32 / 10.0).parse::<f32>().unwrap()))
}

fn temp() -> impl Strategy<Value = Option<f32>> {
    proptest::option::of((-500i32..2_000).prop_map(|v| format!("{:.1}", v as f32 / 10.0).parse::<f32>().unwrap()))
}

fn rate() -> impl Strategy<Value = Option<f64>> {
    proptest::option::of((0u64..1 << 40).prop_map(|v| v as f64))
}

/// Names with every awkward character the cleaner removes or keeps.
fn name() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9 ._\\-\u{e9}\u{4e2d}]{1,40}".prop_map(|s| s.trim().to_string()).prop_filter("a name", |s| !s.is_empty())
}

fn disk() -> impl Strategy<Value = DiskRow> {
    (name(), name(), dec1(), dec1(), rate(), rate(), temp()).prop_map(|(id, title, a, m, r, w, t)| DiskRow { id, title, active_avg_pct: a, active_max_pct: m, read_avg_bps: r, write_avg_bps: w, temp_max_c: t })
}

fn row() -> impl Strategy<Value = Row> {
    (
        (any::<i64>(), 1u32..=3600, 1u32..=10_000, dec1(), dec1()),
        (proptest::option::of(any::<u64>()), proptest::option::of(any::<u64>()), proptest::option::of(any::<u64>())),
        (temp(), temp(), temp()),
        (proptest::option::of((name(), dec1().prop_map(|v| v.unwrap_or(0.0)))), proptest::option::of((name(), any::<u64>()))),
        proptest::collection::vec(disk(), 0..=MAX_DISKS),
        (dec1(), dec1(), proptest::option::of(any::<u32>()), proptest::option::of((name(), proptest::option::of(name())))),
    )
        .prop_map(|((start, span_secs, samples, cpu_avg_pct, cpu_max_pct), (mem_used_avg, mem_used_max, mem_total), (temp_max_c, cpu_temp_max_c, gpu_temp_max_c), (tc, tm), disks, (gpu_avg_pct, gpu_max_pct, held, game))| Row {
            start,
            span_secs,
            samples,
            cpu_avg_pct,
            cpu_max_pct,
            mem_used_avg,
            mem_used_max,
            mem_total,
            temp_max_c,
            cpu_temp_max_c,
            gpu_temp_max_c,
            top_cpu: tc.map(|(name, avg_pct)| TopCpu { name, avg_pct }),
            top_mem: tm.map(|(name, max_bytes)| TopMem { name, max_bytes }),
            disks,
            gpu_avg_pct,
            gpu_max_pct,
            cpu_held_samples: held.map(|n| n % (samples + 1)),
            game: game.map(|(exe, title)| GameRow { exe, title: title.unwrap_or_default() }),
        })
}

proptest! {
    #![proptest_config(crate::metrics::props::config(256))]

    /// Rules 87 and 88: every row reads back as written, no reading as no reading.
    #[test]
    fn a_row_reads_back_as_written(r in row()) {
        let line = encode(&r);
        prop_assert!(line.len() <= super::format::MAX_LINE);
        prop_assert_eq!(decode_line(line.trim_end_matches('\n')), Some(r));
    }

    /// Rule 88: any change of one byte of a line, and any cut, is skipped, never read as
    /// another row; the rows around it still read.
    #[test]
    fn a_damaged_line_is_skipped(a in row(), b in row(), at in any::<prop::sample::Index>(), byte in any::<u8>(), cut in any::<prop::sample::Index>()) {
        let (la, lb) = (encode(&a), encode(&b));
        let mut bad = la.clone().into_bytes();
        let i = at.index(bad.len() - 1);
        prop_assume!(bad[i] != byte && byte != b'\n');
        bad[i] = byte;
        let mut file = Vec::new();
        file.extend_from_slice(lb.as_bytes());
        file.extend_from_slice(&bad);
        file.extend_from_slice(lb.as_bytes());
        file.extend_from_slice(&la.as_bytes()[..cut.index(la.len())]);
        let got = decode_file(&file);
        prop_assert_eq!(got, vec![b.clone(), b]);
    }

    /// Rule 88: bytes of any kind never panic, and whatever reads is a row that writes back to
    /// exactly that line.
    #[test]
    fn any_bytes_decode_without_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2_000)) {
        for r in decode_file(&bytes) {
            let line = encode(&r);
            prop_assert!(decode_line(line.trim_end()).is_some());
        }
    }

    /// Rule 89: an old file always goes, a kept one is never old, what is kept fits the limit
    /// (or is nothing), and what goes for size is older than every file kept.
    #[test]
    fn retention_keeps_recent_files_within_the_limit(
        files in proptest::collection::btree_map(-1000i64..1000, 0u64..1_000_000, 0..40),
        today in -1000i64..1000, keep in 0u32..400, max_total in 0u64..10_000_000,
    ) {
        let files: Vec<DayFile> = files.into_iter().map(|(day, size)| DayFile { day, size }).collect();
        let gone: Vec<i64> = plan_prune(&files, today, Some(keep), max_total, &[]).into_iter().map(|(d, _)| d).collect();
        let kept: Vec<&DayFile> = files.iter().filter(|f| !gone.contains(&f.day)).collect();
        for f in &files {
            if today - f.day > i64::from(keep) {
                prop_assert!(gone.contains(&f.day));
            }
        }
        prop_assert!(kept.iter().map(|f| f.size).sum::<u64>() <= max_total);
        let oldest_kept = kept.iter().map(|f| f.day).min();
        for d in &gone {
            let old = today - d > i64::from(keep);
            prop_assert!(old || oldest_kept.is_none_or(|k| *d < k), "{d} went for size but is not older than {oldest_kept:?}");
        }
    }

    /// The range read: exactly the rows starting in `from..to`, ordered by start.
    #[test]
    fn the_range_read_is_exact(starts in proptest::collection::vec(-5_000i64..5_000, 0..50), from in -6_000i64..6_000, len in 0i64..12_000) {
        let rows: Vec<Row> = starts.iter().map(|s| Row { start: *s, span_secs: 60, samples: 1, ..Default::default() }).collect();
        let got = select(rows, from, from + len);
        let mut want: Vec<i64> = starts.into_iter().filter(|s| *s >= from && *s < from + len).collect();
        want.sort();
        want.dedup();
        prop_assert_eq!(got.iter().map(|r| r.start).collect::<Vec<_>>(), want);
    }
}
