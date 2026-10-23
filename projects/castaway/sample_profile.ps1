# Poor man's sampling profiler: attaches lldb to CastawaysRecompiled.exe every few seconds
# and records every thread's backtrace with a unix timestamp, until the game exits.
param([int]$Interval = 3, [int]$Frames = 14)
$lldb = "E:\SimsPort\wiicompiled\toolchain\llvm-mingw\bin\lldb.exe"
$out = Join-Path $PSScriptRoot "session\samples.txt"
Set-Content -Path "$PSScriptRoot\lldb_sample.txt" -Value "bt all`nprocess detach`nquit" -Encoding ascii
"" | Set-Content $out
while ($true) {
    $p = Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { Start-Sleep -Seconds 2; if (-not (Get-Process CastawaysRecompiled -ErrorAction SilentlyContinue)) { break } else { continue } }
    $t = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    "=== SAMPLE t=$t" | Add-Content $out
    & $lldb -p $p.Id -s "$PSScriptRoot\lldb_sample.txt" 2>&1 | Add-Content $out
    Start-Sleep -Seconds $Interval
}
