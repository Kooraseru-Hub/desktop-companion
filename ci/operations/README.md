# CI operations

A lowercase `.luau` file under this directory is a runnable command. Nested
folders form command namespaces; for example `github/projects.luau` is invoked
with `lune run ci/main.luau github projects validate`.

Each operation module returns one function accepting the remaining CLI arguments.
The module validates its own arguments and calls the existing implementation.
No central operation list, aliases table, schema versions, or updates to
`ci/main.luau` are needed. Files outside this directory are never treated as
CLI entry points. Keep authorization checks in the underlying security boundary.

The resolver consumes directory segments only until it reaches a module file;
remaining segments are arguments, not executable paths. Avoid naming an
operation file and directory identically at the same level.

## Early preflight diagnostics

Use `bash ci/run.sh preflight run --static --problems` before hosted CI.
It runs static checks for source policy, workflow boundaries, and repository
configuration without slow compiler jobs. Failures include file-level locations
for the editor Problems panel and GitHub annotations. The location uses line 1
when the checker cannot identify a more precise source position.

In VS Code, use **Tasks: Run Task → Preflight: Static checks** to publish
these diagnostics to the existing Problems matcher without running `act`.

Use `bash ci/run.sh preflight list` to discover checks and
`bash ci/run.sh preflight run <check-id> --problems` for one affected area.
`bash ci/run.sh preflight run --all --problems` executes the complete registry,
including compiler checks. Hosted verification prioritizes static checks while
still executing every independent check.
