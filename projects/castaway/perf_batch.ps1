# Unattended measurement session, for when nobody is using the PC (the game window opens once per
# run; the runs never touch the mouse or keyboard).
#  1. Interleaved A/B rounds: each round runs every build in -Configs once (name=build dir).
#  2. -Pgo: trains the instrumented build (pgo_train.ps1), builds native-build-pgo-use from the
#     new profile and adds it to the rounds as "pgo" (the A/B then runs after the build).
#  3. -SoakMinutes N: one long run of the first config for the memory-growth check.
# Results land in perf_runs/<Batch>-<config>-<round>; perf_compare.py <Batch> prints the table.
# Usage: powershell -File perf_batch.ps1 -Batch b1 -Configs base=native-build-base,sqrt=native-build-v-sqrt
#        [-Rounds 3] [-Pgo] [-SoakMinutes 30] [-Display 1] [-Settle 70]
# -Display n opens the game on monitor n (0 = primary) for every run (CASTAWAY_WINDOW_DISPLAY). Keep
# it the same for runs that are compared: another monitor size changes the GPU load.
# -Settle is the island time before the last 25 s of each run; perf_compare.py needs at least 60 s
# of island in total, so 40 is the shortest useful value.
param([string]$Batch = 'batch', [string[]]$Configs = @('base=native-build-base'), [int]$Rounds = 3,
      [switch]$Pgo, [int]$SoakMinutes = 0, [int]$Display = -1, [int]$Settle = 70, [string]$SoakConfig = '')
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$here = $PSScriptRoot
$log = Join-Path $here "perf_runs\$Batch.log"
New-Item -ItemType Directory -Force (Join-Path $here 'perf_runs') | Out-Null
if ($Display -ge 0) { $env:CASTAWAY_WINDOW_DISPLAY = "$Display" }
# powershell -File passes "a=x,b=y" as one string.
$Configs = @($Configs | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
function Note($text) { $line = "{0:HH:mm:ss} {1}" -f (Get-Date), $text; $line; Add-Content $log $line }

if ($Pgo) {
    Note "PGO: training with native-build-pgo"
    & powershell -ExecutionPolicy Bypass -File (Join-Path $here 'pgo_train.ps1') | ForEach-Object { Note $_ }
    Note "PGO: building native-build-pgo-use"
    Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue | Stop-Process -Force
    & cmd.exe /c "$root\configure_castaway_pgo_use.bat" *> (Join-Path $here 'pgo_use_configure.log')
    # The profile is not a build-graph input, so a new one does not rebuild anything by itself.
    & (Join-Path $root 'toolchain\llvm-mingw\bin\ninja.exe') -C (Join-Path $root 'native-build-pgo-use') clean | Out-Null
    & cmd.exe /c "$root\build_castaway_pgo_use.bat" *> (Join-Path $here 'pgo_use_build.log')
    Note ("PGO: build " + ((Get-Content (Join-Path $here 'pgo_use_build.log') -Tail 1) -join ' '))
    $Configs += 'pgo=native-build-pgo-use'
}

for ($round = 1; $round -le $Rounds; $round++) {
    foreach ($config in $Configs) {
        $name, $dir = $config.Split('=')
        $tag = "$Batch-$name-$round"
        Note "run $tag ($dir)"
        & powershell -ExecutionPolicy Bypass -File (Join-Path $here 'perf_run.ps1') -Tag $tag -BuildDir $dir -Settle $Settle |
            Select-Object -Last 1 | ForEach-Object { Note "  $_" }
    }
}

if ($SoakMinutes -gt 0) {
    # -SoakConfig picks the build for the long run by name; the first config otherwise.
    $soak = @($Configs | Where-Object { $_.Split('=')[0] -eq $SoakConfig }) + $Configs
    $name, $dir = $soak[0].Split('=')
    Note "soak: $SoakMinutes min with $dir"
    & powershell -ExecutionPolicy Bypass -File (Join-Path $here 'perf_run.ps1') -Tag "$Batch-soak" -BuildDir $dir `
        -Settle ($SoakMinutes * 60) | Select-Object -Last 1 | ForEach-Object { Note "  $_" }
}

& python (Join-Path $here 'perf_compare.py') $Batch | ForEach-Object { Note $_ }
