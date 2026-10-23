# Castaways Recompiled: port notes

Working notes for *The Sims 2: Castaway* (Wii PAL, `R42P69`) on PC: how the pieces fit, how to
build and test, what was learned and the known traps. Last updated 2026-10-23.

## 1. What this is

- A **native** port: the game's PowerPC code is translated to C++ by a static recompiler and
  compiled with Clang (LLVM-MinGW). Nothing is emulated or interpreted at runtime.
- The Wii SDK (OS, GX, DVD, VI, AX, NAND, ...) is replaced by native high-level implementations
  (HLE) in `runtime/`.
- Rendering (GX) is done by **Aurora**, a GX reimplementation on WebGPU (Dawn), using Direct3D 12
  or Vulkan on Windows.
- The long-term target includes **phones**, so performance matters and every graphics cost must be
  switchable.
- The project is a fork of [WiiCompiled](https://github.com/patchzyy/wiicompiled) (a Mario Kart
  Wii port). Mario Kart Wii, Retro Rewind, Riivolution, online play and the other MKWii-only code
  have been removed; internal `MKW_` / `mkw_` prefixes still remain in build and macro names.

### Layout

| What | Where |
|---|---|
| Port tree (git, branch `castaway-port`) | repository root |
| Reference decompilation (`config/R42P69/symbols.txt` is the address oracle; `build/R42P69/asm/*.s` has per-function disassembly; `src/revolution/**` the SDK sources) | <https://github.com/HaydnTrigg/Castaway> (checked out next to this tree on the dev machine) |
| Aurora (local fork) | `aurora-main/` |
| Runtime / HLE | `runtime/src`, `runtime/include` |
| Translator (.NET) | `translator/` |
| Project scripts | `projects/castaway/` |
| Translator output (generated from the game, never committed) | `build/castaway/`, linked from `generated/` |
| User config | `%LOCALAPPDATA%\CastawaysRecompiled\Config.toml` |
| Cache, logs, NAND (saves) | `%LOCALAPPDATA%\CastawaysRecompiled\{Cache,Logs,NAND}` |

The game's identity (game code `R42P`, maker `69`, title ID `00010000-52343250`) is defined once
in `runtime/include/runtime_product.h`. Saves live in `NAND\title\00010000\52343250\data`.
Data from older builds (`%LOCALAPPDATA%\WiiCompiled`, and saves under MKWii's title ID
`00010004-524d4350`) is copied over automatically on first run.

## 2. Building and running

