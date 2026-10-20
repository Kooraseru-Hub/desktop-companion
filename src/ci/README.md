# Application CI environment

`../build.toml` owns the platform selections and calls `build.sh`. Linux compilers
and dependencies live in the Dockerfile; Windows uses `windows.ps1` with native
MSVC and the explicitly selected Rust toolchain. Application build requirements
remain source-owned.

From the repository root, `bash src/ci/build.sh` builds and exports the final
artifact stage to `build/distribution/` on Linux. Docker chooses the runnable host
architecture. On Windows, Git Bash dispatches to `pwsh -NoProfile -File
src/ci/windows.ps1`. Hosted CI selects independent Linux and Windows x64 and ARM64
runners. Windows builds the Rust application, not the KDE controller. macOS remains
unimplemented.

The Windows script runs Rust formatting, unit tests, Clippy and release compilation.
Its native-host check creates hidden HWNDs and exercises real GDI bitmap upload and
resource cleanup. It never opens a model picker or moves the pointer. The packaged
output is `build/distribution/bin/desktop-companion.exe`. This does not establish
avatar rendering or GPU-driver compatibility; those need a real model and supported
interactive desktop. Windows runner labels are documented in the
[GitHub runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).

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
Full visual acceptance still needs a supported Windows or KDE/Wayland session and
permitted local model assets; CI cannot establish that coverage from headless unit
tests. Docker/act running Linux on a Windows host cannot validate native Windows
jobs. Report that unavailable coverage separately from native component checks.

Dependency references:

- Bevy's minimum Rust version: https://docs.rs/crate/bevy/0.20.0/source/Cargo.toml
- KF6 build dependencies: https://packages.fedoraproject.org/pkgs/kf6-kconfig/kf6-kconfig-devel/
- Qt QML development packages: https://packages.fedoraproject.org/pkgs/qt6-qtdeclarative/qt6-qtdeclarative-devel/

Generated binaries require a runtime compatible with the selected build distribution.
This environment is not a guarantee of portability to every Linux distribution.

This infrastructure conversion does not rewrite installed animation libraries, playback
selection files or model-bound reference exports. Their existing application-local
storage formats remain a separate migration concern from the plugin API descriptor.
