# Repository architecture and implementation progress

This records approved direction and current progress. It is not a substitute for
the contracts under `rules/`, compiler results or runtime acceptance.

## Owners

```text
source/
  main.rs                    executable composition only
  api/
    host.rs                  compiled desktop-backend contract
    plugin/                  shared content-provider crate
  app/
    mod.rs                   shared startup and headless operation
    cli.rs                   argument and low-frequency preference commands
    animation/               playback, original-rig recordings, gaze and IK
    rendering/               scene, GPU capture and skin preparation
    navigation/              portable roaming behavior and motion calibration
    content/                 providers, Workshop, resources and model selection
    preferences/             SQLite ownership and non-destructive legacy imports
  cargo/                     one workspace, lockfile and explicit configuration
  packaging/                 shared Luau resource staging and acceptance cases
  build.luau                 source-owned build selection, no standalone CLI
  build.toml                 target and factory-resource declarations
hosts/
  mod.rs                     build-time host selection
  windows/
    mod.rs                   native application session and diagnostics
    native/                  safe native crate and isolated Windows FFI
    build.luau               Windows toolchain, checks, compilation and staging
  linux/
    mod.rs                   Linux session composition
    session.rs               Wayland event loop and native lifecycle
    frame.rs                 validated native area/control messages
    cursor.rs                installed KDE cursor helper integration
    present.rs               GPU presentation adapter
    present.wgsl             presenter shader
    wayland/                 raw native-handle lifetime crate
    plasma/                  CMake, Qt backend, QML package and runtime controller
    build.luau               Linux distribution operation
    Dockerfile               Linux compiler/dependency environment
    Dockerfile.dockerignore  explicit distribution input boundaries
plugins/
  built-in/
    vrm/                     combined native VRM/VRMA provider and owned vendor code
    unity/                   Unity format/live-motion support and reference tooling
assets/                      authored distributable inputs
ci/                          orchestration, validation, evidence and publication
build/                       disposable compiler, diagnostic and distribution output
```

Directories have actual owned contents. Additional files are extracted only when
they have an independent responsibility; neither equal file sizes nor a required
class skeleton determines the module tree. Source has no README or setup guide;
contributor commands belong in the root README.

## Application, hosts and providers

The shared application depends on the host contract, not on Windows or KDE
implementations. The executable composition root selects a compiled host. Native
crates expose narrow safe APIs and do not depend back on the application crate.
The initial host contract owns session execution and platform diagnostics. Future
capabilities should be added when an implemented host requires them.

Adding a host means implementing its contract, native integration and declared
build target. No empty macOS backend, dynamic host loader or arbitrary binding
framework is implemented or required.

Content providers remain independent of hosts. Unity supports its specific
animation format and optional live evaluation; it is not the application renderer.
VRM and VRMA share a compiled provider with independent import capabilities.
Future FBX and MMD providers must use the content capability boundary rather than
replace application lifecycle or raise the core platform requirements.

The current renderer still directly uses VRM rendering types. General model
preparation/render handoff, external plugin installation and executable sandboxing
remain unfinished. Metadata cannot create executable authority. Native VRM/VRMA
remain usable without a Unity Player; Player comparison requires the explicit
`unity-player-development` feature.

## Execution and build ownership

Agents trigger tests and smoke runs through GitHub Local Actions using the command
bridge. The bridge exposes run status, real saved log paths and read-only editor
diagnostics. It does not fabricate History or clear language-server diagnostics.
If the bridge is unavailable, report the missing execution route rather than
silently running Cargo or act directly.

`ci.yml` retains the full matrix, evidence and publication boundaries.
`development.yml` is local native verification using the same source-owned build
modules; it creates no accepted publication evidence and cannot publish. Its native
runner works inside the trusted local checkout, not a sandbox. Only trusted local
source belongs in that execution context. Hosted users and PRs must not activate it.

`source/build.toml` selects builds through `source/build.luau`. Each host owns its
complete compiler/environment procedure. CI remains language-agnostic. Platform
modules are importable APIs without standalone argument parsers or import-time
build effects. The former development build shell entry points and Python resource
packager are removed. Linux's installed runtime controller remains native lifecycle
integration; it does not compile code or depend on a developer checkout.

Resource staging validates declared inventory, paths, regular-file boundaries,
defaults and actual content hashes before replacing a baseline. Failed staging
preserves the previous baseline. Publication authority remains repository-owned.

## Resources, user content and state

Factory resource selection lives in `source/build.toml`. Packaged metadata uses
logical resource identities, relative paths, defaults and integrity hashes without
a schema-version number. The current distribution stages `bin/` and
`share/desktop-companion/resources/` on both supported platforms.

The baseline contains distributable idle/walk animations and the retained walk
license. No redistributable factory model is selected. Personal Mambo, extracted
Mate data and captured desktop content must not enter distribution inputs.

SQLite stores preferences independently of deletable Workshop content. Discovery
does not prove file validity or provider availability. Saved primary, desired,
pending and active selections remain distinct; failed replacement retains the
active avatar. Existing legacy imports preserve newer choices and original inputs.
Deleting Workshop does not erase preferences. Factory restoration is explicit and
refuses overwrite; it never silently reinstalls deleted user content.

Locomotion behavior retains explicit pixel/time units and provider calibration.
Navigation owns world placement; authored motion evaluation precedes optional IK.

## Verification status

- Relocation, module imports, embedded fixtures, Cargo paths and publication inputs
  have been updated together.
- Native Windows Local Actions Development #11 passed repository validation,
  compiler checking, 40 Rust tests, Clippy with warnings denied, compilation,
  hidden host checks and resource staging. Resource acceptance also checks omitted
  factory defaults and preservation of a previous baseline on invalid declarations.
- Luau LSP analysis of `ci/`, `source/` and `hosts/` passed using the maintained
  strict configuration and Lune definitions.
- The read-only editor bridge reported zero repository diagnostics after reload.
  Language diagnostics and compiler warnings remain enabled.
- Native Linux/Plasma acceptance, the revised Linux distribution build and full
  configured CI remain unverified in this pass. Windows checks do not establish
  Linux presentation, macOS support or visual animation fidelity.
- Installed execution from an unrelated working directory and all missing/corrupt
  resource recovery cases remain explicit acceptance concerns, not assumptions.

The local conformance contract now permits optional `hosts/`, with a focused
acceptance case. The independent hosted conformance workflow still fetches its
authority from upstream Template; that upstream needs the corresponding approved
ownership change before it can assess this layout without reporting drift.

Retain compiler caches under `build/temp/`, diagnostics under `build/debug/`, and
completed distributions/publication outputs under `build/results/`. Source inputs
and authored assets must survive deletion of the entire build directory.
