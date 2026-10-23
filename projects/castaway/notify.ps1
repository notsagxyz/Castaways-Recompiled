# Plays a Windows notification sound: Claude runs this when it is the user's turn to test.
$wav = "$env:WINDIR\Media\Windows Notify System Generic.wav"
if (-not (Test-Path $wav)) { $wav = "$env:WINDIR\Media\notify.wav" }
if (Test-Path $wav) {
    $player = New-Object System.Media.SoundPlayer $wav
    $player.PlaySync()
    $player.PlaySync()
} else {
    [System.Media.SystemSounds]::Exclamation.Play()
    Start-Sleep -Milliseconds 800
}
