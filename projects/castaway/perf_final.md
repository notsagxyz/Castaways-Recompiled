# Performance: before and after Phase 3

Machine and settings as in [perf_baseline.md](perf_baseline.md) (Ryzen 5 5600G, GTX 1660 SUPER,
4x internal resolution, game data on an HDD). The game window ran on the second monitor
(`CASTAWAY_WINDOW_DISPLAY=1`, same 1080p resolution) and booted itself with
`CASTAWAY_BENCH_AUTOLOAD=1`, so no run touched the mouse or keyboard.

## Final comparison (heavy island view, 5 interleaved rounds)

| Build | Rounds (avg fps) | Mean | vs baseline | 1% low | p99 | Worst frame |
|---|---|---|---|---|---|---|
| Baseline (`7007a1f`, pre-optimization) | 115.5 122.6 116.6 124.4 121.3 | 120.1 | | 60.1 | 13.41 ms | 57.9 ms |
| Final, no PGO | 139.3 136.9 124.0 136.3 130.2 | 133.3 | +11.0% | 64.3 | 12.20 ms | 91.5 ms |
| **Final + new PGO profile** | 156.6 139.9 148.9 141.2 137.5 | **144.8** | **+20.6%** | **77.6** | **10.28 ms** | 57.4 ms |

The baseline build is `7007a1f` plus only the two benchmark helpers (autoload and window display),
branch `perf-baseline`. All three builds were made from the same tree with the same flags; the
PGO profile was trained on the final code with `pgo_train.ps1`.

Save load ("Yes" to the island): 0.88-0.91 s for all three (warm file cache).

## What changed, with its measured effect

| Change | Commit | Effect |
|---|---|---|
| DVD reads on a host I/O thread; the reading guest thread sleeps like on the Wii | `Read DVD data on a host I/O thread...` | Disk stalls of 96-561 ms (cold cache, HDD) gone; load time unchanged |
| Guest matrices copied into the GX FIFO as they are | `Copy guest matrices...` | +2.8% (3 vs 3) |
| Vertex layout hash split (descriptors vs formats) | `Rehash only the vertex descriptors...` | +2.5% (3 vs 3); GXCallDisplayList 6.5% -> 3.8% of the game thread |
| GXSetArray in one FIFO write | `Append GXSetArray's two packets...` | +3.1% (3 vs 3); 1.95% -> 0.73% |
| Display-list buffers reused, copies outside the queue lock | `Reuse display-list buffers...` | profile: enqueue cost down; FPS within noise alone |
| Raw FIFO XF packets appended instead of borrowed | `Append raw FIFO XF packets...` | fixes a use-after-reuse race with async decode; FPS within noise |
| Native sqrt for MSL's libm (bit-exact, verified) | `Native sqrt for the game's MSL libm` | __ieee754_sqrt (~2%) leaves the profile |
| PGO profile retrained on the final code (and the training no longer double-counts) | `Add unattended measurement batches...` | +8.6% over the same code without PGO |

The three small GX-side changes were each measured on their own; the others, too close to the
±4% run-to-run noise to show alone, were confirmed through the profiler share of the functions
they touch and then measured together in the final comparison.

## Tried and reverted

- Decode-worker batching (wake the worker only when it is parked, pop every batch at once): the
  wake-up syscalls dropped from 2.4% to 1.7% of the game thread, FPS unchanged. A spinning worker
  would help more but burns a core, which hurts laptops and phones. Patch kept in
  `perf_runs/patches/decode-worker-batch.patch`.
- Not attempted after review: skipping the vertex-state republish in GXBegin (code marked as a
  known divergence that needs an in-game A/B), a faster indirect-dispatch path (small gain, needs
  a full rebuild and changes crash diagnostics), translator ABI narrowing (measured slower before).

## Stutters

- Fixed: the guest resource loader's synchronous DVD reads, which froze every guest thread (see
  above), and a 277 ms hitch caused by the first version of the frame log writing on the game
  thread.
- Expected: ~65 ms when the main menu first appears and ~90 + 108 ms on the loading screen.
- Open: frames of 56-90 ms when rain starts, and in the 30-minute session 27 frames over 50 ms
  (worst 272 ms; part of that run overlapped a build). Next step: a long run with
  `CASTAWAY_HITCH_TRACE=1` to name each one.

## Memory (30-minute session, final + PGO)

| Time | Private bytes | Dedicated VRAM |
|---|---|---|
| 5 min | 662 MB | 299 MB |
| 11 min | 689 MB | 299 MB |
| 16 min | 735 MB | 303 MB |
| 21 min | 782 MB | 303 MB |
| 31 min | 788 MB | 303 MB |

VRAM is flat. RAM grows during the first ~20 minutes and then levels off (782 -> 788 MB over the
last 10), which looks like caches filling to their limits rather than a leak; a longer session is
needed to rule a slow leak out.

## Quality work (Phase 3.4)

- Reproducible executable: no link timestamp, no absolute paths; relinking gives identical bytes,
  and retranslating plus rebuilding the final code gave the same hash.
- clang-tidy over the 71 runtime sources (`tidy_runtime.py`): two real issues fixed, the rest
  false positives or intentional.
- AddressSanitizer is not usable on Windows with the runtime's fixed guest-memory mapping; a
  UBSan trap build (`MKW_UBSAN`, `ubsan_trap.py`) found two undefined-behavior cases in Aurora
  (misaligned typed pointers in the FIFO reader, out-of-range float-to-int casts), both fixed. The
  full benchmark now runs under UBSan without a trap.
