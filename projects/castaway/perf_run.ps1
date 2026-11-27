# Performance run: bench_load.ps1 with the frame time log on, plus a memory and CPU sample of the
# game process every 5 s (private bytes, working set, dedicated and shared GPU memory, CPU time
# in percent of one core, and the busiest GPU engine's utilization: D3D12 work shows up on
# whichever engine the driver picks, e.g. Graphics_1 rather than 3D on NVIDIA).
# Everything lands in <OutDir>/<Tag>/: frametimes.csv, resources.csv, run.err; with -Profile,
# castaway_profile.txt; with -HitchTrace, castaway_hitches.txt (call stacks of frames over 50 ms).
# frametimes.py summarizes the frame log; gameprof.py names profile and hitch addresses.
# Usage: powershell -File perf_run.ps1 -Tag base1 [-OutDir <dir>] [-Profile] [-HitchTrace] [-Settle 70]
#        [-BuildDir native-build]
# The default OutDir is perf_runs next to this script.
param([string]$Tag = 'run', [string]$OutDir = '', [string]$BuildDir = 'native-build', [int]$Settle = 70,
      [switch]$Profile, [switch]$HitchTrace)
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
if (-not $OutDir) { $OutDir = Join-Path $PSScriptRoot 'perf_runs' }
$dest = Join-Path $OutDir $Tag
New-Item -ItemType Directory -Force $dest | Out-Null
$build = Join-Path $root $BuildDir
$outputs = 'frametimes.csv', 'run.err', 'castaway_profile.txt', 'castaway_hitches.txt'
foreach ($f in $outputs) { if ($f -ne 'run.err') { Remove-Item "$build\$f" -ErrorAction SilentlyContinue } }

$env:CASTAWAY_FRAMETIME_LOG = '1'
if ($Profile) { $env:CASTAWAY_PROFILE = '1' } else { Remove-Item Env:CASTAWAY_PROFILE -ErrorAction SilentlyContinue }
if ($HitchTrace) { $env:CASTAWAY_HITCH_TRACE = '1' } else { Remove-Item Env:CASTAWAY_HITCH_TRACE -ErrorAction SilentlyContinue }
$job = Start-Job -ScriptBlock {
    param($script, $buildDir, $settle)
    & powershell -ExecutionPolicy Bypass -File $script -Worker 1 -BuildDir $buildDir -Settle $settle
} -ArgumentList (Join-Path $PSScriptRoot 'bench_load.ps1'), $BuildDir, $Settle

$samples = @('t_s,private_mb,working_set_mb,gpu_dedicated_mb,gpu_shared_mb,cpu_percent,gpu_engine_percent')
$start = Get-Date
$inv = [Globalization.CultureInfo]::InvariantCulture
$lastCpu = $null; $lastTime = $null
while ($job.State -eq 'Running') {
    Start-Sleep -Seconds 5
    $p = Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { continue }
    $gpu = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -ErrorAction SilentlyContinue |
           Where-Object { $_.Name -like "pid_$($p.Id)_*" }
    $dedicated = ($gpu | Measure-Object -Property DedicatedUsage -Sum).Sum / 1MB
    $shared = ($gpu | Measure-Object -Property SharedUsage -Sum).Sum / 1MB
    $engine = Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -ErrorAction SilentlyContinue |
              Where-Object { $_.Name -like "pid_$($p.Id)_*" }
    $gpuEngine = ($engine | Measure-Object -Property UtilizationPercentage -Maximum).Maximum
    $now = Get-Date
    $cpu = ''
    if ($lastCpu -ne $null) {
        $cpu = [string]::Format($inv, '{0:F1}', 100 * ($p.TotalProcessorTime - $lastCpu).TotalSeconds / ($now - $lastTime).TotalSeconds)
    }
    $lastCpu = $p.TotalProcessorTime; $lastTime = $now
    $samples += [string]::Format($inv, '{0:F0},{1:F0},{2:F0},{3:F0},{4:F0},{5},{6}', ($now - $start).TotalSeconds,
                                 $p.PrivateMemorySize64 / 1MB, $p.WorkingSet64 / 1MB, $dedicated, $shared, $cpu, $gpuEngine)
}
Receive-Job $job | Set-Content "$dest\bench.txt"
Remove-Job $job
$samples | Set-Content "$dest\resources.csv" -Encoding ascii
foreach ($f in $outputs) {
    if (Test-Path "$build\$f") { Copy-Item "$build\$f" "$dest\$f" -Force }
}
# The bench's final screenshot shows whether the run ended in the expected view.
Copy-Item (Join-Path $PSScriptRoot 'shot_bench.png') "$dest\shot.png" -Force -ErrorAction SilentlyContinue
Get-Content "$dest\bench.txt"
