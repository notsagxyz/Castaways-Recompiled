# Reproducible in-game benchmark: boots, loads the saved game ("Yes" to "Load saved game data?"),
# waits for the island (optionally turning the camera once to the left with -TurnLeft), then
# reports FPS and the per-frame stats from the last samples.
# CASTAWAY_BENCH_AUTOLOAD makes the runtime press A through the boot screens by itself, so the run
# never touches the mouse or keyboard and works without window focus; wait-island reads the frame
# time log to know when the save is loaded.
# Usage: powershell -File bench_load.ps1 [-Worker 0|1] [-Hz 240] [-BuildDir native-build]
param([string]$Worker = '0', [int]$Hz = 240, [string]$BuildDir = 'native-build', [int]$Settle = 70, [switch]$TurnLeft)
$env:CASTAWAY_GX_WORKER = $Worker
$env:CASTAWAY_NATIVE_HZ = "$Hz"
$env:CASTAWAY_FRAMETIME_LOG = '1'
$env:CASTAWAY_BENCH_AUTOLOAD = '1'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$steps = @("wait-island:180", "wait:$Settle")
if ($TurnLeft) { $steps += @("key:left") }
$steps += @("wait:25", "shot:bench")
$job = Start-Job -ScriptBlock {
    param($root, $steps, $worker, $hz, $buildDir)
    $env:CASTAWAY_GX_WORKER = $worker; $env:CASTAWAY_NATIVE_HZ = "$hz"
    $env:CASTAWAY_FRAMETIME_LOG = '1'; $env:CASTAWAY_BENCH_AUTOLOAD = '1'
    Set-Location $root
    & "$root\projects\castaway\run_script.ps1" -Steps $steps -BuildDir $buildDir
} -ArgumentList $root, $steps, $Worker, $Hz, $BuildDir
if (-not (Wait-Job $job -Timeout ($Settle + 240))) { Write-Output "TIMEOUT" }
Receive-Job $job | Where-Object { $_ -match '^(wait-island|enter-game|dialog|menu|exited)' }
Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue | Stop-Process -Force
$log = "$root\$BuildDir\run.err"
$fps = Select-String $log -Pattern "frames/2s=(\d+)" | ForEach-Object { [int]$_.Matches[0].Groups[1].Value / 2 } | Select-Object -Last 10
$prof = Select-String $log -Pattern "\[gxprof\] callDL" | ForEach-Object Line | Select-Object -Last 1
Write-Output ("worker={0} build={1}: avg {2:N1} fps (last 10 samples: {3})" -f $Worker, $BuildDir,
              ($fps | Measure-Object -Average).Average, ($fps -join ' '))
Write-Output $prof
