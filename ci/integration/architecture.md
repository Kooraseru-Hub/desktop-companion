# CI ownership and execution architecture

GitHub Actions owns events, independent jobs, their permissions, relationships
and artifact transfers. `bash ci/run.sh` passes commands to `ci/main.luau`,
which discovers executable modules strictly under `ci/operations/`. Implementation
modules retain their existing validation, security, integration and publication
ownership. The filesystem is the command registry; no numerical schemas or
centralized operation tables are required.

```mermaid
flowchart TD
  PR[ci.yml / PR acceptance] --> PV[verification.yml / Independent preflight and compatibility]
  PR --> PA[Trusted PR plan]
  PV --> PG[PR gate and accepted receipts]
  PA --> PG
  SOURCE[source.yml / source push] --> PIPE[pipeline.yml / trusted stages]
  MANUAL[build.yml / manual] --> PIPE
  PIPE --> PLAN[Resolve and validate]
  PLAN --> BUILD[Independent generation and target builds]
  BUILD --> EVIDENCE[Receipts and acceptance gate]
  PLAN --> EVIDENCE
  EVIDENCE --> PUBLISH[Source-only publication]
  OTHER[Governance and maintenance] --> LOCAL[Scoped Luau operations]
```

Jobs may be disabled only when their capabilities are unconfigured or an
explicit selected operation does not request them. Independent checks must not
be skipped solely because an unrelated check failed; an unavailable required
target is not accepted evidence. Accepted receipt identity still binds the exact
tested commit, platform and source inputs.

Local `development.yml` is explicitly selected through act in VS Code and never
runs the hosted publication pipeline. Optional `template.yml` produces warnings
and reports; it cannot block PR acceptance or source promotion.

## Ownership

- `.github/workflows/` — event routing, job boundaries, permissions, evidence
- `.github/actions/` — platform setup, no hidden publication authority
- `ci/operations/` — discovered executable Luau command adapters
- `ci/integration/` — GitHub APIs and invocation context
- `ci/libraries/` — reusable and host-facing utilities
- `ci/validation/` — tests, preflight inventory and workflow boundary verification
- `ci/fabricator/` — application builds, images and packages
- `ci/security/` — authorization, receipt acceptance and integrity
- `ci/publication/` — repository, Pages and release output
- `build/` — ignored disposable output

CI cannot turn an approval click into administrator API credentials. Trusted
source administrators can authorize validation and acceptance, but may not
manufacture passing results or bypass missing build evidence.
