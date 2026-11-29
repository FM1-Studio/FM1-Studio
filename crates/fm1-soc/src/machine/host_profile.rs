//! Optional native benchmark instrumentation. Inclusive wall time; never feeds
//! host time back into the emulated SoC. One active benchmark per host thread.
use std::cell::{Cell, RefCell};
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
#[derive(Clone, Copy, Default)]
pub struct HostProfile {
    machine: Bucket, cpu0: Bucket, cpu1: Bucket, cpu1_wait: Bucket,
}
impl HostProfile {
    const ZERO: Self = Self {
        machine: Bucket::ZERO, cpu0: Bucket::ZERO,
        cpu1: Bucket::ZERO, cpu1_wait: Bucket::ZERO,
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
        format!(concat!(
            "{{\"schema\":1,\"startMs\":{},\"endMs\":{},",
            "\"machineNs\":{},\"cpu0Ns\":{},\"cpu1Ns\":{},\"cpu1WaitNs\":{},\"schedulerNs\":{},",
            "\"machineCalls\":{},\"cpu0Calls\":{},\"cpu1Calls\":{},\"cpu1WaitCalls\":{}}}\n"
        ), start_ms, end_ms, self.machine.ns, self.cpu0.ns, self.cpu1.ns, self.cpu1_wait.ns,
        self.machine.ns.saturating_sub(accounted), self.machine.calls, self.cpu0.calls,
        self.cpu1.calls, self.cpu1_wait.calls)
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
#[cfg(test)]
mod tests {
    use super::*;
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
