@echo off
rem PGO-optimized build (uses pgo/castaway.profdata) in native-build-pgo-use.
setlocal

set "LLVM_MINGW=E:\SimsPort\wiicompiled\toolchain\llvm-mingw"
set "PATH=%LLVM_MINGW%\bin;E:\Programas\CMake\bin;%SystemRoot%\System32;%SystemRoot%"
set "DEPS=E:\SimsPort\wiicompiled\Dependencies"
set "CMAKE=E:\Programas\CMake\bin\cmake.exe"

"%CMAKE%" -S "E:/SimsPort/wiicompiled/runtime" -B "E:/SimsPort/wiicompiled/native-build-pgo-use" ^
  -G Ninja ^
  "-DCMAKE_MAKE_PROGRAM=E:/SimsPort/wiicompiled/toolchain/llvm-mingw/bin/ninja.exe" ^
  "-DCMAKE_C_COMPILER=E:/SimsPort/wiicompiled/toolchain/llvm-mingw/bin/x86_64-w64-mingw32-clang.exe" ^
  "-DCMAKE_CXX_COMPILER=E:/SimsPort/wiicompiled/toolchain/llvm-mingw/bin/x86_64-w64-mingw32-clang++.exe" ^
  "-DCMAKE_RC_COMPILER=E:/SimsPort/wiicompiled/toolchain/llvm-mingw/bin/x86_64-w64-mingw32-windres.exe" ^
  -DCMAKE_BUILD_TYPE=Release ^
  "-DCMAKE_C_FLAGS=-fprofile-instr-use=E:/SimsPort/wiicompiled/pgo/castaway.profdata -Wno-profile-instr-unprofiled -Wno-profile-instr-out-of-date -Wno-backend-plugin" ^
  "-DCMAKE_CXX_FLAGS=-fprofile-instr-use=E:/SimsPort/wiicompiled/pgo/castaway.profdata -Wno-profile-instr-unprofiled -Wno-profile-instr-out-of-date -Wno-backend-plugin" ^
  "-DCMAKE_EXE_LINKER_FLAGS=" ^
  "-DCMAKE_SHARED_LINKER_FLAGS=" ^
  -DCMAKE_SYSTEM_PROCESSOR=x86_64 ^
  -DAURORA_DAWN_PROVIDER=package ^
  -DAURORA_SDL3_PROVIDER=vendor ^
  -DCMAKE_POLICY_DEFAULT_CMP0168=NEW ^
  -DFETCHCONTENT_FULLY_DISCONNECTED=ON ^
  "-DFETCHCONTENT_SOURCE_DIR_SDL=E:/SimsPort/wiicompiled/Dependencies/SDL" ^
  "-DFETCHCONTENT_SOURCE_DIR_ABSEIL-CPP=E:/SimsPort/wiicompiled/Dependencies/abseil-cpp" ^
  "-DFETCHCONTENT_SOURCE_DIR_DAWN_PREBUILT=E:/SimsPort/wiicompiled/Dependencies/dawn_prebuilt" ^
  "-DFETCHCONTENT_SOURCE_DIR_FMT=E:/SimsPort/wiicompiled/Dependencies/fmt" ^
  "-DFETCHCONTENT_SOURCE_DIR_FREETYPE=E:/SimsPort/wiicompiled/Dependencies/freetype" ^
  "-DFETCHCONTENT_SOURCE_DIR_IMGUI=E:/SimsPort/wiicompiled/Dependencies/imgui" ^
  "-DFETCHCONTENT_SOURCE_DIR_LIBUSB=E:/SimsPort/wiicompiled/Dependencies/libusb" ^
  "-DFETCHCONTENT_SOURCE_DIR_PNG=E:/SimsPort/wiicompiled/Dependencies/png" ^
  "-DFETCHCONTENT_SOURCE_DIR_SQLITE3=E:/SimsPort/wiicompiled/Dependencies/sqlite3" ^
  "-DFETCHCONTENT_SOURCE_DIR_TRACY=E:/SimsPort/wiicompiled/Dependencies/tracy" ^
  "-DFETCHCONTENT_SOURCE_DIR_XXHASH=E:/SimsPort/wiicompiled/Dependencies/xxhash" ^
  "-DFETCHCONTENT_SOURCE_DIR_ZLIB=E:/SimsPort/wiicompiled/Dependencies/zlib" ^
  "-DFETCHCONTENT_SOURCE_DIR_ZSTD=E:/SimsPort/wiicompiled/Dependencies/zstd" ^
  "-DMKW_CPPWINRT_INCLUDE_DIR=E:/SimsPort/wiicompiled/Dependencies/cppwinrt" ^
  -DMKW_TRANSLATED_COMPILE_JOBS=6 ^
  "-DAWK:FILEPATH="

echo.
echo Configure exit code: %ERRORLEVEL%
