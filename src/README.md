# Application

Build and launch instructions live in the [repository README](../README.md).
Cargo uses one workspace and lockfile under `src/cargo/`; native platform crates isolate
FFI from the application crate. All generated output belongs under root `build/`.

## Format and simulation packages

Packages are the extension boundary for model formats, motion formats and simulation behavior. VRM is one model provider; VRMA is one motion provider. The desktop host owns its surfaces, scheduling, lifecycle and rendering backend independently of these formats.

### Implemented foundation

`plugins/builtin/vrm/plugin.json` and `plugins/builtin/vrma/plugin.json` declare the bundled providers. `app/packages.rs` defines model and motion import entry points, dispatches file types through those descriptors and refuses ambiguous provider selection. Explicit file imports and user animation-library loads share this dispatch. Use `desktop-companion --list-packages` to inspect the current providers without starting the renderer. File extensions select candidates; the provider validates actual contents.

Descriptors contain `id`, `provides`, `requires`, `permissions` and an `entry`
object with `mode` and `name`. They have no API or schema revision. Compatibility
is checked against the host's actual capability and callable interface. The
current capabilities are `model.import.vrm` and `motion.import.vrma`.

The host owns the file-extension candidates and compiled function registrations.
A descriptor cannot invent a provider, execution mode or permission. Built-in
status comes only from these compiled registrations. The model and VRMA providers have
no additional permissions or required capabilities. Unknown fields, unsupported
capabilities, unmatched entries and missing implementations fail explicitly.
Selection rejects ambiguous providers; the selected provider inspects real input
contents. Invalid motion content fails instead of being accepted by extension.

`--list-packages` remains the existing discovery command and now prints these
versionless descriptors. The built-in Unity provider can launch its application-selected Player worker. External plugin installation and OS sandboxing are not implemented.
These internal Rust traits are not a dynamic-library ABI.

### External package host (design; not implemented)

An independently installed plugin should declare its capabilities, entry and permissions in a plugin descriptor, alongside importer/behavior entry points, supporting mappings and its license. Install packages separately from imported content. Unity is an optional built-in plugin dependency, not the application runtime. Its standalone Player evaluates live poses; Editor/Hub are build-time dependencies only. Retain original user assets and expose derived data/cache versions; do not require users to manually convert every imported file.

Use a structurally validated message protocol for out-of-process import workers, rather than loading arbitrary Rust dynamic libraries across compiler versions. Host requests include operation, source identity, selected subasset, source dependencies and import options. Responses include diagnostics, dependency identities and a model or motion artifact conforming to the host interchange shape. Unity package GUID resolution belongs inside that provider. Model artifacts must describe hierarchy, reference transforms, geometry, materials, skinning and semantic mappings; motion artifacts describe tracks, interpolation, root motion, events and constraints. VRMA can be an interchange for suitable humanoid motion, but cannot be the universal representation for non-humanoid models or unsupported channels.

Real-time simulation hooks are a distinct interface: attach/detach, fixed-step update, parameter/event input and ordered constraint/pose output. Luau is the intended embedded behavior option; no Luau VM or behavior package API is implemented yet. Slow import workers must never run on the animation/render frame path. Do not execute scripts contained inside imported Unity assets as extension code. An installed package's entry point is a separate, deliberate dependency from its input content.

Define hook capabilities and conflicts before exposing them: host-owned entity handles instead of raw renderer pointers, deterministic update ordering, explicit pose layers, root-motion requests and optional IK constraints. One host locomotion resolver owns world movement; packages submit intent rather than independently moving the same root. Behavior must work through model capabilities (skeleton, humanoid mapping, feet, expressions), not assume every model is VRM or humanoid. Unsupported capabilities must produce diagnostics.

Before external installation is advertised, implement supported message/interface negotiation, lifecycle/error containment, provider selection, source/dependency cache invalidation, and end-to-end fixtures with a second provider. A file picker and package-management UI should use KDE/system components. Those interfaces are pending; the current CLI/library and bundled-provider dispatch are working foundations, not a completed external plugin loader.

## Animation import and live playback

The application loads user files through reusable format packages. VRM model loading and VRMA playback remain native. When installed, the built-in Unity plugin supplies the default Mate live-animation demo through an external Player. The application does not embed Unity or use it for rendering. Importing parses motion data; every frame still evaluates that data live, blends poses and applies optional constraints. Storage format and live animation control are separate concerns.

