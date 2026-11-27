# PGO training run: plays the load benchmark (boot, load the save, heavy island view, one camera
# turn) with the instrumented build in native-build-pgo, then merges the profile into
# pgo/castaway.profdata for build_castaway_pgo_use.bat.
# The game dumps its counters every 20 s and is killed at the end, so the dumps must overwrite one
# file per process (no %m): with %m each dump merged the cumulative counters again and inflated
# the profile.
# Usage: powershell -File pgo_train.ps1 [-Settle 120] [-Runs 1]
param([int]$Settle = 120, [int]$Runs = 1)
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$pgo = Join-Path $root 'pgo'
New-Item -ItemType Directory -Force $pgo | Out-Null
Remove-Item "$pgo\*.profraw" -ErrorAction SilentlyContinue
$env:LLVM_PROFILE_FILE = "$pgo\castaway-%p.profraw"
for ($i = 0; $i -lt $Runs; $i++) {
    & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'bench_load.ps1') -Worker 1 `
        -BuildDir native-build-pgo -Settle $Settle -TurnLeft | Select-Object -First 1
}
$profraw = Get-ChildItem "$pgo\*.profraw"
if (-not $profraw) { Write-Output "no .profraw files were written"; exit 1 }
& "$root\toolchain\llvm-mingw\bin\llvm-profdata.exe" merge -o "$pgo\castaway.profdata" $profraw.FullName
Write-Output ("merged {0} profile(s) into pgo\castaway.profdata" -f $profraw.Count)
