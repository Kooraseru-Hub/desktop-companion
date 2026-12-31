# Native host contracts

Existing Docker cross-build contracts remain supported unchanged. A consumer
opts into native command orchestration by adding `source/hosts/<id>/ci.json`
next to its tracked `host.toml` and `init.luau`.

The TOML declares architecture (aarch64 or x86_64) and one regular output under
`build/artifacts/application/`. The JSON declares version 1, a target identity,
a repository-relative policy TOML containing a GitHub-hosted runner, optional
repository runner-variable name, prepare/build/test argv arrays, benchmark
boolean, optional diagnostics path under build/temp, and optional cache paths
and input globs. Prepare owns toolchain/runtime setup and writes GitHub
environment/path entries if needed. No shell interpolation is used by the
dispatcher. Build must produce the declared artifact; test receives
CI_HOST_FILE, CI_HOST_ARCHITECTURE and CI_HOST_BENCHMARK.

The workflow owns cache transport and artifact staging; the managed native
primitives package validates cache paths and hashes inputs. Cache restores
never replace compiler checks. The existing renderer receives result.json
only from a contract declaring benchmark=true. Hosts without ci.json retain
the legacy Docker path. Hostless projects retain their no-host completion.

The managed `tools.ciPackages` dependency supplies the native primitives.

## Host-owned targets

A native product can declare `hosts/<os>/targets/<arch>/target.json` and provide
`source/packaging/targets.cjs`. This product entry point owns record parsing,
schema validation and local invocation. The template reads its `matrix` JSON
and runs `run --target <canonical-id> <prepare|build|test>`. The target ID
derives from its owner path. The retained release alias supplies the workflow
row ID. Runtime-only declarations do not produce matrix rows.

The normalized shipping matrix contains `id`, `target`, `architecture`,
`runner`, `policy` (the target descriptor), `artifact`, and optional
`runner_variable`, `benchmark`, `diagnostics`, `cache_paths`, `cache_key`.
The product owns command validation. The workflow also checks returned
identities, runner policy, artifact and cache bounds before using the matrix.
It keeps its existing job and trust rules. The product loader does not import
`.github/`. For generic local legacy builds, use
`dependencies/packages/core/hostRunner/build-all.luau`.

Use either host-owned records or the legacy layout in a given checkout. A
present invalid record or a missing canonical loader fails discovery. A
repository with no native shipping target emits an empty matrix.
