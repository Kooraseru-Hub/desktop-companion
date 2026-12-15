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
