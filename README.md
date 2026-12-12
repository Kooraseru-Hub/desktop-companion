# Desktop Companion

Desktop Companion renders an animated VRM character on the Windows desktop.
It uses the Kooraseru-Hub Template for CI, package staging, docs, and benchmark reports.

## Windows 11

| Architecture | Package | CI runner |
| --- | --- | --- |
| ARM64 | `windows-arm64.zip` | `windows-11-arm` |
| x64 | `windows-x64.zip` | `windows-2025`, or the managed Windows 11 x64 runner configured by `WINDOWS_11_X64_RUNNER` |

GitHub's standard x64 runner uses Windows Server 2025. Set the repository
variable `WINDOWS_11_X64_RUNNER` to an available GitHub-managed **Base Windows 11
Desktop** x64 larger runner to exercise the x64 package on desktop Windows in CI.

Extract the archive and run `bin/desktop-companion.exe`. Keep `bin` and `share`
together so the executable can find the factory model and animations. The ZIP
includes the matching Visual C++ runtime DLLs beside the executable. The tray
menu opens the controls and provides **Exit**.

CI verifies the archive's PE architecture and factory resource hashes, then runs
the native Windows host probe from a separate working directory. Each test job
uploads the renderer's HTML, SVG, and raw JSON. The report measures the elapsed
time of the host-check process, including launch and teardown. Interactive
rendering and tray behavior require a Windows desktop test.

The native matrix discovers `source/hosts/<id>/ci.json` and its existing
`host.toml` artifact contract. Host declarations select their GitHub-managed
runner, preparation/build/test commands and optional cache and benchmark
outputs. The shared Template native host contract uses the canonical
`tools.ciPackages` dependency. Application-specific commands live in
`source/packaging/`.

Native CI runs formatting concurrently with one Cargo compilation lane per
architecture. Tests, Clippy and distribution compilation share the release
profile and target directory; Cargo schedules parallel compiler jobs internally.
Cache keys isolate the native toolchain, runner image and dependency inputs.
Each CI run retains Cargo timing HTML, per-operation measurements and cache
transport timings alongside its compilation report. The Windows package-probe
report records executable and ZIP sizes and measures process launch and
teardown. Publication rehearsal requires successful native packages and
verification for both architectures.

See [Windows acceptance and profiling](source/packaging/WINDOWS-ACCEPTANCE.md)
for the desktop test matrix, real rendering and process measurements, and
compilation cache evidence. The automated package job also verifies factory
model discovery and preference persistence from an isolated working directory.

Linux code and assets are tracked for the later Linux build pass.
