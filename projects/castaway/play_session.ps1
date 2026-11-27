# Interactive play session: launches CastawaysRecompiled.exe with stdout/stderr logged
# and saves a window capture every -Interval seconds until the game is closed.
# Output: projects\castaway\session\ (run.log, run.err, cap_NNNN.png)
# Press F8 in the game to save a burst of ~40 back-to-back captures (burst_N_MM.png).
# -NativeHz 100 runs the game at 100 FPS instead of 50.
# -BuildDir native-build-pgo runs the PGO-instrumented build; its profile lands in pgo\.
param([int]$Interval = 10, [int]$NativeHz = 0, [string]$BuildDir = "native-build")
if ($NativeHz -gt 0) { $env:CASTAWAY_NATIVE_HZ = "$NativeHz" } else { Remove-Item Env:CASTAWAY_NATIVE_HZ -ErrorAction SilentlyContinue }
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class PlayW { [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
[DllImport("user32.dll")] public static extern short GetAsyncKeyState(int vk);
public struct RECT { public int L, T, R, B; } }
"@
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$out = Join-Path $PSScriptRoot "session"
if (Test-Path $out) { Remove-Item "$out\*" -Force }
New-Item -ItemType Directory -Force $out | Out-Null
Set-Location "$root\$BuildDir"
if ($BuildDir -ne "native-build") {
    New-Item -ItemType Directory -Force "$root\pgo" | Out-Null
    # No %m: the game's periodic dumps are cumulative, so merging each one again inflated counts.
    $env:LLVM_PROFILE_FILE = "$root\pgo\castaway-%p.profraw"
}
$p = Start-Process -FilePath .\CastawaysRecompiled.exe -RedirectStandardOutput "$out\run.log" -RedirectStandardError "$out\run.err" -PassThru
function Capture($h, $path) {
    $r = New-Object PlayW+RECT; [PlayW]::GetWindowRect($h, [ref]$r) | Out-Null
    if ($r.R - $r.L -le 0) { return }
    $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
    [PlayW]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc)
    $bmp.Save($path); $bmp.Dispose(); $g.Dispose()
}
$n = 0; $burst = 0; $nextShot = (Get-Date).AddSeconds($Interval)
while (-not $p.HasExited) {
    Start-Sleep -Milliseconds 50
    $p.Refresh(); if ($p.HasExited) { break }
    if (([PlayW]::GetAsyncKeyState(0x77) -band 0x8000) -ne 0) {
        $h = $p.MainWindowHandle
        for ($i = 0; $i -lt 40; $i++) { Capture $h ("$out\burst_{0}_{1:D2}.png" -f $burst, $i) }
        $burst++
        while (([PlayW]::GetAsyncKeyState(0x77) -band 0x8000) -ne 0) { Start-Sleep -Milliseconds 50 }
        continue
    }
    if ((Get-Date) -lt $nextShot) { continue }
    $nextShot = (Get-Date).AddSeconds($Interval)
    $p.Refresh(); if ($p.HasExited) { break }
    $h = $p.MainWindowHandle; if ($h -eq 0) { continue }
    $r = New-Object PlayW+RECT; [PlayW]::GetWindowRect($h, [ref]$r) | Out-Null
    if ($r.R - $r.L -le 0) { continue }
    $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
    [PlayW]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc)
    $bmp.Save(("$out\cap_{0:D4}.png" -f $n)); $bmp.Dispose(); $g.Dispose(); $n++
}
Write-Output "game exited with code $($p.ExitCode) after $n captures"
