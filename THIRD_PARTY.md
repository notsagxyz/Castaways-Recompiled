# Third-party components

Castaways Recompiled is a fork of [WiiCompiled](https://github.com/patchzyy/wiicompiled) and, like
it, is licensed under the GNU General Public License v3.0 (see [`LICENSE`](LICENSE)). The runtime,
the static translator and the build scripts started as WiiCompiled's code; its authors keep their
copyright and the git history shows which parts came from there.

This repository contains no game code, assets or data. The C++ translated from the game and the
executable built from it are produced on each user's machine from their own copy of the disc, and
must not be redistributed. Every component below keeps its own license.

Versions marked "verified" were read from the source trees used to build this tree
(`Dependencies/`, `toolchain/`) on 2026-10-23.

## Bundled in this repository

| Component | Where | License | Upstream |
| --- | --- | --- | --- |
| WiiCompiled (runtime, translator, scripts) | whole tree | GPL-3.0 | <https://github.com/patchzyy/wiicompiled> |
| Aurora (GX on WebGPU), local fork | `aurora-main/` | MIT, Copyright (c) 2022 Luke Street (`aurora-main/LICENSE`) | <https://github.com/encounter/aurora> |
| magic_enum 0.7.2 (vendored by Aurora) | `aurora-main/include/magic_enum.hpp` | MIT, Copyright (c) 2019-2021 Daniil Goncharov | <https://github.com/Neargye/magic_enum> |
| libogc SRAM structures (vendored by Aurora) | `aurora-main/lib/card/SRAM.hpp` | zlib-style, Copyright (c) Michael Wiedenbauer (shagkur) and Dave Murphy (WinterMute) | <https://github.com/devkitPro/libogc> |
| Crypto++ 8.9.0 | `runtime/third_party/cryptopp` | Boost Software License 1.0 / public domain (`License.txt`) | <https://github.com/weidai11/cryptopp/tree/CRYPTOPP_8_9_0> |
| toml11 4.4.0 | `runtime/third_party/toml11` | MIT, Copyright (c) 2017 Toru Niina | <https://github.com/ToruNiina/toml11/tree/v4.4.0> |
| libco (commit `e18e09d`) | `runtime/third_party/libco` | ISC; `valgrind.h` BSD-style | <https://github.com/higan-emu/libco> |
| Dolphin `dsp_coef.bin` | `runtime/assets/dsp/dsp_coef.bin` | GPL-2.0-or-later | <https://github.com/dolphin-emu/dolphin> (`Data/Sys/GC/dsp_coef.bin`) |
| Dolphin WiiConnect24 bootstrap tree | `runtime/assets/wii/shared2/wc24/**` | GPL-2.0-or-later | <https://github.com/dolphin-emu/dolphin> (`Data/Sys/Wii/shared2/wc24`) |

Crypto++ is used for the SHA-1 and sect233r1 ECDSA operations of the emulated `/dev/sha` and
`/dev/es` devices. `dsp_coef.bin` is the Dolphin team's free DSP resampling coefficient ROM (4096
bytes, SHA-256 `d7741279c2e8ec5c5fb318f8fbdd6de6bf583520d288e836a5383233a4238179`, checked at
build time). The WiiConnect24 files seed a new per-user NAND and are byte-identical to Dolphin's.
Neither contains Nintendo code or game data. Dolphin was also used throughout as a behavioural
reference for the hardware and IOS high-level emulation.

## Fetched at build time

Pinned in `aurora-main/extern/CMakeLists.txt` and `aurora-main/cmake/AuroraDawnProvider.cmake`;
this tree builds from local copies in `Dependencies/`.

| Component | Version | License | Upstream |
| --- | --- | --- | --- |
| Dawn (WebGPU) and Tint | prebuilt `v20260603.191052` | BSD-3-Clause (verified at dawn.googlesource.com; the prebuilt package ships no license file) | <https://dawn.googlesource.com/dawn> |
| DirectXShaderCompiler (`dxcompiler.dll`) | shipped with Dawn | University of Illinois/NCSA | <https://github.com/microsoft/DirectXShaderCompiler> |
| `dxil.dll` | shipped with Dawn | Microsoft redistributable terms (proprietary) | Microsoft |
| SDL | 3.4.4 (verified) | zlib | <https://github.com/libsdl-org/SDL> |
| libusb (built into SDL on Windows) | 1.0.30 (verified) | LGPL-2.1-or-later | <https://github.com/libusb/libusb> |
| Abseil | LTS 20240722.0 | Apache-2.0 | <https://github.com/abseil/abseil-cpp> |
| Dear ImGui | 1.91.9b-docking (verified) | MIT | <https://github.com/ocornut/imgui> |
| {fmt} | 11.1.4 (verified) | MIT | <https://github.com/fmtlib/fmt> |
| xxHash | 0.8.3 | BSD-2-Clause | <https://github.com/Cyan4973/xxHash> |
| zlib | 1.3.2 (verified) | zlib | <https://github.com/madler/zlib> |
| libpng | 1.6.58 (verified) | PNG Reference Library License v2 | <https://github.com/pnggroup/libpng> |
| FreeType | 2.14.3 | FreeType License (FTL), elected over GPL-2.0 | <https://freetype.org/> |
| Zstandard | 1.5.7 | BSD-3-Clause, elected over GPL-2.0 | <https://github.com/facebook/zstd> |
| SQLite | 3.51.3 amalgamation (verified) | Public domain | <https://sqlite.org/> |
| Tracy Profiler | commit `a64b9a2`, compiled with `TRACY_ENABLE=OFF` | BSD-3-Clause | <https://github.com/wolfpld/tracy> |

