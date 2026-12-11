param(
    [Parameter(Mandatory=$true)][string]$Executable,
    [Parameter(Mandatory=$true)][string]$WorkingDirectory,
    [Parameter(Mandatory=$true)][int]$Seconds,
    [switch]$StaticPose,
    [switch]$GpuCounters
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
$series = [System.Collections.Generic.List[object]]::new()
$gpu = [System.Collections.Generic.List[object]]::new()
$nextGpuMs = 0.0
$gpuError = $null
try {
    while (-not $process.HasExited) {
        if ($clock.Elapsed.TotalSeconds -gt ($Seconds + 90)) { throw 'Desktop profile timed out' }
        $process.Refresh()
        try {
            $maxWorkingSet = [Math]::Max($maxWorkingSet, $process.WorkingSet64)
            $maxPrivate = [Math]::Max($maxPrivate, $process.PrivateMemorySize64)
            $cpuMs = $process.TotalProcessorTime.TotalMilliseconds
            $samples++
            $series.Add([ordered]@{
                elapsed_ms = $clock.Elapsed.TotalMilliseconds
                working_set_bytes = $process.WorkingSet64
                private_bytes = $process.PrivateMemorySize64
                cpu_ms = $cpuMs
            })
        } catch {
            if (-not $process.HasExited) { throw }
        }
        if ($GpuCounters -and -not $gpuError -and $clock.Elapsed.TotalMilliseconds -ge $nextGpuMs) {
            $nextGpuMs = $clock.Elapsed.TotalMilliseconds + 1000
            try {
                $prefix = "pid_$($process.Id)_"
                $engines = @(Get-CimInstance -ClassName Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE '$prefix%'" -OperationTimeoutSec 3 |
                    Where-Object { $_.Name.StartsWith($prefix) })
                if ($engines.Count -gt 0) {
                    $values = @($engines | ForEach-Object { [ordered]@{ engine = $_.Name; percent = [double]$_.UtilizationPercentage } })
                    $gpu.Add([ordered]@{ elapsed_ms = $clock.Elapsed.TotalMilliseconds; engines = $values })
                }
            } catch {
                $gpuError = $_.Exception.Message
            }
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
        series = $series
        gpu_requested = [bool]$GpuCounters
        gpu_error = $gpuError
        gpu_samples = $gpu
    } | ConvertTo-Json -Depth 8 -Compress | Set-Content -LiteralPath (Join-Path $WorkingDirectory 'process.json') -Encoding utf8
} finally {
    if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit() }
    $process.Dispose()
}
