# Windows host validation

Validated locally on 2026-10-20, Windows 11 ARM64, Qualcomm Adreno X1-85.
These are native component checks, separate from GitHub Local Actions evidence.

- Application: all 18 Rust tests passed, Clippy passed with warnings denied.
- Platform crate: repeated hidden HWND creation, bitmap upload and destruction
  passed; its Clippy check passed with warnings denied.
- The real executable's `--windows-host-check` passed without showing UI or changing focus.
- The upstream VRM1 Constraint Twist sample rendered through the GPU and ran with
  a native tray and overlay for five seconds, then exited cleanly.
- The supplied local Mambo VRM rendered through Direct3D 12 and ran with the native
  tray and overlay for five seconds, then exited cleanly. Capture output was generated
  from that model, not a placeholder. Test settings were isolated under `build/`.
- An additional eight-second Mambo run exercised opt-in roaming, turning, walking
  and foot IK through the real Windows host, and exited cleanly.
- An explicit Vulkan run of Mambo failed on its 148,635,648-byte morph binding
  against this device's 134,217,728-byte Vulkan limit. After error propagation was
  corrected, the executable returned an error promptly instead of repeating it
  until the capture timeout. This is an actual failed backend test.

GPU testing exposed a shared renderer bug: MToon outline generation still reads
CPU vertices after initial extraction. Outline sources now retain the required
CPU geometry; ordinary meshes retain the existing release-after-upload behavior.
The mesh-preparation test covers both source kinds and skin compaction.

To reproduce from the repository root:

```powershell
cargo test --locked --manifest-path src/Cargo.toml
cargo clippy --locked --manifest-path src/Cargo.toml --all-targets -- -D warnings
cargo build --locked --manifest-path src/Cargo.toml --bin desktop-companion
./src/target/debug/desktop-companion.exe --windows-host-check
./src/target/debug/desktop-companion.exe --model "$env:USERPROFILE/Downloads/mambo.vrm" --render-only --capture build/mambo.png
./src/target/debug/desktop-companion.exe --model "$env:USERPROFILE/Downloads/mambo.vrm" --run-for 5
```

The private model remains outside tracked source and publication assets. Captures,
downloaded sample content, logs and isolated settings remain ignored build output.
The upstream sample is the VRM Consortium's
[VRM1 Constraint Twist sample](https://github.com/vrm-c/vrm-specification/tree/94e82dd346fa6cf0337c4421728640e5252dd38e/samples/VRM1_Constraint_Twist_Sample),
copyright 2022 pixiv Inc., supplied under the VRM Public License 1.0.

Windows x64 and ARM64 hosted builds are declared in `build.toml`; hosted execution
and release compilation have not been run in this local check. Native Windows
component results do not turn unavailable Windows jobs inside Linux act into passes.
Menu interaction, Explorer restart recovery and extended runtime behavior still
need interactive acceptance; no pointer or keyboard automation was used.

GitHub Local Actions was invoked through its editor command bridge. The first
two runs failed on the stock act artifact protocol. The existing template-built
patched runner allowed the third run to upload evidence and generate repository
and documentation artifacts. Its Linux build labels lacked local act mappings,
so those targets were not built and the promotion gate failed. This is not a full CI pass.
