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
| Portable ZIP runs without development tools | Pending | Pending | Clean Windows 11 desktop |
| Factory model first transparent frame and idle animation | Pending | Pending | Bounded desktop benchmark, capture PNG |
| Walking/roaming, position and bounds | Pending | Pending | Desktop observation, roaming benchmark |
| Tray controls, visibility, exit and settings | Pending | Pending | Desktop observation |
| Multiple monitors, mixed DPI and negative monitor coordinates | Pending | Pending | Desktop observation |
| Repeated model loading and long-running resource stability | Pending | Pending | Desktop soak test |
| Equivalent ARM64/x64 behavior | Pending | Pending | Both native Windows 11 sessions |

## Local desktop profile

Extract the native ZIP to a directory, use native Node.js, and supply the exact
source commit recorded in the package's `share/desktop-companion/build.json`.
The harness rejects a mismatched revision, toolchain, target or non-release
profile. Run from the repository root on an interactive
Windows 11 desktop. Keep the display configuration and GPU driver fixed during
comparisons. Do not compare different physical machines as a performance regression.

```bash
node source/packaging/benchmark-windows.cjs build/native-package build/desktop-profile-idle "$(git rev-parse HEAD)" idle 5 30
bash .github/components/quality/benchmark/render.sh build/desktop-profile-idle full
```

Repeat with fresh output directories for `static` and `roaming`. The harness
uses temporary preference data, verifies package integrity, warms up once,
captures actual rendered frames, collects process telemetry, and saves raw
profiles and screenshots. It rejects missing frames and insufficient samples.
CPU percentage is measured in one-core equivalents; memory peaks are sampled,
not OS-wide or guaranteed absolute peaks. Capture FPS and intervals are not GPU
hardware timing; GPU hardware execution time is not inferred from capture intervals.
Use the separate GPU counter scenario to sample the busiest per-process
Windows GPU engine, and the soak scenario to compare early and late memory
medians. Unsupported GPU counters fail explicitly; zero counters are retained
in raw evidence rather than invented. These samples are not a whole-device
GPU percentage, and memory growth alone is not a leak verdict.

```bash
node source/packaging/benchmark-windows.cjs build/native-package build/desktop-profile-gpu "$(git rev-parse HEAD)" gpu 5 30
node source/packaging/benchmark-windows.cjs build/native-package build/desktop-profile-soak "$(git rev-parse HEAD)" soak 1 900
bash .github/components/quality/benchmark/render.sh build/desktop-profile-soak full
```

Soak runs retain the full timestamped process series; they use a 30-second
warmup and 120–1800 second measured sessions. The normal five-trial harness
covers repeated fresh model loads. Repeated replacement in a single running
desktop session is still a separate interactive acceptance check.

The local result uses a numeric **local** run identifier solely for the existing
renderer. It is not an Actions run or a trusted paired comparison. Keep
`local-evidence.json`, the per-trial logs and package hashes with each report.

## Compilation measurements

The native CI diagnostics contain Cargo timing HTML and `native-build.json`
with elapsed build time, cache state, revision and runner image. A first run
with no cache is cold; a later same-toolchain run must show `cacheRestored`
before calling it warm. `cacheExactHit` distinguishes an exact revision hit
from a prefix restore after a source-only change. To assess incremental performance, compare the same
runner class after a small source-only change, not after changing Cargo.lock
or the native toolchain. No speedup is claimed until these runs exist.
