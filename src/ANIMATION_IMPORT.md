# Animation import and live playback

The application loads user files through reusable format packages. The core runtime remains Unity-free. Neither the app nor installed asset packages may require Unity Editor, Hub or Player. Unity may be used during development to evaluate/export reference animations. Small redistributable asset libraries are a separate possibility, subject to their actual capabilities and licenses. Importing parses motion data; every frame still evaluates that data live, blends poses and applies optional constraints. Storage format and live animation control are separate concerns.

## Public library interface (implemented)

On Linux, the default library is `$XDG_DATA_HOME/desktop-companion/animations`, falling back to `~/.local/share/desktop-companion/animations`. macOS uses `~/Library/Application Support/desktop-companion/animations`; Windows uses `%APPDATA%/desktop-companion/animations`. `DESKTOP_COMPANION_ANIMATIONS` overrides the directory. These are ordinary user-accessible files, not a remote upload or proprietary archive.

From the repository root, after building:

```sh
build/target/debug/desktop-companion --import-animation /path/to/walk.vrma my-walk
build/target/debug/desktop-companion --list-animations
build/target/debug/desktop-companion --set-walk-animation my-walk
build/target/debug/desktop-companion --walk-animation my-walk
# Direct source paths remain supported; import is optional.
build/target/debug/desktop-companion --walk-animation /path/to/walk.vrma
```

Imports validate first, preserve the original bytes and refuse existing IDs. An entry is a directory named by its ID, containing `source.vrma` and `manifest.json`. The manifest is published last; incomplete entries have no manifest. Version 1 fields are `version`, `id`, `source` (local filename), `format`, `duration_seconds` and `humanoid_tracks`. IDs contain 1–80 ASCII letters, digits, hyphens or underscores. Preserve accompanying licenses yourself; importing does not grant redistribution rights. Deleting an entry removes it from the library on the next launch.

`--set-walk-animation FILE_OR_ID` validates a motion and saves the walk slot in library `playback.json` (version 1, `walk` string). The next launch uses it; an explicit `--walk-animation` overrides it. The command interface works without a display or GPU. Both direct-file playback and library playback use `app/motions.rs::decode`; future adapters belong behind that same entry point. There is currently no file picker, drag-and-drop, running-process library reload or animation selection in the Plasma applet. Only VRMA 1.0 is playable today. The current Mate profile bypasses VRMA for idle/walk and uses original-model local poses with native transition/locomotion and mouse-tracking logic; see [LOCOMOTION_VALIDATION.md](LOCOMOTION_VALIDATION.md). A general graph and arbitrary Unity importer remain unfinished.

## Adapter contract and support boundaries

| Source | Current behavior | Work required for native support |
| --- | --- | --- |
| `.vrma` | Validated and playable; imported or direct | Extend supported channels beyond humanoid rotations and hips translation as needed |
| Unity text `.anim` | Reports an explicit unsupported error; identifies common Humanoid muscle attributes | Parse full curves, interpolation and bindings; Generic clips require a source skeleton mapping; Humanoid clips require avatar-aware muscle evaluation |
| Unity binary `.anim` | Unsupported | Unity serialization reader, then the same evaluators |
| `.unitypackage` | Unsupported with dependency explanation | gzip/tar asset inventory, GUID resolution, nested clip/avatar dependencies; package contents must remain data, never executable editor scripts |
| MMD `.vmd` / `.vpd` | Unsupported with constraint explanation | Actual content validation, name decoding, bone profile, interpolation, coordinates/units, append transforms and IK controls |

The dispatcher does not claim that checking an extension implements a format. Rejected sources are never registered as playable library entries. Unity diagnostic detection is a limited text probe, not a full YAML parser.

Adapters should produce a common skeletal motion representation: source hierarchy and reference pose, mapped humanoid tracks, interpolation, duration/loop metadata, separate root trajectory, events and format-specific constraints. The existing `Clip`/`Track` evaluator is the first implementation of this boundary; its glTF parser and storage types still need separating before a second playable adapter lands. Do not discard unsupported channels silently during future imports. Skeleton mappings belong to reusable profiles, not hardcoded per-character hacks. Cache entries should carry importer version and source identity once conversion caching exists; original assets remain available.

The live controller owns state, parameters, phase, playback speed and transitions. A single locomotion owner chooses world position and facing; root motion must be explicitly extracted, applied or suppressed, never competing with path placement. Evaluate and blend local skeletal poses first, apply root placement next, optional ground/IK constraints last, then skin/render. The Mate controller moves immediately while blending into directional walking over one second, and blends back to idle over half a second. This removes the frozen-pose pivot, but is a blended stepping turn rather than a separate authored turning clip. Walk phase uses the selected clip duration, and speed/distance are scaled in logical pixels so frame resizing does not change the intended desktop pace.

## Mate-Engine investigation

Reference revision: `2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4`. Local reference assets remain ignored under `build/reference/mate-engine`; they are not redistributed with this project.

`PET_WALK_LEFT.anim` and `PET_WALK_RIGHT.anim` contain Humanoid muscle float curves, RootT/RootQ and goal streams, rather than ordinary per-bone rotation curves. They run at 24 Hz with a 1.4166666-second loop and opposite orientation offsets. Reading their YAML is possible; treating muscle values as Euler angles would produce incorrect motion. Faithful Unity-free playback additionally needs the avatar's muscle ranges/reference axes, Human bone mapping, body/root conventions, muscle evaluator and matching constraints. This evaluator is not implemented here. Supporting arbitrary Unity packages cannot be promised from clip parsing alone.

Animator Controller state transitions and parameters are separate assets. Mate-Engine's C# locomotion/window logic is separate again: a clip importer cannot reproduce arbitrary MonoBehaviour behavior. Port the movement intent into the native live controller; do not execute imported scripts. Its original window-moving code is platform-specific.

AssetRipper's animation converter reconstructs muscle float curves bound to an Animator; that does not itself provide a verified standalone muscle-to-pose solver. UniVRM/HumanPoseHandler-based exporters require Unity; they are usable as development-only reference/export tools, not as a final-product importer dependency. No faithful Unity-free replacement has yet been verified. This remains a substantive implementation/research task, rather than a finished conversion feature.

Primary references:

- [Unity muscle definitions](https://docs.unity3d.com/Manual/MuscleDefinitions.html)
- [Unity HumanPoseHandler](https://docs.unity3d.com/ScriptReference/HumanPoseHandler.html)
- [AssetRipper animation conversion source](https://github.com/AssetRipper/AssetRipper/tree/master/Source/AssetRipper.Processing/AnimationClips)
- [VRM Animation specification](https://vrm.dev/en/vrma/)
- [Mate-Engine source and asset license](https://github.com/shinyflvre/Mate-Engine/blob/2c5ea6b8f4cf5e1773a0816b46d9267cda5174d4/LICENSE.md)
