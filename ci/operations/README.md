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
