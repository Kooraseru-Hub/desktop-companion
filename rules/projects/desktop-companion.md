# Desktop Companion project rules

These rules apply to work on Desktop Companion. They supplement the tracked Rust language, writing and comment conventions under `rules/languages/rust/`.

## Owners and boundaries

- `source/cargo/` owns the Rust workspace manifest, lockfile and explicit Cargo configuration. Never add another root Cargo manifest or an implicit configuration copy.
- `source/app/` owns shared rendering, animation, navigation, content selection and persistent preferences.
- `hosts/windows/` owns Windows application integration, native tray/overlay APIs and the Windows build operation. `hosts/linux/` owns Linux integration and its build operation; `runtime/wayland/` isolates GPU/Wayland unsafe code.
- `source/main.rs` composes the selected host with the shared application through `source/api/host.rs`. Host and architecture folders register implementations through `hosts/<os>/build.luau`, `runtime/mod.rs` and `targets/<architecture>/build.toml`. Folder names determine identity; target policy files hold runner and compiler requirements, never an inventory. Dispatch through the shared callable shape. Application modules must not import concrete host implementations.
- `source/api/plugin/` owns common plugin capabilities. `plugins/built-in/` owns compiled-in providers; external worker processes are not automatically trusted.
- `hosts/linux/runtime/plasma/` owns the KDE/Qt integration; the companion's character renderer must not become a conventional application window.
- `assets/repo/` holds repository-only media. `assets/workshop/` holds bundled defaults under `characters/`, `animations/`, and `emotes/`. Animation authoring sources live with their development tools. Never commit private models, Mate exports, unlicensed media, or captured desktop content.
- `source/packaging/` owns shared factory-resource staging. `source/build.luau` delegates application builds to the selected host; these are importable modules, not independent CLIs.

Host distribution environments follow `hosts/<host>/distributions/<name>/build.json`.
Folders supply identity; each declaration supplies `build` settings and optional
`image` requirements. Recipes, installation helpers, and platform probes stay with
the host. Fabricator discovers, validates, executes, and packages these definitions;
it must not own a second list of hosts, distributions, or compiler environments.
Development executor tooling remains under `ci/integration/`.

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
- Run targeted formatting, compiler checks, workspace tests, Clippy and named validation cases through `lune run ci/main.luau preflight`. Run integration builds and native smoke checks through extension-owned Local Actions workflows. Local preflight does not establish full target coverage, accepted receipts or publication eligibility. Do not bypass these entry points with direct Cargo, act, development scripts or application launches; report unavailable tooling or runners explicitly.
- Headless checks cannot establish compositor layering, native UI focus, actual GPU output or model fidelity. Report untested runtime coverage accurately.

Contributor commands belong in the root README; architecture progress belongs in
`.github/planning/repository-architecture.md`. Do not add source-directory guides.
