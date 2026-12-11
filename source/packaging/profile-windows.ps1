param(
    [Parameter(Mandatory=$true)][string]$Executable,
    [Parameter(Mandatory=$true)][string]$WorkingDirectory,
    [Parameter(Mandatory=$true)][int]$Seconds,
    [switch]$StaticPose
)
$ErrorActionPreference = 'Stop'
$arguments = @('--run-for', [string]$Seconds, '--capture', 'frame.png')
if ($StaticPose) { $arguments += '--tpose' }
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = Start-Process -FilePath $Executable -ArgumentList $arguments -WorkingDirectory $WorkingDirectory -PassThru -RedirectStandardOutput (Join-Path $WorkingDirectory 'stdout.log') -RedirectStandardError (Join-Path $WorkingDirectory 'stderr.log')
$maxWorkingSet = 0L
$maxPrivate = 0L
$cpuMs = 0.0
$samples = 0
try {
    while (-not $process.HasExited) {
        if ($clock.Elapsed.TotalSeconds -gt ($Seconds + 90)) { throw 'Desktop profile timed out' }
        $process.Refresh()
        try {
            $maxWorkingSet = [Math]::Max($maxWorkingSet, $process.WorkingSet64)
            $maxPrivate = [Math]::Max($maxPrivate, $process.PrivateMemorySize64)
            $cpuMs = $process.TotalProcessorTime.TotalMilliseconds
            $samples++
        } catch {
            if (-not $process.HasExited) { throw }
        }
        Start-Sleep -Milliseconds 250
    }
    $process.WaitForExit()
    if ($process.ExitCode -ne 0) { throw "Desktop companion exited with $($process.ExitCode)" }
    try { $cpuMs = $process.TotalProcessorTime.TotalMilliseconds } catch {}
    $elapsed = $clock.Elapsed.TotalMilliseconds
    if ($samples -lt 2 -or $maxWorkingSet -le 0 -or $maxPrivate -le 0 -or $cpuMs -le 0) {
        throw 'Incomplete process telemetry'
    }
    [ordered]@{
        elapsed_ms = $elapsed
        cpu_ms = $cpuMs
        cpu_one_core_percent = 100.0 * $cpuMs / $elapsed
        sampled_peak_working_set_bytes = $maxWorkingSet
        sampled_peak_private_bytes = $maxPrivate
        samples = $samples
    } | ConvertTo-Json -Compress | Set-Content -LiteralPath (Join-Path $WorkingDirectory 'process.json') -Encoding utf8
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
}
