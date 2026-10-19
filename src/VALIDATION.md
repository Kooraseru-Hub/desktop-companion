# Local milestone validation

Tested October 18, 2026 on the user's KDE Plasma Wayland session. These are local results, not CI or cross-platform certification.

## Environment

- KWin 6.8.0; Qt 6.12.0; one 1920×1080 output at scale 1.
- Renderer: NVIDIA GeForce RTX 2060 through Vulkan. KWin composites on the Intel integrated GPU.
- Rust 1.97.1, stable; Bevy 0.20.0; bevy_vrm 0.5.0 with the documented stable API patch.
- Existing Luau Language Server 1.70.1 found inside the installed JohnnyMorganz VS Code extension. No server installation was needed.
- Test asset: local `mambo.vrm`, VRM 0.0 / UniVRM 0.53.0. SHA-256: `179de38817c5fc8baaf272ab89dbe2880c5bf2e99c07e96c36ba44d921bbaa9e`.

## Build and compiler checks

Passed:

```sh
(cd src && cargo build --locked -j 4)
(cd src && cargo fmt --check)
(cd src && cargo clippy --locked --all-targets -- -D warnings)
(cd src && cargo test --locked)
```

Three tests passed: sparse skin compaction preserves all referenced joints and inverse bind poses, MSAA resolve converts to straight alpha in linear space, and the Wayland buffer has native-endian premultiplied ARGB channels. Case data lives under `src/tests/`. No diagnostics were suppressed.

The imported minimal standard Luau definition file was accepted by the installed language server with the strict `.luaurc` and template settings. There is no application Luau yet, so no scripting behavior is claimed as tested.

## Rendering and native integration

The actual VRM rendered in a stationary, upright T-pose with its textured MToon materials. The 480×560 capture has transparent background pixels (alpha 0), opaque character pixels (alpha 255), and partially covered antialiased edge pixels. The visible character bounds are `(48, 30)..(432, 530)` within the capture. Captures were visually inspected.

The model's original skin tables exceed Bevy's 256-joint limit. The runtime compacts the tables to 109/110 referenced joints per primitive before extraction into the renderer. It preserves vertex positions, weights, joint identity, and inverse bind matrices. Bevy logs its original joint-count warnings before this adaptation; those diagnostics remain enabled. The source VRM is never rewritten.

Wire-level Wayland inspection verified:

- `zwlr_layer_shell_v1.get_layer_surface(..., layer=3, namespace="desktop-companion")`.
- `set_keyboard_interactivity(0)`.
- `set_exclusive_zone(-1)`.
- An explicitly empty input region, with no region rectangles added.
- No `get_xdg_surface` or `get_toplevel` request.
- One pixel-buffer presentation, with no frame callback/redraw loop during idle.
- Layer-role and surface destruction on shutdown.

A temporary KWin script inspected only this process's surface and was unloaded after testing. It reported `skipTaskbar=true`, `skipSwitcher=true`, `active=false`, and geometry `(1416,456,480,560)` on the tested output. The ordinary test application retained keyboard focus when the companion mapped. Switching to a second test application activated that application and left Mambo visible.

KWin also reports generic `normalWindow=true` and `keepAbove=false` properties for this layer surface. The actual Wayland role is `layer_surface`; stacking comes from the overlay layer. The protocol trace and KWin taskbar/switcher properties establish the relevant behavior independently of those generic flags.

Desktop screenshots were inspected over two differently colored native Qt application windows and a fullscreen Qt window. Mambo remained visible, with genuine transparency, in all three cases. This verifies the tested KWin configuration, not every compositor/fullscreen policy.

## Input and lifecycle

A separate temporary test client used KWin's fake-input protocol to deliver real compositor-routed events into a fullscreen native Qt test application. It clicked `(1660,660)`, on an opaque torso pixel, and `(1420,460)`, on a transparent background pixel within the companion's surface. Both clicks reached the underlying application. Both test `a` key events also reached it, and it retained focus. The input-test helper is not an application dependency or runtime feature.

SIGTERM and SIGINT were each tested. Both produced exit code 0 and clean surface destruction. The bounded CLI and failure paths were checked: help exits 0; an unknown argument, missing model, nonpositive duration, or unavailable Wayland endpoint exits 1. No conventional-window fallback was created.

After rendering, the final build spent 60 seconds idle, sampled every 10 seconds:

- CPU time remained at 172 ticks throughout, at 100 ticks/second: no additional measured process CPU time.
- RSS remained at 325,008 KiB (about 317 MiB) throughout.
- The Wayland host presented one frame across the test.

An earlier run held steady at about 300 MiB. This is a nontrivial memory baseline even though the host is idle. These short runs show stable sampled memory and no busy frame loop; they do not establish leak freedom over hours or days. Ongoing compositor GPU work was not benchmarked separately.

All temporary test windows, KWin inspection scripts, and test companion processes were closed after verification. A separate persistent instance can be launched using the README command.

## Local evidence

Generated, Git-ignored artifacts:

- `build/compile.log`, `build/clippy.log`, `build/tests.log`, `build/luau-check.log`.
- `build/render.log`, `build/mambo.png`.
- `build/wayland.log`, `build/runtime-results.json`.
- `build/desktop-normal-a.png`, `build/desktop-normal-b.png`, `build/desktop-fullscreen.png`.
- `build/input-results.json`, `build/input-runtime.log`, `build/boundary-results.json`.

## Limits and next development step

This is a single static frame retained by KWin, rendered from the model at startup. No animation, physics, Luau execution, dragging, settings UI, or desktop-object integration exists.

Windows/macOS/X11 hosts are unimplemented. Only the supplied VRM and this single-output scale-1 session were validated. Other VRM poses, material features, output scales, monitor hotplug, and compositor policies require their own tests. Fractional scaling currently uses compositor resampling. The scene-loading/capture loop has a 90-second deadline after engine initialization; GPU initialization has no independent deadline. Shutdown signals registered for desktop mode are consumed when presentation starts, so a signal during startup may be deferred until rendering finishes.

Before adding movement, integrate ongoing engine output with native surface presentation while preserving the proven layer-shell role, focus policy, and input region. Avoid turning the one-time CPU readback into an unmeasured per-frame transfer path.

## Per-user development runtime

The development helper was tested with restart/rebuild, clean replacement of the previous process, and status reporting. The running executable and working directory resolve beneath `/run/user/1000/desktop-companion`; the PID and log are stored there as well. The original workspace-launched instance was stopped. Builds still use the repository's `build/target` cache, and only the successfully built executable is copied into the runtime directory.
