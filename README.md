# Castaways Recompiled

A native PC port of *The Sims 2: Castaway* (Wii, PAL), made with static recompilation.

The game's PowerPC code is translated to C++ ahead of time and compiled for x86-64. There is no
emulator, interpreter or JIT at runtime: the Wii SDK calls the game makes (OS, GX, DVD, VI, AX,
NAND, ...) are replaced with native implementations, and graphics go through
[Aurora](https://github.com/encounter/aurora) on top of WebGPU (Direct3D 12 or Vulkan).

> [!IMPORTANT]
> This project contains no game code, assets or data, and none will ever be distributed. You need
> your own copy of the PAL disc. Translation and compilation run on your machine, against your
> disc image; the translated C++ and the executable built from it must not be shared.

## Status

Playable on Windows from start to finish of what has been tested so far (character creation, the
first islands, saving and loading). It is still a work in progress: expect bugs, and please report
anything that behaves differently from the original game.

There is no installer yet. A launcher that checks your disc image, downloads the build tools and
compiles the game for you is being designed; until then the game has to be built from source.

## Features

- **Native frame rates.** Original 50 Hz, or 60, 100, 120 and 144 FPS with the game logic running
  at the correct speed (Options menu). This is not frame interpolation.
- **Higher internal resolution** (up to 8x) and 16:9.
- **In-game Options panel** (it takes the place of the Credits entry in the main menu) and an
  **F10 settings bar** for resolution, display mode, controllers, audio and an FPS counter.
  Settings are saved to `Config.toml`.
- **Controls:** keyboard and mouse (the mouse is the Wii Remote pointer), gamepads mapped to Wii
  Remote + Nunchuk, and real Wii Remotes over Bluetooth. Dolphin-style input expressions are
  supported.
- **Texture dumping and replacement** (Dolphin-compatible names), off by default.

## Requirements

- Windows 10 or 11, 64-bit
- A CPU with AVX2 (x86-64-v3: Intel Haswell / AMD Excavator or newer)
- A GPU with Direct3D 12 or Vulkan support
- A disc image of the PAL release, game ID `R42P69` (ISO, WBFS, RVZ and other common formats).
  Other regions and modified executables are not supported.

## Building from source

You need the .NET 8 SDK (or newer, with roll-forward), CMake, Ninja and
[LLVM-MinGW](https://github.com/mstorsjo/llvm-mingw). The build scripts in the repository root
currently expect the layout of the development machine (`toolchain/`, `Dependencies/`); see
[`projects/castaway/PORT_NOTES.md`](projects/castaway/PORT_NOTES.md) for the full workflow.

1. Build the translator: `dotnet build translator/Translator.sln -c Release`
2. Extract your disc image and point `RECOMP_CASTAWAY_DOL` at its `sys/main.dol`.
3. Translate: `sh projects/castaway/retranslate.sh`
4. Configure and build: `configure_castaway.bat`, then `build_castaway.bat`
   (or the `*_pgo_*` scripts for a profile-guided build).
5. Set `[paths] dvd_root` in `%LOCALAPPDATA%\CastawaysRecompiled\Config.toml` to the extracted
   `DATA` directory and run `native-build\CastawaysRecompiled.exe`.

The translator's own tests need no game data: `dotnet test translator/Translator.sln -c Release`.

User data (settings, saves, logs, caches) lives in `%LOCALAPPDATA%\CastawaysRecompiled`. Older
builds used `%LOCALAPPDATA%\WiiCompiled`; the first run copies the settings and saves from there.

## FAQ

**Is this an emulator?**
No. Everything is compiled to native code before you start the game.

**Can I download a ready-made build?**
No. A build is generated from the game itself, so it cannot be distributed. The planned launcher
will produce one on your machine from your own disc.

**Will original bugs be fixed?**
The goal is the same behaviour as the console. Port-specific problems are bugs; please report them
with the log from `%LOCALAPPDATA%\CastawaysRecompiled\Logs`.

## Credits

- **[WiiCompiled](https://github.com/patchzyy/wiicompiled)** by patchzyy and contributors: the
  static recompiler, runtime and tooling this project is forked from (originally a Mario Kart Wii
  port).
- **[Aurora](https://github.com/encounter/aurora)** by Luke Street: the GX-on-WebGPU layer.
- **[Dawn](https://dawn.googlesource.com/dawn)**: the WebGPU implementation behind Aurora.
- **[Dolphin](https://github.com/dolphin-emu/dolphin)**: the reference for Wii hardware and IOS
  behaviour, and the source of the free DSP coefficient ROM and WiiConnect24 bootstrap files.
- **[HaydnTrigg/Castaway](https://github.com/HaydnTrigg/Castaway)**: the decompilation whose
  symbol map names the game's functions and variables.

Third-party components and their licenses are listed in [`THIRD_PARTY.md`](THIRD_PARTY.md).

AI coding tools were used during the development of this project.

## License

Castaways Recompiled is free software: you can redistribute it and/or modify it under the terms of
the [GNU General Public License, version 3](LICENSE), as published by the Free Software
Foundation. It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.

Not affiliated with, endorsed by or associated with Electronic Arts, Maxis or Nintendo.
*The Sims* is a trademark of Electronic Arts Inc. and *Wii* is a trademark of Nintendo.