### Public library interface (implemented)

On Linux, the default library is `$XDG_DATA_HOME/desktop-companion/animations`, falling back to `~/.local/share/desktop-companion/animations`. macOS uses `~/Library/Application Support/desktop-companion/animations`; Windows uses `%APPDATA%/desktop-companion/animations`. `DESKTOP_COMPANION_ANIMATIONS` overrides the directory. These are ordinary user-accessible files, not a remote upload or proprietary archive.

From the repository root, after building:

```sh
build/target/debug/desktop-companion --import-animation /path/to/walk.vrma my-walk
build/target/debug/desktop-companion --list-animations
build/target/debug/desktop-companion --set-walk-animation my-walk
build/target/debug/desktop-companion --walk-animation my-walk
## Direct source paths remain supported; import is optional.
build/target/debug/desktop-companion --walk-animation /path/to/walk.vrma
```

Imports validate first, preserve the original bytes and refuse existing IDs. An entry is a directory named by its ID, containing `source.vrma` and `manifest.json`. The manifest is published last; incomplete entries have no manifest. Version 1 fields are `version`, `id`, `source` (local filename), `format`, `duration_seconds` and `humanoid_tracks`. IDs contain 1–80 ASCII letters, digits, hyphens or underscores. Preserve accompanying licenses yourself; importing does not grant redistribution rights. Deleting an entry removes it from the library on the next launch.