- `configure_castaway.bat` + `build_castaway.bat`: normal build in `native-build\`.
- `configure_castaway_pgo_gen.bat` + `build_castaway_pgo_gen.bat`: instrumented PGO build in
  `native-build-pgo\`. Playing it writes `pgo\*.profraw` (one per module, `%m`), dumped every
  20 s because the exe's atexit does not run.
- Merge with `llvm-profdata merge` into `pgo\castaway.profdata`.
- `configure_castaway_pgo_use.bat` + `build_castaway_pgo_use.bat`: PGO-optimized build in
  `native-build-pgo-use\`. The fastest one. Regenerate the profile after large code changes.
- `projects/castaway/retranslate.sh`: re-runs the translator (`translate-recursive`,
  `generate-data-init`, `emit-build-shards`). Needed when hook *addresses* change and whenever HLE
  code changes which guest globals it reads or writes: the translator scans `runtime/src` and
  emits different code for translated functions that touch globals an HLE function writes.
  - Runs with `DOTNET_ROLL_FORWARD=Major`; the input DOL is `RECOMP_CASTAWAY_DOL`.
  - Keep the ABI narrowing flags at 0: they were measured ~10% **slower**.
  - The output is deterministic: two runs on the same inputs produce byte-identical files.
- Kill `CastawaysRecompiled.exe` before linking, or the exe stays locked.
- Translated shards include `abi_bridge.h`, `memory.h`, `ppc_runtime.h`, `recomp_mod_loader.h`
  and what they include; touching those headers (or project-wide compile definitions) recompiles
  all translated code (~5 minutes).
- Git: `generated/`, `build/`, `native-build*/`, `pgo/`, `toolchain/` and `Dependencies/` are
  ignored. Nothing derived from the game (translated C++, data blobs, PGO profiles, pipeline
  caches, screenshots) is ever committed.

### Helper scripts (`projects/castaway`)

- `play_session.ps1 [-NativeHz N] [-BuildDir dir]`: interactive session; logs and periodic
  captures go to `session\`.
- `bench_load.ps1 [-Worker 0|1] [-Hz N] [-BuildDir dir]`: reproducible benchmark. Boots, loads
  the save (which already faces a heavy area), reports FPS and saves `shot_bench.png`. Note the
  default is `-Worker 0`; pass `-Worker 1` to match the game's default.
  - Weather changes between runs (rain costs ~10-15% FPS); compare like with like.
- `run_script.ps1`: timed key/mouse/capture sequences. `run_and_capture.ps1`: timed captures.
- `notify.ps1`: plays a sound when it is the tester's turn.
- `gameprof.py`: summarizes `castaway_profile.txt` from the sampling profiler (still points at
  symbol dumps from a past session; to be cleaned up).

### Environment variables

| Variable | Effect |
|---|---|
| `CASTAWAY_NATIVE_HZ` | Force the native frame rate. |
| `CASTAWAY_GX_WORKER=0` | Disable the asynchronous GX decode thread. |
| `CASTAWAY_PRESENT_PACE=1` | Wait for the retrace when presenting again. |
| `CASTAWAY_PROFILE=1` | In-process sampling profiler (`runtime/src/castaway_profiler.cpp`): samples every thread every 2 ms, writes `castaway_profile.txt` as module+offset. |
| `CASTAWAY_AUDIO_LEVELS=1` | Logs RMS/peak of the audio output every ~2 s (before volume/mute). |

## 3. What was done (summary)

1. **Boot and compatibility.** The runtime was hard-wired to MKWii addresses. A one-off script
   (`remap_hle.py`, since removed) remapped hooks by name; SDK globals were remapped by hand. A preemption point was added to
   `EEngine::Idle`, and the CP breakpoint callback is delivered deferred. Skinning, the pointer and
   the black ground were fixed. 3D menus, Create a Crew and saving work.
2. **Options.** An ImGui panel replaces "Credits" (`castaway_options.cpp`). It wraps
   `MMUTarget::OnButtonSelect`/`Update` and calls `mmuHide`/`mmuShow` so the island stays visible
   behind it. Rows: FPS, resolution, per-pixel lighting, show FPS.
3. **Native FPS.** The EA engine uses `_dt = d_retraces * _retracetime` (`0x805DBEA8`; `_tvHZ` at
   `0x805DC098`). VI runs at 3x the target FPS and a frame limiter sits in the
   `EEngine::PreFrameUpdate` hook. Options: Original (50) / 60 / 100 / 120 / 144, saved as
   `castaway_fps` (default 100), applied live. Walking faster when zoomed out is intentional
   (`kCameraZoomVelocityFactor`).
4. **Looping music.** `DVDReadAsyncPrio` HLE called the callback synchronously; the stream
   callback `0x802CE774` is now queued and delivered from the Idle loop. Deferring *all* callbacks
   hangs the loaders.
5. **Intro.** The wrist-strap and Nunchuk warnings are skipped by starting their Fader (+36)
   fade-out on the first update (`TheSimsNGCHealthWarningState`,
   `TheSimsWiiNunchuckRequiredState`); the EA logo stays.
6. **Performance.** Heavy view went from ~63 to ~130+ FPS: async GX decode thread in Aurora
   (+20%), SDL event pump throttled to 8 ms (~+10%), `AuroraClearEfb` instead of a per-frame copy
   texture for the shadow pass, `DCInvalidateRange` no longer sweeps GX, and PGO. Translator ABI
   narrowing was tried and reverted (slower).
7. **Island-change slowdown (game bug).** The `SyncPerEntity` counter (`0x80540CF4`) leaked and
   forced `GXDrawDone` after every batch. `RepairSyncPerEntityCounter` resets it to the
   `CasScene` depth once it has been high for more than 60 frames, and fixes negative values.
8. **Rejected by the user:** antialiasing (WebGPU MSAA only offers 1x/4x) and removing plant LOD.
9. **Graphics effect experiments** were all reverted on 2026-10-22 (see section 5).
10. **Cleanup for the public release (2026-10-23):** own identity (name, exe, data folder,
    Discord), correct game/title ID with save migration, removal of the MKWii, Retro Rewind,
    Riivolution, online, Kamek and unmapped-hook code, and HLE code that still used MKWii data
    addresses (AI/DSP/AX, STM, power callback, OSCreateThread, BTM, SC, NAND, ISFS) now uses
    Castaway's SDK globals, taken from the decompilation's symbols and disassembly.

## 4. How Aurora works (the important parts)

### A frame

1. The game calls GX functions. The HLE writes them to a **FIFO** or calls display lists
   (`GXCallDisplayList`).
2. `lib/gx/fifo.cpp` decodes the commands; with the **async worker**
   (`aurora_set_async_gx_decode`) it does so on another thread.
   - `sync()` waits for the worker. It is used before reading GX state or taking the renderer
     mutex. Lock order matters; there have been deadlocks.
3. `command_processor.cpp` turns each draw into a `PipelineConfig`.
   - `populate_pipeline_config` is in `gx.cpp`.
   - `resolve_pipeline_state` memoizes its result by `pipelineStateGeneration`. Anything new that
     affects the shader **must be added to that memo** (binding textures does not bump the
     generation).
4. `ShaderConfig` (`gx.hpp`) is the shader key; `shader.cpp::build_shader` generates WGSL.
   - The vertex shader loads attributes from storage buffers (`in_pos`, `in_pnmtxidx`, ...).
   - Position: `mv_pos = vec4(in_pos,1) * ubuf.postex_mtx[in_pnmtxidx]` (view space), then
     `out.pos = mv_pos * ubuf.proj`.
   - The fragment shader emulates the TEV stages into `prev`, then fog and alpha compare.
   - The uniform struct starts with `vtx_start, current_pnmtx, render_viewport_size,
     logical_viewport_size, pad: vec2u, array_start[12]`; written by
     `shader_info.cpp::build_uniform`, sized by `build_shader_info`.
5. If the `ShaderConfig`/`PipelineConfig` layout changes, bump `GXPipelineConfigVersion`
   (`pipeline.hpp`) to invalidate the on-disk pipeline cache.
6. **Textures:** `gx.cpp` converts and caches (`resolve_static_texture`,
   `resolve_static_palette_texture`) into a `TextureRef` (`gfx/texture.hpp`).
7. **Presentation** (`aurora.cpp`): `encode_presentation_snapshot` draws the XFB to the
   `PresentationImage` with `g_CopyPipeline`, ImGui on top; the presenter copies to the swapchain.
8. **Render passes** (`gfx/common.cpp`): a frame is a list of `RenderPass`es. `resolve_pass` (EFB
   copies) ends the current pass and opens one that continues on the same targets. Passes are
   encoded after the frame is sealed (`render_impl`) on the render thread. The EFB depth is
   `Depth32Float` and can be sampled. GX pipelines use bind groups 0 (storage), 1 (uniform) and 2
   (textures); group 3 is free.
9. **EFB copies:** `GXCopyTex`/`GXCopyDisp` in `runtime/src/hle/gx/gx_copy.cpp`; copies stay on
   the GPU except small probe-sized ones. `AuroraClearEfb` clears the EFB with a single draw.

### Texture dumping and replacement (Dolphin style)

- `Config.toml [video]`: `texture_replacements = true`, `texture_dumps = true`.
- Dumps go to `Cache\texture_dumps\tex1_WxH_<textureHash>[_<paletteHash>]_<format>.dds` (XXH64
  of the base level).
- Replacements go in `%LOCALAPPDATA%\CastawaysRecompiled\texture_replacements\` with the same
  names (`.dds` or `.png`).
- Plant textures are CI8 (format 9) greyscale with a palette; some share a texture hash with
  different palettes.

### APIs added to `include/aurora/gfx.h`

`aurora_set_async_gx_decode`, `aurora_gx_sync`, `AuroraCallDisplayListTransient`,
`AuroraClearEfb(r,g,b,a,depth24)`, `aurora_set_per_pixel_lighting(bool)` (needs a restart).

## 5. Graphics effects that were tried (all discarded)

On 2026-10-22 every effect was reverted and the game confirmed running normally;
`GXPipelineConfigVersion` stays at 22 to invalidate old caches. What was learned:

- Screen-space filters (bloom, tonemapping, vignette over the final image) touch the HUD and
  menus and were rejected. If effects come back, they should be in-render and per material (like
  Minecraft shader packs or GTA SA's Proper Shaders), researched and proposed first, one at a
  time, each with an FPS measurement and an off switch.
- **Postfx** in `encode_presentation_snapshot` cost ~3 FPS but looked like a filter.
- **Material tagging by texture hash** (XXH64 of the base level, the same as the dumps) into a
  `ShaderConfig` bit and extra WGSL per material works. New shader inputs must go into the
  `resolve_pipeline_state` memo.
- **Wind** by displacing `in_pos` in model space by height: trees and palms are **already
  animated by the game**; a leaning trunk zigzagged when the phase varied per vertex, and big menu
  leaves moved too much.
- **Water** (waves, procedural ripples, fresnel, sky reflection, sun glint; at high quality also
  refraction, depth tint and foam by splitting the EFB pass at the first water draw and copying
  colour and depth into group 3). The water is opaque: a 197-vertex triangle strip, no blend,
  depth write on, 4 TEV stages.

Texture hashes identified (be careful): `d384142dd54cd266` looks like water but is a **sky
layer**; `c1feee20e32518c8` is the 2D sea of the language menu; `b0851a5a2951b86d` cyan caustics
on the far water (horizon); `042ea9775fd7f1d5` a 64x64 blue gradient (not the menu lagoon);
`5f62514fb96ca3c4` / `1d0d475fdba54675` / `607b6d35e7c4e5af` one is the menu lagoon and one is
used on sand (unconfirmed); `de62bc...`, `07eff6...`, `8697e7...`, `af0dd3...` ground plants.

Useful game symbols: `ERLevel::DrawToShadowMap`, `EGraphics::GetShadowMapTexture`,
`EInstance::DrawShadow` (the game has its own shadow map); `ERLevel::GetSunLight`,
`ERLevel::GetSun`, `WeatherManager::GetSunDirection`, `cSimulator::GetTimeOfDay`,
`ERLevel::InterpolateLevelLighting`; camera: `CasScene::UpdateCamera`, `ESimsCam`,
`CameraDirector::UpdateCameraPosAndFOV`.

## 6. Known traps

- HLE that touches a hard-coded guest address must use **Castaway's** address. In Castaway the
  range `0x803xxxxx` is game code (`.text` ends around `0x80400000`, data and `.sdata` follow up
  to `0x805E4EC0`; r13 = `0x805E0360`, r2 = `0x805E4EC0`). Look the variable up in
  `symbols.txt` and confirm it in the disassembly of the function that uses it.
- PrintWindow captures can be **stale** with this swapchain; identical captures are not a freeze.
- Do not call `OwnerSetNextState` directly to skip states; use the Fader.
- OBS or another game running spoils benchmarks; so does any heavy background job.
- PowerShell 5.1 `Set-Content -Encoding utf8` adds a BOM; write `Config.toml` without one.
- Shell heredocs mangle backslashes inside C++ strings (`\n`): use an editor or a script file.
- Git Bash's Python has no Pillow; use the Windows `python`.
- For hangs: `toolchain\llvm-mingw\bin\lldb.exe` attach. Fibers are not visible to it.
- Each run creates a log folder under `Logs\`; they are never cleaned up yet.

## 7. Working with the tester

- The tester plays; changes are built, measured and checked with logs and captures.
- Play `notify.ps1` when it is the tester's turn.
