# Preflight library

This pure executor consumes Arbor contracts without starting processes, reading
files, publishing VS Code diagnostics, writing reports, or granting CI authority.

`FromRules(id, input, rules)` binds caller-owned input and contracts into a check.
`Run(checks)` returns check results containing each contract case and its findings.
Checks report `passed`, `failed`, or `error`; duplicate IDs and evaluator crashes
are errors. A failed check does not prevent independent checks from running.

This is the isolated library foundation. The existing preflight dispatcher,
registration system, scripts, and editor bridge have not been migrated to it.
Consumer adapters and adoption rules are a separate step after validation.

Run the standalone verification for both libraries:

```powershell
lune run libraries/preflight/tests.luau
```

The five cases cover runtime/preflight contract parity, failure aggregation,
execution errors, duplicate identities, and inferred field types. These are tests
of the libraries themselves; contract definitions become preflight cases without
requiring a duplicate test suite for every predicate.
