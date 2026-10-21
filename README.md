# Desktop Companion

A VRM desktop companion with native Windows and KDE Plasma/Wayland hosts. The renderer plays idle and walking animations in a transparent, click-through overlay. Native tray controls manage the companion without a conventional application window or scripting runtime.

## Build and launch

Requires Rust/Cargo and a GPU supported by Bevy/wgpu. Linux presentation requires a live Wayland compositor exposing `zwlr_layer_shell_v1` and a compatible GPU surface with premultiplied alpha. Windows uses native notification-area and layered-window APIs. macOS hosting is not implemented.

## Windows

Use MSYS2 Bash or Git Bash, with native Windows Rust/MSVC and the Visual Studio
C++ build tools installed. From the repository root:

```bash
bash src/tools/windows.sh start
# Or select Mambo explicitly. MSYS2 home can differ from the Windows user profile.
bash src/tools/windows.sh start --model "$(cygpath -u "$USERPROFILE")/Downloads/mambo.vrm"
```

The helper builds current source before launching, with generated output under
root `build/`. It selects Windows rustup Cargo and does not use PowerShell. Exit an
existing companion through its tray menu before rebuilding its executable;
Windows locks a running executable. The helper never terminates an instance.

```bash
bash src/tools/windows.sh check    # Hidden native checks, no model/GPU required
bash src/tools/windows.sh test     # Formatting, workspace tests and Clippy
bash src/tools/windows.sh preview  # Offscreen flyout PNG under build/reports/
bash src/tools/windows.sh decode "path/to/animation.anim" 0.5
bash src/tools/windows.sh unity-check "path/to/model.vrm"
```

`decode` inspects Unity source curves. The optional Unity Player plugin provides live Mate demo playback when installed; decoding alone is not a playback test.

These commands run from the repository root. Open **Desktop Companion** in the
Windows notification area, including its overflow panel if Windows places it there.
Left-click the icon to open the app-owned Quick Settings-style flyout. Right-click
opens a compact context menu. The flyout has live tiles for visibility, cursor
tracking, foot ground IK and roaming, plus model and area selection. Escape or
clicking outside dismisses it. No service, startup entry or administrator privilege
is required. Release builds do not create a console window.

**Choose area** opens a borderless, Spectacle-style selector on a frozen desktop.
Drag a clear rectangle, drag inside it to move it, or adjust its eight resize handles.
Dimensions are shown in physical pixels. Mouse release leaves the area adjustable;
**✓ Apply** or Enter commits it, while Cancel or Escape preserves the previous area.
Small selections cannot be applied. The selection stays inside one display's work
area, and can be moved onto another display. There is no native title bar or
window frame. Companion presentation and roaming pause while selecting so the avatar
cannot compete with the selection UI. Desktop capture stays in memory and is
released when selection closes; it does not use the clipboard or save screenshots.
This matches Spectacle's interaction without adding Qt as a Windows dependency.
Selecting a valid region
also enables roaming. Width and height can be edited and applied in the panel;
**Use primary display work area** clears the custom region. Coordinates and sizes
are physical desktop pixels, including negative origins on secondary displays.
An invalid or disconnected region reports an error rather than silently roaming
another display. The avatar remains click-through; only the explicit area picker
accepts desktop input.

The frame-rate slider defaults to **60 FPS**; its leftmost value, **0**, selects
**Unlimited**. The look-transition slider controls cursor acquisition/release over
0.2 to 3.0 seconds. Changes apply live and persist when the drag ends or the panel
closes. Foot IK remains an optional correction after the authored animation,
independent of roaming and cursor tracking.

**Idle animation...** and **Walk animation...** select validated VRMA files.
Under **More settings**, **Pose cache (diagnostic)...** selects an existing model-bound `mate-local-poses.json`
export containing `PET_IDLE`, `PET_WALK_LEFT` and `PET_WALK_RIGHT`. This uses the
same original-rig evaluator, directional blending and optional IK as Linux.
**Bundled animations** clears those overrides. Replacements are staged and saved
only after the candidate renders successfully; a recoverable failure keeps the
previous avatar and selection active. Directly selecting a VRMA clears the Mate
profile so that the requested clip actually plays.

