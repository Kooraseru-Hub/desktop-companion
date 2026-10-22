# Repository, build outputs, Workshop, and state

Status: implementation authorized and in progress. Source relocation, combined VRM/VRMA provider, shared preferences, Workshop discovery and resource packaging are implemented. Platform and distribution acceptance checks remain in progress; unchecked items below are not completion claims.

## Purpose

Make the repository straightforward for someone creating a plugin or building a fork. Keep source organization, installed distribution, and runtime user data distinct. Preserve the working Linux/Plasma and Windows implementations throughout migration.

This is a planning document, not a rule source. Current contracts under `rules/` remain authoritative. An approved relocation must update affected contracts and validation together, rather than bypassing them.

## Established decisions

- Prefer outer `source/` over `src/`; exact moves remain proposed below.
- Plugin implementations belong under `plugins/built-in/`, separate from the host and shared API.
- Combine VRM and VRMA in one built-in plugin with independent model-import and motion-import capabilities. A plugin is not limited to one extension.
- Plugin authors should have an obvious entry point and a working provider example.
- Top-level `assets/` holds distributable resource inputs, not asset-management code.
- Keep third-party code distinguishable from first-party code, preferably beside the plugin that owns its use. Do not create a general top-level vendor directory by default.
- Do not introduce general top-level tests/ or tools/ directories. Tests, fixtures, and development helpers should follow their actual owners.
- Build configuration selects factory resources. Runtime preferences are independent. No `workshop/defaults.toml` is approved or needed.
- Workshop is freely editable user content; missing or invalid files cannot destroy persistent preferences or core controls.
- Prefer direct loading of an offline packaged baseline; restoration into Workshop is explicit, never automatic reinstallation of deleted content.
- SQLite is the preferred persistence direction; exact schema and migration remain open.
- Keep built-in linkage separate from source layout: providers may compile into the app without separate DLLs or workers.
- Preserve the existing plugin API/registration boundary. Ordinary asset metadata cannot activate code or grant permissions.
- Unity asset integration does not authorize a Unity runtime in the final product. Existing Player/reference tooling must be classified explicitly before packaging.
- Separate mechanical relocation from behavior rewrites.

## Current owners and gaps

| Current location | Responsibility and migration concern |
|---|---|
| `src/app/packages.rs` | Trusted registrations and importer dispatch. Extension hints precede content validation; general dependency resolution and installed-plugin lifecycle are absent. |
| `src/api/plugin/` | Bounded animation decoding and humanoid evaluation contracts. Keep interfaces here; extend deliberately for general model preparation. |
| `src/plugins/builtin/vrm/`, `vrma/` | Descriptors only; actual adapters still live in `packages.rs`. Combining folders alone does not extract implementations. |
| `src/plugins/builtin/unity/` | First-party Unity support code, including an optional Player backend. The engine name does not make this copied third-party code. |
| `src/vendor/bevy_vrm/` | Third-party patched library; the renderer imports it directly today. Relocating its files does not remove the core renderer's VRM coupling. |
| `src/app/model.rs`, `render.rs` | Inspection and VRM-specific rendering. Other formats need a real preparation/render handoff, not just a new descriptor. |
| `src/app/motions.rs` | Animation library, manifest-based entries, direct-file support, playback preferences. Preserve compatibility while separating discovery and preferences. |
| `src/app/windows.rs` | Existing pending/active replacement and JSON settings; reuse successful-frame activation behavior. |
| `src/plasma/` | KDE controls, KConfig preferences, KWin cursor helper, and runtime frame messages. Keep under Linux platform integration. |
| `src/assets/locomotion.json` | Mixes user-tunable behavior with calibration and internal thresholds; needs a dedicated later cleanup. |
| `src/tools/`, `src/tests/`, `src/ci/` | Different owners: developer launchers, provider reference tooling, app fixtures, and application packaging. Do not move all of them into generic CI storage. |

## Proposed source tree

Only create directories when moving actual owned content into them.

