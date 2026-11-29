# FM1 Studio — Windows diagnostic baseline

Base: upstream master at 3e94cf0170479ca49b8d6a2228c84d41cfb4cf0f; workspace 0.5.1. No changes to emulation, timings or firmware.

## Reproduce

Use the original Windows fm1-live.exe (recorded by SHA-256 and --version) and run from PowerShell:

    powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools/fm1-studio-diagnostic.ps1 -Emulator C:\path\to\fm1-live.exe

Use -FirmwareDir to reuse exact named firmware files, -Rounds 3 for repeatability, -KeepAudio to retain raw stereo signed 16-bit little-endian PCM (nominal 44.1 kHz). The script downloads the two catalog packages if absent and checks the upstream catalog's 64-bit SHA-256 prefixes; full SHA-256 is recorded. No physical FM-1 or existing virtual flash is modified.

## Test matrix

12 seconds of emulated time, PLAY pressed at 3000 ms and released at 3120 ms. Fresh boot each run. 386DX idle and PLAY at 100 and 240 MHz; Felucca 1.8.2 at 240 MHz with scripted notes. Separate 386DX 240 MHz JIT profile; its timing is not comparable to unprofiled runs. Steady-speed measurement starts at 4000 ms, not necessarily steady-state playback.

Outputs: metadata.json, summary.csv/json, per-case stdout/stderr logs and benchmark JSON, a final panel PPM in the profiled case. Audio sample count, nonzero count, peak and SHA-256 are reported. Nonzero audio is not proof of correct playback: boot sounds and idle noise can count. Inspect the panel and listen to retained audio if needed; verify the demo was triggered. Headless throughput is not a live audio latency test. Profile data measures execution routes and counters, not a sampled wall-time CPU profile.

## User observations

- Joakim native/browser: 386DX 2.0 stalls on PLAY at all tested clocks.
- Original 386DX source-based browser simulator: smooth audio and graphics on same PC.
- DHRV Firefox 240 MHz: minimum 0.15x, peak load 658%, 5/5 seconds with drops.
- DHRV Edge 240 MHz: minimum 0.18x, peak load 555%, 6/6 seconds with drops.
- DHRV Edge 100 MHz: later ~2.7x but no audible 386DX output; Felucca audible. Idle/PLAY phase not established; hidden tab drops confound comparison.
- User browser reports 16 logical processors and 32 GB RAM. Browser reports do not establish native CPU utilisation.

## Next gate

Confirm the actual demo input and native output, then compare identical workloads across baseline and candidate. Inspect CPU0/CPU1 JIT profile and slow routes, then measure wall-time hot spots with an appropriate host profiler. Separate real-time audio transport from emulated audio generation. No change to JIT or scheduling without evidence. Retest Felucca; add stock V15 and LoFi sampler once exact packages and workloads are pinned. Later validate 10 minutes live, with no audible dropouts or UI freezing, at intended hardware timing. Do not equate faster headless execution with correct audio.

## Source references

- [Upstream PLAN.md](https://github.com/joakimeriksson/fm1-emu/blob/3e94cf0170479ca49b8d6a2228c84d41cfb4cf0f/PLAN.md): core 1 carry arithmetic, previous optimisations, profiling overhead and accuracy checks.
- [386DX host implementation](https://github.com/seajaysec/386-DX-FM1-KaraokeBot/blob/HEAD/host/emu.c): compiled source, not a general binary emulator.
- [Alternative QEMU emulator](https://github.com/simonjohansson/fm1-emulator), [browser emulator](https://github.com/shcherbakov7/m-wave-fm1-browser-emulator), [DHRV](https://fm1.dhrv.pw/): further comparative review pending.

This is a research harness, not a performance fix. The PowerShell harness needs execution on Windows before it is considered validated. No third-party GPL code incorporated.