Windows settings live in `%LOCALAPPDATA%/desktop-companion/settings.json`.
When no Windows animation override is selected, the existing shared library's
`playback.json` is used from `%APPDATA%/desktop-companion/animations` (or
`DESKTOP_COMPANION_ANIMATIONS`). Linux's local animation library and ignored Mate
exports are not automatically transferred by Git. Copy the matching export and
select it in the flyout; a VRM alone does not contain those Mate animations.
No model or private animation export is distributed with the executable.

The overlay never activates or accepts input. Unlike the Linux GPU presenter,
the Windows presenter uses a bounded pipeline of GPU readbacks and uploads
premultiplied BGRA through `UpdateLayeredWindow`. The GPU renders at the overlay's
actual pixel dimensions for monitor DPI; the CPU does not resize each frame. It
is not a zero-copy Windows compositor. Actual avatar/GPU behavior still requires a permitted local VRM
model; none is distributed with the executable.

Direct3D 12 is the Windows default. `WGPU_BACKEND` remains available for explicit
backend diagnostics. On the tested Adreno GPU, Vulkan's 128 MiB storage-binding
limit cannot accommodate Mambo's morph buffer; that is a render error, not skipped
coverage. Native checks and performance reports are generated under `build/reports/`.

`--windows-host-check` exercises hidden native window creation, bitmap upload and
cleanup without showing an overlay, opening menus, taking focus or requiring a GPU.
It validates native host plumbing, not avatar rendering. `--run-for SECONDS` also
bounds an ordinary Windows tray session.

## Linux

For local development, run from the repository root:

```sh
./src/tools/dev.sh restart  # Build, copy into your user runtime directory, and restart
./src/tools/dev.sh status
./src/tools/dev.sh stop
```

`rebuild` is an alias for `restart`. Development updates should use this helper so the running copy matches the latest successful build. Compilation finishes before the current instance stops; build failures leave it running. The helper checks process identity before sending a shutdown signal and waits for the new surface to be presented.

The executable, working directory, PID, log, and control lock live under `$XDG_RUNTIME_DIR/desktop-companion` (currently `/run/user/1000/desktop-companion`). This is private per-user temporary runtime storage, cleared with the login session. The model remains in the workspace and is passed by absolute path. No watcher, service, or extra resident manager is installed.

For a foreground launch instead:

```sh
cargo --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml -j 4
./build/target/debug/desktop-companion --model ./mambo.vrm
```

On Linux, stop with Ctrl+C in the launching terminal, or send SIGTERM to this process. Signals arriving during startup rendering may be deferred until presentation starts. No service or automatic startup entry is installed.

```sh
./build/target/debug/desktop-companion --model ./mambo.vrm --capture ./build/mambo.png --run-for 30
./build/target/debug/desktop-companion --model ./mambo.vrm --capture ./build/mambo.png --render-only
```

`--capture` saves the frame generated from the actual model. `--render-only` tests the avatar renderer without requiring a Wayland connection. `--run-for` limits the live desktop session, including render warmup. Relative model paths resolve against the working directory.

The personal test model and rendered captures are Git-ignored. The model metadata credits Cygames and prohibits redistribution; obtain your own permitted local copy. It is never embedded in the binary or copied into tracked assets.

## Implementation

