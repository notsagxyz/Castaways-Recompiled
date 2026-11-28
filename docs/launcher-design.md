# Launcher design (Phase 4)

Status: design and prototype only; nothing is published. The prototype lives in
`Launcher/castaways-launcher/` (Rust; section 9 says what it does and what is still missing).
Values marked *(to measure)* are still estimates.

## 1. The constraint that shapes everything

Nothing generated from the game may be distributed: not the translated C++, not object files
compiled from it, not the executable. The project distributes only its own code and third-party
tools: the launcher, the runtime and Aurora (sources, or prebuilt libraries built only from them),
the translator, and a pinned toolchain. Each user produces the game executable on their own PC
from their own disc image.

The old WiiCompiled installer (`Launcher/WiiCompiled.Setup.*`, Mario Kart Wii) already enforced
this with `Test-PayloadBoundary.ps1`, which fails a release package that contains a disc image, a
DOL/REL, generated sources or game-derived objects. The new launcher keeps that check as a release
gate, extended with Castaway's names.

## 2. User flow

1. **Choose the game image.** ISO, WBFS, RVZ/WIA/CISO or GCZ. Images are read with the `nod`
   library (encounter/nod, MIT OR Apache-2.0) linked into the launcher, so there is no `nodtool`
   executable to download, verify or parse. Reading the header, the FST and `main.dol` of the
   RVZ takes 0.3 s. Extracted folders are not accepted yet.
2. **Validate the disc.** Read the disc header and check the game ID (`R42P69`, The Sims 2:
   Castaway, PAL) and the SHA-256 of `sys/main.dol` against the table of supported builds shipped
   with the launcher. Anything else stops with a clear message: which ID/region was found, which
   ones are supported, and that dumps must come from the user's own disc. Optionally also hash the
   FST and the files the runtime reads at boot, so a modified dump is reported before a 20-minute
   build instead of crashing later.
