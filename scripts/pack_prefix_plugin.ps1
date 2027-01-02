#requires -Version 7.0
# Build the Prefix Manager tool plugin zip: <release>/prefix-manager-plugin.zip
# Archive layout matches MOSSC tool-plugin installation conventions:
#   prefix-manager/plugin.toml
#   prefix-manager/prefix-manager.exe
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
$exe = Join-Path $release 'prefix-manager.exe'
$manifest = Join-Path $root 'crates\mossc-ui\src\bin\prefix_manager\plugin.toml'

if (-not (Test-Path -LiteralPath $exe)) {
    throw "Missing prefix-manager binary: $exe"
}
if (-not (Test-Path -LiteralPath $manifest)) {
    throw "Missing plugin manifest: $manifest"
}

$output = Join-Path $release 'prefix-manager-plugin.zip'
if (Test-Path -LiteralPath $output) {
    Remove-Item -LiteralPath $output -Force
}

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [System.IO.Compression.ZipFile]::Open($output, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    [void]$archive.CreateEntry('prefix-manager/')

    $manifestEntry = $archive.CreateEntry('prefix-manager/plugin.toml')
    $entryStream = $manifestEntry.Open()
    try {
        $bytes = [System.IO.File]::ReadAllBytes($manifest)
        $entryStream.Write($bytes, 0, $bytes.Length)
    } finally {
        $entryStream.Dispose()
    }

    $exeEntry = $archive.CreateEntry('prefix-manager/prefix-manager.exe', [System.IO.Compression.CompressionLevel]::Optimal)
    $entryStream = $exeEntry.Open()
    $sourceStream = [System.IO.File]::OpenRead($exe)
    try {
        $sourceStream.CopyTo($entryStream)
    } finally {
        $sourceStream.Dispose()
        $entryStream.Dispose()
    }
} finally {
    $archive.Dispose()
}

$outputInfo = Get-Item -LiteralPath $output
Write-Output ("Created plugin zip: {0} ({1:N0} bytes)" -f $outputInfo.FullName, $outputInfo.Length)
