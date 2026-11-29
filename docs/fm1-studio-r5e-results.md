# R5E local verdict

Archive FM1-R5E-Burst-20261129-175251.zip SHA256 1532956e41adaeb9d88ea51e785ab6c80591c911cd5b8debadf17b327871d21d. 14 entries, valid CRC, 4 runs x 120 windows, empty stderr, all guest checkpoints and PCM identical. Commit c5841fe250c8e5423f50afc9067f0e85991d86d3; successful CI run 46278999108. Ryzen 7 3700X, 386DX v2.0, 240 MHz, 20k budget, 30 guest seconds.

| Metric | Baseline | R5E |
| --- | ---: | ---: |
| R1 realtime | 1.421148 | 1.443323 |
| R2 realtime | 1.404693 | 1.438047 |
| Aggregate | 1.412872 | 1.440680 |
| Post-PLAY | 1.352901 | 1.380588 |
| 12 R5D pinned windows | 0.626742 | 0.655446 |
| P95 window wall ms | 364.703 | 348.677 |
| P99 window wall ms | 507.564 | 481.839 |
| Maximum window wall ms | 571.997 | 549.843 |
| Below realtime windows, two rounds | 56 | 54 |

Aggregate +1.968%; reduction in summed pinned wall time from 9.5733134 s to 9.1540664 s = 4.3793%. Each of the 12 pinned windows improved on the two-round mean. Improvement consistent across both rounds, but small, short test and below the 10% pinned-time target. P95/P99 pooled across both rounds. Window rate uses actual guest duration. All runs 1317376 audio frames, CPU0 6958277338 and CPU1 1102614308 retired instructions, zero firmware starved halves, frozen PCM 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3. No evidence yet of live audio improvement. Retain R5E in both R5F arms; not merged to master.
