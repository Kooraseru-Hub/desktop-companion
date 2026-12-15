# Windows 11 acceptance matrix

Do not mark a check passed until its evidence exists for the stated architecture.
Windows Server 2025 can establish native x64 compilation and package behavior, not
interactive Windows 11 compatibility.

| Check | ARM64 | x64 | Evidence |
| --- | --- | --- | --- |
| Native compiler, Clippy, workspace tests | Pending | Pending | CI logs |
| Correct PE machine type and package resource hashes | Pending | Pending | Native package job |
| Packaged factory model loads from a different working directory | Pending | Pending | Native package job |
| Preferences persist across process restarts | Pending | Pending | Native package job |
| Portable ZIP runs without development tools or a preinstalled VC redistributable | Pending | Pending | Clean Windows 11 desktop |
| Factory model first transparent frame and idle animation | Pending | Pending | Bounded desktop benchmark, capture PNG |
| Walking/roaming, position and bounds | Pending | Pending | Desktop observation, roaming benchmark |
| Tray controls, visibility, exit and settings | Pending | Pending | Desktop observation |
| Mouse tracking on and off | Pending | Pending | Desktop observation |
| Multiple monitors, mixed DPI and negative monitor coordinates | Pending | Pending | Desktop observation |
| Repeated model loading and long-running resource stability | Pending | Pending | Desktop soak test |
| Equivalent ARM64/x64 behavior | Pending | Pending | Both native Windows 11 sessions |

## Local desktop profile

Use a native Node.js 24 installation, PowerShell 7 and Git on each physical
Windows 11 desktop. Download the matching ZIP from a passing #17 workflow run.
Run these commands from the repository root in PowerShell, with the ZIP in
the Downloads folder. The package may record the PR merge commit that Actions
built. Check out that revision for the test harness.

```powershell
$hostId = if ((node -p process.arch) -eq 'arm64') { 'windows-arm64' } else { 'windows-x64' }
$zip = Join-Path $HOME "Downloads/$hostId.zip"
$package = "build/acceptance-$hostId/package"
Expand-Archive -LiteralPath $zip -DestinationPath $package
$revision = (Get-Content "$package/share/desktop-companion/build.json" -Raw | ConvertFrom-Json).revision
git fetch origin refs/pull/17/merge
git switch --detach $revision
$env:MEASURED_SHA = $revision
$architecture = if ($hostId -eq 'windows-arm64') { 'aarch64' } else { 'x86_64' }
node source/packaging/test-windows.cjs $package $architecture "build/acceptance-$hostId/probe" $zip
if ($LASTEXITCODE -ne 0) { throw "Package verification failed" }
foreach ($scenario in @('static', 'idle', 'roaming', 'gpu')) {
    node source/packaging/benchmark-windows.cjs $package "build/acceptance-$hostId/$scenario" $revision $scenario 5 30
    if ($LASTEXITCODE -ne 0) { throw "$scenario benchmark failed" }
}
node source/packaging/benchmark-windows.cjs $package "build/acceptance-$hostId/soak" $revision soak 1 900
```

After each automatic run, open the packaged executable normally and test the
manual acceptance rows above. Verify that enabling mouse tracking follows the
pointer, changing monitors or display scaling preserves the selected region,
and exiting from the tray ends the process. Alternate between two known-good
VRM models, then try an invalid file. Check that every successful replacement
renders and that the invalid selection leaves the previous avatar visible.
Record the monitor layout, Windows build, GPU driver and the corresponding
logs or captures with each architecture's results.

From Git Bash, render the collected results with the existing ECharts renderer.

```bash
host_id=windows-arm64 # use windows-x64 on x64
for scenario in static idle roaming gpu soak; do
  bash .github/components/quality/benchmark/render.sh "build/acceptance-$host_id/$scenario" full || exit
done
```

The harness uses temporary preference data, verifies the ZIP's factory
resources and revision, warms up once, captures rendered frames, and records
process telemetry. CPU percentages use one-core equivalents. Memory peaks are
sampled. GPU samples describe the busiest per-process Windows GPU engine.
Unsupported GPU counters fail explicitly and valid zeroes are retained in raw
evidence. Compare measurements on the same hardware and driver configuration.

Soak runs retain the full timestamped process series; they use a 30-second
warmup and 120–1800 second measured sessions. The normal five-trial harness
covers repeated fresh model loads. Repeated replacement in a single running
desktop session is still a separate interactive acceptance check.

A reviewer can validate a copied evidence directory against the matching
extracted package and regenerate the report without running the application.
The report includes trial summaries and a capture-interval distribution when
the run has multiple trials. Startup timing covers entry into the native
Windows controller through the first capture or completed window upload.
Render durations describe time spent in the CPU render update. Presentation
durations cover premultiplication and the native upload call.

```bash
node source/packaging/benchmark-windows.cjs --ingest "$evidence_directory" "$package_directory" "$packaged_revision"
bash .github/components/quality/benchmark/render.sh "$evidence_directory" full
```

Keep the package hashes, raw per-trial profiles and process telemetry, and
`statistics.json` with the report. The ingest command binds the evidence to the
native executable and factory manifest hashes and recomputes the renderer
input from raw samples. These checks validate bundle consistency. The evidence
is supplied by the physical machine's operator. The local run identifier is
separate from Actions and the PR pair authorization policy still applies to
reports published through the paired benchmark workflow.

## Compilation measurements

The `native-diagnostics-<host>` artifacts contain Cargo timing HTML,
`cargo-operations.json`, `cache-transport.json` and `native-build.json`.
The `compilation-benchmark-<host>` artifacts render the successful build using
the shared ECharts renderer. Restore and save measurements include the action
boundary overhead. A first run
with no cache is cold; a later same-toolchain run must show `cacheRestored`
before calling it warm. `cacheExactHit` distinguishes an exact revision hit
from a prefix restore after a source-only change. To assess incremental performance, compare the same
runner class after a small source-only change, not after changing Cargo.lock
or the native toolchain. No speedup is claimed until these runs exist.


For a warm result, rerun the same successful Actions revision once on the same
runner image and check `cacheExactHit`. For source-only incremental timing,
compare a subsequent application commit with unchanged Cargo manifests, lockfile,
target policy and toolchain. Confirm that the prefix restore used the intended
parent build and retain both runs' diagnostics. Cargo may still relink binaries
when a dependency cache is warm. The hosted release profile leaves Cargo's
incremental code generation settings unchanged.
