# Application architecture

Use the [setup guide](GETTING_STARTED.md) to build and run, or the
[plugin author guide](../plugins/README.md) to add format support.

## Source and platform owners

`app/` owns rendering, animation, locomotion and model-selection coordination.
`api/plugin/` defines shared capability contracts. Provider implementations live
under `plugins/built-in/` at the repository root. The combined VRM provider handles
VRM inspection and VRMA decoding; Unity handles bounded source-curve decoding.
The renderer still depends directly on the VRM rendering library. Additional
formats need an actual preparation/render handoff, not merely an extension entry.

`platform/linux/wayland/` isolates GPU/Wayland FFI. `platform/linux/plasma/`
contains the native KDE controls, cursor helper and installed lifecycle controller.
`platform/windows/` owns native Windows overlay, tray and control APIs.
Application-facing adapters remain in `app/wayland.rs` and `app/windows.rs`.

`cargo/` is the single workspace, lockfile and explicit Cargo configuration owner.
`development/` stages developer builds into user runtime storage.
`packaging/` owns resource staging and platform build operations. Container recipes
and their ignore rules live under `config/docker/`.

## Persistent preferences and selection

`app/state.rs` owns SQLite preferences and low-frequency selection coordination.
The database stores JSON preference values in a keyed table. It does not establish
whether referenced files exist. Legacy KConfig, Windows settings and animation
playback selections are imported without overwriting newer choices; original files
remain intact. A corrupt database is reported rather than silently replaced.

Factory default, saved primary, desired selection and actually presented model are
separate. Choosing a saved primary is explicit. A missing primary remains remembered
and reports its failure; restoration does not automatically change an active model.
Factory selection is used when no primary is set. Loading failures retain an existing
active selection where the host supports replacement. Linux model changes currently
require stopping and starting the companion; the native controls explain this.

Useful commands, after building:

```sh
build/temp/cargo/debug/desktop-companion --preferences
build/temp/cargo/debug/desktop-companion --library-state
build/temp/cargo/debug/desktop-companion --primary-model /absolute/path/model.vrm
build/temp/cargo/debug/desktop-companion --clear-primary
```

`DESKTOP_COMPANION_DATA` overrides the user data root. Otherwise Linux uses
`$XDG_DATA_HOME/desktop-companion` (or `~/.local/share/desktop-companion`), Windows
uses `%LOCALAPPDATA%/desktop-companion`, and macOS uses
`~/Library/Application Support/desktop-companion`. macOS rendering is not implemented.

```text
user data/desktop-companion/
  state.sqlite
  workshop/                 # user-owned loose assets and collections
user runtime/desktop-companion/
  process and selection state, frame messages, development executable
```

`app/library.rs` discovers loose Workshop files without mandatory manifests.
Discovery is bounded and does not imply validity or loader support. Missing,
invalid, unsupported and disabled-provider conditions are distinct. Workshop
content cannot install or execute code. External plugin installation and an OS
sandbox are not implemented.

## Factory resources and recovery

`build.toml` selects distributable resources and category defaults. The resource
packager emits a JSON manifest with relative paths and SHA-256 digests. Runtime
lookup uses executable-relative installed locations, or an explicit
`DESKTOP_COMPANION_RESOURCES` override, independently of the working directory.

The current baseline includes idle and walk animations. No redistributable model
has been selected; personal Mambo is not shipped. An installation with no usable
model keeps its controls available with the renderer inactive.

The baseline can be loaded directly. `--restore-factory COLLECTION_NAME` explicitly
copies it into a new Workshop collection, refusing overwrites and preserving the
saved primary. Recovery never silently repopulates deleted Workshop content.
Missing or corrupt packaged resources require application repair or reinstallation.

## Animation and behavior

VRMA motions play natively. The existing animation library remains readable under
its original user-data location; `DESKTOP_COMPANION_ANIMATIONS` overrides it.
Direct motion files need no manifest. The older `--import-animation` command retains
its manifest-based collection format for compatibility; selection preferences now
live in SQLite. `--list-animations`, `--set-walk-animation FILE_OR_ID`, and
`--walk-animation FILE_OR_ID` retain their existing interface.

Model-bound Mate pose profiles remain supported for existing users. They are not
a general Unity importer and are not distributable application resources. Unity
Editor/Player comparison tooling lives with the Unity provider; the optional Player
path requires the explicit `unity-player-development` feature. Normal distributions
do not include a Unity runtime. Decoding a Unity `.anim` source curve does not
establish playable humanoid animation. MMD playback and generic Unity asset/model
import remain unimplemented.

User locomotion preferences have validated units: speed and distance in logical
pixels, timing in seconds. Clip calibration and navigation thresholds remain runtime
implementation details. `locomotion.json` is no longer a second settings store.
KDE controls expose roaming speed, separate avatar/frame sizing, cursor tracking,
ground IK and independent skeleton/foot/gaze diagnostics. FK filtering and pose
blending retain motion continuity; this is not a full-body IK solver.

## Generated output and validation

Compiler caches live under `build/temp/cargo/`, CMake under
`build/temp/cmake/plasma/`, diagnostics under `build/debug/`, and completed builds,
publication outputs and evidence under `build/results/`. User-owned content never
belongs in disposable build output.

```sh
cargo --config source/cargo/config.toml fmt --manifest-path source/cargo/Cargo.toml --all --check
cargo --config source/cargo/config.toml test --locked --manifest-path source/cargo/Cargo.toml --workspace
cargo clippy --config source/cargo/config.toml --locked --manifest-path source/cargo/Cargo.toml --workspace --all-targets -- -D warnings
python3 source/packaging/test_resources.py
bash ci/run.sh validate
```

Headless tests do not prove compositor layering, native Windows rendering or
interactive control behavior. Those require platform-specific runtime checks.