- `src/cargo/Cargo.toml`, `src/cargo/Cargo.lock`: pinned Rust application dependencies.
- `src/cargo/config.toml`: Cargo output goes to root `build/target/` when the source-owned configuration is explicitly selected.
- `src/cargo/Cargo.toml`: one workspace for the application and its native platform crates, sharing `src/cargo/Cargo.lock`.
- `src/app/main.rs`: command line and lifecycle.
- `src/app/model.rs`: container inspection, bounds, and VRM 0 rest-pose checks.
- `src/app/render.rs`: headless Bevy, `bevy_vrm`, MToon, orthographic camera, transparent GPU render target, and readback with correct linear/sRGB alpha conversion.
- `src/app/wayland.rs`: native Smithay layer-shell host and event-driven presentation.
- `src/app/windows.rs`: Windows controller and render lifecycle.
- `src/platform/windows-host/`: isolated Windows FFI, tray controls and layered presentation.
- `src/app/skin.rs`: in-memory compaction of unused skin joints to fit Bevy’s per-skin GPU limit.
- `src/tests/`: presentation-format contract fixtures.
- `src/tools/dev.sh`: build and manage the temporary per-user development instance.
- `config/luau/`: tracked Luau, editor and Rust Analyzer configuration; no application Luau runs in this milestone.
- `rules/`: plain Markdown language, repository and project rules. Locally generated `AGENTS.md` remains Git-ignored.

Bevy's winit backend is not enabled. The renderer has no primary window and renders to an image. The host creates a native `wl_surface` with the **layer-surface** role on the **overlay** layer, with KWin’s recognized `dock` scope so Peek at Desktop leaves it visible. It never requests an `xdg_toplevel`. Keyboard interactivity is `none`, the input region is empty (the entire character is click-through), and the exclusive zone is `-1` (no reserved space; ignore other exclusive zones). Before an area is selected, positioning is bottom-right with a 480 × 560 logical-pixel frame. Selecting an area switches to output-local top/left positioning.

The engine stays alive and presents through a native GPU surface, capped at 30 FPS and paced by compositor frame callbacks. Normal presentation performs no per-frame CPU image readback; explicit PNG captures still use readback. A small isolated native bridge in `src/platform/wayland-gpu` owns the raw Wayland handle lifetime required by wgpu; application code retains its unsafe-code prohibition.

The supplied model is VRM 0.0, exported by UniVRM 0.53.0, with two meshes, seven material primitives, six textures, and MToon materials. Its upper-arm bones are horizontal in the rest pose. Its two skins declare 440 and 439 joints, but reference only 109 and 110. Joint tables and inverse bind poses are compacted in memory for Bevy’s 256-joint limit; geometry and vertex weights remain unchanged. The loader’s initial joint-count warnings are expected before this adaptation. Mesh bounds determine framing. VRM 0 avatars whose upper arms are not horizontal fail explicitly rather than silently appearing in a different pose. General humanoid T-pose normalization is not implemented. The dependency also supports VRM 1.0, but other models and their pose/material fidelity require separate validation.

## Validation

```sh
cargo --config src/cargo/config.toml fmt --manifest-path src/cargo/Cargo.toml --all --check
cargo --config src/cargo/config.toml clippy --locked --manifest-path src/cargo/Cargo.toml --workspace --all-targets -- -D warnings
cargo --config src/cargo/config.toml test --locked --manifest-path src/cargo/Cargo.toml --workspace
WAYLAND_DEBUG=client ./build/target/debug/desktop-companion --capture ./build/mambo.png --run-for 10 > ./build/wayland.log 2>&1
```

Inspect `build/wayland.log` for `get_layer_surface`, overlay layer `3`, `set_keyboard_interactivity(0)`, `set_exclusive_zone(-1)`, an empty `set_input_region`, and no `get_xdg_surface`/`get_toplevel` requests. The compositor, rather than window decorations or appearance, establishes the surface role.

The existing VS Code Luau extension supplies its language server on this machine. Its `bin/server analyze --platform=standard --settings=config/luau/luau-lsp/settings.json` command can validate future Luau files. `config/luau/.luaurc` enables strict typing, all lint categories, and type/lint errors. There is no application Luau to validate yet.

Measured validation and performance reports belong under ignored `build/reports/`. Historical reports from the earlier milestones have been archived there; implementation history remains in Git.

## Limits and next step

The overlay is intended to stay above ordinary applications. It does not promise visibility above lock screens, security UI, other overlay surfaces, compositor effects, or every fullscreen policy. Layer-shell is compositor-dependent; Linux environments without it fail explicitly. X11, Windows, and macOS presentation need their own native hosts.

