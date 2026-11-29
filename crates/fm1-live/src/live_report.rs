//! Opt-in live telemetry for a real FM-1 window and shared CPAL output.
use super::{AudioRing, Machine};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

#[derive(Default)]
pub(super) struct AudioCounters {
    pub rate: AtomicU64,
    pub channels: AtomicU64,
    pub callbacks: AtomicU64,
    pub output_frames: AtomicU64,
    pub nonzero_callbacks: AtomicU64,
    pub missing_source_frames: AtomicU64,
    pub errors: AtomicU64,
    pub gui_frames: AtomicU64,
    pub prefill_callbacks: AtomicU64,
}
impl AudioCounters {
    pub fn callback(&self, out: &[f32], channels: usize, missing: u64) {
        self.callbacks.fetch_add(1, Relaxed);
        self.output_frames.fetch_add((out.len() / channels.max(1)) as u64, Relaxed);
        if out.iter().any(|&v| v != 0.0) { self.nonzero_callbacks.fetch_add(1, Relaxed); }
        self.missing_source_frames.fetch_add(missing, Relaxed);
    }
}

/// Diagnostic modes only. The normal GUI/audio path is unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Window,
    AudioOnly,
    Uncapped,
}
impl Mode {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "window" => Some(Self::Window),
            "audio-only" => Some(Self::AudioOnly),
            "uncapped" => Some(Self::Uncapped),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self { Self::Window => "window", Self::AudioOnly => "audio-only", Self::Uncapped => "uncapped" }
    }
}

// Disjoint spans on the emulation thread. Wall time includes descheduling,
// lock waits and timer overhead. It is not the same as actual CPU time.
#[derive(Clone, Copy)]
pub(super) enum Phase { Pace = 0, Run, Sleep, Audio, Panel }
#[derive(Clone, Copy, Default)]
struct Bucket { ns: u64, calls: u64 }
#[derive(Default)]
pub(super) struct Timing { buckets: [Bucket; 5] }
impl Timing {
    pub fn record(&mut self, phase: Phase, since: Instant) {
        let b = &mut self.buckets[phase as usize];
        b.ns = b.ns.saturating_add(since.elapsed().as_nanos().min(u64::MAX as u128) as u64);
        b.calls = b.calls.saturating_add(1);
    }
}

// Windows per-thread CPU time (kernel + user), read only at report checkpoints.
// A missing API result is represented by an empty CSV cell, not a zero.
#[cfg(windows)]
fn thread_cpu_ns() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct FileTime { low: u32, high: u32 }
    impl FileTime {
        fn ticks(&self) -> u64 { (u64::from(self.high) << 32) | u64::from(self.low) }
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadTimes(thread: isize, creation: *mut FileTime, exit: *mut FileTime,
                          kernel: *mut FileTime, user: *mut FileTime) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) =
        (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY: the pseudo-handle is for this thread; all output pointers are
    // valid writable FILETIME layouts. There is no handle to close.
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut creation, &mut exit, &mut kernel, &mut user) };
    (ok != 0).then(|| kernel.ticks().saturating_add(user.ticks()).saturating_mul(100))
}
#[cfg(not(windows))]
fn thread_cpu_ns() -> Option<u64> { None }

// Only the two diagnostic reserve sizes plus the original behavior.
fn parse_reserve_ms(s: &str) -> Option<u32> {
    match s { "0" => Some(0), "600" => Some(600), "1500" => Some(1500), _ => None }
}

const HEADER: &str = "phase,wallMs,emulatedMs,queueMs,targetMs,hostUnderruns,firmwareStarvedHalves,generatedFrames,nonzeroBatches,droppedSourceFrames,outputCallbacks,outputFrames,nonzeroCallbacks,missingSourceFrames,audioErrors,guiFrames,deviceRate,deviceChannels,audioStarted,deviceOpened,audioLost,clockOffsetMs,mode,paceNs,paceCalls,runNs,runCalls,sleepNs,sleepCalls,audioNs,audioCalls,panelNs,panelCalls,threadCpuNs,cpu0Instructions,cpu1Instructions,reserveMs,prefillCallbacks,prefillReadyWallMs";

