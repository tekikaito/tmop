//! What the linked Performance history keeps beside the graphs: for each sample the processes that used the most, and a
//! history of its own for each GPU engine, GPU memory and temperature sensor. After pull request #212 by Galygious.

use super::{is_gap, GpuTempKind, Series, Snapshot};
use crate::process::ProcessRow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

/// Processes a ranking shows.
pub const VISIBLE_PROCESSES: usize = 12;
/// Samples whose rankings are kept, however long the graphs are: bounds the memory to about 10 MB.
pub const RANKED_SAMPLES: usize = 1800;

#[derive(Clone, Debug)]
pub struct RankedProcess {
    pub pid: u32,
    pub create_time: i64,
    /// Shared by all samples the process is in.
    pub name: Arc<str>,
    pub value: f64,
}

/// The processes with the highest value first; only values above 0.
pub type Ranking = Vec<RankedProcess>;

/// Each is `None` where no process had a reading in the sample: that is no "nothing used it".
#[derive(Debug, Default)]
pub struct ProcessRankings {
    pub cpu: Option<Ranking>,
    pub memory: Option<Ranking>,
    /// `None` also without a comparable sample before it.
    pub memory_growth: Option<Ranking>,
    pub read: Option<Ranking>,
    pub write: Option<Ranking>,
    pub receive: Option<Ranking>,
    pub send: Option<Ranking>,
    pub gpu: Option<Ranking>,
    /// By [`super::GpuAdapter::id`].
    pub gpu_adapters: Vec<(String, GpuRankings)>,
}

#[derive(Debug)]
pub struct GpuRankings {
    /// `None`: the GPU gave no reading in this sample.
    pub utilization: Option<Ranking>,
    /// `None`: the memory of each process was not read.
    pub dedicated: Option<Ranking>,
}

/// Makes the rankings of each sample, on the sampler's thread.
#[derive(Default)]
pub struct RankingSampler {
    /// `None`: the process was there, its memory was not read.
    previous_memory: HashMap<(u32, i64), Option<u64>>,
    names: HashMap<(u32, i64), Arc<str>>,
    last: Option<(f64, Option<Duration>)>,
}

impl RankingSampler {
    /// The rankings of the sample taken at `t` seconds while sampling every `interval`.
    pub fn sample(&mut self, snap: &Snapshot, rows: &[ProcessRow], t: f64, interval: Option<Duration>) -> Option<Arc<ProcessRankings>> {
        let gap = self.last.is_none_or(|(before, iv)| is_gap(t - before, iv, interval));
        self.last = Some((t, interval));
        let before = std::mem::take(&mut self.previous_memory);
        if !rows.iter().any(|r| r.pid != 0) {
            return None;
        }
        let cpu = self.rank(rows, |r| r.cpu_pct.map(f64::from));
        let memory = self.rank(rows, |r| r.private_working_set.map(|b| b as f64));
        let memory_growth = (!gap && !before.is_empty()).then_some(()).and_then(|()| {
            self.rank(rows, |r| {
                let now = r.private_working_set.filter(|_| r.create_time != 0)?;
                // All of it for a process that was not there before.
                Some(now.saturating_sub(before.get(&(r.pid, r.create_time)).copied().unwrap_or(Some(0))?) as f64)
            })
        });
        self.previous_memory = rows.iter().filter(|r| r.pid != 0 && r.create_time != 0).map(|r| ((r.pid, r.create_time), r.private_working_set)).collect();
        let read = self.rank(rows, |r| r.read_bps);
        let write = self.rank(rows, |r| r.write_bps);
        let receive = self.rank(rows, |r| r.net_recv_bps);
        let send = self.rank(rows, |r| r.net_send_bps);
        let gpu = self.rank(rows, |r| r.gpu_pct.map(f64::from));
        let memory_read = snap.gpu.processes.iter().any(|p| p.dedicated.is_some());
        let mut gpu_adapters = Vec::new();
        for a in &snap.gpu.adapters {
            let procs: HashMap<u32, _> = snap.gpu.processes.iter().filter(|p| p.gpu_id == a.id).map(|p| (p.pid, p)).collect();
            let utilization = a.utilization_pct.is_some().then(|| self.rank(rows, |r| Some(procs.get(&r.pid)?.utilization_pct as f64)).unwrap_or_default());
            let dedicated = memory_read.then(|| self.rank(rows, |r| Some(procs.get(&r.pid)?.dedicated? as f64)).unwrap_or_default());
            gpu_adapters.push((a.id.clone(), GpuRankings { utilization, dedicated }));
        }
        // Names of processes that are gone are still held by the samples that show them.
        let live: std::collections::HashSet<(u32, i64)> = rows.iter().map(|r| (r.pid, r.create_time)).collect();
        self.names.retain(|k, _| live.contains(k));
        Some(Arc::new(ProcessRankings { cpu, memory, memory_growth, read, write, receive, send, gpu, gpu_adapters }))
    }

