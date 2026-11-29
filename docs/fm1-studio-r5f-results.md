# R5F local verdict

Archive FM1-R5F-Burst-20261129-183023.zip SHA256 01dbd1a9088a8cfa36996db3de4d61b0f28a14409e7cb89d7e0765874f857d77. 14 entries, valid CRC, 4 runs x 120 windows, no stderr, identical guest checkpoints ignoring wallNs. Both binaries b146e038add26837840010174715b4233ef606b3; CI 46283024767 successful. Ryzen 7 3700X, 386DX v2.0, 240 MHz, 20k budget, 30 guest seconds.

| Metric | R5E control | R5F |
| --- | ---: | ---: |
| R1 | 1.417816 | 1.427334 |
| R2 | 1.441353 | 1.448328 |
| Aggregate | 1.429488 | 1.437754 |
| Post-PLAY | 1.370279 | 1.377656 |
| 12 R5D pinned windows | 0.645544 | 0.653444 |
| P95 wall ms | 355.981 | 353.548 |
| P99 wall ms | 495.196 | 480.100 |
| Maximum wall ms | 554.800 | 548.635 |
| Below realtime windows, two rounds | 56 | 54 |

Aggregate +0.5783%; pinned summed wall time 9.2944914 s vs 9.1821201 s (-1.2090%), 9/12 improved on two-round averages. Pinned indices 13,12,76,92,2,112,48,96,16,44,80,52. All runs 1317376 audio frames, CPU0 6958277338 and CPU1 1102614308 retired instructions, zero firmware starved halves, PCM SHA256 12fe3f86da94867fd304104d328f153169dac5b5bed447ec83d25b1c21df44b3. Small consistent direction but inadequate evidence for additional complexity or live improvement. Do not retain native-pair-ram in next candidate; branch R5G from R5E, preserve R5F research branch. No merge to master.
