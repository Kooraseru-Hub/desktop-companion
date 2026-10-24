# Repository architecture

## Modularity always

Discover interchangeable components from their owning directory and validate their
shared shape before using them. Do not maintain parallel lists of child scripts,
workflow filenames, generated filenames, host names, or temporary installation paths
in dispatchers, validators, tests, or packaging scripts. Adding, renaming, or moving
a conforming child must not require editing its consumers.

A folder boundary and a documented conventional entry contract are appropriate
discovery inputs. Explicit imports of a stable module API are dependencies, not
component inventories. When selecting a component for a role, match its declared
capabilities or document structure; never infer identity from a convenient basename.
Reject missing, malformed, duplicate, or ambiguous candidates explicitly. Never
execute arbitrary discovered files before their registration contract is established.

Temporary and generated executable artifacts must be obtained through their
producer's result or discovery API. Tests must exercise the same discovery and include renamed and
new conforming children. Deliberately invalid fixtures may name nonexistent files;
production component names must not become test fixtures' hidden requirements.

Keep trust, permissions, provenance, and acceptance requirements intact while
replacing filename coupling. Security-sensitive discovery must use the trusted
revision or verified remote document, not an untrusted worktree substitute.

- `rules/`: tracked Markdown conventions, contracts, and workflows.
- `config/`: repository and development tooling configuration.
- `libraries/`: shared Luau utilities, bootstrap primitives, registry, and testing infrastructure.
- `source/`: optional application implementation, with source-owned `build.toml`.
- `hosts/`: host-owned runtime implementations, distribution images, toolchains, dependencies, and build definitions.
- `ci/fabricator/`: universal discovery and fabrication of host-owned contracts; no independent platform or image catalogue.
- `ci/`: Luau-owned repository orchestration, validation, security, and publication.
- `build/`: disposable generated output, not committed.
- `.github/workflows/`: shape-discovered GitHub orchestration and separate permission boundaries.

The target command interface is `ci/run.sh` calling `ci/main.luau`. Each domain owns its implementation; domain modules must not become alternative public CI entry points. Internal shell helpers are allowed only when they perform real environment integration.

`source` is authored. `main` is generated publication. Keep publication authority outside `source/`; untrusted application code must not gain access to publishing credentials.

Changes to the current structure are staged. Until cutover, existing implementations and paths must continue to pass current checks.

The shared application consumes the host contract under `source/api/host.rs`;
only the executable composition root selects a host. Content plugins cannot
implement that trusted platform boundary or acquire native execution authority.
