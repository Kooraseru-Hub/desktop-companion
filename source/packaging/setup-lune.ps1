$ErrorActionPreference = 'Stop'
switch ($env:RUNNER_ARCH) {
  X64 {
    $platform = 'windows-x86_64'
    $sha256 = 'ad0305f5cc6d7ff20996644b40bf7de0de613812f431ca241456e16f9fc89cda'
  }
  ARM64 {
    $platform = 'windows-aarch64'
    $sha256 = 'b98bc49ded9183951c1d01b428872cd8ce518f200b48824ea3b31e3d7dec28ae'
  }
  default { throw "Unsupported Windows runner architecture $env:RUNNER_ARCH" }
}
$destination = Join-Path $env:RUNNER_TEMP 'lune'
New-Item -ItemType Directory -Path $destination -Force | Out-Null
$archive = Join-Path $destination 'lune.zip'
Invoke-WebRequest -Uri "https://github.com/lune-org/lune/releases/download/v0.10.5/lune-0.10.5-$platform.zip" -OutFile $archive -MaximumRetryCount 3
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash -ine $sha256) {
  throw "Lune archive checksum mismatch for $platform"
}
Expand-Archive -LiteralPath $archive -DestinationPath $destination -Force
Add-Content -LiteralPath $env:GITHUB_PATH -Value $destination
