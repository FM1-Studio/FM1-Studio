//! Optional native benchmark instrumentation. Inclusive wall time; never feeds
//! host time back into the emulated SoC. One active benchmark per host thread.
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::time::Instant;

#[derive(Clone, Copy)]
pub(crate) enum Region { Machine, Cpu0, Cpu1, Cpu1Wait }
#[derive(Clone, Copy, Default)]
struct Bucket { ns: u64, calls: u64 }
impl Bucket {
    const ZERO: Self = Self { ns: 0, calls: 0 };
    fn record(&mut self, ns: u64) {
        self.ns = self.ns.saturating_add(ns);
        self.calls = self.calls.saturating_add(1);
    }
}
// R6C: separate CPU1 run_fast calls by phase. Call/retired/zero counts
// are exact within this diagnostic; timings are independently sampled
// inclusive wall time and include nested core instrumentation.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum Cpu1Phase { ProbeStretch, ProbeBlock, Busy, LockWait }
const PHASES: [&str; 4] = ["probeStretch", "probeBlock", "busy", "lockWait"];
const RUNNER_RATE: u64 = 256;
#[derive(Clone, Copy, Default)]
struct RunnerBucket {
    calls: u64, retired: u64, zero: u64, samples: u64,
    ns: u64, sample_retired: u64, rng: u64,
}
impl RunnerBucket {
    const ZERO: Self = Self {
        calls: 0, retired: 0, zero: 0, samples: 0, ns: 0, sample_retired: 0, rng: 0,
    };
    fn choose(&mut self, phase: usize) -> bool {
        self.calls += 1;
        if self.rng == 0 {
            self.rng = (0x2545_f491_4f6c_dd1d ^ ((phase as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15))) | 1;
        }
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x & (RUNNER_RATE - 1) == 0
    }
    fn record(&mut self, retired: u32, elapsed: Option<u64>) {
        self.retired = self.retired.saturating_add(retired as u64);
        self.zero += u64::from(retired == 0);
        if let Some(ns) = elapsed {
            self.samples += 1;
            self.ns = self.ns.saturating_add(ns);
            self.sample_retired = self.sample_retired.saturating_add(retired as u64);
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct HostProfile {
    machine: Bucket, cpu0: Bucket, cpu1: Bucket, cpu1_wait: Bucket,
    runner: [RunnerBucket; 4],
}
impl HostProfile {
    const ZERO: Self = Self {
        machine: Bucket::ZERO, cpu0: Bucket::ZERO,
        cpu1: Bucket::ZERO, cpu1_wait: Bucket::ZERO,
        runner: [RunnerBucket::ZERO; 4],
    };
    fn record(&mut self, region: Region, ns: u64) {
        let bucket = match region {
            Region::Machine => &mut self.machine,
            Region::Cpu0 => &mut self.cpu0,
            Region::Cpu1 => &mut self.cpu1,
            Region::Cpu1Wait => &mut self.cpu1_wait,
        };
        bucket.record(ns);
    }
    /// CPU0 includes its SoC ticks; CPU1 includes probes and JIT work.
    /// CPU1 lock-wait calls are separate. Scheduler is the residual including
    /// instrumentation overhead. These are inclusive WALL times, not CPU samples.
    pub fn json(&self, start_ms: u64, end_ms: u64) -> String {
        let accounted = self.cpu0.ns.saturating_add(self.cpu1.ns).saturating_add(self.cpu1_wait.ns);
        let mut s = format!(concat!(
            "{{\"schema\":2,\"startMs\":{},\"endMs\":{},",
            "\"machineNs\":{},\"cpu0Ns\":{},\"cpu1Ns\":{},\"cpu1WaitNs\":{},\"schedulerNs\":{},",
            "\"machineCalls\":{},\"cpu0Calls\":{},\"cpu1Calls\":{},\"cpu1WaitCalls\":{},",
            "\"cpu1RunnerSampleRate\":{},\"cpu1Runner\":["
        ), start_ms, end_ms, self.machine.ns, self.cpu0.ns, self.cpu1.ns, self.cpu1_wait.ns,
        self.machine.ns.saturating_sub(accounted), self.machine.calls, self.cpu0.calls,
        self.cpu1.calls, self.cpu1_wait.calls, RUNNER_RATE);
        for (i, b) in self.runner.iter().enumerate() {
            if i != 0 { s.push(','); }
            write!(s, "{{\"phase\":\"{}\",\"calls\":{},\"retired\":{},\"zeroReturns\":{},\"samples\":{},\"sampleNs\":{},\"sampleRetired\":{}}}",
                PHASES[i], b.calls, b.retired, b.zero, b.samples, b.ns, b.sample_retired).unwrap();
        }
        s.push_str("]}\n");
        s
    }
}
thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static PROFILE: RefCell<HostProfile> = const { RefCell::new(HostProfile::ZERO) };
}
pub fn start() {
    PROFILE.with(|p| *p.borrow_mut() = HostProfile::ZERO);
    ACTIVE.with(|a| a.set(true));
}
pub fn finish() -> Option<HostProfile> {
    if !ACTIVE.with(|a| a.replace(false)) { return None; }
    Some(PROFILE.with(|p| *p.borrow()))
}
#[inline]
pub(crate) fn measure<T>(region: Region, f: impl FnOnce() -> T) -> T {
    if !ACTIVE.with(Cell::get) { return f(); }
    let start = Instant::now();
    let result = f();
    let ns = start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
    // Do not hold a RefCell borrow during f: Machine measures nested regions.
    PROFILE.with(|p| p.borrow_mut().record(region, ns));
    result
}
/// Instrument run_fast, not the runner's fallback step or its surrounding
/// polling comparisons. No clock readings when inactive or unselected.
#[inline]
pub(crate) fn measure_cpu1_run<E>(phase: Cpu1Phase, f: impl FnOnce() -> Result<(u32, bool), E>) -> Result<(u32, bool), E> {
    if !ACTIVE.with(Cell::get) { return f(); }
    let i = phase as usize;
    let selected = PROFILE.with(|p| p.borrow_mut().runner[i].choose(i));
    let start = selected.then(Instant::now);
    let result = f();
    let elapsed = start.map(|t| t.elapsed().as_nanos().min(u64::MAX as u128) as u64);
    let retired = result.as_ref().map_or(0, |&(k, _)| k);
    PROFILE.with(|p| p.borrow_mut().runner[i].record(retired, elapsed));
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu1_runner_phases_count_and_sample_without_affecting_result() {
        assert_eq!(measure_cpu1_run(Cpu1Phase::Busy, || Ok::<_, ()>((7, true))), Ok((7, true)));
        start();
        for _ in 0..65536 {
            assert_eq!(measure_cpu1_run(Cpu1Phase::ProbeStretch, || Ok::<_, ()>((13, false))), Ok((13, false)));
        }
        assert_eq!(measure_cpu1_run(Cpu1Phase::ProbeBlock, || Ok::<_, ()>((0, true))), Ok((0, true)));
        assert_eq!(measure_cpu1_run(Cpu1Phase::LockWait, || Ok::<_, ()>((9, false))), Ok((9, false)));
        let p = finish().unwrap();
        assert_eq!(p.runner[0].calls, 65536);
        assert_eq!(p.runner[0].retired, 65536 * 13);
        assert!((120..400).contains(&p.runner[0].samples));
        assert_eq!(p.runner[0].sample_retired, p.runner[0].samples * 13);
        assert_eq!(p.runner[1].zero, 1);
        assert_eq!(p.runner[2].calls, 0);
        assert_eq!(p.runner[3].retired, 9);
        let j = p.json(0, 250);
        assert!(j.contains("\"cpu1RunnerSampleRate\":256"));
        assert!(j.contains("\"phase\":\"probeStretch\",\"calls\":65536"));
        start();
        assert!(finish().unwrap().runner.iter().all(|b| b.calls == 0));
    }

    #[test]
    fn host_profile_counts_nested_regions_and_resets() {
        assert!(finish().is_none());
        assert_eq!(measure(Region::Cpu0, || 7), 7);
        start();
        let value = measure(Region::Machine, || {
            measure(Region::Cpu0, || 2) + measure(Region::Cpu1, || 3)
                + measure(Region::Cpu1Wait, || 4)
        });
        assert_eq!(value, 9);
        let p = finish().unwrap();
        assert_eq!((p.machine.calls, p.cpu0.calls, p.cpu1.calls, p.cpu1_wait.calls), (1, 1, 1, 1));
        assert!(p.machine.ns >= p.cpu0.ns + p.cpu1.ns + p.cpu1_wait.ns);
        assert!(finish().is_none());
        start();
        assert_eq!(finish().unwrap().machine.calls, 0);
    }
}
