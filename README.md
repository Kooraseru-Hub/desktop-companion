# Desktop Companion

Desktop Companion renders an animated VRM character on KDE Plasma and Windows.
It uses the Kooraseru-Hub Template for CI, package staging, docs, and benchmark reports.

## Frontend development

Use the [frontend workbench](content/docs/repository/frontend-workbench.md) to edit the
management interface in the browser or Storybook and try it inside Tauri.

## KDE Plasma 6 on Wayland

KDE Plasma is the primary development desktop. The tray applet uses Spectacle
to select the roaming area. Open **Choose roaming area…**, drag a rectangle on
one monitor, then press Enter. Esc keeps the previous area. The companion hides
while Spectacle captures the selection and resumes in the selected area.

### Build and install on your desktop

On Arch, use the Plasma 6 Wayland session, a working Vulkan driver, and the native
build tools. Install the prerequisites you are missing. Node.js 24 should be on your PATH.
The installer provisions the pinned Lune release through the workspace dependency loader.

```bash
sudo pacman -S --needed base-devel cmake ninja pkgconf qt6-base qt6-declarative kconfig kpackage spectacle wayland libxkbcommon vulkan-icd-loader
rustup toolchain install 1.98.0 --profile minimal
bash hosts/linux/runtime/plasma/install.sh
```

Open **System Tray Settings → Entries**, enable **Desktop Companion**, choose an
area, and start the companion. If the tray entry does not appear after an
install or upgrade, log out and back in to reload Plasma.

The installer writes the renderer and its helpers to the user's data directory
under `desktop-companion/installation`. It reuses saved preferences and models,
including the roaming area, and keeps the compiled objects in `build/temp` for
subsequent builds. The running applet uses that installation even if
`~/.local/bin` is absent from Plasma's PATH.

### Use the x64 Linux build

Extract `linux-x64.tar.gz` from the latest successful **application-linux-x64**
CI artifact, then run this from the extracted directory.

```bash
bash install.sh --package .
```

The CI archive uses the Fedora build environment. Build locally when your
distribution's Qt, KDE Frameworks, or system libraries differ. CI checks the
ELF files, dependencies, resources, and preference persistence in Fedora.
Interactive acceptance on Plasma covers tray controls, Spectacle selection
and cancellation, click-through rendering, and roaming on the selected monitor.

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
verification for the configured hosts.

See [Windows acceptance and profiling](source/packaging/WINDOWS-ACCEPTANCE.md)
for the desktop test matrix, real rendering and process measurements, and
compilation cache evidence. The automated package job also verifies factory
model discovery and preference persistence from an isolated working directory.