FreeType's license requires this credit in distributed builds:

> Portions of this software are copyright © 2026 The FreeType Project (www.freetype.org).
> All rights reserved.

libusb is LGPL-2.1: every executable is linked on the user's machine from sources the user can
replace, which satisfies the relinking requirement.

## Translator dependencies

| Component | Version | License | Upstream |
| --- | --- | --- | --- |
| .NET 8 SDK / runtime | 8.x | MIT | <https://github.com/dotnet> |
| YamlDotNet | 15.1.2 | MIT | <https://github.com/aaubry/YamlDotNet> |
| xUnit.net, Microsoft.NET.Test.Sdk, coverlet (tests only) | see `translator/tests` | Apache-2.0 / MIT | <https://xunit.net/> |

## Build toolkit

The toolkit used to translate and compile on the user's machine. It is not stored in this
repository.

| Component | Version | License | Upstream |
| --- | --- | --- | --- |
| llvm-mingw (Clang, LLD, libc++, libunwind, mingw-w64) | release 20260616, Clang 22.1.8 (verified) | Apache-2.0 WITH LLVM-exception; mingw-w64 runtime under its own permissive terms; bundled GNU utilities GPL-2.0+/GPL-3.0+ | <https://github.com/mstorsjo/llvm-mingw> |
| CMake | 4.3.3 | BSD-3-Clause | <https://cmake.org/> |
| Ninja | 1.13.2 | Apache-2.0 | <https://ninja-build.org/> |
| nodtool (disc image reading) | v2.0.0-alpha.10 | MIT OR Apache-2.0 (verified on the upstream repository) | <https://github.com/encounter/nod> |

The GNU utilities inside llvm-mingw are GPL-licensed. Their corresponding source is available from
the pinned upstream release.

## Launcher dependencies

`Launcher/castaways-launcher` is built from Rust crates pinned in its `Cargo.lock` (385 crates).
The main ones, with the license each crate declares:

| Component | Version | License | Upstream |
| --- | --- | --- | --- |
| nod (disc image reading, linked in) | 1.4.4 | MIT OR Apache-2.0 | <https://github.com/encounter/nod> |
| egui / eframe (window) | 0.37.0 | MIT OR Apache-2.0 | <https://github.com/emilk/egui> |
| egui default fonts (Ubuntu, Noto Emoji, emoji-icon-font) | bundled with epaint | Ubuntu Font Licence 1.0 / OFL-1.1 / MIT | <https://github.com/emilk/egui/tree/main/crates/epaint_default_fonts> |
| winit | 0.30.13 | Apache-2.0 | <https://github.com/rust-windowing/winit> |
| rfd (file dialogs) | 0.18.0 | MIT | <https://github.com/PolyMeilex/rfd> |
| ureq (downloads) | 3.5.2 | MIT OR Apache-2.0 | <https://github.com/algesten/ureq> |
| rustls / ring (TLS) | 0.23.46 / 0.17.14 | Apache-2.0 OR ISC OR MIT / Apache-2.0 AND ISC | <https://github.com/rustls/rustls> |
| webpki-roots (Mozilla CA list) | 1.0.12 | CDLA-Permissive-2.0 | <https://github.com/rustls/webpki-roots> |
| zstd-sys, bzip2-sys, liblzma-sys (compressed images) | see `Cargo.lock` | BSD-3-Clause AND BSD-2-Clause / bzip2-1.0.6 / MIT OR Apache-2.0 | via nod |

Every other crate is under MIT, Apache-2.0, Zlib, ISC, BSD, Unlicense or Unicode-3.0 terms
(as listed by `cargo metadata`); a full generated list belongs in the release package.

## Game symbols

`projects/castaway/function_map.txt` and the addresses used throughout `runtime/src/hle` come
from the symbol map of the community decompilation of *The Sims 2: Castaway*,
[HaydnTrigg/Castaway](https://github.com/HaydnTrigg/Castaway) (`config/R42P69/symbols.txt`),
which is dedicated to the public domain under CC0 1.0. That project is built on
[decomp-toolkit](https://github.com/encounter/decomp-toolkit) for the PAL release (R42P69) and
includes a DWARF debug-information dump (`dwarf/`) that the names come from; its README does not
say which binary that debug information was taken from. The map holds function and variable names
and their addresses, not game code.

## Not affiliated

*The Sims* is a trademark of Electronic Arts Inc. *Wii* is a trademark of Nintendo. This project
is not affiliated with or endorsed by either company, and you need your own copy of the game.

## Could not be confirmed

- `dxil.dll`: shipped inside the Dawn prebuilt package without a license file. Its redistribution
  terms are Microsoft's (DirectX Shader Compiler releases), but the exact text was not checked.
- Abseil, xxHash, FreeType and Zstandard versions come from the pinned download URLs, not from the
  extracted sources (the license files were checked; the version strings were not).
- The origin of the debug information behind the decompilation's symbol names (see "Game
  symbols") is not documented upstream.

If something is missing or misattributed here, please open an issue.
