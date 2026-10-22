# Plugin development

Start with the [combined VRM/VRMA provider](built-in/vrm/). Its [descriptor](built-in/vrm/plugin.json) declares two independent capabilities; [model.rs](built-in/vrm/model.rs) inspects models and [animation.rs](built-in/vrm/animation.rs) decodes motions. The [Unity provider](built-in/unity/) demonstrates source-curve decoding and optional development evaluation tooling.

## How a built-in provider joins the host

1. Implement the relevant capability using the [shared plugin API](../source/api/plugin/). Decoder data contracts and humanoid evaluation are already defined there; model/render preparation remains VRM-specific today.
2. Declare the provided capabilities, dependencies, and requested permissions in `plugin.json`. Declarations do not create authority or executable registrations.
3. Add the provider crate to the [workspace](../source/cargo/Cargo.toml), then register its callable functions and candidate formats in [packages.rs](../source/app/packages.rs). One provider may handle multiple capabilities, with separate candidate formats for each.
4. Validate content and bound parser resources. File extensions narrow candidates; they do not establish validity. The host rejects ambiguous handlers and validates provider output.
5. Keep provider fixtures/tests, development helpers, copied third-party code, licenses, and patch notes with the provider that owns them. CI runs tests through the workspace.
6. Run workspace tests and Clippy with the explicit Cargo config; see the [setup guide](../source/GETTING_STARTED.md).

Built-in providers compile into the executable unless packaging explicitly defines another backend. An external file or Workshop descriptor cannot register executable code. See the [plugin boundary](../rules/contracts/extensions.md).

The renderer still imports the VRM rendering library directly. Adding a format descriptor alone cannot make FBX/PMX models render; a general model preparation interface is a subsequent capability change. No external native plugin loader or OS sandbox is currently supplied. Unity Editor/Player tooling is not included in the normal distribution.