```text
source/
  app/                       # host lifecycle, renderer, state coordination
    tests/                   # app fixtures; local unit tests stay with modules
  api/
    plugin/                  # shared capability interfaces and data contracts
  platform/
    linux/
      wayland/               # existing low-level wayland-gpu crate
      plasma/                # plasmoid, Qt backend, KWin cursor helper
    windows/                 # existing windows-host crate and its tests
  cargo/                     # one manifest/lockfile/explicit Cargo config owner
  development/               # shared app launch/build diagnostics helpers
  packaging/                 # application build operations and resource staging
  build.toml                 # application build and proposed factory-resource inputs
plugins/
  README.md                  # start here: implement a plugin, test it, register it
  built-in/
    vrm/
      plugin.json
      model.rs               # proposed implementation extraction, not present today
      animation.rs           # proposed VRMA implementation extraction
      tests/                 # plugin-owned fixtures/tests
      development/           # generator/reference helpers where actually owned
      vendor/
        bevy_vrm/            # retain license and patch provenance
    unity/
      ...existing implementation
      tests/
      development/           # Unity-specific reference/evaluation projects
assets/
  animations/
    idle.vrma
    idle.source.json
    walk.vrma
    walk.LICENSE.md
config/
rules/
ci/                          # orchestration, CI tests, security and publication
.github/
  planning/                  # this plan and subsequent migration records
```

`source/app/wayland.rs` and `windows.rs` initially remain application adapters: their renderer/lifecycle dependencies differ from the low-level platform crates. Avoid introducing crate cycles just to achieve visual symmetry.

`plugins/built-in/vrm/vendor/` is the proposed file owner for bevy_vrm, but dependency isolation is a separate step. Audit the renderer's imports and Cargo patch before claiming the host is format-neutral. Likewise, third-party Baxter code belongs with its owning reference tooling and license; Unity itself is not automatically vendored.

Plugin documentation should explain model and animation capabilities, content probing, registration, host validation, dependencies, permissions, tests, and build inclusion. The combined VRM provider is the practical example. Do not scaffold an empty example plugin merely to populate the tree.

CI runs tests; it does not own every application's test fixture or developer utility. Keep CI tests under existing CI owners, platform tests with platform code, and provider tests with providers. Exact fixture moves require a usage inventory first.

## Locomotion settings cleanup

Do this after relocation, without silently changing existing motion behavior.

| Existing values | Proposed treatment |
|---|---|
| `speed`, `idle_min/max`, `distance_min/max` | Candidates for persistent user behavior preferences with application defaults, clear units, and validation. |
| `turn_seconds`, `blend_seconds` | Candidates for user transition preferences; decide whether separate advanced settings are warranted. Do not merge them blindly with cursor look-transition timing. |
| `stride` | Fallback motion calibration; prefer clip/provider metadata where available. Not necessarily a user preference. |
| `reference_pixels_per_meter` | Existing Mate-reference conversion assumption. Document units and isolate compatibility calibration rather than expose an unexplained user slider. |
| `minimum_span` | Navigation/fit threshold. Determine whether this should derive from avatar footprint or remain an internal limit. |

The final implementation should have one owner for effective behavior settings and their validated defaults. Do not retain locomotion.json as a second editable settings database. Providers supply relevant motion metadata; core navigation retains ownership of world placement. The exact replacement representation remains to be designed.

## Source resource classification

- `idle.vrma` is a committed authored animation, even though a tool can regenerate it. It is not disposable build output.
- `idle.source.json` is editable animation authoring data. Keep it with the resource; distribution inclusion is optional.
- `walk.vrma` is an imported CC0 animation; preserve its provenance/license file.
- `locomotion.json` currently describes behavior implementation, not a user model or animation resource. Do not move it into distributable assets unchanged as the final design.
- `present.wgsl` stays with renderer implementation.
- Personal Mambo and extracted Mate poses remain outside committed/distributable resources. A factory model requires an independently approved distributable asset.
- Generated conversions, captures, and compiler products belong in ignored output. Unique original inputs must not depend on build/ surviving cleanup.

## Distribution and build-defined defaults

Propose extending the existing application build declaration at `source/build.toml`; exact resource keys need review. Keep publication configuration in `config/project.toml`.

The build selects factory model/animation resources, validates companion dependencies, stages them, and emits packaged metadata with logical identities, relative resource paths, defaults, and integrity information. No arbitrary schema-version field. Changing the chosen model must not require Rust selection-logic edits.

```text
Windows distribution/
  desktop-companion.exe
  resources/
    manifest.toml            # proposed generated metadata format
    models/                  # selected baseline plus dependencies
    animations/
  plugins/                   # only if separately packaged providers exist
  licenses/

Linux prefix/
  bin/desktop-companion
  libexec/desktop-companion/companion-cursor   # KDE integration when installed
  share/desktop-companion/resources/
  share/desktop-companion/licenses/
  share/plasma/plasmoids/org.kooraseru.desktopcompanion/
```

These installed layouts and metadata format remain proposals. KDE backend library placement must match packaging requirements. Resolve actual dynamic library dependencies. Built-in source directories do not require runtime directories or separately linked modules.

