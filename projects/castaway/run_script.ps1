# Launch CastawaysRecompiled.exe and run a timed script of key presses and window captures.
# Steps: "wait:<s>", "key:<name>", "hold:<name>:<ms>", "shot:<name>",
#        "move:<fx>:<fy>" (cursor to a fraction of the client area), "click" (left button).
param([string[]]$Steps, [string]$BuildDir = "native-build")
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public class RunW {
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint code, uint type);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  public struct POINT { public int X, Y; }
  public struct RECT { public int L, T, R, B; } }
"@
$vk = @{ enter=0x0D; space=0x20; back=0x08; up=0x26; down=0x28; left=0x25; right=0x27; a=0x41; b=0x42; c=0x43; z=0x5A; w=0x57; s=0x53; d=0x44; h=0x48; '1'=0x31; '2'=0x32; minus=0xBD; equals=0xBB }
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location "$root\$BuildDir"
$p = Start-Process -FilePath .\CastawaysRecompiled.exe -RedirectStandardOutput run.log -RedirectStandardError run.err -PassThru -NoNewWindow
function Press($code, $ms) {
  $h = $p.MainWindowHandle; [RunW]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 100
  $sc = [byte][RunW]::MapVirtualKey($code, 0); $ext = if ($code -ge 0x25 -and $code -le 0x28) { 1 } else { 0 }
  [RunW]::keybd_event([byte]$code, $sc, $ext, [UIntPtr]::Zero); Start-Sleep -Milliseconds $ms
  [RunW]::keybd_event([byte]$code, $sc, (2 -bor $ext), [UIntPtr]::Zero)
}
foreach ($step in $Steps) {
  $parts = $step.Split(':'); $p.Refresh()
  if ($p.HasExited) { Write-Output "exited early: $($p.ExitCode)"; break }
  switch ($parts[0]) {
    'wait' { Start-Sleep -Seconds ([double]$parts[1]) }
    'key'  { Press $vk[$parts[1]] 150; Write-Output "key $($parts[1])" }
    'hold' { Press $vk[$parts[1]] ([int]$parts[2]); Write-Output "hold $($parts[1])" }
    'move' {
      $h = $p.MainWindowHandle; [RunW]::SetForegroundWindow($h) | Out-Null
      $c = New-Object RunW+RECT; [RunW]::GetClientRect($h, [ref]$c) | Out-Null
      $pt = New-Object RunW+POINT; $pt.X = [int]($c.R * [double]$parts[1]); $pt.Y = [int]($c.B * [double]$parts[2])
      [RunW]::ClientToScreen($h, [ref]$pt) | Out-Null; [RunW]::SetCursorPos($pt.X, $pt.Y) | Out-Null
      Write-Output "move $($parts[1]),$($parts[2])" }
    'click' {
      [RunW]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
      [RunW]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Write-Output "click" }
    'shot' {
      $h = $p.MainWindowHandle; $r = New-Object RunW+RECT; [RunW]::GetWindowRect($h, [ref]$r) | Out-Null
      $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
      $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
      [RunW]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc)
      $bmp.Save("$PSScriptRoot\shot_$($parts[1]).png"); Write-Output "shot $($parts[1])" }
  }
}
Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
