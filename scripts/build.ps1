#requires -Version 5.1
<#
.SYNOPSIS
    Builds a Sprig release into dist\.

.DESCRIPTION
    1. cargo build --release -p sprig-app
    2. copies sprig.exe and WebView2Loader.dll into dist\

    The installer (crates\sprig-installer) is not built here.

    Needs the GNU Rust toolchain and MinGW-w64 (windres.exe, ar.exe) on PATH.
#>
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-gnu'
$release = Join-Path $root "target\$target\release"
$dist = Join-Path $root 'dist'

function Invoke-Cargo([string[]] $Arguments) {
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
    }
}

# webview2-com-sys links WebView2Loader.dll dynamically on the GNU target. The app build copies
# it next to sprig.exe; fall back to the newest copy in the webview2-com-sys build output.
function Find-WebView2Loader {
    $beside = Join-Path $release 'WebView2Loader.dll'
    if (Test-Path -LiteralPath $beside) {
        return $beside
    }
    # build\webview2-com-sys-<hash>\out, or build\webview2-com-sys\<hash>\out from Cargo 1.100 on.
    $found = Get-ChildItem -Path (Join-Path $release 'build') -Directory -Filter 'webview2-com-sys*' -ErrorAction SilentlyContinue |
        Get-ChildItem -Recurse -Filter 'WebView2Loader.dll' -ErrorAction SilentlyContinue |
        Where-Object { $_.Directory.Name -eq 'x64' -and $_.Directory.Parent.Name -eq 'out' } |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1
    if (-not $found) {
        throw "WebView2Loader.dll was not found next to sprig.exe or under $release\build\webview2-com-sys*"
    }
    return $found.FullName
}

if (-not (Get-Command windres.exe -ErrorAction SilentlyContinue)) {
    throw 'windres.exe is not on PATH. Add the MinGW-w64 bin folder (for example C:\mingw64\bin) to PATH.'
}

Push-Location $root
try {
    Invoke-Cargo @('build', '--release', '--target', $target, '-p', 'sprig-app')
    $app = Join-Path $release 'sprig.exe'
    if (-not (Test-Path -LiteralPath $app)) {
        throw "The app build did not produce $app"
    }
    $loader = Find-WebView2Loader

    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    # Windows refuses to overwrite an exe that is running or still mapped (an antivirus scan, a
    # process that just quit), but it allows a rename. Move the old one aside, then copy.
    $distApp = Join-Path $dist 'sprig.exe'
    Get-ChildItem -LiteralPath $dist -Filter 'sprig.exe.old*' | Remove-Item -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $distApp) {
        Move-Item -LiteralPath $distApp -Destination (Join-Path $dist ("sprig.exe.old-{0}" -f [DateTime]::Now.Ticks)) -Force
    }
    Copy-Item -LiteralPath $app -Destination $distApp -Force
    # Gone now unless something still holds it; then the next build removes it.
    Get-ChildItem -LiteralPath $dist -Filter 'sprig.exe.old*' | Remove-Item -Force -ErrorAction SilentlyContinue
    Copy-Item -LiteralPath $loader -Destination (Join-Path $dist 'WebView2Loader.dll') -Force

    Get-ChildItem -LiteralPath $dist | Format-Table Name, Length -AutoSize
}
finally {
    Pop-Location
}
