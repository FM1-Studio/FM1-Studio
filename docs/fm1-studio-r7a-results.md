# R7A local verdict

Archive FM1-R7A-Burst-20261130-010921.zip SHA256 cea8983b6b694b30eaa54db36d0d0b365fbe6042ed60b160563f78649cca2675. Valid CRC, 26 entries, all eight stdout/stderr pairs empty, 8 x 120 identical guest windows excluding wallNs. Both builds 49ba0cee9, successful CI run 46318698201. Ryzen 7 3700X, official 386DX v2.0, 240MHz, 20k budget, 30 guest seconds.

| Metric | R6B control | R7A |
| --- | ---: | ---: |
| R1 | 1.455368 | 1.442000 |
| R2 | 1.447129 | 1.420547 |
| R3 | 1.458457 | 1.441038 |
| R4 | 1.457290 | 1.440541 |
| Aggregate | 1.454547 | 1.435975 |
| Post-PLAY | 1.395395 | 1.376967 |
| 12 R5D pinned windows | 0.650687 | 0.637204 |
| P95 wall ms | 353.509 | 361.521 |
| P99 wall ms | 488.254 | 506.291 |
| Maximum wall ms | 558.201 | 569.592 |
| Below realtime windows, four rounds | 108 | 108 |

Aggregate -1.27684%; pinned summed wall time 18.4420599 vs 18.8322722 s (+2.11588%), 0/12 pinned windows improve across four-round means; all four aggregate rounds regress. Pins 13,12,76,92,2,112,48,96,16,44,80,52. All eight PCM hashes 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3, 1317376 frames, CPU0 6958277338 / CPU1 1102614308 retired instructions and zero firmware starvation. Reject native Windows ABI: overhead from shuffles, extra GPR preservation or different generated layout is plausible but not separately attributed. Preserve R7A branch; return to clean R6B feature set on R6C source. Pinned average still requires ~53.7% higher throughput merely to reach 1x.
