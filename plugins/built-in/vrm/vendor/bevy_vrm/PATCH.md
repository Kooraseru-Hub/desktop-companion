# Stable Rust compatibility patch

Source: crates.io `bevy_vrm` 0.5.0, https://github.com/unavi-xyz/bevy_vrm.

The published package calls unstable `Option::map_or_default` three times in
`src/extensions/vrm0.rs` and `vrm1.rs`. These calls fail with E0658 on the locally
installed stable Rust 1.97.1. Replace them with the semantically equivalent stable
`map_or_else(Default::default, ...)`. No diagnostics or feature gates are disabled.

Only the library source is vendored. Published example/test targets and development
dependencies are omitted from its local manifest. The upstream license expression
is MIT OR Apache-2.0; license texts are retained here.

Remove this patch when an upstream release supports the stable toolchain and passes
our actual-model/rendering checks. This is a dependency compatibility patch, not an
application-owned VRM engine.
