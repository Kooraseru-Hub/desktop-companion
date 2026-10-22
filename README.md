# Desktop Companion

Contributor commands use Bash from the repository root.

Open the tracked workspace:

```bash
code config/vscode/desktop-companion.code-workspace
```

For first-time command access, install the Local Actions Command Bridge and
configure the workspace, then use **Developer: Reload Window** once:

```bash
python ci/integration/editor-bridge/install.py
bash ci/run.sh configure-editor
```

Requires Lune, VS Code's GitHub Local Actions extension, act and Docker.
The bridge is separate from the Local Actions sidebar. For act 0.2.89 artifact
support, use the [maintained executor](ci/fabricator/distribution/images/act/README.md).

## Build and test

Check existing runs before starting another. Builds and tests run through the
extension so their real results and logs appear in **History**.

```bash
bash ci/run.sh local-actions status
bash ci/run.sh local-actions diagnostics
bash ci/run.sh local-actions start development.yml
```

**Development** checks and builds the current machine's host. It runs on the
native machine, inside this trusted checkout, and requires its native build tools.
Windows requires Rust/MSVC and Visual Studio C++ tools. Linux builds its distribution
through Docker and also requires Lune on the host. Unimplemented hosts fail explicitly.
Development execution is local-only and cannot publish.

For the full configured CI matrix and repository artifacts:

```bash
bash ci/run.sh local-actions start ci.yml
```

Local runs do not publish. Unavailable coverage is unverified, never passed.
The local adapter limits job concurrency; hosted CI retains its parallel matrix.
Do not reload VS Code while a workflow is active. A detached task can still be running.

## Run the built application

After a successful native build, Windows users can launch their own model:

```bash
./build/results/builds/local/bin/desktop-companion.exe --model "$(cygpath -u "$USERPROFILE")/Downloads/mambo.vrm"
```

Replace that path for another model. No personal model is shipped. Controls are in
the notification area; **Exit** closes the companion. Windows locks running
executables, so exit before rebuilding.

Linux output uses the same `bin/` and `share/` distribution layout. Run it in a
supported KDE Plasma/Wayland desktop with the packaged native dependencies.
Container builds do not establish live compositor acceptance.

Agents must use extension-owned workflows for tests and application smoke runs;
the manual executable command above is for contributor interaction.

## Repository owners

- `source/`: shared application, contracts, Cargo metadata and factory-resource staging.
- `hosts/`: native desktop backends, platform dependencies and build implementations.
- `plugins/`: independently owned format/capability providers; [plugin author guide](plugins/README.md).
- `assets/`: authored distributable inputs.
- `ci/`: universal orchestration, validation, evidence and publication.
- `build/`: disposable compiler caches, diagnostics and completed outputs.

See [project rules](rules/projects/desktop-companion.md) and the
[architecture plan](.github/planning/repository-architecture.md) for contracts and
implemented-versus-planned boundaries. No source-directory setup guides are required.