Installed execution must work without the repository and from an unrelated working directory. Development should explicitly stage or select a development resource root; do not silently search the working directory for factory resources.

## Runtime ownership

```text
user data/desktop-companion/
  state.sqlite
  workshop/
    models/
    animations/
    collections/
  plugins/                   # deliberately installed code, distinct from assets
user cache/desktop-companion/
  thumbnails/
  derived/
user runtime/desktop-companion/
  session/control files and IPC
```

Use native platform locations; these are logical roots. Workshop loose files need no mandatory per-model manifest. Preserve multi-file resource relationships.

- Packaged metadata identifies the factory default and offline baseline.
- SQLite retains primary-model preferences, user configuration, plugin choices, and remembered/provider references, including missing assets.
- Discovery determines physical availability; database records do not prove files exist.
- The runtime coordinator tracks desired/pending/active states and structured failures, delegating parsing, rendering, recovery, and installation.
- Activation commits only after successful preparation/presentation. A failed replacement retains the active avatar.
- Missing asset, unsupported format, missing/disabled plugin, missing dependency, incompatible features, invalid content, and loader failure remain distinct.
- Keep controls available when no model can load. Deleting Workshop must not remove the database or core controls.
- Load the packaged baseline directly when policy permits. Restore copies into Workshop only on explicit request; preserve preferences through repair.
- Missing or corrupt packaged baseline leads to application repair/reinstallation, without requiring an online service.
- No Workshop defaults file and no mandatory duplicate recovery store.

## Build output organization

```text
build/
  temp/
    cargo/                   # stable compiler target cache, including debug/release
    cmake/plasma/
    staging/
    downloads/
    reference/
    unity/
    publication/
  debug/
    <task-or-run>/
      logs/
      captures/
      reports/
  results/
    repo/main/               # generated repository destination
    pages/
    builds/<target>/<profile>/<build-id>/
    releases/
    evidence/<run-id>/
```

No empty destinations are required. `repo/release/` only makes sense if an actual repository output targets it; release binaries belong in build/release results. Candidate outputs and accepted evidence remain separately identified; directory names do not confer verification or publication authority.

Map `build/target` to `temp/cargo`, `build/plasma` to `temp/cmake/plasma`, working reference/Unity projects to named temp folders, diagnostics to debug task folders, and completed distribution/publication outputs to results. Keep incremental compiler paths stable. Build output remains disposable; running development copies remain in user temporary runtime storage.

## Migration sequence and acceptance evidence

Implementation is authorized. Check boxes require actual verification, not intent; remaining platform acceptance work keeps the relevant phases open.

1. [x] Inventory moves and references, including uncommitted work, retained personal inputs, licenses, Cargo paths, embedding, scripts, fixture includes, generated source publication, and installed integrations.
2. [ ] Approve exact ownership/path mapping. Preserve current setup instructions while adding the plugin-author entry point and updating navigation to real paths.
3. [x] Relocate source, resources, platform crates, and provider directories mechanically. Keep existing plugin behavior and host controls; do not mix in SQLite, generic loaders, or locomotion redesign.
4. [x] Combine VRM/VRMA registration and extract provider implementations in a separate focused change, preserving both capabilities. Verify explicit provider resolution and malformed-input rejection.
5. [ ] Migrate build output producers/consumers together: Cargo, CMake, scripts, Docker, workflow transfers, publication, receipts, validation fixtures, and cleanup. Verify evidence bindings and publication authorization remain intact.
6. [ ] Add build-selected factory resources and standalone resource lookup. Verify staged Windows/Linux distributions without a source checkout and from an unrelated working directory.
7. [ ] Introduce shared state coordination, persistent preferences and Workshop discovery incrementally. Preserve existing libraries/preferences until migration succeeds; no destructive reset on startup errors.
8. [x] Clean up locomotion settings with explicit units and behavior regression checks. Keep animation calibration, user settings, and internal solver limits distinct.
9. [ ] Extend format preparation and provider integration only through the existing plugin architecture, with explicit capability and execution boundaries.

Applicable evidence: Rust formatting/workspace tests/Clippy, CI contract checks, Linux/Plasma controls including stop/start and empty-library behavior, native Windows checks and actual Windows rendering where available, packaged resource validation, independent-working-directory launch, corrupted/missing resource recovery, and persistence migration failure/rollback tests. Do not infer compositor acceptance from headless tests.

## Relocation dependencies and risks

