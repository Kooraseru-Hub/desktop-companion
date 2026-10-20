$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

if (-not $IsWindows) {
    throw 'Windows application CI requires a native Windows runner.'
}

$repositoryRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
Set-Location -LiteralPath $repositoryRoot
$env:CARGO_TARGET_DIR = Join-Path $repositoryRoot 'build/target'
$env:CARGO_BUILD_JOBS = '2'

function Invoke-Cargo {
    param([string[]] $CargoArguments)
    & cargo @CargoArguments
    if ($LASTEXITCODE -ne 0) { throw "cargo failed with exit code $LASTEXITCODE" }
}

Invoke-Cargo -CargoArguments @('fmt', '--manifest-path', 'src/Cargo.toml', '--check')
Invoke-Cargo -CargoArguments @('fmt', '--manifest-path', 'src/platform/windows-host/Cargo.toml', '--check')
Invoke-Cargo -CargoArguments @('test', '--locked', '--manifest-path', 'src/platform/windows-host/Cargo.toml')
Invoke-Cargo -CargoArguments @('clippy', '--locked', '--manifest-path', 'src/platform/windows-host/Cargo.toml', '--all-targets', '--', '-D', 'warnings')
Invoke-Cargo -CargoArguments @('test', '--locked', '--manifest-path', 'src/Cargo.toml')
Invoke-Cargo -CargoArguments @('clippy', '--locked', '--manifest-path', 'src/Cargo.toml', '--all-targets', '--', '-D', 'warnings')
Invoke-Cargo -CargoArguments @('build', '--locked', '--manifest-path', 'src/Cargo.toml', '--release', '--bin', 'desktop-companion')

$executable = Join-Path $env:CARGO_TARGET_DIR 'release/desktop-companion.exe'
$probe = Start-Process -FilePath $executable -ArgumentList '--windows-host-check' -WindowStyle Hidden -Wait -PassThru
if ($probe.ExitCode -ne 0) { throw "Native Windows host check failed: $($probe.ExitCode)" }

$outputDirectory = Join-Path $repositoryRoot 'build/distribution/bin'
New-Item -ItemType Directory -Force -Path $outputDirectory | Out-Null
Copy-Item -LiteralPath $executable -Destination (Join-Path $outputDirectory 'desktop-companion.exe')
