param([switch]$Release)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

$profileDir = if ($Release) { "release" } else { "debug" }
$buildArgs = @("build", "--offline")
if ($Release) { $buildArgs += "--release" }

& cargo @buildArgs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$dll = Join-Path $root "vendor\mpv\libmpv-2.dll"
$targetDir = Join-Path $root "target\$profileDir"
$targetDll = Join-Path $targetDir "libmpv-2.dll"
if ((Test-Path -LiteralPath $dll) -and -not (Test-Path -LiteralPath $targetDll)) {
    Copy-Item -LiteralPath $dll -Destination $targetDll
}

& (Join-Path $targetDir "music-one.exe")
