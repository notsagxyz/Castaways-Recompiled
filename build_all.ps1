# Sims 2: Castaway - Full configure + build script
# Run with: powershell -ExecutionPolicy Bypass -File build_all.ps1

$ErrorActionPreference = 'Continue'
$env:PATH = "E:\SimsPort\wiicompiled\toolchain\llvm-mingw\bin;E:\Programas\CMake\bin;$env:SystemRoot\System32;$env:SystemRoot"

$cmake = "E:\Programas\CMake\bin\cmake.exe"
$src = "E:/SimsPort/wiicompiled/runtime"
$build = "E:/SimsPort/wiicompiled/native-build"
$deps = "E:/SimsPort/wiicompiled/Dependencies"
$toolchain = "E:/SimsPort/wiicompiled/toolchain/llvm-mingw/bin"

Write-Host "=== CONFIGURING ===" -ForegroundColor Green
& $cmake `
  -S $src -B $build -G Ninja `
  "-DCMAKE_MAKE_PROGRAM=$toolchain/ninja.exe" `
  "-DCMAKE_C_COMPILER=$toolchain/x86_64-w64-mingw32-clang.exe" `
  "-DCMAKE_CXX_COMPILER=$toolchain/x86_64-w64-mingw32-clang++.exe" `
  "-DCMAKE_RC_COMPILER=$toolchain/x86_64-w64-mingw32-windres.exe" `
  -DCMAKE_BUILD_TYPE=Release `
  -DCMAKE_SYSTEM_PROCESSOR=x86_64 `
  -DAURORA_DAWN_PROVIDER=package `
  -DAURORA_SDL3_PROVIDER=vendor `
  -DCMAKE_POLICY_DEFAULT_CMP0168=NEW `
  -DFETCHCONTENT_FULLY_DISCONNECTED=ON `
  "-DFETCHCONTENT_SOURCE_DIR_SDL=$deps/SDL" `
  "-DFETCHCONTENT_SOURCE_DIR_ABSEIL-CPP=$deps/abseil-cpp" `
  "-DFETCHCONTENT_SOURCE_DIR_DAWN_PREBUILT=$deps/dawn_prebuilt" `
  "-DFETCHCONTENT_SOURCE_DIR_FMT=$deps/fmt" `
  "-DFETCHCONTENT_SOURCE_DIR_FREETYPE=$deps/freetype" `
  "-DFETCHCONTENT_SOURCE_DIR_IMGUI=$deps/imgui" `
  "-DFETCHCONTENT_SOURCE_DIR_LIBUSB=$deps/libusb" `
  "-DFETCHCONTENT_SOURCE_DIR_PNG=$deps/png" `
  "-DFETCHCONTENT_SOURCE_DIR_SQLITE3=$deps/sqlite3" `
  "-DFETCHCONTENT_SOURCE_DIR_TRACY=$deps/tracy" `
  "-DFETCHCONTENT_SOURCE_DIR_XXHASH=$deps/xxhash" `
  "-DFETCHCONTENT_SOURCE_DIR_ZLIB=$deps/zlib" `
  "-DFETCHCONTENT_SOURCE_DIR_ZSTD=$deps/zstd" `
  "-DMKW_CPPWINRT_INCLUDE_DIR=$deps/cppwinrt" `
  -DMKW_TRANSLATED_COMPILE_JOBS=6 `
  "-DAWK:FILEPATH="

if ($LASTEXITCODE -ne 0) { Write-Host "CONFIGURE FAILED" -ForegroundColor Red; exit 1 }

$hasBuildNinja = Test-Path "$build/build.ninja"
Write-Host "build.ninja exists: $hasBuildNinja" -ForegroundColor Yellow
if (-not $hasBuildNinja) { Write-Host "FATAL: no build.ninja" -ForegroundColor Red; exit 1 }

Write-Host ""
Write-Host "=== BUILDING ===" -ForegroundColor Green
& $cmake --build $build --target CastawaysRecompiled --parallel 8
Write-Host ""
Write-Host "=== BUILD EXIT: $LASTEXITCODE ===" -ForegroundColor $(if ($LASTEXITCODE -eq 0) {'Green'} else {'Red'})
