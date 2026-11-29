//! Fixed guest-time diagnostic windows, preserving the 20k live run budget.
use super::{Machine, Opts, script_keys};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Instant;

pub(super) fn run(o: &Opts, ms: u64, dir: PathBuf) -> Result<(), String> {
    if !(1000..=60000).contains(&ms) || o.mhz != 240 || o.fwsc.is_none()
        || o.flash.is_some() || o.usb || o.exclusive || o.listen || o.syx.is_some()
        || o.midi != "none" || o.flaky_core1.is_some() || o.cpu1_survives {
        return Err("burst report requires a 1..60s headless FM-1 FWSC benchmark at 240MHz, --midi none, no flash/USB/exclusive/listen/SYX/fault injection".into());
    }
    let detailed = match std::env::var("FM1_BENCH_BURST_DETAIL") {
        Ok(v) if v == "1" => true,
        Err(std::env::VarError::NotPresent) => false,
        _ => return Err("FM1_BENCH_BURST_DETAIL must be 1 or absent".into()),
    };
    #[cfg(not(feature = "detail-profile"))]
    if detailed { return Err("burst detail requires detail-profile build".into()); }
    let mut m = Machine::new(o).map_err(|e| super::load_error(o, &e))?;
    if m.soc.board != fm1_soc::Board::Fm1 || !script_keys(&mut m) || m.soc.periph.script.is_empty() {
        return Err("burst report requires FM-1 and a nonempty FM1_BENCH_KEYS script".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut csv = String::from("index,startMs,endMs,wallNs,runCalls,cycles,cpu0Instructions,cpu1Instructions,audioFrames,starvedHalves\n");
    let mut index = 0u32;
    while m.soc.periph.ms() < ms {
        let start = m.soc.periph.ms();
        let target = (((start / 250) + 1) * 250).min(ms);
        #[cfg(feature = "detail-profile")]
        if detailed {
            fm1_core::detail_profile::start_window();
            fm1_soc::machine::host_profile::start();
        }
        let t = Instant::now();
        let mut calls = 0u64;
        while m.soc.periph.ms() < target {
            m.run(20_000)?;
            calls += 1;
        }
        let elapsed = t.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        let end = m.soc.periph.ms();
        let c1 = m.cpu1.as_ref().map_or(0, |c| c.insn_count);
        writeln!(&mut csv, "{index},{start},{end},{elapsed},{calls},{},{},{c1},{},{}",
            m.soc.periph.cycles, m.cpu.insn_count, m.soc.periph.audio.len()/2, m.soc.refill.starved).unwrap();
        #[cfg(feature = "detail-profile")]
        if detailed {
            let host = fm1_soc::machine::host_profile::finish().ok_or("missing host profile")?;
            let detail = fm1_core::detail_profile::finish_json(start, end).ok_or("missing detail profile")?;
            std::fs::write(dir.join(format!("window-{index:04}.host.json")), host.json(start,end)).map_err(|e| e.to_string())?;
            std::fs::write(dir.join(format!("window-{index:04}.detail.json")), detail).map_err(|e| e.to_string())?;
        }
        index += 1;
    }
    std::fs::write(dir.join("windows.csv"), csv).map_err(|e| e.to_string())?;
    let pcm: Vec<u8> = m.soc.periph.audio.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(dir.join("audio.raw"), pcm).map_err(|e| e.to_string())?;
    Ok(())
}