3. **Check the PC.** Windows 10/11 x64; free disk space on the data folder's drive: toolchain and
   sources about 1.0 GB (measured), game data 1.1 GB (measured, 208 files), build folder about
   4 GB *(to measure on the launcher's first full run)*; RAM sets the job count
   (`min(threads, (RAM - 3 GB) / 2 GB)`, which gives 6 jobs on 16 GB and 12 threads; the 2 GB per
   translated shard is *(to measure)*); D3D12 or Vulkan is left to the game's own start-up check.
   The CPU is probed for AVX2/FMA/BMI2. The build targets x86-64-v3 (`PublicProducts.cmake`
   hard-codes `-march=x86-64-v3`), so a v2 CPU is reported as unsupported until an x86-64-v2
   build option exists; the runtime's startup CPU guard stays as the last line of defence. When
   the drive is too full, the user can move the data folder to another drive from the same
   screen.
4. **First-run notice.** One screen that says, before anything starts: how much will be downloaded
   (231 MB for the pinned entries with a known size, plus CMake and Ninja), roughly how long the
   first build takes on this PC *(estimated from the job count until real build times are
   recorded)*, that it happens only once, and that later updates are incremental.
5. **Download the toolchain.** llvm-mingw (clang/lld), CMake, Ninja, the .NET runtime for the
   translator (or a self-contained translator), Dawn and the other pinned native dependencies.
   Every file is pinned by URL + size + SHA-256 in a manifest compiled into the launcher
   (`toolchain.toml`); downloads resume (HTTP range), retry with backoff over the entry's mirrors,
   and are verified before they are unpacked into a staging folder and moved into place by a
   rename. A part file with the wrong content is caught by the hash and downloaded again.
6. **Extract, translate, compile.** Extract the disc into the user's data folder (the prototype's
   extraction is byte-identical to `nodtool`'s: 217 files, 1.1 GB, 19 s from the RVZ); run the
   translator (`translate-recursive`, `generate-data-init`, `emit-build-shards`) with a copy of
   `projects/castaway/manifest.yml` whose paths point at the data folder, so nothing is written
   into the source tree; configure and build with CMake/Ninja (`MKW_GENERATED_DIR` tells the
   runtime's CMake where the translator output is). The progress bar follows the stages and, during the build, Ninja's
   `[n/m]` counter, with an ETA from the measured rate. Full logs go to the data folder; the UI
   shows the last lines and, on failure, a short explanation plus "copy log" and "retry".
7. **Install and launch.** The finished executable, its DLLs, `dsp_coef.bin` and `wii_bootstrap\`
   go to `<data>\game\` through a staging folder and a rename, so a failed or cancelled build
   never breaks a working install. `[paths] dvd_root` in the game's `Config.toml` is set to the
   extracted disc; every other setting and comment is kept. The launcher then starts the game
   outside its own job object, so closing the launcher does not close the game. A Start menu
   shortcut is still to do.

Data layout: `<data>` defaults to `%LOCALAPPDATA%\CastawaysRecompiled\` and can be moved to any
drive (remembered in `launcher-location.txt` there). It holds `toolchain\` (pinned tools and
`deps\`), `disc\` (extracted game data, never leaves the PC), `build\generated\` (translator
output) and `build\native\` (objects, reused by incremental builds), `game\` (the installed
executable), `logs\` and `launcher-state.json` (stage fingerprints). The runtime's own
`Config.toml`, `NAND\` and `Cache\` stay in `%LOCALAPPDATA%\CastawaysRecompiled\` wherever
`<data>` is, so moving the big files never moves the player's saves. `--portable` puts them in
`<data>\UserData\` instead (the runtime's `portable.txt`).

## 3. Updates without redoing everything

Each stage records a fingerprint of its inputs and is skipped when the fingerprint is unchanged
(the old installer's `CompileInputsFingerprint` / `ToolkitFingerprint` idea):

| Stage | Inputs in the fingerprint | Typical trigger |
|---|---|---|
| Toolchain | manifest entry per tool | toolchain update (rare) |
| Disc extraction | image path, size and modification time + main.dol SHA-256 (hashing the whole image would add a minute to every run) | user picks another image |
| Translation | main.dol hash, translator version, manifest, `runtime/src` native index | translator update or new natives |
| Build | translated output hash, runtime/Aurora version, flags, toolchain | runtime update |

Because the translator's output is byte-identical for identical inputs (verified: two runs gave the
same 27,924 files), a runtime-only update recompiles just the runtime and relinks; a translator
update rewrites only the shards whose content changed, and Ninja rebuilds only those.

## 4. Verifying the result

The launcher can confirm the user got exactly the intended executable by comparing its hash with
the expected hash for (disc build, launcher release). Publishing a hash is not distributing the
game. This needs a reproducible build, which it is not yet (Phase 3.4):

- the PE timestamp changes on every link: link with `-Wl,--no-insert-timestamp` (`/Brepro`);
- absolute source paths are embedded (e.g. toml11's `__FILE__`): `-ffile-prefix-map`;
- `shards.cmake` lists absolute paths and the emitter uses the host's newline: emit paths relative
  to the manifest and `\n` everywhere;
- `__DATE__`/`__TIME__` in Aurora: `SOURCE_DATE_EPOCH`.

Once those are fixed the fingerprint also has to include the compiler version, the full flag list
and the PGO profile hash.

## 5. PGO profile distribution

PGO gives a large speedup *(to measure in the current batch; it was +13-20% earlier)*. Options:

- **Ship a `.profdata`.** It contains counters and hashes of function names and control flow, keyed
  by function name. It holds no game code or data, but it is derived from running the game, so it is
  a judgement call; ask before relying on it. Because the translator is deterministic, a profile
  matches every user's translation of the same disc with the same translator and runtime versions,
  so one profile per release works technically.
- **Train locally.** An instrumented build plus a 5-minute scripted session (`pgo_train.ps1` shows
  how; the runtime's `CASTAWAY_BENCH_AUTOLOAD` already plays the boot without input) and a second
  build. That doubles the first-run time.
- **No PGO.** Simplest, slowest.

Recommendation: offer local training as an optional "optimize for this PC" step after the first
build, and decide about shipping a profile after a legal opinion.

## 6. Error handling

- All network access is resumable and retried; the launcher works offline once everything is
  downloaded.
- One operation lock, so two launcher windows cannot build into the same folder.
- Cancel at any point; the next run resumes from the last completed stage.
- Antivirus: real-time scanning of thousands of compiler outputs slows the build a lot; the first
  run notice suggests (does not perform) adding the build folder to the exclusions.
- Every failure shows what failed, the likely cause and the next step, and points to the log.

## 7. Technology

Rust with egui/eframe for the UI (Windows first; Linux and macOS share the code): one
self-contained executable of about 9 MB that imports only Windows system DLLs. Chosen on
2026-11-28 over the earlier C#/Avalonia plan for size, memory use and start-up time, and because
`nod` is itself a Rust library. The launcher's own speed hardly matters, since almost all the time
is spent in clang, Ninja and the translator. The old installer's ideas (portable layout, install
transaction, operation lock, payload boundary test, fingerprints) are ported as logic; its C# code
is not reused. The launcher is built with the project's own llvm-mingw through Rust's
`x86_64-pc-windows-gnullvm` target (host and target), so no MSVC or GCC is involved.

The translator stays C#, so the build still needs a .NET runtime (or a self-contained translator
in the release package).

## 8. Other platforms

- **macOS (Phase 6).** Same flow with Apple clang from the Xcode Command Line Tools instead of
  llvm-mingw and Metal through Dawn. Without a Mac to test on, CI on GitHub's macOS runners can at
  least build the runtime and the translator and run their tests; the game itself needs a tester
  with a Mac and the disc.
- **Android (Phase 7).** A phone cannot run this build: there is no practical toolchain on the
  device, a full build takes long even on a desktop, and thermal limits would make it worse. The
  build therefore happens on the user's PC: the desktop launcher gains an "Android" target that
  cross-compiles with the Android NDK (clang, arm64), packages an APK signed with a key generated on
  the user's PC, and installs it over USB (adb) or saves it for sideloading. The APK still contains
  game-derived code, so it stays on the user's devices like the desktop executable. On the device,
  every optional cost (resolution multiplier, frame interpolation, high frame rates) must be
  switchable from the in-game options, as the project rules already require.

## 9. Prototype status (2026-11-28)

Done and tested from the command line on the development PC:

- Disc check with `nod`: the R42P69 RVZ is identified and its `main.dol` matched in 0.3 s; a file
  that is not a disc image is rejected with a clear message.
- Extraction: byte-identical to `nodtool` (217 files, same SHA-256), 19 s.
- Downloads: verified by size + SHA-256, resumed from a partial file (HTTP 206), a corrupt part
  file caught and fetched again, unpacked through staging (zip, tar.gz, tar.bz2; links skipped,
  paths confined to the target).
- PC check: Windows build, x86-64-v3 features, memory, free space (it correctly flagged a nearly
  full C: drive on the development PC).
- Operation lock, stage fingerprints, Cancel that kills the whole process tree, a job object so
  closing the launcher never leaves compilers running, and the game started outside that job.

Written but not yet run end to end: translate, configure, build and install with
`--dev-toolchain`, and the window itself.

Still to do before a release: a Start menu shortcut; a pinned .NET runtime or a self-contained
translator; sizes for the CMake and Ninja entries; an x86-64-v2 build option; extracted-folder
input; a payload-boundary check for the new release package; signing the launcher, which is what
vouches for the compiled-in manifest; and real build times and sizes in place of the estimates
above.
