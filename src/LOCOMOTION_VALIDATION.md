# Native Mate-Engine locomotion and idle tracking — October 19, 2026

Mambo now uses original-rig local poses for Mate-Engine's idle and walk, with native locomotion and additive mouse tracking. This supersedes the previous VRMA walk experiment: its skeleton reconstruction/retargeting produced incorrect leg motion, and its clip-only sampling lost directional orientation settings. The user confirmed that the corrected original-rig version works.

## Reference and verification

The separate `../Mate-Engine` checkout is pinned to `2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4`. Open `../desktop-companion.code-workspace` from this document's directory to inspect both repositories. The reference remains outside the companion source and is not redistributed with it.

The locomotion states are in **AvatarAnimatorControllerV2 1.controller**, not the similarly named controller without the ` 1` suffix. Its WalkLeft/WalkRight transitions take one second into walking and half a second back to idle. The walk clips differ in their directional orientation settings. The source window logic moves immediately when a walk starts, at a reference 200 logical pixels/sec over 250–550 pixels, chooses direction away from an edge, and waits 10–20 seconds between decisions. The native host reproduces this movement intent inside the selected frame, with root direction blended through the transition. It does not execute Windows window-positioning code.

`tools/unity-reference/Assets/Editor/LocalPoseReference.cs` evaluates PET_IDLE and both PET_WALK clips directly on the user's **original VRM0 Avatar**, preserving its hierarchy, rest transforms and muscle settings. It does not reconstruct a normalized skeleton or export the active motion through VRMA. Unity's Z-reflected transforms are converted back to the model's glTF coordinates. The development cache contains bone-local transforms, reference world positions, exact model SHA-256 and sampled frame times. The runtime validates the model identity and bind pose before using these poses.

Both Unity 2022.3.9f1 and Mate-Engine's own Unity **6000.2.6f2** completed reference evaluation. The native FK checker compared 321 frames, including all mapped bones and both feet. Against the 6000.2.6f2 reference, maximum joint position error was **3.63784e-7 m** and maximum foot-separation error **1.78814e-7 m**. Native rest-bind error reported zero at the printed precision. Evidence is local in `build/mate-pose-comparison.json` and `build/mate-pose-comparison6000.json`.

The active model-bound poses and license/provenance sidecars are stored in the user animation library under `profiles/mate-engine-mambo/`. Library `playback.json` selects the file through `mate_reference`. These are personal reference assets, not a universal animation format or redistributable Mate-Engine asset pack. Direct Unity `.anim`/`.me` loading for arbitrary users remains unfinished. The final desktop process has no Unity runtime dependency; Editors and the reference project are development tools only.

## Idle tracking and settings

The existing click-through layer-shell overlay cannot receive global Wayland pointer events. A small Qt DBus helper loads a KWin cursor script, throttles updates, and supplies only cursor coordinates to the native host. Output origin, chosen frame, avatar viewport and current travel are accounted for when projecting the cursor into the scene. The script is unloaded when the helper's parent pipe closes; a clean start/sample/exit was exercised. Other compositors do not yet have this cursor adapter.

Tracking adds spine/chest/upper-chest, head and eye rotations after the base pose, with source head limits of 45° yaw / 30° pitch and eye limits of 12°. It fades out during locomotion. On returning to idle it waits 150 ms, then acquires the cursor through a critically damped influence envelope. Inactive pose filters return to neutral, so a previous walk's retained head target does not reappear abruptly. Every frame starts from the base pose; additive rotations do not accumulate.

The installed Plasma tray popup exposes **Follow mouse while idle** and **Look transition**, alongside optional foot IK and the existing frame/process controls. Settings persist in `desktop-companionrc` and apply through the atomic frame update without restarting Mambo. The native Qt properties were exercised through a settings round trip and restored; the loaded widget published the new fields. Plasma was reloaded with inherited LC_ALL removed to preserve the user's locale/clock format.

## Checks and evidence

Nine Rust tests pass. They cover gaze limits, idle acquisition/release, pose reset, locomotion bounds and phase, retargeting, optional IK, skin compaction, alpha, animation-library import and CPU/GPU mesh preparation. Formatting and Clippy with warnings denied pass. The Qt backend and cursor helper build with warnings denied. Persistent native playback reached walking in both directions, returning and idle, while retaining Overlay/dock, no keyboard focus, empty pointer region and no per-frame CPU readback.

A diagnostic recorder produces a six-second native walk/turn sequence plus a state trace; screenshot readbacks are confined to recording. Local evidence: `build/mate-motion-sequence/`, `build/mate-native-motion.mp4`, native runtime logs and `build/plasma-look-install.log`. No new resource benchmark or claim of arbitrary Unity-script/controller compatibility is made.
