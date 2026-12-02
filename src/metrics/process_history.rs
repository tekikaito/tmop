//! A bounded set of process rankings for one graph sample.

use super::Snapshot;
use crate::process::{netio, ProcessRow};
use std::collections::HashMap;
use std::sync::Arc;

pub const VISIBLE_PROCESSES: usize = 12;

#[derive(Debug)]
pub struct RankedProcess<T> {
    pub pid: u32,
    pub create_time: i64,
    pub name: String,
    pub value: T,
}

#[derive(Debug)]
pub struct ProcessRankings {
    pub cpu: Vec<RankedProcess<f32>>,
    pub memory: Vec<RankedProcess<u64>>,
    /// None when there is no comparable previous sample.
    pub memory_growth: Option<Vec<RankedProcess<u64>>>,
    pub io: RateRankings,
    pub network: Option<RateRankings>,
    pub gpu: Vec<RankedProcess<f32>>,
    pub gpu_adapters: Vec<(String, GpuRankings)>,
}

#[derive(Debug)]
pub struct RateRankings {
    pub read: Vec<RankedProcess<f64>>,
    pub write: Vec<RankedProcess<f64>>,
}

#[derive(Debug)]
pub struct GpuRankings {
    /// None when no per-process utilization counters were available for this card.
    pub utilization: Option<Vec<RankedProcess<f32>>>,
    pub dedicated: Vec<RankedProcess<u64>>,
}

#[derive(Default)]
pub(super) struct RankingSampler {
    previous_memory: HashMap<(u32, i64), u64>,
}

impl RankingSampler {
    pub(super) fn sample(&mut self, snap: &Snapshot, rows: &[ProcessRow], gap: bool) -> Option<Arc<ProcessRankings>> {
        let cpu = rank(rows, |r| positive_pct(r.cpu_pct), f32::total_cmp);
        let memory = rank(rows, |r| (r.private_working_set > 0).then_some(r.private_working_set), u64::cmp);
        let memory_growth = (!gap && !self.previous_memory.is_empty()).then(|| {
            rank(rows, |r| {
                if r.create_time == 0 {
                    return None;
                }
                let before = self.previous_memory.get(&(r.pid, r.create_time)).copied().unwrap_or(0);
                let growth = r.private_working_set.saturating_sub(before);
                (growth > 0).then_some(growth)
            }, u64::cmp)
        });

        self.previous_memory.clear();
        self.previous_memory.extend(rows.iter().filter(|r| r.pid != 0 && r.create_time != 0).map(|r| ((r.pid, r.create_time), r.private_working_set)));

        if !rows.iter().any(|r| r.pid != 0) {
            return None;
        }
        let io = rank_rates(rows, |r| r.read_bps, |r| r.write_bps);
        let network = matches!(netio::state(), netio::State::Running).then(|| rank_rates(rows, |r| r.net_recv_bps, |r| r.net_send_bps));
        let gpu = rank(rows, |r| positive_pct(r.gpu_pct), f32::total_cmp);
        let mut by_adapter = HashMap::<&str, HashMap<u32, _>>::new();
        for p in &snap.gpu.processes {
            by_adapter.entry(p.gpu_id.as_str()).or_default().insert(p.pid, p);
        }
        let gpu_adapters = snap.gpu.adapters.iter().filter_map(|adapter| {
            let procs = by_adapter.get(adapter.id.as_str());
            if !adapter.process_utilization_available && procs.is_none() {
                return None;
            }
            let utilization = adapter.process_utilization_available.then(|| procs.map_or_else(Vec::new, |procs| {
                rank(rows, |r| positive_pct(procs.get(&r.pid)?.utilization_pct), f32::total_cmp)
            }));
            let dedicated = procs.map_or_else(Vec::new, |procs| {
                rank(rows, |r| procs.get(&r.pid)?.dedicated.filter(|&v| v > 0), u64::cmp)
            });
            Some((adapter.id.clone(), GpuRankings { utilization, dedicated }))
        }).collect();
        Some(Arc::new(ProcessRankings { cpu, memory, memory_growth, io, network, gpu, gpu_adapters }))
    }
}

fn positive_pct(v: f32) -> Option<f32> {
    (v.is_finite() && v > 0.0).then_some(v)
}

fn rank_rates(rows: &[ProcessRow], read: impl Fn(&ProcessRow) -> f64, write: impl Fn(&ProcessRow) -> f64) -> RateRankings {
    let positive = |v: f64| (v.is_finite() && v > 0.0).then_some(v);
    RateRankings {
        read: rank(rows, |r| positive(read(r)), f64::total_cmp),
        write: rank(rows, |r| positive(write(r)), f64::total_cmp),
    }
}

fn rank<T: Copy>(rows: &[ProcessRow], value: impl Fn(&ProcessRow) -> Option<T>, cmp: impl Fn(&T, &T) -> std::cmp::Ordering) -> Vec<RankedProcess<T>> {
    let mut candidates: Vec<_> = rows.iter().filter(|r| r.pid != 0).filter_map(|r| value(r).map(|v| (r, v))).collect();
    let descending = |(a, av): &(&ProcessRow, T), (b, bv): &(&ProcessRow, T)| cmp(bv, av).then_with(|| a.pid.cmp(&b.pid));
    // Keep a spare row so the view can hide TMOP itself without dropping a visible result.
    let limit = VISIBLE_PROCESSES + 1;
    if candidates.len() > limit {
        candidates.select_nth_unstable_by(limit, descending);
        candidates.truncate(limit);
    }
    candidates.sort_unstable_by(descending);
    candidates.into_iter().map(|(r, value)| RankedProcess { pid: r.pid, create_time: r.create_time, name: r.name.clone(), value }).collect()
}
