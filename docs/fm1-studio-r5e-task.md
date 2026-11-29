# FM1 Studio R5E — Native x64 immediate pair shifts

## Task for Codex

Implement, test, commit and push R5E on the existing branch `research/performance-r5e-native-pair-ops` in FM1-Studio/FM1-Studio. This branch was deliberately forked from R5D commit `eecaf6b7136837c62231775b19e080c694e512a7` to reuse the fixed-window harness, matched PGO tooling and shared semantics/tests. R5D's optional specialized-helper experiment is NOT accepted as a performance improvement. Keep it disabled in BOTH R5E variants; the control is the generic PGO path. Do not merge to master, modify other research branches, or change ordinary user defaults.

## Evidence and verdict

Local archive FM1-R5D-Burst-20261129-171218.zip SHA256 `0f2a3541ab8025b64f8c868e09f7a48a67bcfe24b7cf748897a6d636a144127d`; CRC verified, 4 runs x 120 windows, all guest checkpoints identical (all CSV fields except wallNs), identical PCM hashes and zero starved halves. Ryzen 7 3700X, official 386DX v2.0, 240 MHz, 20k budget, 30 guest seconds, 250 ms target windows, keys 3000:PLAY,3120:PLAY^.

| Metric | Baseline | R5D specialized helpers |
| --- | ---: | ---: |
| R1 realtime | 1.418534 | 1.408010 |
| R2 realtime | 1.414932 | 1.430908 |
| Aggregate (60 guest s / summed wall s) | 1.416731 | 1.419367 |
| Post-PLAY | 1.357418 | 1.361752 |
| Pinned 12-window aggregate rate | 0.634795 | 0.639985 |
| Below 1x windows, two rounds | 55 | 54 |

Aggregate gain 0.186%; no demonstrated useful speedup. Correlation between mean window wall time and CPU1 retired instruction DELTAS (not cumulative CSV counts): baseline 0.9943, candidate 0.9933. At PLAY, consecutive 250 ms windows require roughly 1 s wall time combined. Zero firmware starvation does not prove a live audio device queue never underruns. User reports audible microstutters; do not claim a fix from a headless result.

R5C profiling evidence is documented in docs/fm1-studio-r5d.md: Raw21_d0, StPair and LdPair account for about 83% of sampled CPU1 general h_op calls in the selected heavy windows, not 83% of total CPU1 time. Detail profiling is non-PGO, sampled, inclusive and potentially layout-distorting. R5D specialization still executes helper calls; eliminating the shift helper boundary safely is the next experiment.

## Scope: direct native pair shifts only

- Inspect the existing interpreter/reference semantics and x64 JIT emitter, including the R5D changes in crates/fm1-core/src/jit.rs and lib.rs and existing native emission patterns.
- Implement direct x64 emission for supported immediate Raw21_d0 pair-shift encodings, avoiding the general h_op call on supported paths. Determine supported operations from actual decode and reference semantics, not an assumed instruction format. Keep unsupported/unsafe cases on the generic path. If native semantics or side effects cannot be proven, document the blocker rather than approximating.
- Add a separate opt-in feature (e.g. native-pair-shifts) propagated through fm1-core/fm1-live. Both builds use the same source, same generic x64 target, same compiler/toolchain/settings and independently trained matched PGO; only this feature differs. Keep special-pair-helpers off for both. Do not activate native code on other host architectures.
- Preserve exact guest register pairing, aliases, zero/sign extension, flag effects, shift count edge cases, saturation/overflow as applicable, cycle accounting, PC progression, interrupt checks, stop_io, MMIO/code invalidation and synchronization semantics. Respect the x64 ABI and existing emitter register/stack conventions. Explicitly audit any helper-boundary side effects removed. Do not use unsafe direct RAM shortcuts or combine load/store optimization in this experiment.
- No changes to guest clock, scheduler, run budget, firmware, audio buffering, device latency, pacing or accuracy. No new required host ISA or x86-64-v3. No new unrelated optimizations. No native pair load/store optimization until measured separately.

