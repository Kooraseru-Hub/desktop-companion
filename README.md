# Desktop Companion

Desktop Companion renders an animated VRM character on KDE Plasma.
It uses the Kooraseru-Hub Template for CI, package staging, docs, and benchmark reports.

## Qt management application

The Plasma applet, radial menu, and application launcher open
`desktop-companion-management`. The application uses the session appearance by
default. Set `DESKTOP_COMPANION_DATA` to use an isolated profile while testing.

Use **Run Installer** in VS Code to build, stage, and open the graphical
installer. The task runs `bash source/qt/stage-installer.sh`. Official Linux KDE builds include KWin Glass (`extra-cmake-modules` is a source-build prerequisite only; end users installing prebuilt releases do not need it). The installer offers Core (required), Management application, Plasma system tray, KWin Glass effect, and Spectacle as selectable components with runtime dependency detection.
To carry over appearance choices from a preview, use the installed app's
`--import-appearance /path/to/appearance.ini` option.

Liquid Glass requires the matching KWin effect and a working GPU backend.
The installer build scripts enable it by default. Install your distribution's
KWin SDK, Extra CMake Modules, and KDE Frameworks development packages. The first
activation asks for permission to configure KWin. Use `DC_BUILD_KWIN_GLASS=OFF`
to build an installer for System Appearance without building the Glass effect.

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
sudo pacman -S --needed base-devel cmake ninja pkgconf qt6-base qt6-declarative qt6-svg qt6-tools kconfig kpackage spectacle wayland libxkbcommon vulkan-icd-loader
sudo pacman -S --needed kwin extra-cmake-modules kdecoration kcolorscheme kwindowsystem layer-shell-qt yaml-cpp
rustup toolchain install 1.98.0 --profile minimal
bash hosts/linux/desktops/plasma/install.sh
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
./desktop-companion-setup
# Or install from the terminal
bash install.sh --package .
```

The CI archive uses the Fedora build environment. Build locally when your
distribution's Qt, KDE Frameworks, or system libraries differ. CI checks the
ELF files, dependencies, resources, and preference persistence in Fedora.
Interactive acceptance on Plasma covers tray controls, Spectacle selection
and cancellation, click-through rendering, and roaming on the selected monitor.

## Native packaging

The native matrix discovers Linux package commands from `hosts/linux/targets/x86_64/target.json` via `source/packaging/targets.cjs`. The shared CI contract comes from `tools.ciPackages`. Application packaging lives in `source/packaging/`.
