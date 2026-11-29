# R6D local verdict

Archive FM1-R6D-Burst-20261129-234656.zip SHA256 6432a1f80cc8bb423f388ba319ca582e7ec970ed1f7259170bedcd822ab1b4c2. CRC valid, 26 entries, all eight logs pairs empty, 8 x 120 identical guest windows excluding wallNs. Both builds da1b60764, successful CI run 46311099141. Ryzen 7 3700X, official 386DX v2.0, 240MHz, 20k budget, 30 guest seconds.

| Metric | R6B control | R6D |
| --- | ---: | ---: |
| R1 | 1.438141 | 1.419240 |
| R2 | 1.461881 | 1.428337 |
| R3 | 1.457351 | 1.427110 |
| R4 | 1.473350 | 1.427813 |
| Aggregate | 1.457570 | 1.425615 |
| Post-PLAY | 1.397964 | 1.366451 |
| 12 R5D pinned windows | 0.651600 | 0.635395 |
| P95 wall ms | 353.587 | 360.338 |
| P99 wall ms | 488.455 | 503.386 |
| Maximum wall ms | 552.842 | 573.206 |
| Below realtime windows, four rounds | 108 | 108 |

Aggregate -2.1923%; paired gains -1.3143%, -2.2946%, -2.0751%, -3.0907%. Pinned summed wall 18.4162043 vs 18.8858836 s (+2.55036%); all four rounds worse; 0/12 pinned windows improve across four-round means. Pins 13,12,76,92,2,112,48,96,16,44,80,52. All eight PCM hashes 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3, 1317376 frames, CPU0 6958277338 / CPU1 1102614308 retired instructions and zero firmware starvation. Reject L1 dispatch cache. Added branch/cache footprint/copy cost is a hypothesis, not separately measured. Return to R6B clean features on R6C source; preserve R6D branch for evidence.
