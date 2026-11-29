# R6A local verdict

Archive FM1-R6A-Burst-20261129-191930.zip SHA256 04c70dd1fe21176188a9a9d922c7422bd732398c7c943ee86e8467ad9b78033d. Valid CRC, 14 entries, 480 windows, all guest fields identical except wallNs. Empty stdout/stderr. Commit bd5049c0e777bdb455e0f5dd6c66b0370f5fde63, CI 46287419324 successful. Ryzen 7 3700X, official 386DX v2.0, 240 MHz, 20k budget, 30 guest seconds, 250 ms windows.

| Metric | R5E control | R6A |
| --- | ---: | ---: |
| R1 | 1.415161 | 1.433550 |
| R2 | 1.364388 | 1.432632 |
| Aggregate | 1.389311 | 1.433091 |
| Post-PLAY | 1.331626 | 1.373421 |
| 12 R5D pinned windows | 0.618578 | 0.648717 |
| P95 wall ms | 369.286 | 352.577 |
| P99 wall ms | 506.237 | 488.000 |
| Maximum wall ms | 699.378 | 557.278 |
| Below realtime windows, two rounds | 57 | 55 |

Aggregate +3.1512%; pinned summed wall time 9.6996702 vs 9.2490317 s (-4.6459%). 12/12 pinned windows improve on two-round averages. R1 +1.2994%, R2 +5.0018%; pinned cost reduction R1 1.5062%, R2 7.5772%. The slower second control creates considerable uncertainty about magnitude; candidate absolute throughput resembles earlier R5E results. No claim of 20% robust worst-case gain or live improvement. Pinned indices 13,12,76,92,2,112,48,96,16,44,80,52. All runs 1317376 audio frames, CPU0 6958277338 and CPU1 1102614308 retired instructions, zero firmware starved halves, PCM SHA256 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3. Retain R6A as provisional experimental base; no master merge.
