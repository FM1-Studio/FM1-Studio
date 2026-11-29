# FM1 Studio v0.2.0 P1 — host-time attribution

This is measurement, not an optimization. Same upstream source and firmware timing as diagnostic a0a9921. No scheduling slice, JIT code generation, memory semantics or firmware is changed. The normal executable is built without the optional host-profile feature. A second executable adds native-only instrumentation, activated only in headless benchmarks when FM1_HOST_PROFILE_JSON is set.

## Workload

Identical fixed packages (386DX 2.0, Felucca 1.8.2), 240 MHz, 12 seconds emulated, scripted PLAY or notes from 3000 ms. Measure host wall time after the actual 4000 ms warmup checkpoint. Separate normal and instrumented runs, no route/PC profiling.

CPU0 time includes run_blocks and SoC services within it. CPU1 time includes its scheduling/probing and JIT calls; CPU1 lock-wait time is separately inclusive of run_cpu1 during a CPU0 lock wait. Residual is Machine::run minus these nonoverlapping intervals, including timer/accounting overhead and other scheduler work. It is not a precise CPU-cycle sampling profiler. Host wall time includes OS scheduling interruptions. Timing is perturbed by instrumentation; compare median speed to the uninstrumented binary and do not claim a CPU bottleneck if overhead is material. If necessary, follow up with a native sampled stack profiler or narrower attribution. Counts from the earlier route profile are not wall-time shares.

## Use

Extract ZIP to a new directory. Double-click Run-FM1-Performance.bat. It runs 3 normal rounds and 2 profile rounds, each with 3 cases (386DX idle, 386DX PLAY, Felucca notes). The firmware cache is shared, exact hashes are checked, and a single FM1-Performance-*.zip is generated, including partial logs if a test fails. No physical FM-1 or existing virtual flash is modified.

Both binaries must produce identical PCM on all repetitions, with no firmware audio starvation. The wrapper also checks previous diagnostic PCM hashes and records reference matches; any reference mismatch warrants investigation. Nonzero PCM is not proof of correct playback or low live latency. The CI runner is not a performance proxy for the user's machine.

Next gate: select dominant inclusive region from measured host times. Only then change a narrowly scoped hot path and compare repeated uninstrumented performance and exact PCM; retain the normal binary as a reference. Run a live audio/GUI soak test before declaring the performance fix successful.