- Cargo manifests, workspace paths, vendor patch, embedded assets and fixtures all need explicit updates; keep one manifest/config owner.
- `ci/fabricator/project.luau` and contracts currently expect `src/build.toml`. Change readers, validation and documentation as one approved cutover.
- Current Docker context is src/. A larger context must have explicit inclusions/exclusions so personal models and captures cannot accidentally ship.
- `config/project.toml` currently publishes only src/. Generated source output must include every required first-party/provider/vendor/resource input after relocation.
- Update editor settings, scripts' root calculations, Plasma installers and installed helper references. Production control must not depend on a developer checkout.
- Existing release artifact paths and receipt consumers are spread through CI. Do not replace verification with broad directory globbing.
- Keep the original data while migrating KConfig, Windows settings.json and animation playback.json into one persistence owner. Do not reset a broken database silently or erase a missing preferred identity.
- Use remembered locators/provider identities and fingerprints for asset relinking. Paths alone break on moves; hashes alone break on edits. Ambiguous matches require explicit handling.
- Preserve existing work and private inputs before any build-output cleanup. Never run a broad destructive cleanup as part of a path rename.

## Open decisions

- Exact source moves, placement of shared development helpers and the combined provider's implementation boundary.
- Factory-resource declaration keys, packaged metadata format and an approved distributable default model.
- Per-platform installed layouts and which providers, if any, ship separately.
- Whether ordinary selection changes the saved primary preference.
- Automatic fallback policy, preferred-model restoration/reactivation, and incomplete-capability loading policy.
- External linked folders, asset identity/relinking policy, and exact SQLite schema/migration.
- Final behavior-setting defaults, units, UI exposure and calibration ownership.

## Original planning pass

- Root README reduced to current navigation.
- Existing root setup instructions retained at `src/GETTING_STARTED.md`, with relative Markdown links adjusted.
- This plan and its index added under `.github/planning/`.
- No implementation, source relocation, rules changes, packaging changes or runtime restart performed.


## Implementation record

The source, plugin, asset, platform and build-output relocations are present in the
working tree. VRM and VRMA implementations now share one compiled provider.
SQLite is the shared preference owner, with non-destructive legacy imports;
Workshop discovery and explicit offline baseline restoration are implemented.
The factory declaration lives in `source/build.toml`; generated metadata is
`manifest.json`. No factory model is selected because the personal model is not
redistributable. Both platform build scripts currently stage executables under
`bin/` and resources under `share/desktop-companion/resources/`.

Selection policy implemented in this pass: primary selection is explicit, missing
primary remains remembered, no automatic switch on restoration, and factory
selection applies when there is no primary. Loose external file selection remains
available; linked-folder management and automatic relinking are not implemented.
The SQLite keyed preference table needs no arbitrary schema-version field; future
structural changes require deliberate, transactional migrations.

Container configuration now lives at `config/docker/companion.Dockerfile` and
`companion.Dockerfile.dockerignore`. Packaging requires Buildx to honor the named
ignore file. Act's maintained settings remain under `config/docker/actrc`; its
ignored root adapter is generated for tool discovery.

Rust workspace tests and CI validation have passed during migration. Final native
KDE interaction, Windows runtime acceptance and complete distribution verification
are not yet established. The normal product excludes the Unity Player;
`unity-player-development` explicitly opts into development comparison support.
General format-neutral model rendering, external plugin installation/sandboxing,
provider services and asset relinking remain future capabilities, not claims made
by this structural migration.


### Acceptance evidence gathered

- Rust workspace tests, formatting and Clippy passed in `build/debug/migration/`.
- Windows GNU cross-target Rust check passed using host SQLite metadata; no
  Windows binary was linked or executed by that check.
- Standalone executable/resource lookup from `/` passed, including missing-primary
  retention, Workshop deletion, explicit restoration, overwrite refusal and
  corruption rejection without a partial collection.
- Empty-library launch ran to its deadline with no Wayland display or GPU.
- Qt backend preference roundtrips passed with an isolated user directory.
- Native runtime stop/start succeeded; the active selection was published after
  presentation. The user supplied a desktop screenshot confirming Mambo renders
  over the migrated workspace. Existing debug preferences remain enabled.
- Plasma package upgraded and plasmashell reloaded successfully.
- Docker Buildx recipe checks passed. The full container distribution build and
  extension-owned CI run remain in progress, so their acceptance is still open.

The first extension run failed artifact upload on stock act 0.2.89. The existing
repository patches were built into a local runner; the second extension run passed
that upload stage. Runner selection is machine-local in ignored editor settings.