    /// `None` when `value` gives no reading for any process.
    fn rank(&mut self, rows: &[ProcessRow], value: impl Fn(&ProcessRow) -> Option<f64>) -> Option<Ranking> {
        let mut any = false;
        let mut top: Vec<(&ProcessRow, f64)> = Vec::new();
        for r in rows.iter().filter(|r| r.pid != 0) {
            let Some(v) = value(r).filter(|v| v.is_finite()) else { continue };
            any = true;
            if v > 0.0 {
                top.push((r, v));
            }
        }
        let order = |a: &(&ProcessRow, f64), b: &(&ProcessRow, f64)| b.1.total_cmp(&a.1).then_with(|| a.0.pid.cmp(&b.0.pid));
        // One to spare, so the page can leave TMOP itself out.
        let limit = VISIBLE_PROCESSES + 1;
        if top.len() > limit {
            top.select_nth_unstable_by(limit, order);
            top.truncate(limit);
        }
        top.sort_unstable_by(order);
        let ranked = top.into_iter().map(|(r, value)| {
            let name = self.names.entry((r.pid, r.create_time)).or_insert_with(|| r.name.as_str().into());
            // A process can take another name (exec).
            if **name != *r.name {
                *name = r.name.as_str().into();
            }
            RankedProcess { pid: r.pid, create_time: r.create_time, name: name.clone(), value }
        });
        any.then(|| ranked.collect())
    }
}

/// The engines and the memory of one GPU over time.
#[derive(Clone, Debug)]
pub struct GpuParts {
    pub engines: BTreeMap<String, Series>,
    pub dedicated: Series,
    pub shared: Series,
}

/// What a temperature sensor measures; the page says it in its language.
#[derive(Clone, Debug)]
pub enum Measured {
    Cpu,
    /// The card's number, when there is more than one.
    Gpu(Option<usize>, GpuTempKind),
    /// Name and title of the drive, as in [`super::DiskDrive`].
    Drive(String, String),
    Zone(String),
}

/// One temperature sensor over time.
#[derive(Clone, Debug)]
pub struct SensorHistory {
    pub what: Measured,
    pub values: Series,
}

/// The part of [`super::History`] behind the linked charts. Every series lines up with the graphs by its newest value.
#[derive(Clone, Debug, Default)]
pub struct Linked {
    rankings: VecDeque<Option<Arc<ProcessRankings>>>,
    gpus: BTreeMap<String, GpuParts>,
    /// By what the sensor is, not by who reports it.
    pub sensors: BTreeMap<String, SensorHistory>,
}

impl Linked {
    /// The rankings of the sample `age` samples back from the newest.
    pub fn rankings_at(&self, age: usize) -> Option<&ProcessRankings> {
        self.rankings.get(self.rankings.len().checked_sub(age.checked_add(1)?)?)?.as_deref()
    }

    pub fn gpu(&self, id: &str) -> Option<&GpuParts> {
        self.gpus.get(id)
    }

