# Builds CastawaysLauncher.exe with the project's pinned llvm-mingw (see .cargo/config.toml and
# rust-toolchain.toml). Output: target\x86_64-pc-windows-gnullvm\release\CastawaysLauncher.exe
[CmdletBinding()]
param([switch]$DebugBuild)

$ErrorActionPreference = 'Stop'
$llvm = Join-Path $PSScriptRoot '..\..\toolchain\llvm-mingw\bin'
if (-not (Test-Path -LiteralPath (Join-Path $llvm 'clang.exe'))) {
    throw "llvm-mingw not found at $llvm; the launcher is built with the project's toolchain."
}
# llvm-mingw first: Rust looks up dlltool/clang on PATH, and an older MinGW there breaks the link.
$env:PATH = "$((Resolve-Path $llvm).Path);$env:PATH"
Push-Location $PSScriptRoot
try {
    $cargoArgs = @('build')
    if (-not $DebugBuild) { $cargoArgs += '--release' }
    cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}
