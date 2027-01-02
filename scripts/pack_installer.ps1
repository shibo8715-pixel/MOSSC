#requires -Version 7.0
# Append application binaries to the installer exe to produce one self-contained setup file.
# Payload format matches crates/mossc-installer/src/payload.rs:
#   entry = u32 name_len (LE) + UTF-8 relative path + u64 data_len (LE) + raw bytes
#   footer = ASCII "MOSSCPK1" + u64 total payload length (LE)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
$usvfs = Join-Path $root 'third_party\parallel-usvfs\prebuilt\v1.1.0-portable'

$entries = @(
    [pscustomobject]@{ Name = 'mossc-ui.exe'; Path = Join-Path $release 'mossc-ui.exe' }
    [pscustomobject]@{ Name = 'prefix-manager.exe'; Path = Join-Path $release 'prefix-manager.exe' }
    [pscustomobject]@{ Name = 'tools/mossc-cli.exe'; Path = Join-Path $release 'mossc-cli.exe' }
    [pscustomobject]@{ Name = 'tools/uninstall.exe'; Path = Join-Path $release 'mossc-uninstaller.exe' }
    [pscustomobject]@{ Name = 'tools/usvfs/usvfs_x64.dll'; Path = Join-Path $usvfs 'usvfs_x64.dll' }
    [pscustomobject]@{ Name = 'tools/usvfs/usvfs_x86.dll'; Path = Join-Path $usvfs 'usvfs_x86.dll' }
    [pscustomobject]@{ Name = 'tools/usvfs/usvfs_proxy_x64.exe'; Path = Join-Path $usvfs 'usvfs_proxy_x64.exe' }
    [pscustomobject]@{ Name = 'tools/usvfs/usvfs_proxy_x86.exe'; Path = Join-Path $usvfs 'usvfs_proxy_x86.exe' }
    [pscustomobject]@{ Name = 'tools/LICENSE.txt'; Path = Join-Path $root 'LICENSE' }
)

$setupSource = Join-Path $release 'mossc-wizard.exe'
if (-not (Test-Path -LiteralPath $setupSource)) {
    throw "Missing installer binary: $setupSource"
}
$missing = $entries | Where-Object { -not (Test-Path -LiteralPath $_.Path) }
if ($missing) {
    throw "Missing payload file(s): $($missing.Path -join ', ')"
}

$output = Join-Path $release 'MOSSC-Setup.exe'
if (Test-Path -LiteralPath $output) {
    Remove-Item -LiteralPath $output -Force
}
Copy-Item -LiteralPath $setupSource -Destination $output

$utf8 = [System.Text.UTF8Encoding]::new($false)
[uint64]$payloadLength = 0
$stream = [System.IO.File]::Open($output, [System.IO.FileMode]::Append, [System.IO.FileAccess]::Write)
try {
    foreach ($entry in $entries) {
        $nameBytes = $utf8.GetBytes([string]$entry.Name)
        $dataBytes = [System.IO.File]::ReadAllBytes([string]$entry.Path)
        $nameLength = [BitConverter]::GetBytes([uint32]$nameBytes.Length)
        $dataLength = [BitConverter]::GetBytes([uint64]$dataBytes.Length)
        $stream.Write($nameLength, 0, $nameLength.Length)
        $stream.Write($nameBytes, 0, $nameBytes.Length)
        $stream.Write($dataLength, 0, $dataLength.Length)
        $stream.Write($dataBytes, 0, $dataBytes.Length)
        $payloadLength += [uint64](4 + $nameBytes.Length + 8 + $dataBytes.Length)
        Write-Output ("  + {0} ({1:N0} bytes)" -f $entry.Name, $dataBytes.Length)
    }
    $magic = $utf8.GetBytes('MOSSCPK1')
    $lengthBytes = [BitConverter]::GetBytes([uint64]$payloadLength)
    $stream.Write($magic, 0, $magic.Length)
    $stream.Write($lengthBytes, 0, $lengthBytes.Length)
} finally {
    $stream.Dispose()
}

$outputInfo = Get-Item -LiteralPath $output
Write-Output ("Created setup: {0} ({1:N0} bytes, payload {2:N0} bytes)" -f $outputInfo.FullName, $outputInfo.Length, $payloadLength)

# Headless self-check: parse embedded payload only; no window, no disk writes.
$verify = Start-Process -FilePath $output -ArgumentList '--verify-payload' -Wait -PassThru -WindowStyle Hidden
if ($verify.ExitCode -ne 0) {
    throw "Embedded payload verification failed (exit code $($verify.ExitCode))"
}
Write-Output 'Embedded payload verification passed.'
