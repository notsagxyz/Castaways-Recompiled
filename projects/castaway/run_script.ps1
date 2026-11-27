# Launch CastawaysRecompiled.exe and run a timed script of key presses and window captures.
# Steps: "wait:<s>", "key:<name>", "hold:<name>:<ms>", "shot:<name>",
#        "move:<fx>:<fy>" (cursor to a fraction of the client area), "click" (left button),
#        "enter-game:<timeout s>" (drive the boot screens with the mouse until the saved game is
#        loaded; stops the script if that fails), "wait-island:<timeout s>" (wait for the island
#        without any input, for runs with CASTAWAY_BENCH_AUTOLOAD=1).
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
# A frame log left by the previous run would read as "island reached" before this one starts.
Remove-Item frametimes.csv -ErrorAction SilentlyContinue
$p = Start-Process -FilePath .\CastawaysRecompiled.exe -RedirectStandardOutput run.log -RedirectStandardError run.err -PassThru -NoNewWindow
function Press($code, $ms) {
  $h = $p.MainWindowHandle; [RunW]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 100
  $sc = [byte][RunW]::MapVirtualKey($code, 0); $ext = if ($code -ge 0x25 -and $code -le 0x28) { 1 } else { 0 }
  [RunW]::keybd_event([byte]$code, $sc, $ext, [UIntPtr]::Zero); Start-Sleep -Milliseconds $ms
  [RunW]::keybd_event([byte]$code, $sc, (2 -bor $ext), [UIntPtr]::Zero)
}
function Capture() {
  $h = $p.MainWindowHandle; $r = New-Object RunW+RECT; [RunW]::GetWindowRect($h, [ref]$r) | Out-Null
  $bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
  $g = [System.Drawing.Graphics]::FromImage($bmp); $hdc = $g.GetHdc()
  [RunW]::PrintWindow($h, $hdc, 2) | Out-Null; $g.ReleaseHdc($hdc); $g.Dispose()
  return $bmp
}
function Pixels($bmp, $points) {
  foreach ($pt in $points) { $bmp.GetPixel([int]($bmp.Width * $pt[0]), [int]($bmp.Height * $pt[1])) }
}
function MoveClick($fx, $fy) {
  $h = $p.MainWindowHandle; [RunW]::SetForegroundWindow($h) | Out-Null
  $c = New-Object RunW+RECT; [RunW]::GetClientRect($h, [ref]$c) | Out-Null
  $pt = New-Object RunW+POINT; $pt.X = [int]($c.R * $fx); $pt.Y = [int]($c.B * $fy)
  [RunW]::ClientToScreen($h, [ref]$pt) | Out-Null; [RunW]::SetCursorPos($pt.X, $pt.Y) | Out-Null
  Start-Sleep -Milliseconds 300
  [RunW]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
  [RunW]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}
# Which boot screen is showing, from a few pixels (positions are fractions of the window, so any
# window size works): 'loading' (plain beige), 'dialog' ("Load saved game data?" white title box),
# 'menu' (the grey wooden "Continue Game" / "Start New Game" signs) or 'other'.
function Classify($bmp) {
  $wide = Pixels $bmp @(@(0.1, 0.1), @(0.5, 0.3), @(0.9, 0.5), @(0.3, 0.9))
  if (@($wide | Where-Object { [math]::Abs($_.R - 217) -le 6 -and [math]::Abs($_.G - 213) -le 6 -and [math]::Abs($_.B - 188) -le 6 }).Count -eq 4) { return 'loading' }
  $title = Pixels $bmp @(@(0.56, 0.385), @(0.60, 0.385), @(0.64, 0.385), @(0.67, 0.385), @(0.56, 0.425), @(0.60, 0.425), @(0.64, 0.425), @(0.67, 0.425))
  if (@($title | Where-Object { $_.R -ge 240 -and $_.G -ge 240 -and $_.B -ge 240 }).Count -eq 8) { return 'dialog' }
  $signs = Pixels $bmp @(@(0.52, 0.585), @(0.57, 0.585), @(0.62, 0.585), @(0.66, 0.585), @(0.52, 0.67), @(0.57, 0.67), @(0.62, 0.67), @(0.66, 0.67), @(0.52, 0.80), @(0.58, 0.80), @(0.64, 0.80))
  $grey = @($signs | Where-Object { $_.R -ge 120 -and $_.R -le 245 -and $_.B -ge 100 -and $_.R -ge $_.G - 5 -and $_.R - $_.B -le 45 })
  if ($grey.Count -ge 10) { return 'menu' }
  return 'other'
}
# Draw count of the last logged frame, or -1 before the log has rows.
function LastDraws() {
  if (-not (Test-Path frametimes.csv)) { return -1 }
  $last = Get-Content frametimes.csv -Tail 1
  if (-not $last) { return -1 }
  $fields = $last.Split(',')
  if ($fields.Count -ge 3 -and $fields[2] -match '^\d+$') { return [int]$fields[2] }
  return -1
}
function IslandReached() { return (LastDraws) -ge 1500 }
# Drives the boot screens until the saved game's island is on screen: Enter through the language,
# logo and "Press the A Button" screens, "Yes" on "Load saved game data?", "Continue Game" in the
# main menu once its signs have stopped moving (two matching captures in a row). Needs
# CASTAWAY_FRAMETIME_LOG=1, whose draw count tells when the island is drawn.
function EnterGame($timeout) {
  $deadline = (Get-Date).AddSeconds($timeout); $seenDialog = $false; $lastState = ''
  while ((Get-Date) -lt $deadline) {
    $p.Refresh(); if ($p.HasExited) { return 'exited' }
    if (IslandReached) { return 'island' }
    if ($p.MainWindowHandle -eq [IntPtr]::Zero) { Start-Sleep -Seconds 1; continue }
    $bmp = Capture; $state = Classify $bmp; $bmp.Dispose()
    # Click only while the frame log shows a menu-sized scene: the island streaming in (draws
    # climbing past ~900) can look like the menu's grey signs, and a click there sends the sim
    # walking and changes the benchmark view.
    $menuScene = (LastDraws) -lt 900
    switch ($state) {
      'dialog' { if ($menuScene) { MoveClick 0.497 0.503; $seenDialog = $true; $script:enterLog += 'dialog: Yes' } }
      'menu' { if ($menuScene -and $lastState -eq 'menu') { MoveClick 0.59 0.63; $script:enterLog += 'menu: Continue Game' } }
      'other' { if (-not $seenDialog) { Press $vk['enter'] 150 } }
    }
    $lastState = $state
    Start-Sleep -Seconds 2
  }
  return 'timeout'
}
$abort = $false
foreach ($step in $Steps) {
  if ($abort) { break }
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
    'wait-island' {
      # With CASTAWAY_BENCH_AUTOLOAD=1 the runtime presses A by itself; this only waits.
      $deadline = (Get-Date).AddSeconds([double]$parts[1]); $result = 'timeout'
      while ((Get-Date) -lt $deadline) {
        $p.Refresh(); if ($p.HasExited) { $result = 'exited'; break }
        if (IslandReached) { $result = 'island'; break }
        Start-Sleep -Milliseconds 500
      }
      Write-Output "wait-island: $result"; $abort = $result -ne 'island' }
    'enter-game' { $script:enterLog = @(); $result = EnterGame ([double]$parts[1])
                   $script:enterLog | ForEach-Object { Write-Output $_ }; Write-Output "enter-game: $result"
                   $abort = $result -ne 'island' }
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
