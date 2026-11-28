# Builds a release into Launcher\dist\v<version>\ (the version comes from Cargo.toml):
#
#   castaways-recompiled-source-v<version>.zip  the repository at HEAD (without the launcher's own
#                                               sources) plus the prebuilt translator, so players
#                                               only need the .NET runtime
#   CastawaysLauncher.exe                       built with that zip's SHA-256 and size pinned in
#   SHA256SUMS.txt                              both files' SHA-256, read by older launchers
#
# Publish the three files as GitHub release v<version>, with the changes as its notes:
#   gh release create v<version> <the three files> --title "v<version>" --notes-file notes.md
# Every launcher already out there finds it on its next start.
[CmdletBinding()]
param(
    # Build from uncommitted changes (for a local test only, never for a published release).
    [switch]$AllowDirty
)

$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$repo = (Resolve-Path (Join-Path $here '..\..')).Path
$version = ([regex]::Match((Get-Content -Raw (Join-Path $here 'Cargo.toml')), '(?m)^version = "([^"]+)"')).Groups[1].Value
if (-not $version) { throw 'No version in Cargo.toml.' }
if (-not $AllowDirty -and (git -C $repo status --porcelain)) {
    throw 'The working tree has uncommitted changes: commit them first (or pass -AllowDirty for a local test).'
}

$out = Join-Path $repo "Launcher\dist\v$version"
if (Test-Path -LiteralPath $out) { Remove-Item -LiteralPath $out -Recurse -Force }
$staging = Join-Path $out 'source'
New-Item -ItemType Directory -Force $staging | Out-Null

# 1. The tracked files at HEAD. The launcher's sources are not needed to build the game.
$tarball = Join-Path $out 'source.tar'
git -C $repo archive --format=tar -o $tarball HEAD
if ($LASTEXITCODE -ne 0) { throw 'git archive failed.' }
tar -x -f $tarball -C $staging
if ($LASTEXITCODE -ne 0) { throw 'Unpacking the archive failed.' }
Remove-Item -LiteralPath $tarball
Remove-Item -LiteralPath (Join-Path $staging 'Launcher') -Recurse -Force

# 2. The translator, prebuilt (framework-dependent .NET 8; the launcher runs it with roll-forward).
# No PDBs and the build folder mapped to a fixed path: the same sources give byte-identical DLLs,
# so an update that does not touch the translator does not make the launcher translate again.
$translator = Join-Path $staging 'translator\src\Translator.Cli\bin\Release\net8.0'
dotnet build (Join-Path $staging 'translator\src\Translator.Cli\Translator.Cli.csproj') -c Release --nologo -v quiet `
    -p:DebugType=none "-p:PathMap=$staging=/src" -o $translator
if ($LASTEXITCODE -ne 0) { throw 'Building the translator failed.' }
Get-ChildItem -LiteralPath $staging -Recurse -Directory -Filter obj | Remove-Item -Recurse -Force

# 3. The source package (bsdtar writes a zip because of the extension).
$zipName = "castaways-recompiled-source-v$version.zip"
$zip = Join-Path $out $zipName
$top = Get-ChildItem -LiteralPath $staging -Name -Force
tar -a -c -f $zip -C $staging @top
if ($LASTEXITCODE -ne 0) { throw 'Creating the source package failed.' }
Remove-Item -LiteralPath $staging -Recurse -Force
$zipHash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
$zipSize = (Get-Item -LiteralPath $zip).Length

# 4. The launcher, with the source package pinned (cargo rebuilds when these change).
$env:CASTAWAYS_SOURCE_SHA256 = $zipHash
$env:CASTAWAYS_SOURCE_SIZE = "$zipSize"
try {
    & (Join-Path $here 'build.ps1')
} finally {
    Remove-Item Env:CASTAWAYS_SOURCE_SHA256, Env:CASTAWAYS_SOURCE_SIZE -ErrorAction SilentlyContinue
}
$exe = Join-Path $out 'CastawaysLauncher.exe'
Copy-Item -LiteralPath (Join-Path $here 'target\x86_64-pc-windows-gnullvm\release\CastawaysLauncher.exe') -Destination $exe
$exeHash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash.ToLowerInvariant()

# 5. Checksums, in the sha256sum format.
$sums = "$exeHash  CastawaysLauncher.exe`n$zipHash  $zipName`n"
[IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), $sums)

Write-Host "Release v$version in $out"
Get-ChildItem -LiteralPath $out | ForEach-Object { Write-Host ("  {0,-48} {1,12:N0} bytes" -f $_.Name, $_.Length) }