The current host uses one compositor-selected output, integer buffer scaling, and a fixed logical viewport. Fractional scale uses compositor resampling. Monitor selection, multiple simultaneous surfaces, crisp rerendering on DPI changes, and output hotplug policy are future work. This milestone does not inspect other windows or interact with desktop objects.

Rust owns native presentation, humanoid playback, and foot IK. A narrow typed Luau behavior API remains future work.

## Architecture references

- [Bevy headless rendering](https://github.com/bevyengine/bevy/blob/main/examples/app/headless_renderer.rs): existing engine rendering to an image without a window.
- [bevy_vrm](https://github.com/unavi-xyz/bevy_vrm): VRM 0.x/1.0 loading and MToon materials. Only `VrmPlugin` is used; spring simulation is omitted. A [documented stable-Rust compatibility patch](src/vendor/bevy_vrm/PATCH.md) replaces three unstable library calls.
- [Wayland layer-shell protocol](https://wayland.app/protocols/wlr-layer-shell-unstable-v1): surface roles, overlay stacking, exclusive zones, and keyboard policy.
- [Smithay client toolkit](https://github.com/Smithay/client-toolkit): Rust Wayland client and layer-shell support.
- [LayerShellQt](https://github.com/KDE/layer-shell-qt): KDE's Qt host alternative. It would add a Qt bridge here without removing avatar-renderer integration work.
- [godot-vrm](https://github.com/V-Sekai/godot-vrm): fallback with VRM and MToon support; a Godot-to-layer-shell presentation bridge would still be required.
- [Qt PipeWire Audio Manager](https://github.com/Kooraseru/Qt-Pipewire-Audio-Manager): reviewed for native application lifecycle, diagnostics, and cleanup patterns. Its Qt/QML application-window setup is not suitable for this surface role and is not reused.

Bevy was selected because its existing VRM loader covers the actual VRM 0 model and its headless render target can feed a native layer-shell surface. A custom avatar renderer is unnecessary for this milestone. `bevy_vrm1` targets VRM 1.0 and does not cover the supplied asset directly. Three.js would add a JavaScript subsystem; Godot remains a fallback if model fidelity or engine integration proves insufficient.

## Animation and mouse tracking

When installed, the earlier Linux Mambo reference profile uses Mate-Engine idle/walk poses evaluated against her original rig, with native locomotion, directional transitions and idle head/eye tracking. It bypasses the experimental VRMA walk retargeting. The user-bound reference poses live in the animation library selected by `playback.json`; the companion has no Unity runtime dependency. The native pose comparison is available through `--check-mate-reference`; write its reports under `build/reports/`.

The tray popup exposes **Follow mouse while idle** and **Look transition**. Tracking waits for locomotion to finish and blends in smoothly; controls apply live. KDE/KWin supplies global cursor position through the small Qt DBus helper, preserving the overlay's empty input region. This input adapter is currently KDE-specific.

For models without the local reference profile, the authored fallback idle remains in `src/assets/idle.source.json` and the VRMA importer remains available. Optional foot IK corrects a sampled pose; it does not generate the active walk. Terrain, collisions, hand targets and spring/cloth simulation remain future work. The Unity plugin can decode and inspect source `.anim` scalar curves. Native skeletal playback, `.me` containers, FBX, BVH and MMD imports remain unimplemented.

Open `desktop-companion.code-workspace` to inspect the companion and the adjacent
[Mate-Engine upstream source](https://github.com/shinyflvre/Mate-Engine) together.
The **Mate-Engine (reference)** folder maps to `../Mate-Engine`, an independent Git
checkout with that upstream as `origin`. Its sparse checkout includes source and
project configuration while leaving large binary assets out. It is development
reference material, not an application dependency or redistributed content. This
checkout does not change the historical animation-validation baseline.

## Plasma tray controller

```sh
./src/tools/install-plasma.sh
```

Requires Plasma 6, Spectacle, Qt 6 development libraries, KDE Frameworks 6 Config, CMake, `kpackagetool6`, `kwriteconfig6`, and `qdbus6`. The installer builds the small Qt/QML adapter under `build/plasma`, installs it for the current user, and enables it in existing system trays. Native plugin updates take effect after reloading plasmashell. The controller uses Plasma Components, Kirigami, and the installed icon theme; its tray icon is `user-identity`.

Open **Desktop Companion** in the tray. The **Mambo** switch starts/stops the temporary development process without compiling. **Choose roaming area…** opens Spectacle’s actual rectangular selector; drag, adjust, and accept, or press Escape to cancel. Width and height controls resize the selected frame live without restarting the renderer. No desktop-sized frame is chosen automatically; selecting the whole screen explicitly is allowed.

Spectacle uses isolated temporary settings and a temporary capture, which is deleted after selection. It does not copy that capture to the clipboard or screenshot library. Area selection commits on acceptance; live resizing afterward uses the width/height controls. The companion is temporarily hidden while selecting. This adapter reads Spectacle’s installed `GuiConfig/selectionRect` setting rather than inventing a replacement selector; changes to Spectacle’s configuration schema may require adapting it.

`~/.config/desktop-companionrc` persists the selected output, logical rectangle, and development helper path. The adapter publishes atomic frame updates to `$XDG_RUNTIME_DIR/desktop-companion/frame.json`; Rust validates and applies them while running. The renderer retains one bounded, click-through overlay surface. Frame dimensions influence avatar scale, horizontal travel bounds, and gait resets when a resize moves the boundary inward. The tray widget itself does not define the roaming surface geometry. Rust owns animation and rendering; C++ is confined to the native Plasma/Qt adapter. Luau behavior remains future work.

One companion/controller is supported. Areas must fit on one connected output. Multi-output selection, hotplug recovery, multiple companions, and arbitrary desktop obstacle navigation are not implemented. Scale changes currently resample the fixed avatar render target.

Animation import, user-library storage, commands and format support boundaries are documented in [application guide](src/README.md#animation-import-and-live-playback). An optional built-in Unity plugin uses a standalone Player for live Mate demo animation. VRM/VRMA remain native; Unity does not render the application. Existing Unity Editor export tooling remains development-only. General Unity Humanoid and MMD importing are not implemented yet; the local Mate profile uses development-evaluated original-rig poses. See the [package architecture](src/README.md#format-and-simulation-packages).

## Template infrastructure and CI

Run `bash ci/run.sh validate` for Luau infrastructure validation and `bash ci/run.sh rules sync` to generate the ignored agent index. The sole public repository CI command is `ci/run.sh`; `src/ci/build.sh` is an internal, project-owned build operation selected by the fabricator. The project-specific implementation rules live in `rules/projects/desktop-companion.md`.


This repository follows the [template architecture](rules/contracts/repository/template-architecture.md).
Application dependencies, both native build systems and compiler/environment choices
remain under `src/`. `src/build.toml` selects Linux and Windows x64 and ARM64 builds.
Linux uses the source-owned `src/ci/Dockerfile`; Windows uses Bash via `src/ci/build.sh`
on native MSVC runners. Both run formatting, unit tests, Clippy and compilation;
Linux also builds Plasma. Exported artifacts live under `build/distribution/`;
the personal test model is excluded from the build context.
See [the application CI instructions](src/README.md#application-ci).

`.github/workflows/ci.yml` owns validation, artifact generation, evidence and gated
publication. `config/project.toml` controls publication separately from compilation.
Publication is configured off during this conversion; enabling it requires the
repository protection and Pages setup described in the template documentation.
The release selection is empty and no public release is requested.

The optional **Template conformance** workflow reads the current upstream contract
and reports structural drift independently of CI. Remove
`.github/workflows/template.yml` to opt out. A passing structural assessment does
not establish compositor behavior, GPU rendering or native platform support.
macOS desktop hosting remains unsupported. A build or hidden-host check does not
establish visual GPU acceptance on either supported platform.
