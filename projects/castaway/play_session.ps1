# Interactive play session: launches WiiCompiled.exe with stdout/stderr logged
# and saves a window capture every -Interval seconds until the game is closed.
# Output: projects\castaway\session\ (run.log, run.err, cap_NNNN.png)
param([int]$Interval = 10)
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class PlayW { [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
public struct RECT { public int L, T, R, B; } }
"@
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$out = Join-Path $PSScriptRoot "session"
if (Test-Path $out) { Remove-Item "$out\*" -Force }
New-Item -ItemType Directory -Force $out | Out-Null
Set-Location "$root\native-build"
$p = Start-Process -FilePath .\WiiCompiled.exe -RedirectStandardOutput "$out\run.log" -RedirectStandardError "$out\run.err" -PassThru
$n = 0
while (-not $p.HasExited) {
    Start-Sleep -Seconds $Interval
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
