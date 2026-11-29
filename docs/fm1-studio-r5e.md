# FM1 Studio R5E — Native x64 immediate pair shifts

See docs/fm1-studio-r5e-task.md for the R5D local verdict, frozen reference and benchmark plan. R5D's specialized helper flag is disabled in both builds. Same source, independently trained generic x64 PGO; only candidate enables native-pair-shifts.

## Implementation and limits

The x64 emitter directly generates 64-bit immediate Raw21_d0 shift instructions for all four forms and all eight register pairs. Counts are 1..64 (encoded 0 is 64); explicitly handle 64 to avoid x86 count masking. Signed saturating left shift detects overflow by reverse arithmetic shift and comparison to the unchanged original value. Carry is computed from the original bit and all other flag bits are preserved. No new host ISA or assembler encodings.

Important conservative design choice: keep one small bus-boundary helper for each supported shift. It performs the original sync, stop_io, next-tick/code-write checks and irq bookkeeping before the pure register operation. Bus state is unchanged by the shift; the original check_brk/check_pair still occurs after it. This eliminates the general h_op dispatch, Fast pointer, and jump-return check but NOT the sync helper call. The extent of any speed improvement is unknown; no claim that CPU1 sync or live audio is fixed. Register-count shifts, other raw routes, pair loads/stores and explicit helper-count profiling stay on their original path. No scheduler, audio, guest timing, firmware, or defaults changes.

The new differential test executes generated x64 blocks over all 2048 immediate encodings, 12 edge/deterministic-random inputs per encoding, with and without runner stop checks, varied flags, due/IRQ state, and a following op. It checks registers, flags, PC, retired count, stop_io, and that native sites did not retain an executor-op pointer. Also tests generic fallback for register count and explicit helper profiling. This is a comparison to the existing reference implementation, not a hardware oracle. The Windows CI additionally runs both feature configurations' core/live regressions and frozen PCM/checkpoint gates. CI status and local performance remain to be established.

## Test on Ryzen 3700X

Extract the successful portable R5E A/B artifact into a fresh folder. Run Run-FM1-R5E-Burst.bat. Two alternating rounds (baseline, candidate, candidate, baseline), intentionally silent, 30 guest seconds each, official 386DX v2.0 at 240 MHz with 20k budget, fixed 250 ms windows. Send the resulting FM1-R5E-Burst-*.zip, including any errors. No installation or local compiler is needed. Compare R5D pinned worst windows as in the task document. Real live listening remains a separate acceptance gate; do not merge to master.
