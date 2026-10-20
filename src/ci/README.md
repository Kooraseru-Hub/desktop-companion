# Application CI environment

`../build.toml` owns the platform selections and calls `build.sh`. The Dockerfile
keeps the application's compilers and native dependencies under source ownership;
template infrastructure does not install application-specific libraries.

From the repository root, `bash src/ci/build.sh` builds and exports the final
artifact stage to `build/`. Docker chooses the runnable host architecture. Hosted
CI uses independent Linux x64 and ARM64 runners. This does not claim Windows or
macOS application support.

Rust and Plasma stages share their dependency environment, then build separately.
The Rust stage runs formatting, all unit tests, Clippy and release compilation.
The Plasma stage builds the Qt/KDE backend and cursor helper. Neither starts an
application, compositor, Plasma shell or GPU presentation session. Missing packages,
compiler failures and test failures are errors; no runnable stage is silently skipped.

The final stage exports only the application executable, cursor helper and Plasma
package. Build/test caches, downloaded dependencies and user assets are not exported.
Private VRM/VRMA files and development Unity reference tooling are excluded by
`../.dockerignore`; the two bundled animation assets retain their tracked exceptions.
No dependency script installs anything into the user's desktop session.

A component check can build only the Plasma stage:

```sh
docker build --target plasma-build --file src/ci/Dockerfile src
```

This is a component build, not extension workflow evidence. For actual local
workflow runs follow [local testing](../../.kero/data/contracts/repository/local-testing.md).
Full visual acceptance still needs a supported KDE/Wayland session and permitted
local model assets; CI cannot establish that coverage from headless unit tests.

Dependency references:

- Bevy's minimum Rust version: https://docs.rs/crate/bevy/0.20.0/source/Cargo.toml
- KF6 build dependencies: https://packages.fedoraproject.org/pkgs/kf6-kconfig/kf6-kconfig-devel/
- Qt QML development packages: https://packages.fedoraproject.org/pkgs/qt6-qtdeclarative/qt6-qtdeclarative-devel/

Generated binaries require a runtime compatible with the selected build distribution.
This environment is not a guarantee of portability to every Linux distribution.

This infrastructure conversion does not rewrite installed animation libraries, playback
selection files or model-bound reference exports. Their existing application-local
storage formats remain a separate migration concern from the plugin API descriptor.
