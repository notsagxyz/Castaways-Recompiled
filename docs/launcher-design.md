# Launcher design (Phase 4)

Status: design and prototype only; nothing is published. Values marked *(to measure)* are filled
in from the Phase 3 measurement batch.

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

1. **Choose the game image.** ISO, WBFS, RVZ/WIA/CISO or an extracted folder. Images are read
   with `nodtool` (encounter/nod, MIT OR Apache-2.0), which the launcher ships pinned by SHA-256.
   The old provider downloaded it without verifying it; the new one always verifies.
2. **Validate the disc.** Read the disc header and check the game ID (`R42P69`, The Sims 2:
   Castaway, PAL) and the SHA-256 of `sys/main.dol` against the table of supported builds shipped
   with the launcher. Anything else stops with a clear message: which ID/region was found, which
   ones are supported, and that dumps must come from the user's own disc. Optionally also hash the
   FST and the files the runtime reads at boot, so a modified dump is reported before a 20-minute
   build instead of crashing later.
3. **Check the PC.** Windows 10/11 x64; free disk space for toolchain + build cache + game data
   *(to measure)*; RAM for the parallel build *(to measure, the job count adapts to it)*; a
   D3D12 or Vulkan GPU. The CPU is probed for AVX2/FMA/BMI2: the default build targets
   x86-64-v3, and because the build is local, older CPUs get an x86-64-v2 build instead of being
   turned away (the runtime's startup CPU guard stays as the last line of defence).
4. **First-run notice.** One screen that says, before anything starts: how much will be downloaded
   *(to measure)*, roughly how long the first build takes on this PC *(to measure; estimated from
   core count)*, that it happens only once, and that later updates are incremental.
5. **Download the toolchain.** llvm-mingw (clang/lld), CMake, Ninja, the .NET runtime for the
   translator (or a self-contained translator), Dawn and the other pinned native dependencies.
   Every file is pinned by URL + size + SHA-256 in a manifest signed into the launcher; downloads
   resume (HTTP range), retry with backoff, and are verified before they are unpacked into a
   staging folder and moved into place atomically.
6. **Extract, translate, compile.** Extract the disc with `nodtool` into the user's data folder;
   run the translator (`translate-recursive`, `generate-data-init`, `emit-build-shards`); configure
   and build with CMake/Ninja. The progress bar follows the stages and, during the build, Ninja's
   `[n/m]` counter, with an ETA from the measured rate. Full logs go to the data folder; the UI
   shows the last lines and, on failure, a short explanation plus "copy log" and "retry".
7. **Install and launch.** The finished executable and its DLLs go to
   `%LOCALAPPDATA%\CastawaysRecompiled\game\` through a staging folder and an atomic rename, so a
   failed or cancelled build never breaks a working install. The launcher then starts the game and
   can create a Start menu shortcut.

Data layout under `%LOCALAPPDATA%\CastawaysRecompiled\`: `toolchain\` (pinned tools), `disc\`
(extracted game data, never leaves the PC), `build\` (translated sources and objects, reused by
incremental builds), `game\` (the installed executable), `logs\`, plus the runtime's own
`Config.toml`, `NAND\` and `Cache\`.

## 3. Updates without redoing everything

Each stage records a fingerprint of its inputs and is skipped when the fingerprint is unchanged
(the old installer's `CompileInputsFingerprint` / `ToolkitFingerprint` idea):

| Stage | Inputs in the fingerprint | Typical trigger |
|---|---|---|
| Toolchain | manifest entry per tool | toolchain update (rare) |
| Disc extraction | disc image SHA-256 | user picks another image |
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

C# / .NET 8, Avalonia 11 for the UI (Windows first; Linux and macOS share the code), published as a
single self-contained executable. The old installer's tested pieces (portable layout, install
transaction, payload boundary test, fingerprints, nodtool parsing) are ported instead of rewritten.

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
