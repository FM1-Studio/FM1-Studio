# R6E local verdict

Archive FM1-R6E-Burst-20261130-002100.zip SHA256 84f04f6281d8b4166127b229fa8b54ac28eb04f3feb9a470d00e5b2e194ca5d1. CRC valid, 26 entries, all eight logs pairs empty, 8 x 120 identical guest windows excluding wallNs. Both builds e70996231, successful CI run 46314803069. Ryzen 7 3700X, official 386DX v2.0, 240MHz, 20k budget, 30 guest seconds.

| Metric | R6B control | R6E |
| --- | ---: | ---: |
| R1 | 1.448447 | 1.442037 |
| R2 | 1.441238 | 1.437365 |
| R3 | 1.456682 | 1.460840 |
| R4 | 1.453011 | 1.464263 |
| Aggregate | 1.449822 | 1.451033 |
| Post-PLAY | 1.390941 | 1.392788 |
| 12 R5D pinned windows | 0.649269 | 0.650156 |
| P95 wall ms | 353.084 | 351.301 |
| P99 wall ms | 496.700 | 500.437 |
| Maximum wall ms | 551.996 | 563.781 |
| Below realtime windows, four rounds | 109 | 108 |

Aggregate +0.083585%; paired gains -0.442529%, -0.268695%, +0.285416%, +0.774375%. Pinned summed wall 18.4823146 vs 18.4571098 s (-0.136373%), 7/12 improve on four-round means. Pins 13,12,76,92,2,112,48,96,16,44,80,52. All eight PCM hashes 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3, 1317376 frames, CPU0 6958277338 / CPU1 1102614308 retired instructions and zero firmware starvation. No meaningful speed gain established; P99/max worsened. Do not retain preflight; R6B remains reference. Preserve R6E branch and return to R6C source with only the R6B performance features enabled.
