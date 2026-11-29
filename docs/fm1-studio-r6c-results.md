# R6C local profile verdict

Archive FM1-R6C-Profile-20261129-230730.zip SHA256 fed56e37b6071a57ee49506f7d2b3e787c5b597c816211d3bac158957c7a5ce6. CRC valid, 501 entries, 720 checkpoint rows across six 30s runs; 480 detail/host JSON reports across two active profiles. All stderr/stdout empty, metadata and BUILD.json agree on candidate/detail executable hash. Commit 3073131669211f9cd9b3c217ea57d0b797f24d50, successful CI 46292459162. Same Ryzen 7 3700X, 386DX v2.0, 240MHz, 20k budget, fixed 250ms windows. All checkpoint fields except wallNs identical; all six golden PCM hashes 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3, 1317376 frames, CPU0 6958277338 and CPU1 1102614308 retired, zero firmware starvation.

| Metric | Normal R6B PGO | Diagnostic OFF | Diagnostic ON |
| --- | ---: | ---: | ---: |
| R1 | 1.459485 | 1.339278 | 1.101085 |
| R2 | 1.461207 | 1.348390 | 1.089418 |
| Aggregate | 1.460346 | 1.343819 | 1.095221 |
| Post-PLAY | 1.399627 | 1.288072 | 1.046906 |
| 12 R5D pinned | 0.656432 | 0.583609 | 0.472378 |
| P95 wall ms | 347.078 | 388.537 | 483.992 |
| P99 wall ms | 483.511 | 564.271 | 673.082 |
| Max wall ms | 545.468 | 603.604 | 767.928 |
| Below realtime windows, two rounds | 54 | 60 | 69 |

Inactive diagnostic wall cost +8.671%; active vs inactive +22.698%; active vs clean +33.338%. Inclusive sampled timings are perturbed and not exclusive partitions; use counts and concentration as strong evidence, timings directionally. Per active run CPU1: 918831407 native JIT returned guest instructions (83.3321% of total), 64591410 JIT calls, 7417469 zero-instruction returns (11.4837%), 14.2253 returned instructions per call, 109300458 block lookups, 66865328 run_fast calls, 12611327 stepOne calls. Both rounds' region call and sample counts agree. Pinned 12 windows per run: CPU1 instructions 399535707, JIT returned 329373321 (82.439%), 21729500 JIT calls, 2719843 zero returns (12.517%), 38914231 block lookups. Pins across both rounds: machine 12.6967455s, CPU1 8.9070317s (70.152%), CPU0 3.6796831s, residual 0.1100307s. CPU1 sampled blockLookup extrapolation 2.8089s (~31.5% of instrumented CPU1 inclusive total; not clean exclusive share); jitRun 4.3694s, jitCode 3.8810s, opHelper 1.2974s, nativeShiftBoundary 0.7480s. No addition of nested estimates. Pinned CPU1 runner calls 32115972 probeStretch, 13210482 busy, zero probeBlock/lockWait across two rounds; sampled time estimates 5.8502s and 3.1611s. XIP entry PC samples in R1 pins: 83367 of 84142 = 99.079%; sampled jitRun duration at XIP entry PCs 8524400 of 8563600 ns = 99.542%. This identifies entry addresses, not every chained instruction. Top 128 entry PCs account for 93.878% of R1 pinned JIT entry samples. R6D targets repeated dispatch overhead, not a proven cause of every zero return. Do not equate 33% profiling overhead with possible clean speedup.

Pins: 13,12,76,92,2,112,48,96,16,44,80,52. Keep normal R6B as optimized reference, no diagnostic instrumentation in speed A/B.
