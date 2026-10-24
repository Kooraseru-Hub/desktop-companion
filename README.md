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
support, use the [maintained executor](ci/integration/executor/README.md).

## Build and test

For quick checks of saved files, use the native Lune dispatcher:

```bash
lune run ci/main.luau preflight list
lune run ci/main.luau preflight run rust.format
lune run ci/main.luau preflight run rust.check
lune run ci/main.luau preflight run luau.testing --case "Duplicate names are rejected"
lune run ci/main.luau preflight results
```

`rust.test` and `rust.clippy` are also available. `preflight run --all` runs all
registered checks. Unknown IDs or case names fail before any check runs. VS Code's
**Run Task** menu exposes the same checks under **Preflight**; located findings
appear in Problems. On Windows, these commands use native Lune without Bash.

The repository bridge runs static checks and discovered analyzer/compiler diagnostics
on workspace load and saved input changes. Problems retains findings independently
of open tabs; checks run separately so compiler work does not delay other findings.
`luau.analyze` is available as a named check. The editor resolves its installed
analyzer automatically; standalone use requires `luau-lsp` on PATH or
`CI_LUAU_ANALYZER` pointing to that executable. Native language extensions keep
providing unsaved-buffer diagnostics.


Reports under `build/debug/preflight/` describe the last execution of saved files;
they are not cached approvals or proof that later edits pass. Preflight preserves
compiler caches and does not write accepted CI evidence or update release plans.
Do not overlap preflight with an integration workflow in the same checkout.

For integration builds and smoke tests, check existing runs before starting
another. Extension-owned results and logs appear in **History**.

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

After a successful native build, Windows users can launch the bundled demo character:

```bash
./build/results/builds/local/bin/desktop-companion.exe --model assets/workshop/characters/demo.vrm
```

Controls are in the notification area; **Exit** closes the companion. Windows
locks running executables, so exit before rebuilding.

Linux output uses the same `bin/` and `share/` distribution layout. Run it in a
supported KDE Plasma/Wayland desktop with the packaged native dependencies.
Container builds do not establish live compositor acceptance.

Agents use preflight for targeted checks and extension-owned workflows for
integration builds and application smoke runs. The manual executable command
above is for contributor interaction.

## Repository owners

- `source/`: shared application, contracts, Cargo metadata and factory-resource staging.
- `hosts/`: discovered OS/architecture implementations; runtime code and native dependencies live under each host’s `runtime/`.
- `plugins/`: independently owned format/capability providers; [plugin author guide](plugins/README.md).
- `assets/`: repository media and bundled Workshop defaults.
- `ci/`: universal orchestration, validation, evidence and publication.
- `build/`: disposable compiler caches, diagnostics and completed outputs.

See [project rules](rules/projects/desktop-companion.md) and the
[architecture plan](.github/planning/repository-architecture.md) for contracts and
implemented-versus-planned boundaries. No source-directory setup guides are required.
