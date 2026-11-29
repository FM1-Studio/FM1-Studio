//! Optional scoped wall-time sampling and static x64 emission statistics.
//! Not a hardware sampling profiler; nested regions are inclusive, not additive.
//! No timings, counters or results feed back into guest execution.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Region {
    RunFast, BlockLookup, StepOne, JitRun, JitCode,
    ReadHelper, WriteHelper, OpHelper, QuietHelper, PairHelper, RamGuard, NativeShiftBoundary,
}
const REGIONS: usize = 12;
const NAMES: [&str; REGIONS] = [
    "runFast", "blockLookup", "stepOne", "jitRun", "jitCode",
    "readHelper", "writeHelper", "opHelper", "quietHelper", "pairHelper", "ramGuard", "nativeShiftBoundary",
];
const RATE: u64 = 256;

#[derive(Clone, Copy, Default)]
struct Bucket {
    calls: u64,
    samples: u64,
    ns: u64,
    rng: u64,
}
impl Bucket {
    fn choose(&mut self, seed: u64) -> bool {
        self.calls += 1;
        if self.rng == 0 { self.rng = seed | 1; }
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        x & (RATE - 1) == 0
    }
    fn add(&mut self, ns: u64) {
        self.samples += 1;
        self.ns = self.ns.saturating_add(ns);
    }
}

#[derive(Default)]
pub(crate) struct Traffic {
    pub loads: [u32; 16],
    pub stores: [u32; 16],
    pub immediate_stores: u32,
    pub probe_loads: u32,
    pub helper_sites: u32,
}
struct Emission {
    pc: u32,
    stops: bool,
    probe_copy: bool,
    guest_insns: u32,
    bytes: usize,
    traffic: Traffic,
}
#[derive(Default)]
struct Profile {
    active: bool,
    collect_emission: bool,
    helper_samples: BTreeMap<(u32, String, u32), Bucket>,
    buckets: [[Bucket; REGIONS]; 2],
    entry_pcs: BTreeMap<(u32, u32), Bucket>,
    jit_retired: [u64; 2],
    jit_zero_returns: [u64; 2],
    emitted: Vec<Emission>,
    clock_median_ns: u64,
}

thread_local! {
    static PROFILE: RefCell<Option<Profile>> = const { RefCell::new(None) };
}

