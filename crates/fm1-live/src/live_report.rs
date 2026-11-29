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
}
impl AudioCounters {
    pub fn callback(&self, out: &[f32], channels: usize, missing: u64) {
        self.callbacks.fetch_add(1, Relaxed);
        self.output_frames.fetch_add((out.len() / channels.max(1)) as u64, Relaxed);
        if out.iter().any(|&v| v != 0.0) { self.nonzero_callbacks.fetch_add(1, Relaxed); }
        self.missing_source_frames.fetch_add(missing, Relaxed);
    }
}

const HEADER: &str = "phase,wallMs,emulatedMs,queueMs,targetMs,hostUnderruns,firmwareStarvedHalves,generatedFrames,nonzeroBatches,droppedSourceFrames,outputCallbacks,outputFrames,nonzeroCallbacks,missingSourceFrames,audioErrors,guiFrames,deviceRate,deviceChannels,audioStarted,deviceOpened,audioLost,clockOffsetMs";

pub(super) struct Report {
    path: PathBuf,
    pub duration_ms: u64,
    csv: String,
    generated_frames: u64,
    nonzero_batches: u64,
    pub dropped_frames: u64,
}
impl Report {
    pub fn from_env() -> Result<Option<Self>, String> {
        let Some(path) = std::env::var_os("FM1_LIVE_REPORT") else { return Ok(None) };
        let duration_ms = match std::env::var("FM1_LIVE_MS") {
            Ok(v) => v.parse::<u64>().ok().filter(|n| (5000..=120000).contains(n)).ok_or("FM1_LIVE_MS must be 5000..120000")?,
            Err(_) => 60000,
        };
        Ok(Some(Self {
            path: PathBuf::from(path),
            duration_ms,
            csv: format!("{HEADER}\n"),
            generated_frames: 0,
            nonzero_batches: 0,
            dropped_frames: 0,
        }))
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
        let row = [
            phase.to_owned(), start.elapsed().as_millis().to_string(), m.soc.periph.ms().to_string(),
            format!("{queue_ms:.3}"), format!("{target_ms:.3}"), ring.underruns.load(Relaxed).to_string(),
            m.soc.refill.starved.to_string(), self.generated_frames.to_string(), self.nonzero_batches.to_string(),
            self.dropped_frames.to_string(), d.callbacks.load(Relaxed).to_string(), d.output_frames.load(Relaxed).to_string(),
            d.nonzero_callbacks.load(Relaxed).to_string(), d.missing_source_frames.load(Relaxed).to_string(),
            d.errors.load(Relaxed).to_string(), d.gui_frames.load(Relaxed).to_string(), d.rate.load(Relaxed).to_string(),
            d.channels.load(Relaxed).to_string(), (ring.started.load(Relaxed) as u8).to_string(),
            (audio_ok as u8).to_string(), (audio_lost as u8).to_string(), format!("{offset_ms:.3}"),
        ];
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
