# Arbor for Lune

This project library applies [Arbor's](https://github.com/Kooraseru/Arbor) separation
of analyzer-visible type projection and runtime validation to ordinary Luau tables.
It is an independent implementation of that pattern, not the Roblox package or an
implementation of its Instance APIs.

- `Parsed<Validators>` projects the single return type of each field reader.
- `Parse(input, validators)` collects reader failures and undeclared fields. It
  exposes a typed `value` only if validation succeeds, including optional fields.
- `Evaluate(input, rules)` evaluates shared named contracts into cases and findings.
- `Require(input, rules)` enforces those same contracts at a runtime boundary.

Rule predicates return booleans. A false result is a contract failure; a thrown
predicate is an execution error. Independent predicates still run after either.
IDs must be unique within an evaluation. Predicates should be pure and inputs
must remain stable while evaluated; this API does not freeze caller-owned data.
Field readers return a validated value or raise a descriptive error, which `Parse`
captures. They must not perform effects that depend on traversal order.

Type functions inspect concrete analyzer-visible tables. They cannot read disk,
infer literal child names from a runtime `string`, or validate a function body's
behavior. Loading, filesystem inventory, provenance, and permissions remain caller
responsibilities. A preflight result never replaces runtime enforcement.

Lune 0.10.5 rejects `const` syntax. These initial library sources therefore use
`local`; a const migration needs a runtime, analyzer, and formatter that all support
it. No source rewriting or alternate runtime was added.

Import this library with `require("@arbor")` and the preflight library with
`require("@preflight")`. The repository-root `.luaurc` owns these aliases for both
Lune and the analyzer. No global installation or existing-consumer migration is
required, and no adoption rules have been installed.
