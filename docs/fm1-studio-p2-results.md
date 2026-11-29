# P2 x64 division experiment — user A/B results (2026-11-29)

Reference: c9265e71623d03604201ff9c26be0fb75d6aa6fc. Candidate: acdd79554f920583c9cc40c5f57b861907cc091a. Source: local user archive FM1-P2-AB-20261129-035130.zip, comparison.json, runs.csv, metadata.json and stdout/stderr logs; raw reports are not published.

Windows, AMD Ryzen 7 3700X (16 logical processors). Three alternating baseline/candidate rounds, 240 MHz, 12 s emulated, steady speed after 4 s warmup. Same exact 386DX v2.0 and Felucca v1.8.2 packages in all runs.

| Case | Baseline median | Candidate median | Ratio gain | Paired round gains |
|---|---:|---:|---:|---|
| 386DX idle | 1.883133x | 2.164786x | +14.96% | +14.98%, +18.78%, +11.67% |
| 386DX PLAY | 0.991583x | 1.024376x | +3.31% | +3.31%, +2.61%, +2.13% |
| Felucca notes | 2.433519x | 2.523328x | +3.69% | +3.71%, -0.78%, +7.53% |

All 18 runs returned ok, all matched frozen reference PCM hashes, identical frame counts and CPU1 instruction counts per workload, zero firmware starvation, no nonempty stderr. 386DX PLAY CPU1 count 450833864, 523264 audio frames, candidate steady speeds 1.024376x, 1.039068x, 0.985876x. The absolute speeds vary by session (P1 earlier median about 1.046x), so compare paired runs, not absolute values across sessions. This small, consistent playback gain is promising, not proof of statistical significance or live stability. The idle gain is considerably larger. Felucca is mixed across individual rounds.

Decision: retain P2 as the provisional experimental baseline for further work, not a production merge. Further firmware regression tests and a live audio/GUI soak test are required. No claim that host audio underruns are fixed; firmware starvation is distinct. The 2x PLAY target remains far away.

Next investigation: the P1 inclusive wall-time report attributed 45.46% to CPU1 on PLAY; the prior route report showed 25.6 million JIT entries (14.6 instructions per entry) and about 5.24 million sreg_mov_craw slow-path counts. Before altering stop/probe boundaries or scheduler timing, inspect actual hot instruction sites, helper costs and safe dispatch fast paths. Keep CPU interleaving and audio reference unchanged. Prefer an isolated experiment with CI screening and measured A/B gates.
