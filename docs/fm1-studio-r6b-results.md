# R6B local verdict

FM1-R6B-Burst-20261129-194304.zip SHA256 988fdd31b8b622ff79095ee0093b81630dbb0a921d47125627a009c3627d5bf6. 26 entries, CRC valid, 8 runs x 120 windows, all logs empty, all guest checkpoint fields except wallNs identical. Both executables identify e7940276e (2026-11-29); successful CI run 46289583319. Ryzen 7 3700X, official 386DX v2.0, 240MHz, 20k run budget, 30 guest s.

| Metric | R6A control | R6B |
| --- | ---: | ---: |
| R1 | 1.401699 | 1.424617 |
| R2 | 1.410645 | 1.414845 |
| R3 | 1.421248 | 1.433066 |
| R4 | 1.402556 | 1.434765 |
| Aggregate | 1.408993 | 1.426780 |
| Post-PLAY | 1.352155 | 1.368353 |
| 12 R5D pinned windows | 0.632249 | 0.638645 |
| P95 wall ms | 364.013 | 361.529 |
| P99 wall ms | 506.824 | 493.637 |
| Maximum wall ms | 567.256 | 554.990 |
| Below realtime windows, 4 rounds | 112 | 109 |

Paired gain +1.6350%, +0.2977%, +0.8316%, +2.2965%; aggregate +1.26234%. Pinned summed wall 18.9798613 vs 18.7897684 s (-1.00155%), all four rounds improve (reductions 1.5332%,0.0724%,0.4966%,1.8948%); 8/12 individual pinned windows improve across four-round means. Pinned indices 13,12,76,92,2,112,48,96,16,44,80,52. All runs 1317376 frames, CPU0 6958277338 / CPU1 1102614308 retired instructions, zero firmware starved halves, PCM SHA256 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3. Consistent small gain, not enough to repair live performance. Retain R6B as provisional optimized reference. New detailed profiling before another optimization, not a master merge. Pinned mean needs ~56.6% more throughput merely for aggregate 1x; worst individual windows need still more.
