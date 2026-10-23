# Incremental rebuild of CastawaysRecompiled.exe and a time-boxed boot test.
# Usage: powershell -ExecutionPolicy Bypass -File projects\castaway\build_and_run.ps1 [-Seconds 45]
param([int]$Seconds = 45)
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
cmd /c "$root\build_castaway.bat" *> "$PSScriptRoot\build.log"
$errors = Select-String -Path "$PSScriptRoot\build.log" -Pattern "FAILED:| error: " -CaseSensitive | Select-Object -First 15
if ($errors) { $errors | ForEach-Object { $_.Line }; Write-Output "BUILD FAILED"; exit 1 }
Set-Location "$root\native-build"
$p = Start-Process -FilePath .\CastawaysRecompiled.exe -RedirectStandardOutput run.log -RedirectStandardError run.err -PassThru -NoNewWindow
if (-not $p.WaitForExit($Seconds * 1000)) { Stop-Process -Id $p.Id -Force; Write-Output "STILL RUNNING after $Seconds s (killed)" }
else { Write-Output "exited: $($p.ExitCode)" }
