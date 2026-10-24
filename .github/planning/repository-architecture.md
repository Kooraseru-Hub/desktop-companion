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

Agents run targeted checks through the approved preflight dispatcher. Integration
builds and smoke runs use GitHub Local Actions through the command bridge. The bridge exposes run status, real saved log paths and read-only editor
diagnostics. It does not fabricate History or clear language-server diagnostics.
If the bridge is unavailable, report unavailable integration coverage. Targeted
preflight remains usable without the editor; direct Cargo or act is not a substitute
for the approved execution entry points.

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

The baseline contains the declared demo character, idle/walk animations and the
retained walk license under `assets/workshop/`. Repository media belongs under
`assets/repo/`; animation authoring inputs remain with their development tools.
Extracted Mate data and captured desktop content must not enter distribution inputs.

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


## Local validation

`ci/validation/registry.luau` owns stable check IDs and the existing full-validation
ordering. `preflight` selects those checks or exact named cases through the public
Lune dispatcher. Full validation retains its CI evidence and release-plan effects;
preflight writes only local reports under `build/debug/preflight/`. Reports are
validated by their supported fields and shapes without numeric schema versions.

Targeted Rust formatting, checking, tests and Clippy use source-owned command
definitions and native host toolchain setup shared with the Windows build.
Linux preflight requires installed native dependencies; Docker distribution and
native smoke coverage remain integration operations. VS Code tasks call the same
preflight entry point and publish located findings through a problem matcher.
Compiler JSON diagnostics retain original spans and captured output.

Preflight operates on saved files and preserves compiler caches. Its last-run
reports are historical observations, not reusable passes or accepted receipts.
Custom result caching, dependency graphs and Test Explorer adapters are deferred.
Targeted agent verification is permitted through preflight; full platform,
integration and publication authority remain with the existing workflows.

Host entries implement `Run(target, development)`, `Checks(target)`, optional
`Toolchain(target)` and optional native `Architecture()` discovery. Discovery
recognizes `hosts/<os>/build.luau`, `runtime/mod.rs` and
`targets/<architecture>/build.toml`. Host and architecture identities come from
those folders; generated target names are `<os>-<architecture>`. There is no
central host registry, authored application matrix or preflight provider list.
The conventional `source/build.luau` may expose application checks.

Target policy files own external runner labels, compiler triples and platform
settings. They cannot override the identity inferred from their paths. Planning
reads folder inventories and policies from the selected Git revision without
executing its build modules; local iteration inventories saved files, including
untracked additions and deletions. Rust selects `runtime/mod.rs` by the same
OS/architecture convention and requires its `Native` export to implement
`DesktopHost`. Optional runtime linker policy lives beside that implementation.

The generic target shape carries `name`, `host`, `architecture` and generated
`configuration`. Hosts validate their own execution settings; generic dispatchers
do not name concrete implementations. Cargo diagnostics remain source-owned.
Native architecture discovery may be delegated to the host to handle emulated
editor processes correctly. Runtime crates and compositor integration now live
under their host's `runtime/` directory.

On October 23, 2026, the revised native Development workflow passed repository
validation, 40 Rust tests, Clippy with warnings denied, executable compilation,
the Windows host probe and resource staging. Strict Luau analysis passed across
`ci/`, `source/` and `hosts/`. CLI contract checks verified exact selection,
unknown-selection rejection, locking and preservation of CI evidence/release plans.
A subsequent warm native compiler preflight completed in 1.89 seconds. These
results do not establish Linux distribution or compositor acceptance.


The folder discovery refactor passed all 43 preflight checks and Development #3
(repository validation, 40 Rust tests, Clippy, native build/probe and resource
staging). Local CI planning, validation and documentation/repository artifacts
also passed. Its Linux ARM64 test compilation found a missing `Behavior` import
in the frame contract. That import is fixed; runtime formatting now explicitly
covers the discovered module roots, and Linux Docker builds retain per-architecture
Cargo caches through BuildKit mounts. Formatting, provider/discovery/selection tests,
strict Luau analysis and diff checks pass after those fixes. The repaired Linux
build and cache mounts have not yet been rerun; Linux distribution acceptance
remains pending.


### Script discovery audit — October 24, 2026

Workflow consumers now discover document roles from the workflow directory and
validate the selected shapes. Receipt dispatch uses the trusted source revision;
hosted receipt authentication reads the workflow at the verified controller SHA.
The consumers no longer duplicate production workflow basenames. GitHub's declared
`uses` relationships remain explicit and are tested after renaming every workflow.

Validation modules own stable registration metadata. The registry discovers
registered children in the trusted checkout, validates the exported contract, and
preserves existing check IDs and full-validation evidence behavior. Source-owned
Cargo and packaging test folders use the same registration mechanism. Dependencies
and unregistered integration helpers are not automatically executed.

The editor discovers its workspace and managed executor by shape. Bridge packaging
follows the manifest entry and its literal local CommonJS dependencies. Windows
staging consumes Cargo's returned compiler artifact instead of reconstructing its
temporary filename. Stable API imports, native compiler dependency declarations,
and signed data-record paths remain owner contracts rather than component lists.

All 38 discovered script test suites passed, alongside three installer tests.
Renamed/new child, ambiguous/malformed shape, trusted remote workflow, and real
Cargo artifact/output-directory cases are covered. The final Luau analysis reports
seven existing findings in GitHub integration and dynamic operation loading; these
remain visible. This audit does not establish a new full platform-build result.


### Host-owned fabrication inputs — October 24, 2026

Host folders own distribution environments through
`hosts/<host>/distributions/<name>/build.json`. Discovery derives host and
distribution identity from folders and reads definitions at the selected source
revision. The separate fabricator image and target catalogues are removed; their
32 environment definitions now live under their hosts, including 24 optional
Linux container environments. These compiler environments do not declare new
application runtime support. Application host entries and architecture targets
continue to own native application builds.

Fabricator retains generic image execution and output packaging. A single
host-owned Dockerfile replaces nine identical distro/profile recipes. Installation
helpers, toolchain policy, and previously missing compiler smoke inputs live with
the host. Image recipe inventories and release fingerprints follow those host
inputs. The patched Actions executor is development integration tooling under
`ci/integration/executor/`, outside application distributions.

The active fabricator suites retain their registrations and stable IDs. Three
unreferenced legacy test wrappers and their private fixture document were removed;
no active case was dropped. Discovery tests now cover renamed/new host definitions
and identity spoofing. All 38 registered script suites, static checks, and Luau
analysis passed after the ownership migration. Full platform and Docker builds require separate integration verification;
static and targeted results must not be represented as distribution acceptance.
