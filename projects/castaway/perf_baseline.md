# Performance baseline (Phase 3.1)

Code: commit `7007a1f` (before any Phase 3 optimization), non-PGO build (`native-build`,
`build_castaway.bat`). Machine: Ryzen 5 5600G, GTX 1660 SUPER (D3D12), 16 GB, game data on a
SATA HDD. Settings: resolution multiplier 4 (2560x2112 EFB), 1920x1080 borderless, frame
interpolation 120, audio muted, `CASTAWAY_NATIVE_HZ=240`, `CASTAWAY_GX_WORKER=1`.

## How it was measured

- `perf_run.ps1` runs `bench_load.ps1` (boot, load the save, ~95 s in the heavy island view) with
  `CASTAWAY_FRAMETIME_LOG=1` and samples RAM, VRAM, CPU and GPU engine use every 5 s.
- `frametimes.py` turns the per-frame log into average FPS, 1% / 0.1% low (FPS of the average of
  the slowest 1% / 0.1% frames), p99 and worst frame, and the save load time.
- `CASTAWAY_PROFILE=1` + `gameprof.py` for the hotspot list, `CASTAWAY_HITCH_TRACE=1` for the call
  stacks of frames over 50 ms.
- Run-to-run noise is about +-4% in average FPS for the same build, with the same scene sequence
  in every run, so comparisons use interleaved A/B runs (at least 3 per side) and, for changes
  under ~3%, the profiler share of the affected functions.

## Scenarios

| Scenario | Avg FPS | 1% low | p99 | Worst frame | Notes |
|---|---|---|---|---|---|
| Heavy island view (11 runs) | 124-136, median ~128 | 60-91 | 9.4-10.7 ms | 21-561 ms | frames > 50 ms in about half the runs |
| Main menu, 4x | 188-192 | 84-100 | 7.0-8.3 ms | 20-27 ms | GPU-bound (see below) |
| Main menu, 1x | 237 | 93 | 5.3 ms | 26 ms | at the 240 Hz cap |
| Save load ("Yes" to island) | 0.88-0.92 s | | | | warm OS file cache |
| Island change | not measured | | | | needs gameplay; part of the manual playtest |

Weather: every baseline run had rain level 0 (read from `WeatherManager`), so no rain/clear split
was needed. The scene itself is reproducible: the draw count follows the same 1953 / 2081 / 1953
sequence at the same times in every run.

## Memory (heavy view, steady state)

| | Resolution 4x | Resolution 1x |
|---|---|---|
| Private bytes | ~650 MB | ~495 MB |
| Dedicated VRAM | ~290 MB | ~140 MB |
| Shared GPU memory | ~157 MB | |

No growth over the ~95 s of a run; the 30-minute leak check is part of Phase 3.3.

## CPU or GPU?

- Island: 4x and 1x give the same FPS (130.8 / 129.9 vs 129.2 / 129.5) => **CPU-bound**.
- The game (guest) thread is 96.4% busy; the GX decode worker ~16%; presentation ~6%. The process
  uses ~1.8 cores.
- The busiest GPU engine is ~87% busy at 4x on the island and ~29% at 1x. At 4x the GPU is close
  to being the next limit on this card, and the 4x main menu is already GPU-bound.

Decision: attack the game thread first (translated code, GX HLE on the game thread, dispatch),
and keep the GPU cost in mind because faster CPU work will make 4x GPU-bound on mid-range cards.

## Game thread profile (heavy view, 8 windows of 10 s)

| Share | Category |
|---|---|
| 51.9% | translated game code |
| 24.1% | GX / Aurora HLE on the game thread |
| 10.1% | dispatch / memory glue |
| 4.8% | other runtime and HLE |
| 3.1% | OS / C runtime |
| 2.4% | waking other threads (`ZwAlertThreadByThreadId`) |
| 3.6% | waiting (frame limiter / retrace pacing) |

Top 20 functions:

| Share | Function |
|---|---|
| 6.09% | `GX__CallDisplayList_80172f64` (HLE) |
| 3.00% | `ntdll!ZwWaitForSingleObject` (pacing timer) |
| 2.62% | `ENgcRenderStateCache::Apply` (`func_802CB140`) |
| 2.39% | `__ieee754_sqrt` (`func_804105F0`, translated libm) |
| 2.37% | `ntdll!ZwAlertThreadByThreadId` (decode worker wake-ups) |
| 2.37% | `ENgcRenderer::UpdateLightingEquation` (`func_802BE2DC`) |
| 2.04% | `GXLoadPosMtxImm` (HLE) |
| 1.61% | `TryDispatchRawCpuTarget` |
| 1.61% | `aurora::gx::fifo::enqueue_display_list` |
| 1.46% | `GXSetArray` (HLE) |
| 1.44% | `GXLoadNrmMtxImm` (HLE) |
| 1.35% | `EAnimController::Layer` (`func_8028A4B4`) |
| 1.34% | `EAnimController::Animate` (`func_80289C5C`) |
| 1.34% | `PSMTXConcat` (`func_803D91B0`) |
| 1.27% | `EAnimController::ComputeUniformScaleMatrices` (`func_8028ADD0`) |
| 1.22% | `ENgcRenderer::ModelMatrixIndices` (`func_802C0A38`) |
| 1.09% | `HleFifoWrite` |
| 1.09% | `ENgcRenderer::TriStripPackedInt` (`func_802BFBA0`) |
| 0.99% | `ucrtbase.dll` (allocation and copies) |
| 0.91% | `InvokeDirectCpu<...>` |

## Stutters found while measuring

- **DVD reads stalled the whole game** (100-561 ms on the island, also during boot): the guest
  resource loader thread's `DVDReadPrio` did a blocking host read on the single host thread that
  runs every guest thread. Fixed in `d66df11` (host I/O thread + parking the reader).
- The first version of the frame log itself caused a 277 ms hitch (a blocked `fprintf` to disk on
  the game thread); it now writes from its own thread.
- Consistent, expected: ~65 ms when the main menu first appears and ~90 + 108 ms during the save
  loading screen.