/// Before warm-up: collect static emission metadata, but not sampled durations.
pub fn prepare() {
    let mut baseline: Vec<_> = (0..1024).map(|_| {
        let t = Instant::now();
        t.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }).collect();
    baseline.sort_unstable();
    PROFILE.with(|p| *p.borrow_mut() = Some(Profile {
        collect_emission: true,
        clock_median_ns: baseline[baseline.len() / 2],
        ..Profile::default()
    }));
}
/// Begin the timed interval, retaining the already emitted prefix metadata.
pub fn start() {
    PROFILE.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.active = true;
            p.buckets = [[Bucket::default(); REGIONS]; 2];
            p.entry_pcs.clear();
            p.helper_samples.clear();
            p.jit_retired = [0; 2];
            p.jit_zero_returns = [0; 2];
        }
    });
}
/// Reset timing and counters for one guest window without retaining static emission metadata.
pub fn start_window() {
    PROFILE.with(|p| *p.borrow_mut() = Some(Profile { active: true, ..Profile::default() }));
}
/// Exact generated-code return counts, including chained blocks. These
/// count guest instructions, not host instructions or exclusive time.
/// Do not enable Cpu::profile: that would select different JIT emission.
#[inline]
pub(crate) fn record_jit_return(core: u32, retired: u32) {
    PROFILE.with(|p| {
        let mut p = p.borrow_mut();
        if let Some(p) = p.as_mut().filter(|p| p.active) {
            let i = (core as usize).min(1);
            p.jit_retired[i] = p.jit_retired[i].saturating_add(retired as u64);
            p.jit_zero_returns[i] += u64::from(retired == 0);
        }
    });
}
pub(crate) struct Span {
    start: Instant,
    core: u32,
    region: Region,
    pc: u32,
    helper: Option<crate::Fast>,
}
#[inline]
pub(crate) fn span(core: u32, region: Region, pc: u32) -> Option<Span> {
    let core_index = (core as usize).min(1);
    let r = region as usize;
    let selected = PROFILE.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return false };
        if !p.active { return false; }
        p.buckets[core_index][r].choose(
            0x2545_f491_4f6c_dd1d ^ ((core_index * REGIONS + r + 1) as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        )
    });
    selected.then(|| Span { start: Instant::now(), core: core_index as u32, region, pc, helper: None })
}
/// next_pc is the compiler-supplied fall-through address, not the sampled current PC.
pub(crate) fn helper_span(core: u32, region: Region, next_pc: u32, op: &crate::Fast) -> Option<Span> {
    let mut s = span(core, region, next_pc)?;
    s.helper = Some(*op);
    Some(s)
}
fn helper_kind(op: crate::Fast) -> String {
    match op {
        crate::Fast::Raw { route: 21, raw } => format!("Raw21_{:02x}", raw & 0xff),
        crate::Fast::Raw { route, .. } => format!("Raw{route}"),
        crate::Fast::Div { k, .. } => format!("Div{k}"),
        crate::Fast::Un { k, .. } => format!("Un{k}"),
        _ => format!("{op:?}").split([' ', '{']).next().unwrap().to_owned(),
    }
}
impl Drop for Span {
    fn drop(&mut self) {
        let ns = self.start.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        PROFILE.with(|p| {
            if let Some(p) = p.borrow_mut().as_mut() {
                p.buckets[self.core as usize][self.region as usize].add(ns);
                if self.region == Region::JitRun {
                    p.entry_pcs.entry((self.core, self.pc)).or_default().add(ns);
                }
                if let Some(op) = self.helper {
                    p.helper_samples.entry((self.core, helper_kind(op), self.pc)).or_default().add(ns);
                }
            }
        });
    }
}
/// Counts code *sites*, not executed memory operations. Probe copies, alternate
/// exits and helpers may be emitted but not executed. Includes attempted code
/// generation even if the JIT code cache later refuses to install a prefix.
pub(crate) fn emission(pc: u32, stops: bool, probe_copy: bool, guest_insns: u32, bytes: usize, traffic: Traffic) {
    PROFILE.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            if p.collect_emission { p.emitted.push(Emission { pc, stops, probe_copy, guest_insns, bytes, traffic }); }
        }
    });
}
pub fn finish_json(start_ms: u64, end_ms: u64) -> Option<String> {
    let p = PROFILE.with(|p| p.borrow_mut().take())?;
    if !p.active { return None; }
    let mut s = format!(
        "{{\"schema\":2,\"sampleRate\":{},\"startMs\":{},\"endMs\":{},\"clockMedianNs\":{},\"jitRetired\":{:?},\"jitZeroReturns\":{:?},\"regions\":[",
        RATE, start_ms, end_ms, p.clock_median_ns, p.jit_retired, p.jit_zero_returns
    );
    let mut comma = "";
    for (core, bs) in p.buckets.iter().enumerate() {
        for (r, b) in bs.iter().enumerate() {
            write!(s, "{}{{\"core\":{},\"region\":\"{}\",\"calls\":{},\"samples\":{},\"sampleNs\":{}}}",
                comma, core, NAMES[r], b.calls, b.samples, b.ns).unwrap();
            comma = ",";
        }
    }
    s.push_str("],\"jitEntryPcs\":[");
    let mut entries: Vec<_> = p.entry_pcs.into_iter().collect();
    entries.sort_by_key(|(_, b)| std::cmp::Reverse(b.ns));
    comma = "";
    for ((core, pc), b) in entries {
        write!(s, "{}{{\"core\":{},\"pc\":{},\"samples\":{},\"sampleNs\":{}}}",
            comma, core, pc, b.samples, b.ns).unwrap();
        comma = ",";
    }
    s.push_str("],\"helperSamples\":[");
    comma = "";
    for ((core, kind, next_pc), b) in p.helper_samples {
        write!(s, "{}{{\"core\":{},\"kind\":{:?},\"nextPc\":{},\"samples\":{},\"sampleNs\":{}}}",
            comma, core, kind, next_pc, b.samples, b.ns).unwrap();
        comma = ",";
    }
    s.push_str("],\"emittedPrefixes\":[");
    comma = "";
    for e in p.emitted {
        let t = e.traffic;
        write!(s, "{}{{\"pc\":{},\"stopChecks\":{},\"probeCopy\":{},\"guestInsns\":{},\"codeBytes\":{},\"loadsByReg\":{:?},\"storesByReg\":{:?},\"immediateStores\":{},\"probeLoads\":{},\"helperSites\":{}}}",
            comma, e.pc, e.stops, e.probe_copy, e.guest_insns, e.bytes,
            t.loads, t.stores, t.immediate_stores, t.probe_loads, t.helper_sites).unwrap();
        comma = ",";
    }
    s.push_str("]}\n");
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_retired_counts_are_window_local() {
        record_jit_return(1, 100);
        start_window();
        record_jit_return(0, 7);
        record_jit_return(1, 13);
        record_jit_return(1, 0);
        record_jit_return(1, 17);
        let s = finish_json(0, 250).unwrap();
        assert!(s.contains("\"jitRetired\":[7, 30]"));
        assert!(s.contains("\"jitZeroReturns\":[0, 1]"));
        start_window();
        assert!(finish_json(250, 500).unwrap().contains("\"jitRetired\":[0, 0]"));
    }

    #[test]
    fn burst_window_samples_helper_types_and_resets() {
        start_window();
        emission(2, false, false, 1, 42, Traffic::default());
        let op = crate::Fast::Raw { route: 21, raw: 0xe1f8 };
        for _ in 0..65536 {
            let _span = helper_span(1, Region::OpHelper, 0x02000004, &op);
        }
        PROFILE.with(|p| {
            let p = p.borrow();
            let p = p.as_ref().unwrap();
            assert!(p.emitted.is_empty());
            let bucket = p.helper_samples.get(&(1, "Raw21_f8".to_owned(), 0x02000004)).unwrap();
            assert_eq!(bucket.samples, p.buckets[1][Region::OpHelper as usize].samples);
            assert!((120..400).contains(&bucket.samples));
        });
        assert!(finish_json(1000, 1250).unwrap().contains("\"kind\":\"Raw21_f8\""));
        start_window();
        assert!(finish_json(1250, 1500).unwrap().contains("\"helperSamples\":[]"));
    }

    #[test]
    fn scoped_profile_counts_calls_and_retains_warmup_emission() {
        assert!(finish_json(0, 0).is_none());
        prepare();
        assert!(span(0, Region::JitRun, 2).is_none());
        emission(2, false, false, 1, 42, Traffic::default());
        start();
        for _ in 0..65536 {
            let _a = span(0, Region::JitRun, 2);
            let _b = span(1, Region::BlockLookup, 4);
        }
        PROFILE.with(|p| {
            let p = p.borrow();
            let p = p.as_ref().unwrap();
            for (core, region) in [(0, Region::JitRun), (1, Region::BlockLookup)] {
                let b = p.buckets[core][region as usize];
                assert_eq!(b.calls, 65536);
                assert!((120..400).contains(&b.samples), "{}", b.samples);
            }
            assert_eq!(p.emitted.len(), 1);
            assert!(p.entry_pcs.contains_key(&(0, 2)));
        });
        let json = finish_json(4000, 12000).unwrap();
        assert!(json.contains("\"codeBytes\":42"));
        assert!(finish_json(0, 0).is_none());
    }
}