    pub(super) fn push(&mut self, snap: &Snapshot, capacity: usize, rankings: Option<Arc<ProcessRankings>>) {
        while self.rankings.len() >= capacity.min(RANKED_SAMPLES) {
            self.rankings.pop_front();
        }
        self.rankings.push_back(rankings);
        for a in &snap.gpu.adapters {
            let parts = self.gpus.entry(a.id.clone()).or_insert_with(|| GpuParts { engines: BTreeMap::new(), dedicated: Series::new(capacity), shared: Series::new(capacity) });
            for (name, _) in &a.engines {
                parts.engines.entry(name.clone()).or_insert_with(|| Series::new(capacity));
            }
        }
        // What has no reading in this sample gets a gap (NaN), never a 0.
        for (id, parts) in &mut self.gpus {
            let a = snap.gpu.adapters.iter().find(|a| a.id == *id);
            let bytes = |b: Option<u64>| b.map_or(f32::NAN, |b| b as f32);
            parts.dedicated.push(bytes(a.and_then(|a| a.dedicated_used)));
            parts.shared.push(bytes(a.and_then(|a| a.shared_used)));
            for (name, s) in &mut parts.engines {
                s.push(a.and_then(|a| a.engines.iter().find(|e| e.0 == *name)).map_or(f32::NAN, |e| e.1));
            }
        }
        // An id that is gone with its last reading (a driver that restarted names its GPU anew) goes too.
        let empty = |s: &Series| s.values.iter().all(|v| !v.is_finite());
        self.gpus.retain(|id, p| snap.gpu.adapters.iter().any(|a| a.id == *id) || !(empty(&p.dedicated) && empty(&p.shared) && p.engines.values().all(empty)));
        let now = sensors(snap);
        for (id, what, _) in &now {
            self.sensors.entry(id.clone()).or_insert_with(|| SensorHistory { what: what.clone(), values: Series::new(capacity) }).what.clone_from(what);
        }
        for (id, s) in &mut self.sensors {
            s.values.push(now.iter().find(|n| n.0 == *id).map_or(f32::NAN, |n| n.2));
        }
        self.sensors.retain(|id, s| now.iter().any(|n| n.0 == *id) || !empty(&s.values));
    }

    pub(super) fn resize(&mut self, capacity: usize) {
        while self.rankings.len() > capacity.min(RANKED_SAMPLES) {
            self.rankings.pop_front();
        }
        for p in self.gpus.values_mut() {
            p.dedicated.resize(capacity);
            p.shared.resize(capacity);
            p.engines.values_mut().for_each(|s| s.resize(capacity));
        }
        self.sensors.values_mut().for_each(|s| s.values.resize(capacity));
    }
}

/// (its key, what it measures, °C) of every temperature in `snap`.
fn sensors(snap: &Snapshot) -> Vec<(String, Measured, f32)> {
    let mut out = Vec::new();
    if let Some((_, c)) = &snap.thermal.cpu {
        out.push(("0cpu".to_string(), Measured::Cpu, *c));
    }
    for (i, a) in snap.gpu.adapters.iter().enumerate() {
        for t in &a.temps {
            let card = (snap.gpu.adapters.len() > 1).then_some(i);
            out.push((format!("1gpu:{}:{}", a.id, t.kind.label()), Measured::Gpu(card, t.kind), t.c));
        }
    }
    for d in &snap.disk.drives {
        if let Some(t) = &d.temperature {
            out.push((format!("2disk:{}", d.id), Measured::Drive(d.name.clone(), d.title.clone()), t.c));
        }
    }
    for (name, c) in &snap.thermal.zones {
        out.push((format!("3zone:{name}"), Measured::Zone(name.clone()), *c));
    }
    out.retain(|s| s.2.is_finite());
    out
}

#[cfg(test)]
mod tests {
    use super::super::{GpuAdapter, GpuProcessUsage, GpuSample, History};
    use super::*;

    fn process(pid: u32, create_time: i64, name: &str, cpu: f32, memory: u64) -> ProcessRow {
        ProcessRow { pid, create_time, name: name.into(), cpu_pct: Some(cpu), private_working_set: Some(memory), ..Default::default() }
    }

