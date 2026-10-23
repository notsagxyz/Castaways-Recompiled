@echo off
setlocal
set "PATH=E:\SimsPort\wiicompiled\toolchain\llvm-mingw\bin;E:\Programas\CMake\bin;%SystemRoot%\System32;%SystemRoot%"
E:\Programas\CMake\bin\cmake.exe --build E:/SimsPort/wiicompiled/native-build-pgo-use --target CastawaysRecompiled --parallel 8
echo.
echo Build exit code: %ERRORLEVEL%
