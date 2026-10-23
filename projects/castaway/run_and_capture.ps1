# Launch CastawaysRecompiled.exe, save window captures at the given seconds, then kill it.
param([int[]]$At = @(15, 30, 45))
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class CapW { [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
public struct RECT { public int L, T, R, B; } }
"@
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location "$root\native-build"
$p = Start-Process -FilePath .\CastawaysRecompiled.exe -RedirectStandardOutput run.log -RedirectStandardError run.err -PassThru -NoNewWindow
$elapsed = 0
foreach ($t in $At) {
    Start-Sleep -Seconds ($t - $elapsed); $elapsed = $t
    $p.Refresh(); if ($p.HasExited) { Write-Output "exited early: $($p.ExitCode)"; break }
    $h = $p.MainWindowHandle; if ($h -eq 0) { Write-Output "no window at $t s"; continue }
    $r = New-Object CapW+RECT; [CapW]::GetWindowRect($h, [ref]$r) | Out-Null
    $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
    [CapW]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc)
    $bmp.Save("$PSScriptRoot\shot_$t.png"); Write-Output "saved shot_$t.png"
}
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
