# Castaways Recompiled launcher

The launcher, written in Rust with [egui](https://github.com/emilk/egui). It turns the player's own
disc image into the game on the player's PC: nothing generated from the game is ever downloaded or
distributed.

One self-contained `CastawaysLauncher.exe` (about 17 MB, only Windows system DLLs). The disc is read
with the [`nod`](https://github.com/encounter/nod) library linked in, so there is no `nodtool.exe`
to download or parse.

## Flow

1. **Disc**: ISO, WBFS, RVZ, WIA, CISO or GCZ. The game ID and the SHA-256 of `main.dol` must match
   a build in `src/supported.rs` (today: `R42P69`, Europe). Takes well under a second, even for RVZ.
2. **PC check**: Windows 10/11, x86-64-v3 CPU, memory (sets the parallel job count) and free space
   on the drive of the data folder. The data folder can be moved to another drive.
3. **First-run notice**: download size, rough build time, disk use, antivirus tip.
4. **Pipeline** (`src/pipeline.rs`), each stage skipped when its input fingerprint is unchanged:
   toolchain → extract → translate → configure → build → install. Progress, ETA and the last log
   lines are shown live; Cancel stops the whole process tree; Retry resumes at the stage that
   did not finish. Full logs go to `<data folder>\logs\`.
5. **Play**: the game starts outside the launcher's job, so closing the launcher leaves it running.

## Where things go

| Folder | What |
|---|---|
| `<data>\toolchain\` | llvm-mingw, CMake, Ninja, `deps\<FetchContent name>` sources, each pinned in `toolchain.toml` (size + SHA-256) |
| `<data>\disc\R42P69\` | extracted game data (`sys\` + `files\`), never leaves the PC |
| `<data>\build\generated\` | translator output (`MKW_GENERATED_DIR`) |
| `<data>\build\native\` | CMake/Ninja build |
| `<data>\game\` | installed game, swapped in by rename |
| `%LOCALAPPDATA%\CastawaysRecompiled\` | the game's `Config.toml` (the launcher sets `[paths] dvd_root`), `NAND\`, `Cache\` |

`<data>` defaults to `%LOCALAPPDATA%\CastawaysRecompiled` and is remembered when changed.
`--portable` keeps the game's settings in `<data>\UserData\` instead (runtime `portable.txt`).

## Build

```powershell
.\build.ps1
```

It needs Rust (`rustup`; `rust-toolchain.toml` selects the `x86_64-pc-windows-gnullvm` toolchain),
the repository's `toolchain\llvm-mingw`, which links the launcher just as it builds the game, and
[NASM](https://www.nasm.us/) 2.14 or newer on `PATH` (the AV1 decoder's assembly).

## The beach behind the window

The beach is our own shader (`src/background.rs`; no game art). Running it live cost a large share
of a mid-range GPU, so it is recorded once as a seamless 20-second loop and the launcher plays
that (`ui/beach_loop.ivf`, AV1, about 2 MB, decoded by `src/beach_video.rs`). After changing the
shader, record it again (needs `ffmpeg` on `PATH`) and encode it with the command in
`record_loop`'s comment:

```powershell
$env:CASTAWAYS_RECORD_BEACH = "$env:TEMP\beach_master.mkv"; .\target\x86_64-pc-windows-gnullvm\release\CastawaysLauncher.exe
elease\CastawaysLauncher.exe
```

## Releases and updates

`.\release.ps1` builds a release into `Launcher\dist\v<version>\` (the version is the one in
`Cargo.toml`): the source package (the repository at HEAD plus the prebuilt translator), the
launcher with that package's SHA-256 pinned in, and `SHA256SUMS.txt`. Publish the three files as
GitHub release `v<version>`; the release notes are what players see in the update card.

A released launcher builds from its own source package, downloaded into `<data>\source\` and
verified against the pinned hash; only files whose content changed are rewritten, so the build
after an update recompiles only what changed. On every start it looks for a newer release. Its
"Update" button downloads the new launcher, checks it against `SHA256SUMS.txt`, swaps it in
(the old one is renamed and deleted on the next start) and restarts it, and the new launcher
rebuilds the game. The desktop shortcut starts the launcher with `--play`: up to date, it opens
the game directly; otherwise it shows the update.

`CASTAWAYS_RELEASES` and `CASTAWAYS_RELEASES_API` point it at another server, for testing an update.

## Command line

The same code runs without the window, for tests and scripts:

```text
CastawaysLauncher check-disc IMAGE
CastawaysLauncher check-pc
CastawaysLauncher --home DIR fetch [NAME...]
CastawaysLauncher extract IMAGE DIR
CastawaysLauncher --home DIR --portable --dev-toolchain install IMAGE
CastawaysLauncher play
CastawaysLauncher check-update
CastawaysLauncher --home DIR update
CastawaysLauncher --home DIR fetch-source
```

`--dev-toolchain` uses the checkout's `toolchain\llvm-mingw`, `Dependencies\` and the CMake on
PATH instead of downloading them.