    #[test]
    fn rankings_follow_their_samples_through_exits_gaps_and_a_resize() {
        let (mut h, mut r) = (History::new(3), RankingSampler::default());
        let iv = Some(Duration::from_secs(1));
        let mut sample = |t, rows: &[ProcessRow]| {
            let snap = Snapshot::default();
            let ranked = r.sample(&snap, rows, t, iv);
            h.push_sample(&snap, t, iv, ranked);
        };
        sample(0.0, &[process(10, 100, "worker", 1.0, 200), process(20, 200, "steady", 0.0, 1000)]);
        sample(1.0, &[process(10, 100, "worker", 29.0, 700), process(20, 200, "steady", 1.0, 1010)]);
        sample(2.0, &[process(10, 300, "replacement", 0.0, 300), process(20, 200, "steady", 1.0, 1010)]);
        sample(10.0, &[process(20, 200, "steady", 1.0, 1200)]);
        let spike = h.linked.rankings_at(2).unwrap();
        assert_eq!((&*spike.cpu.as_ref().unwrap()[0].name, &*spike.memory.as_ref().unwrap()[0].name), ("worker", "steady"));
        let growth = &spike.memory_growth.as_ref().unwrap()[0];
        assert_eq!((&*growth.name, growth.value), ("worker", 500.0));
        let next = &h.linked.rankings_at(1).unwrap().memory_growth.as_ref().unwrap()[0];
        assert_eq!((&*next.name, next.value), ("replacement", 300.0), "a reused PID is another process");
        assert!(h.linked.rankings_at(0).unwrap().memory_growth.is_none(), "nothing to compare with after a gap");
        assert!(h.linked.rankings_at(3).is_none(), "dropped with its sample");
        h.resize(2);
        assert!(h.linked.rankings_at(2).is_none());
        h.push(&Snapshot::default());
        assert!(h.linked.rankings_at(0).is_none(), "a sample without processes borrows none");
        assert_eq!(&*h.linked.rankings_at(1).unwrap().cpu.as_ref().unwrap()[0].name, "steady");
        assert!(h.linked.rankings_at(1).unwrap().read.is_none(), "rates nobody read are not 'nothing'");
    }

    #[test]
    fn engines_and_processes_stay_with_their_gpu() {
        let gpu = |id: &str, pct: f32| GpuAdapter { id: id.into(), utilization_pct: Some(pct), engines: vec![("3D".into(), pct)], dedicated_used: Some(1024), ..Default::default() };
        let used = |id: &str, pct| GpuProcessUsage { pid: 42, gpu_id: id.into(), utilization_pct: pct, ..Default::default() };
        let both = Snapshot { gpu: GpuSample { adapters: vec![gpu("a", 10.0), gpu("b", 40.0)], processes: vec![used("a", 10.0), used("b", 40.0)], ..Default::default() }, ..Default::default() };
        let one = Snapshot { gpu: GpuSample { adapters: vec![gpu("b", 2.0)], ..Default::default() }, ..Default::default() };
        let (mut h, mut r) = (History::new(4), RankingSampler::default());
        for (t, snap) in [(0.0, &both), (1.0, &one)] {
            let ranked = r.sample(snap, &[process(42, 1, "game", 1.0, 1)], t, Some(Duration::from_secs(1)));
            h.push_sample(snap, t, Some(Duration::from_secs(1)), ranked);
        }
        assert_eq!(h.linked.gpu("b").unwrap().engines["3D"].values, [40.0, 2.0]);
        let a = h.linked.gpu("a").unwrap();
        assert!(a.engines["3D"].values[0] == 10.0 && a.engines["3D"].last().is_nan(), "gone is a gap, not 0");
        let ranked = &h.linked.rankings_at(1).unwrap().gpu_adapters;
        assert_eq!(ranked.iter().map(|(id, g)| (id.as_str(), g.utilization.as_ref().unwrap()[0].value)).collect::<Vec<_>>(), [("a", 10.0), ("b", 40.0)]);
        assert!(ranked[0].1.dedicated.is_none(), "memory that was not read is not 0");
    }

    #[test]
    fn the_rankings_stay_bounded() {
        let mut l = Linked::default();
        for _ in 0..RANKED_SAMPLES + 5 {
            l.push(&Snapshot::default(), 20_000, None);
        }
        assert_eq!(l.rankings.len(), RANKED_SAMPLES);
    }
}
