# Linux Qt migration report

## Repository changes

| Component | Disposition | Reason |
| --- | --- | --- |
| Qt management | Promoted to `source/qt/app` as `desktop-companion-management` | The application launcher, Plasma applet, and radial menu use the installed application and its runtime bridge. |
| Qt infrastructure | Consolidated in `source/qt/shared` | Appearance, color calculations, accessibility, window chrome, icons, and bridge code have a common owner. The installer and radial menu link the shared Qt target. |
| Linux runtime and Plasma integration | Retained in `hosts/linux/runtime` | The runtime still owns Shared World and Per Character rendering, lifecycle, and data. The Plasma integration continues to own the tray controls and cursor helper. |
| Optical rendering | Supported integrations: `source/qt/material-worker` and `hosts/linux/compositors/kwin/glass` | Build: official KDE-compatible release targets compile and package KWin Glass by default (`extra-cmake-modules` is a build-time prerequisite for source builds only, never a runtime requirement for prebuilt releases). Installation: selectable component on page 2 of the Setup Wizard alongside Plasma tray integration and Spectacle. Runtime: exposed through distinct `available` / `compatible` / `installed` / `enabled` / `operational` states (`CompositorEffectStatus`); absence or failure falls back gracefully without blocking the core app. |
| liquid-rust | Vendored under `dependencies/vendor/liquid-rust` | The worker uses the preview's pinned 0.2.6 source. The vendored manifest records the upstream repository. The source and distribution retain the MIT and Apache notices. |
| Themes, icons, Help, and factory resources | Retained in the owning `content/` directory | Qt embeds the icons and presets and installs Help and notices. The package stages the existing factory model and motions from their authored sources. |
| Tauri management and build outputs | Retired after installed parity | The Plasma/Qt path replaces the executable and its frontend transport. The Vite mock application and Storybook remain usable development tools. The retired tree was checkpointed locally under `build/`. |
| Windows package, release, and CI declarations | Removed | These declarations referred to the implementation removed in `6f81b80`. Generic native CI contracts and independently useful shared platform code remain. |
| Local preview | Retained under `temp/ui-preview` | Its profile, optical sources, and launcher remain available for recovery and side-by-side comparison. Production builds and installed binaries use their own sources and resource paths. |

## Libraries audit

| Former component | Consumers and disposition |
| --- | --- |
| `arbor/` | Contract executor consumed by the legacy preflight and artifact wrappers. The native CI workflow has its own established execution path. Removed with the legacy callers. |
| `bootstrap/` | Contained platform execution, input collection, document, command, Git, artifact, and output wrappers. Its repository consumers were the retired dispatcher, registry, and legacy tests. The tracked native workflow and managed CI packages own active CI primitives. Removed rather than vendored. |
| `preflight/` | Orchestrated the legacy contract executor and its self-tests. Active native packaging invokes the Linux host contract directly. Removed with its consumers. |
| `registry/` | Host, distribution, workflow, and rule discovery served the retired dispatcher. The native host matrix already discovers tracked host declarations. Factory resource shape and path checks moved into the resource packager, their remaining consumer. |
| `testing/` | Registered legacy preflight, Cargo wrapper, and resource tests. CI already discovers suite manifests and Cargo runs its workspace tests directly. The factory resource fixtures moved to `tests/ci` and exercise the maintained packager. Removed the legacy harness and its wrapper tests. |
| `operations.luau` | Exposed retired CI operations. There was no active application, installer, or native CI consumer. Removed. |

The migration preserves the existing runtime data location. Preview appearance settings can be copied explicitly with `desktop-companion-management --import-appearance /path/to/appearance.ini`. The importer validates the theme IDs, accessibility values, and per-element overrides before saving them to the destination profile.

## Verification

### Automated tests

- Rust workspace tests passed with 139 tests and 6 explicitly ignored cases.
- The Qt style and contrast CTest passed. The native CI and Node suites passed 38 tests. The Luau resource tests passed, including preservation of a previously staged package after invalid input.
- The frontend mock application and Storybook built successfully.

### Clean build and packaging

- An isolated Git checkout started without root `temp/`, `libraries/`, the old Tauri project, Windows host declarations, or generated build outputs. It built the Rust runtime with its optimized development profile and the Qt application, installer, radial menu, material worker, KWin Glass module, and Plasma helpers. The build used fresh Cargo and CMake target directories.
- The resulting native Linux x64 archive passed ELF architecture, dynamic linkage, and factory resource integrity checks. The KWin Glass module also compiled against the Fedora container SDK.
- The Fedora release archive remains unverified. Its Rust build stage stopped at the existing repository formatting check. The native verification archive uses the local Linux distribution's libraries.

### Installed application

- The command-line installer passed fresh installation and upgrade. The Plasma applet registered correctly and the saved runtime preference survived the upgrade. The graphical installer passed a user-level install and wrote the application launcher and installation manifest.
- The installed app served the Plasma management D-Bus contract. The installed runtime started both Per Character and Shared World rendering in an isolated Wayland session, and the radial menu launched. Factory resource discovery and the runtime snapshot also worked.
- An isolated appearance import read the preview settings and preserved unrelated destination settings. The preview source file was unchanged. An unavailable Liquid Glass backend showed the recovery dialog while preserving the saved theme ID on disk.
- The Glass activation test injected a failed module install and verified rollback. It then loaded the packaged module in KWin and restored stock Blur on disable. The test used a temporary plugin directory in place of host-wide elevation.

### Live visual parity

The installed and preview apps ran in isolated KWin 6.8.4 Wayland sessions on an NVIDIA RTX 2060. After the GPU output settled, the Elements editor and contrast warning matched pixel for pixel at the same size. A composited desktop screenshot of the Elements editor also matched. The interaction probe checked keyboard and pointer navigation, splitter dragging, full-row disclosures, independent state edits, warnings, reset, apply/discard, and persistence across restart.

Verification covered the default user install path. Privileged and custom-path installs, live Plasma tray interaction, and interactive multi-monitor roaming remain unverified. The user's preview and local profile stayed in place.

Recovery checkpoints are in `build/migration-checkpoints/`. Logs and the clean-checkout archive are under `build/qt-migration/`.
