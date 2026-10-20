# Format and simulation packages

Packages are the extension boundary for model formats, motion formats and simulation behavior. VRM is one model provider; VRMA is one motion provider. The desktop host owns its surfaces, scheduling, lifecycle and rendering backend independently of these formats.

## Implemented foundation

`plugins/builtin/vrm/plugin.json` and `plugins/builtin/vrma/plugin.json` declare the bundled providers. `app/packages.rs` defines model and motion import entry points, dispatches file types through those descriptors and refuses ambiguous provider selection. Explicit file imports and user animation-library loads share this dispatch. Use `desktop-companion --list-packages` to inspect the current providers without starting the renderer. File extensions select candidates; the provider validates actual contents.

Descriptors contain `id`, `provides`, `requires`, `permissions` and an `entry`
object with `mode` and `name`. They have no API or schema revision. Compatibility
is checked against the host's actual capability and callable interface. The
current capabilities are `model.import.vrm` and `motion.import.vrma`.

The host owns the file-extension candidates and compiled function registrations.
A descriptor cannot invent a provider, execution mode or permission. Built-in
status comes only from these compiled registrations. Both current providers have
no additional permissions or required capabilities. Unknown fields, unsupported
capabilities, unmatched entries and missing implementations fail explicitly.
Selection rejects ambiguous providers; the selected provider inspects real input
contents. Invalid motion content fails instead of being accepted by extension.

`--list-packages` remains the existing discovery command and now prints these
versionless descriptors. No external worker installation or sandbox is implemented.
These internal Rust traits are not a dynamic-library ABI.

## External package host (design; not implemented)

An independently installed plugin should declare its capabilities, entry and permissions in a plugin descriptor, alongside importer/behavior entry points, supporting mappings and its license. Install packages separately from imported content. The final product and its asset packages must not require Unity Editor, Hub or Player. Small redistributable libraries may be package dependencies after license review. Unity Editor tooling is development-only reference/export infrastructure, never an end-user import backend. Retain original user assets and expose derived data/cache versions; do not require users to manually convert every imported file.

Use a structurally validated message protocol for out-of-process import workers, rather than loading arbitrary Rust dynamic libraries across compiler versions. Host requests include operation, source identity, selected subasset, source dependencies and import options. Responses include diagnostics, dependency identities and a model or motion artifact conforming to the host interchange shape. Unity package GUID resolution belongs inside that provider. Model artifacts must describe hierarchy, reference transforms, geometry, materials, skinning and semantic mappings; motion artifacts describe tracks, interpolation, root motion, events and constraints. VRMA can be an interchange for suitable humanoid motion, but cannot be the universal representation for non-humanoid models or unsupported channels.

Real-time simulation hooks are a distinct interface: attach/detach, fixed-step update, parameter/event input and ordered constraint/pose output. Luau is the intended embedded behavior option; no Luau VM or behavior package API is implemented yet. Slow import workers must never run on the animation/render frame path. Do not execute scripts contained inside imported Unity assets as extension code. An installed package's entry point is a separate, deliberate dependency from its input content.

Define hook capabilities and conflicts before exposing them: host-owned entity handles instead of raw renderer pointers, deterministic update ordering, explicit pose layers, root-motion requests and optional IK constraints. One host locomotion resolver owns world movement; packages submit intent rather than independently moving the same root. Behavior must work through model capabilities (skeleton, humanoid mapping, feet, expressions), not assume every model is VRM or humanoid. Unsupported capabilities must produce diagnostics.

Before external installation is advertised, implement supported message/interface negotiation, lifecycle/error containment, provider selection, source/dependency cache invalidation, and end-to-end fixtures with a second provider. A file picker and package-management UI should use KDE/system components. Those interfaces are pending; the current CLI/library and bundled-provider dispatch are working foundations, not a completed external plugin loader.
