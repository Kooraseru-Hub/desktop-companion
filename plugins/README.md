# Adding a built-in plugin

**Settings → Built-in plugins** lists the plugins compiled into the runtime. To add one, work in a source checkout and rebuild the runtime. External plugin installation is currently unavailable.

## Start with an existing plugin

- [VRM](built-in/vrm/) implements separate model and animation imports. Its [manifest](built-in/vrm/plugin.json) declares both capabilities.
- [Unity](built-in/unity/) decodes animation source curves. Its separate live evaluation path requires a development build and worker. Source decoding alone does not register a playable clip picker.

## Add and test your plugin

1. Create a Rust crate and a `plugin.json` in `plugins/built-in/<name>/`. Give the manifest a unique ID, a `displayName` for Settings, and an entry name matching the crate directory. Declare only the capabilities implemented by the plugin. The host validates the manifest against compiled functions and checks requirements and permissions.
2. Add the crate to the [Cargo workspace](../source/cargo/Cargo.toml) and declare it as a runtime dependency. Use the [shared plugin API](../source/api/plugin/) for source decoding or humanoid evaluation.
3. Add the implementation and its candidate filename extensions to [the runtime provider registry](../source/app/content/providers.rs). Keep model input, playable animation input, and decoded source input separate. Check that the host's capability validator recognizes the corresponding interface before advertising the format. Settings reads this registry, so it needs no additional frontend entry.
4. Put focused valid and invalid input fixtures in the plugin crate. Check file contents and resource limits in the importer. Run the plugin tests and the runtime tests, then rebuild with the existing Cargo workflow. Use `--list-packages` with the runtime executable to inspect the validated declarations.

[PMX](built-in/pmx/) converts a local PMX model into a [Virtual Character Asset](../content/docs/repository/virtual-character-asset.md). Keep its textures beside the model in their original relative folders. On Linux the model picker can import PMX through a separate process with a memory limit.

To write a reusable native file from the source checkout, run:

```sh
cargo run --locked --release --config source/cargo/config.toml --manifest-path source/cargo/Cargo.toml -p companion-pmx --bin pmx-to-vca -- input.pmx output.vca
```

The importer maps common MMD humanoid bone names and preserves vertex morphs. PMX SDEF and QDEF weights use linear skinning in the current renderer. The original MMD effect files, physics, and rig constraints are outside this import.