## Correctness and performance gates

1. Add differential tests comparing ACTUALLY EXECUTED native JIT code with interpreter/generic fallback across all supported immediate encodings, source/destination aliases and register pairs, all shift counts and edge bit patterns, flags/side effects, plus unsupported-encoding fallbacks. Include randomized reproducible cases, and tests for block exit/IRQ/boundary semantics where relevant. Report coverage and limitations. A test of only a shared Rust helper is insufficient.
2. Run existing core and live tests on Windows x64, feature off and on, including relevant detail tests. Preserve frozen 100k-budget correctness gate and separate 20k-budget golden PCM gate. CI must fail on any nonzero test/runner exit, mismatched PCM, guest checkpoint, frame/count or starvation discrepancy.
3. R5C/R5D fixed benchmark: official 386DX v2.0 SHA256 `2ba90c24c0586c7519bc524113a9727e43fec60dd3314ddc245179833871e059`, 240 MHz, 20k budget, 30,000 guest ms, PLAY at 3000 ms/release 3120 ms, 250 ms windows, two alternating A/B rounds (B,C,C,B). Headless with no device, fresh VM each run. Expected PCM SHA256 `12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3`, audio frames 1317376, CPU0 retired 6958277338, CPU1 retired 1102614308, starved halves 0. Match all 120 guest checkpoint rows ignoring wallNs. Keep official firmware hash gate and version/executable hashes. Use existing R5D harness and R5A PGO and frozen gates as templates; no changes to timed work.
4. Compare aggregate throughput, post-PLAY throughput, actual guest duration/wall rate per window, P95/P99/max wall cost, below-realtime counts, both rounds individually, and the same pre-pinned worst-window set. For the R5D local baseline the twelve slowest averaged windows are zero-based indices 13,12,76,92,2,112,48,96,16,44,80,52 (start guest ms 3250,3000,19000,23000,500,28000,12000,24000,4000,11000,20000,13000). Pin these rather than reselecting after seeing R5E. If the original R5C pinned set is available, also report it separately with provenance; do not label R5D pins as R5C. Analyze cumulative instruction counts via deltas. Initial milestone: >=10% reduction in summed processing wall time of pinned windows, with exactness and no material aggregate regression. Report noise, both rounds, actual results and uncertainty. Local physical live A/B is a subsequent acceptance gate even if headless speed improves.

## Deliverables

- Native x64 pair-shift implementation, tests, and docs/fm1-studio-r5e.md explaining supported encodings, semantics, limitations and all test/gate results.
- .github/workflows/fm1-studio-r5e.yml triggered by relevant pushes on the R5E branch, with a manual dispatch option, portable Windows x64 matched generic PGO baseline/candidate, and independently trained profiles. Adapt tools/Build-FM1-R5D-PGO.ps1 to R5E; validate Windows PowerShell 5.1 compatibility.
- tools/Build-FM1-R5E-PGO.ps1, tools/Run-FM1-R5E-Burst.ps1, tools/Run-FM1-R5E-Burst.bat. Portable artifact contains both executables and instructions/scripts; on local user PC the BAT automatically runs two alternating pairs and writes FM1-R5E-Burst-*.zip containing metadata, summaries, windows and logs, including errors. No compiler/install required.
- Upload diagnostic logs even on CI failure, but upload the portable A/B artifact only after exactness gates pass. Do not claim CI runner speed is the user's Ryzen speed. No merge to master.

Push the completed branch, confirm actual GitHub Actions status and return the commit, run URL, and direct downloadable portable A/B artifact URL if and only if a successful artifact exists. If CI has not finished, report its real status/run link and do not claim an artifact exists. In case of failure, inspect logs and fix the root cause without weakening gates. If safe native emission is not feasible, report exactly why and stop rather than substituting a cosmetic helper optimization.
