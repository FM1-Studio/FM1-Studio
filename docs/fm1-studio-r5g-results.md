# R5G local verdict

Archive FM1-R5G-Burst-20261129-185130.zip SHA256 f54a8e6cb721c84980ba3f8408d5dd86cf2f93d028dd02ddf37afd20827f459d; 14 entries, valid CRC; 4 runs x 120 windows, empty stderr and stdout, identical all guest checkpoint fields except wallNs. Both builds e6b5e1964fa2956b74dde42cdc35e1179289ad57, successful CI run 46284850739. Ryzen 7 3700X, 386DX v2.0, 240 MHz, 20k budget, 30 guest seconds.

| Metric | R5E control | R5G |
| --- | ---: | ---: |
| R1 | 1.424091 | 1.446533 |
| R2 | 1.452497 | 1.433832 |
| Aggregate | 1.438154 | 1.440154 |
| Post-PLAY | 1.378453 | 1.382183 |
| 12 R5D pinned windows | 0.651717 | 0.652504 |
| P95 wall ms | 353.875 | 353.165 |
| P99 wall ms | 483.206 | 491.416 |
| Max wall ms | 543.287 | 553.583 |
| Below realtime windows, two rounds | 55 | 54 |

Aggregate +0.1391%; pinned summed wall time 9.2064528 vs 9.1953487 s (-0.1206%), 7/12 improved on two-round means. R1 +1.5759%, R2 -1.2850%. Pinned indices 13,12,76,92,2,112,48,96,16,44,80,52. CPU1 instruction deltas vs mean window wall time correlation .99425/.99339. All runs 1317376 frames, CPU0 6958277338 and CPU1 1102614308 retired instructions, zero firmware starved halves, PCM SHA256 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3. No useful speed gain proven; P99/max worsened. Retain R5E, not R5F or R5G, as common R6A source. This test is intentionally headless, not a physical live-audio test.