pub(super) struct Report {
    path: PathBuf,
    pub duration_ms: u64,
    pub mode: Mode,
    pub reserve_ms: u32,
    ready_wall_ms: Option<u64>,
    pub timing: Timing,
    thread_start_ns: Option<u64>,
    csv: String,
    generated_frames: u64,
    nonzero_batches: u64,
    pub dropped_frames: u64,
}
impl Report {
    pub fn from_env() -> Result<Option<Self>, String> {
        let Some(path) = std::env::var_os("FM1_LIVE_REPORT") else {
            if std::env::var_os("FM1_LIVE_MODE").is_some() || std::env::var_os("FM1_LIVE_RESERVE_MS").is_some() {
                return Err("FM1_LIVE_MODE and FM1_LIVE_RESERVE_MS require FM1_LIVE_REPORT".into());
            }
            return Ok(None);
        };
        let mode = match std::env::var("FM1_LIVE_MODE") {
            Ok(v) => Mode::parse(&v).ok_or("FM1_LIVE_MODE must be window, audio-only or uncapped")?,
            Err(std::env::VarError::NotPresent) => Mode::Window,
            Err(e) => return Err(e.to_string()),
        };
        let reserve_ms = match std::env::var("FM1_LIVE_RESERVE_MS") {
            Ok(v) => parse_reserve_ms(&v).ok_or("FM1_LIVE_RESERVE_MS must be 0, 600 or 1500")?,
            Err(std::env::VarError::NotPresent) => 0,
            Err(e) => return Err(e.to_string()),
        };
        if reserve_ms != 0 && mode == Mode::Uncapped {
            return Err("A playback reserve requires window or audio-only mode".into());
        }
        let duration_ms = match std::env::var("FM1_LIVE_MS") {
            Ok(v) => v.parse::<u64>().ok().filter(|n| (5000..=120000).contains(n)).ok_or("FM1_LIVE_MS must be 5000..120000")?,
            Err(_) => 60000,
        };
        Ok(Some(Self {
            path: PathBuf::from(path),
            duration_ms,
            mode,
            reserve_ms,
            ready_wall_ms: None,
            timing: Timing::default(),
            thread_start_ns: None,
            csv: format!("{HEADER}\n"),
            generated_frames: 0,
            nonzero_batches: 0,
            dropped_frames: 0,
        }))
    }
    pub fn start_thread_clock(&mut self) { self.thread_start_ns = thread_cpu_ns(); }
    pub fn ready(&mut self, start: Instant) {
        if self.ready_wall_ms.is_none() {
            self.ready_wall_ms = Some(start.elapsed().as_millis() as u64);
        }
    }
    pub fn produced(&mut self, pcm: &[i16]) {
        self.generated_frames += (pcm.len() / 2) as u64;
        if pcm.iter().any(|&v| v != 0) { self.nonzero_batches += 1; }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn sample(&mut self, m: &Machine, ring: &AudioRing, start: Instant, target_ms: f64,
                  audio_ok: bool, audio_lost: bool, offset_ms: f64, phase: &str) {
        let d = ring.diag.as_ref().expect("live telemetry counters");
        let queue_ms = ring.q.lock().unwrap().len() as f64 / 88.2;
        let mut row = vec![
            phase.to_owned(), start.elapsed().as_millis().to_string(), m.soc.periph.ms().to_string(),
            format!("{queue_ms:.3}"), format!("{target_ms:.3}"), ring.underruns.load(Relaxed).to_string(),
            m.soc.refill.starved.to_string(), self.generated_frames.to_string(), self.nonzero_batches.to_string(),
            self.dropped_frames.to_string(), d.callbacks.load(Relaxed).to_string(), d.output_frames.load(Relaxed).to_string(),
            d.nonzero_callbacks.load(Relaxed).to_string(), d.missing_source_frames.load(Relaxed).to_string(),
            d.errors.load(Relaxed).to_string(), d.gui_frames.load(Relaxed).to_string(), d.rate.load(Relaxed).to_string(),
            d.channels.load(Relaxed).to_string(), (ring.started.load(Relaxed) as u8).to_string(),
            (audio_ok as u8).to_string(), (audio_lost as u8).to_string(), format!("{offset_ms:.3}"),
        ];
        row.push(self.mode.name().to_owned());
        for b in &self.timing.buckets {
            row.push(b.ns.to_string());
            row.push(b.calls.to_string());
        }
        let thread_cpu = self.thread_start_ns.and_then(|start|
            thread_cpu_ns().map(|now| now.saturating_sub(start)));
        row.push(thread_cpu.map(|ns| ns.to_string()).unwrap_or_default());
        row.push(m.cpu.insn_count.to_string());
        row.push(m.cpu1.as_ref().map(|c| c.insn_count).unwrap_or(0).to_string());
        row.push(self.reserve_ms.to_string());
        row.push(d.prefill_callbacks.load(Relaxed).to_string());
        row.push(self.ready_wall_ms.map(|ms| ms.to_string()).unwrap_or_default());
        debug_assert_eq!(row.len(), HEADER.split(',').count());
        writeln!(&mut self.csv, "{}", row.join(",")).unwrap();
    }
    pub fn finish(self) -> std::io::Result<()> {
        std::fs::write(self.path, self.csv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_modes_are_explicit() {
        for mode in [Mode::Window, Mode::AudioOnly, Mode::Uncapped] {
            assert_eq!(Mode::parse(mode.name()), Some(mode));
        }
        assert_eq!(Mode::parse(""), None);
        assert_eq!(Mode::parse("off"), None);
        let mut timing = Timing::default();
        for p in [Phase::Pace, Phase::Run, Phase::Sleep, Phase::Audio, Phase::Panel] {
            timing.record(p, Instant::now());
        }
        assert!(timing.buckets.iter().all(|b| b.calls == 1));
    }

    #[test]
    fn reserve_thresholds_and_startup_gate() {
        for ms in [0, 600, 1500] {
            assert_eq!(parse_reserve_ms(&ms.to_string()), Some(ms));
            let ring = AudioRing::new(true, ms);
            let threshold = 2 * (44_100usize * ms as usize / 1000);
            assert_eq!(ring.cap_samples(), threshold + 22_050);
            assert_eq!(ring.waits_for_prefill(), ms != 0);
            assert!(!ring.started.load(Relaxed));
            if ms != 0 {
                assert!(!ring.publish_ready(threshold - 2));
                assert!(ring.waits_for_prefill());
            }
            assert!(ring.publish_ready(threshold.max(2)));
            assert!(!ring.waits_for_prefill());
            assert!(ring.started.load(Relaxed));
            // No second startup gate if the queue subsequently empties.
            ring.publish_ready(0);
            assert!(!ring.waits_for_prefill());
            assert!(ring.started.load(Relaxed));
        }
        for bad in ["", "-1", "80", "599", "1501", "10000000"] {
            assert_eq!(parse_reserve_ms(bad), None);
        }
    }

    #[test]
    fn counts_output_frames_and_missing_source_frames_separately() {
        let d = AudioCounters::default();
        d.callback(&[0., 0., 0., 0.], 2, 2);
        d.callback(&[0., 0.25, 0., -0.5, 0., 0.], 2, 0);
        assert_eq!(d.callbacks.load(Relaxed), 2);
        assert_eq!(d.output_frames.load(Relaxed), 5);
        assert_eq!(d.nonzero_callbacks.load(Relaxed), 1);
        assert_eq!(d.missing_source_frames.load(Relaxed), 2);
        assert_eq!(d.errors.load(Relaxed), 0);
    }
}
