# Local VRM integration patches

Source: crates.io `bevy_vrm` 0.5.0, https://github.com/unavi-xyz/bevy_vrm.

The published package calls unstable `Option::map_or_default` three times in
`src/extensions/vrm0.rs` and `vrm1.rs`. These calls fail with E0658 on the locally
installed stable Rust 1.97.1. Replace them with the semantically equivalent stable
`map_or_else(Default::default, ...)`. No diagnostics or feature gates are disabled.

Only the library source is vendored. Published example/test targets and development
dependencies are omitted from its local manifest. The upstream license expression
is MIT OR Apache-2.0; license texts are retained here.

The local loader also retains source node indices and VRM 0/1 expression morph
bindings as registered scene components. The host uses these to inspect the
original rig and play named facial animation tracks. Material and texture
expression bindings and spring colliders remain unsupported in this loader.

Reassess these changes when upgrading upstream: the host still needs source
node indices and expression bindings even after the toolchain workaround is
no longer needed.
