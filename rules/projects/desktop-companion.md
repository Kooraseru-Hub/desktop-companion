# Desktop Companion project rules

These rules apply to work on Desktop Companion. They supplement the tracked Rust language, writing and comment conventions under `rules/languages/rust/`.

## Owners and boundaries

- `source/cargo/` owns the Rust workspace manifest, lockfile and explicit Cargo configuration. Never add another root Cargo manifest or an implicit configuration copy.
- `source/app/` owns Bevy rendering, model inspection, live animation, navigation and host-facing application lifecycle.
- `source/platform/windows/` owns Windows native tray and overlay APIs. `source/platform/linux/wayland/` owns the narrow GPU/Wayland unsafe boundary.
- `source/api/plugin/` owns common plugin capabilities. `plugins/built-in/` owns compiled-in providers; external worker processes are not automatically trusted.
- `source/platform/linux/plasma/` owns the KDE/Qt integration; the companion's character renderer must not become a conventional application window.
- `assets/animations/` contains tracked legal-to-redistribute reference animation assets only. Never commit private models, Mate exports, unlicensed media, or captured desktop content.
- `source/packaging/` contains internal app build operations; the public repository CI entry remains `ci/run.sh` -> `ci/main.luau`.

## Runtime guarantees

- Windows native overlay must not steal focus or accept normal character input. Keep desktop selection input explicitly isolated.
- Wayland uses a click-through layer-shell overlay, not an xdg-toplevel. Preserve correct surface, frame, alpha and compositor lifecycle.
- Validate VRM/VRMA assets by content and resource limits; file extensions only identify candidate import providers.
- Preserve one owner for root motion and world placement. Evaluate and blend a pose before ground/IK corrections and skinning.
- Keep the original source/animation data available when applying conversions; distinguish authored values from derived caches.
- An installed plugin is distinct from input data. Untrusted Unity assets must not execute arbitrary scripts merely by being imported.

## Rust writing and verification

- Follow `rules/languages/rust/language/comments.md`. Document public Rust contracts and explain complicated rig bounds, numeric transforms, quaternion validity, ancestry traversal, and lifetime invariants.
- Organize dense functions by clear phases with meaningful guard clauses; avoid nested positive paths that bury the core operation.
- Keep unsafe and FFI contracts small, justified and documented. Application code continues to forbid unsafe Rust where the crate enforces that lint.
- Keep Rust commands explicit: `cargo --config source/cargo/config.toml <command> --manifest-path source/cargo/Cargo.toml`.
- Run `cargo fmt`, workspace tests and Clippy when updating application code, and use the appropriate host-specific validation for Windows or KDE/Wayland.
- Headless checks cannot establish compositor layering, native UI focus, actual GPU output or model fidelity. Report untested runtime coverage accurately.

See the project README and `source/README.md` for implemented-versus-planned subsystem status.