`--set-walk-animation FILE_OR_ID` validates a motion and saves the walk slot in library `playback.json` (version 1, `walk` string). The next launch uses it; an explicit `--walk-animation` overrides it. The command interface works without a display or GPU. Both direct-file playback and library playback use `app/motions.rs::decode`; future adapters belong behind that same entry point. There is currently no file picker, drag-and-drop, running-process library reload or animation selection in the Plasma applet. Only VRMA 1.0 is playable today. The current Mate profile bypasses VRMA for idle/walk and uses original-model local poses with native transition/locomotion and mouse-tracking logic; see [animation and tracking](../README.md#animation-and-mouse-tracking). A general graph and arbitrary Unity importer remain unfinished.

### Adapter contract and support boundaries

| Source | Current behavior | Work required for native support |
| --- | --- | --- |
| `.vrma` | Validated and playable; imported or direct | Extend supported channels beyond humanoid rotations and hips translation as needed |
| Built-in Mate demo | Original clips evaluated live by the optional Unity Player plugin | General Unity asset installation remains separate |
| Unity text `.anim` | Native plugin decodes scalar source curves; inspection/sampling only, not skeletal playback | Avatar-aware muscle/goal evaluation, source skeleton binding and controller integration |
| Unity binary `.anim` | Unsupported | Unity serialization reader, then the same evaluators |
| `.unitypackage` | Unsupported with dependency explanation | gzip/tar asset inventory, GUID resolution, nested clip/avatar dependencies; package contents must remain data, never executable editor scripts |
| MMD `.vmd` / `.vpd` | Unsupported with constraint explanation | Actual content validation, name decoding, bone profile, interpolation, coordinates/units, append transforms and IK controls |

The dispatcher does not claim that checking an extension implements a format. Rejected sources are never registered as playable library entries. Unity scalar curve decoding uses a bounded YAML parser; it is not a complete Unity asset loader or Humanoid evaluator.

Adapters should produce a common skeletal motion representation: source hierarchy and reference pose, mapped humanoid tracks, interpolation, duration/loop metadata, separate root trajectory, events and format-specific constraints. The existing `Clip`/`Track` evaluator remains the native VRMA path. Live providers use `api/plugin/motion.rs` and return validated skeletal transforms independently of `Clip` tracks. Do not discard unsupported channels silently during future imports. Skeleton mappings belong to reusable profiles, not hardcoded per-character hacks. Cache entries should carry source and importer identities once conversion caching exists; original assets remain available.

The live controller owns state, parameters, phase, playback speed and transitions. A single locomotion owner chooses world position and facing; root motion must be explicitly extracted, applied or suppressed, never competing with path placement. Evaluate and blend local skeletal poses first, apply root placement next, optional ground/IK constraints last, then skin/render. The Mate controller moves immediately while blending into directional walking over one second, and blends back to idle over half a second. This removes the frozen-pose pivot, but is a blended stepping turn rather than a separate authored turning clip. Walk phase uses the selected clip duration, and speed/distance are scaled in logical pixels so frame resizing does not change the intended desktop pace.

### Mate-Engine investigation

Reference revision: `2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4`. Local reference assets remain ignored under `build/reference/mate-engine`; they are not redistributed with this project.

`PET_WALK_LEFT.anim` and `PET_WALK_RIGHT.anim` contain Humanoid muscle float curves, RootT/RootQ and goal streams, rather than ordinary per-bone rotation curves. They run at 24 Hz with a 1.4166666-second loop and opposite orientation offsets. Treating muscle values as Euler angles would produce incorrect motion. The Unity Player plugin evaluates the original imported clips through a live PlayableGraph, including Humanoid retargeting, blending and optional Animator foot IK. The incomplete native muscle-to-skeleton evaluator was removed. Supporting arbitrary Unity packages cannot be promised from clip parsing alone.

Animator Controller state transitions and parameters are separate assets. Mate-Engine's C# locomotion/window logic is separate again: a clip importer cannot reproduce arbitrary MonoBehaviour behavior. Port the movement intent into the native live controller; do not execute imported scripts. Its original window-moving code is platform-specific.

AssetRipper's animation converter reconstructs muscle float curves bound to an Animator; that does not itself provide a verified standalone muscle-to-pose solver. Legacy UniVRM-based exporters remain development-only references. The live plugin uses a standalone Unity Player rather than an exported pose cache. General Unity package/controller loading is not implemented.

Primary references:

- [Unity muscle definitions](https://docs.unity3d.com/Manual/MuscleDefinitions.html)
- [Unity HumanPoseHandler](https://docs.unity3d.com/ScriptReference/HumanPoseHandler.html)
- [AssetRipper animation conversion source](https://github.com/AssetRipper/AssetRipper/tree/master/Source/AssetRipper.Processing/AnimationClips)
- [VRM Animation specification](https://vrm.dev/en/vrma/)
- [Mate-Engine source and asset license](https://github.com/shinyflvre/Mate-Engine/blob/2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4/LICENSE.md)


## Application CI

`build.toml` owns the platform selections and calls `build.sh`. Linux compilers
and dependencies live in the Dockerfile; Windows uses `src/ci/build.sh` with native
MSVC and the explicitly selected Rust toolchain. Application build requirements
remain source-owned.

From the repository root, `bash src/ci/build.sh` builds and exports the final
artifact stage to `build/distribution/` on Linux. Docker chooses the runnable host
architecture. On Windows, the internal Bash build helper runs native Cargo/MSVC commands directly. Hosted CI selects independent Linux and Windows x64 and ARM64
runners. Windows builds the Rust application, not the KDE controller. macOS remains
unimplemented.

The Windows Bash build path runs Rust formatting, unit tests, Clippy and release compilation.
Its native-host check creates hidden HWNDs and exercises real GDI bitmap upload and
resource cleanup. It never opens a model picker or moves the pointer. The packaged
output is `build/distribution/bin/desktop-companion.exe`. This does not establish
avatar rendering or GPU-driver compatibility; those need a real model and supported
interactive desktop. Windows runner labels are documented in the
[GitHub runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).

Rust and Plasma stages share their dependency environment, then build separately.
The Rust stage runs formatting, all unit tests, Clippy and release compilation.
The Plasma stage builds the Qt/KDE backend and cursor helper. Neither starts an
application, compositor, Plasma shell or GPU presentation session. Missing packages,
compiler failures and test failures are errors; no runnable stage is silently skipped.

The final stage exports only the application executable, cursor helper and Plasma
package. Build/test caches, downloaded dependencies and user assets are not exported.
Private VRM/VRMA files and development Unity reference tooling are excluded by
`.dockerignore`; the two bundled animation assets retain their tracked exceptions.
No dependency script installs anything into the user's desktop session.

A component check can build only the Plasma stage:

```sh
docker build --target plasma-build --file src/ci/Dockerfile src
```

This is a component build, not extension workflow evidence. For actual local
workflow runs follow [local testing](../rules/contracts/repository/local-testing.md).
Full visual acceptance still needs a supported Windows or KDE/Wayland session and
permitted local model assets; CI cannot establish that coverage from headless unit
tests. Docker/act running Linux on a Windows host cannot validate native Windows
jobs. Report that unavailable coverage separately from native component checks.

Dependency references:

- Bevy's minimum Rust version: https://docs.rs/crate/bevy/0.20.0/source/Cargo.toml
- KF6 build dependencies: https://packages.fedoraproject.org/pkgs/kf6-kconfig/kf6-kconfig-devel/
- Qt QML development packages: https://packages.fedoraproject.org/pkgs/qt6-qtdeclarative/qt6-qtdeclarative-devel/

Generated binaries require a runtime compatible with the selected build distribution.
This environment is not a guarantee of portability to every Linux distribution.

This infrastructure conversion does not rewrite installed animation libraries, playback
selection files or model-bound reference exports. Their existing application-local
storage formats remain a separate migration concern from the plugin API descriptor.


## Windows platform boundary

This platform crate owns Windows FFI. The application crate keeps its
`unsafe_code = "forbid"` policy and consumes safe events, rectangles and pixels.
`Host` is confined to its creating thread and owns its hidden controller window,
click-through overlay, GDI backing bitmap, icon, session mutex and DPI context.
Its drop order removes the notification icon and destroys HWNDs while callback
state remains alive, then releases native handles and restores the DPI context.

The native callback queues commands. Popup menus and file dialogs run outside
callback-state borrows, only after user interaction. The hidden probe does not
register a notification icon, show windows, activate a window or inject input.
An Explorer restart re-registers the real controller's notification icon.

The overlay uses `WS_EX_NOACTIVATE`, `WS_EX_TRANSPARENT`, `WS_EX_TOOLWINDOW` and
`WS_EX_LAYERED`. `UpdateLayeredWindow` receives top-down premultiplied BGRA in a
bounded 32-bit DIB. The caller owns animation and model validation; this crate
neither loads models nor grants plugin execution authority. The tray icon is
original procedural artwork, with no external asset dependency.

Windows SDK notification-interface selection (`NOTIFYICON_VERSION_4`) is an
external API requirement, not an application compatibility version or a legacy
adapter. Settings and plugin contracts remain structurally validated.

API references:

- [Notification area](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area)
- [Notification icon structure](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw)
- [Layered window presentation](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-updatelayeredwindow)
- [Window features and input behavior](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)

## Performance measurements

The development profile optimizes application code as well as dependencies.
To record an actual bounded Windows run, set `DESKTOP_COMPANION_PROFILE` to a file
under root `build/reports/` and pass `--run-for SECONDS`. The report counts completed
frames and native uploads, records render and presentation timing, the viewport
and effective user frame limit. It is component evidence, not a CI pass.

Windows pacing defaults to 60 FPS. The native tray frame-rate slider applies live;
zero means Unlimited. GPU readbacks are bounded independently of the user rate
limit. On a new frame or DPI change, the host uploads native-sized premultiplied
BGRA; unchanged frames are reused and movement only repositions the overlay.

The Windows flyout is app-owned and anchored to the actual notification icon with
`Shell_NotifyIconGetRect` and `CalculatePopupWindowPosition`. Native button and
trackbar controls retain keyboard operation; the panel uses rounded DWM corners,
accent-colored active tiles and high-contrast system colors when requested.
It does not embed or modify the shell's Quick Settings panel, use undocumented
shell hooks, or add a browser/runtime dependency. `flyout.rs` owns its controls and
cancellable region selector; the application controller owns persisted choices.

`--windows-controls-preview build/reports/windows-controls.png` renders the actual
controls into an offscreen bitmap without showing a window or taking focus.
Some system EDIT implementations omit their paint in a hidden preview; their
values and apply notifications are checked separately through the native controls.
This assists visual review but does not prove pointer interaction or accessibility
with a screen reader. The native probe checks real command/slider notifications,
exact look-transition values, invalid regions and unchanged foreground focus.

## Unity/Mate decoder plugin

`plugins/builtin/unity` registers `animation.decode.unity` and
`motion.evaluate.humanoid` through typed host APIs. The decoder only consumes
bounded source bytes. The live provider owns a separate Unity Player process;
only the trusted built-in registration can select its executable. Input assets
cannot declare commands, elevate privileges, register execution providers, or
supply scripts. Other format providers can implement the same motion interface.

The implemented input is a text Unity `.anim` AnimationClip with scalar float
curves. The original properties, binding paths/classes, flags, keys, tangents,
weighted tangents and source infinity settings are retained. The shared curve
primitive evaluates Hermite/weighted Bezier/step segments with explicitly clamped
key bounds. It does not guess Unity-specific infinity semantics. The source clip's
selected time range and loop flag are distinct from those per-curve settings.
Nested aliases, duplicate fields, script bindings, unsupported curve collections,
invalid times/numbers and budget overruns fail explicitly. Native binary serialized
assets, `.me` AssetBundles/ZIP mods, controller execution and scene/model import
are not implemented yet and are not advertised as registered extensions.

Inspect and sample original source curves without opening the renderer:

```sh
./build/target/debug/desktop-companion --decode-animation PATH.anim 0.5
```

On Windows the executable has the `.exe` suffix. Output explicitly reports
`playback_supported: false` and the required muscle, goal, root-motion or transform
binding stages. A successful curve decode does not establish skeletal playback.
An attempt to select these curves as a playable motion fails with those requirements;
it never substitutes the bundled animation. VRMA remains the implemented playable
motion provider. The incomplete native Humanoid evaluator has been removed.
The optional external Unity worker is implemented for live Mate demo playback.
It is selected for the bundled demo only when installed; explicit VRMA selections
retain native playback. A selected worker failure is reported instead of silently
substituting VRMA. The earlier model-bound Mate reference playback remains available
for comparison and is not a general Unity importer.

Build the optional Player from Bash using your native Windows Python:

```bash
python src/tools/build-unity-worker.py --editor 'C:/Program Files/Unity/Hub/Editor/6000.6.6f1/Editor/Unity.exe' --arch arm64
bash src/tools/windows.sh unity-check 'C:/path/to/model.vrm'
bash src/tools/windows.sh start --model 'C:/path/to/model.vrm'
```

The builder imports the three pinned original Mate clips into the isolated project
under `build/reference/unity-worker`; the compiled Player and data live under
`build/plugins/unity`. This is live engine evaluation, not sampled pose tables.
An activated Editor is needed to build, not to run the Player. The worker currently
accepts default-limit VRM 0 humanoid rigs; VRM 1 and custom-limit adapters are not
implemented. General raw `.anim`, `.me`, bundles and controller installation remain
separate import work; the demo build contains the three named original clips.

Packaged installations can place the complete Player directory beside the app at
`plugins/unity/`. `COMPANION_UNITY_WORKER` explicitly selects another trusted
Player executable. The host uses an authenticated loopback connection with bounded
messages, validates the returned joint set and finite transforms, times out failed
requests, and terminates its child on detach. No file paths or scripts are passed
as animation input. This trusted built-in process is **not an OS sandbox**; external
plugin installation, filesystem/network confinement and automatic worker recovery
are not implemented. Ordinary native builds and CI do not require Unity.

The demo uses Mate V2's 0.4-times idle rate. Live poses already include directional
facing; the host does not apply a second heading turn. Desktop translation and
optional ground correction remain host-owned.

Player/Editor comparisons cover idle, both walk directions and blending with foot
IK. Development reference commands are in `worker/Assets/Editor/BuildWorker.cs`;
`cargo run --manifest-path src/cargo/Cargo.toml -p companion-unity --example live -- WORKER RIG.json`
exercises the Rust plugin bridge without a renderer. Private rigs and comparison
outputs belong under root `build/reports/`.

Original Mate reference inputs are kept locally under
`build/reference/mate-engine/originals`, preserving upstream paths and `.meta` GUIDs.
They are not part of application packaging or a replacement pose cache. The source
revision and upstream license accompany them; Mate's asset redistribution terms
must be respected rather than treating public source availability as a permissive
asset license.

References:

- [Mate model exporter](https://github.com/shinyflvre/Mate-Engine/blob/2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4/Assets/Editor/MEModelExporter.cs)
- [Mate mod exporter](https://github.com/shinyflvre/Mate-Engine/blob/2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4/Assets/Editor/ModExporterWindow.cs)
- [Upstream asset terms](https://github.com/shinyflvre/Mate-Engine/blob/2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4/LICENSE.md)
- [Unity weighted keyframes](https://docs.unity3d.com/ScriptReference/Keyframe-weightedMode.html)
