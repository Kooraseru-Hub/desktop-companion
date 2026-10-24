# Editor-host adapter

This optional VS Code extension supplies the command-only access described in
[local testing](../../../rules/contracts/repository/local-testing.md).
It runs only in VS Code's existing extension host. Its package manifest is required
by VS Code; no npm dependencies, standalone Node installation, or JavaScript CI
controller are introduced.

The Python installer packages a VSIX using the standard library and installs it
through `code`. Installation activates a trusted open file workspace when supported
by the editor. The mailbox is session-authenticated, workspace-scoped, and ignored
by Git. The Luau client atomically submits requests and removes timed-out requests.
`status`, `start`, and `diagnostics` are exposed. The adapter calls GitHub Local Actions' own
registered command and observes public VS Code task events for genuine log paths.
It never edits the extension's History, private database, or implementation.

This is a host integration, not a sandbox. Workspace trust and the installed
extension's execution permissions still apply. File workspace access must be shared
with the calling agent. Remote/container editor environments require the adapter
in the extension host that owns that workspace.

`start` selects a single workflow through `githubLocalActions.runWorkflow`, with
the discovered manual-build entrypoint as the client's default. Pass `template.yml` explicitly to assess the
independent maintenance workflow. The client supplies parsed YAML and the exact
source; the bridge verifies that source against the workspace file before invoking
the installed extension. It does not use the run-all-workflows command.

After installing an adapter update, an already loaded extension host may retain
the previous implementation until the next normal editor restart. Do not restart
an active workflow or the editor merely to force activation.

Adapter regression tests can run under the existing VS Code executable, without
installing Node or npm. Set `ELECTRON_RUN_AS_NODE=1` for that process and pass
`tests.cjs`. It mocks VS Code, verifies single-workflow selection, rejects stale
source and escaping filenames, and prevents overlapping starts. It creates no
extension History and is not a workflow execution test.

The bridge also invokes the existing `lune run ci/main.luau preflight run --static`
operation on trusted repository load and saved input changes. Only folders owning
`ci/main.luau` participate. `repositoryBridge.preflightOnSave` disables this behavior
per resource. The adapter never opens documents, changes language settings, or starts applications,
terminals, tests, or workflows. Providers may additionally register compiler/analyzer
diagnostics, which run independently so a slow compiler cannot hide static findings.

Changes are debounced; at most one static run per repository is active. Findings
from superseded runs are discarded and followed by a fresh run. Generated output
under `build/` and conventional dependency/cache directories does not retrigger
checks. Unknown dependencies conservatively rerun the static selection. Unsaved
buffers remain the responsibility of language extensions. A running Local Actions
workflow defers the next check; an existing preflight lock is retried.

Findings are published in check-owned `preflight/<ID>` DiagnosticCollections, independent of tabs.
A current result replaces its previous findings, clearing resolved errors. Invalid
reports and missing tooling produce execution errors rather than successful checks.
The existing `diagnostics` response includes each repository's preflight status,
staleness, run count and check outcomes, alongside unchanged native diagnostics.
Local preflight retains its existing disposable reports and never grants accepted
CI evidence or publication authority.

Automatic language/build diagnostics are discovered from `preflight list`, not an
editor-owned language inventory. `source/build.luau` and `config/<tool>/checks.luau`
expose the same `Checks()` provider shape. A check's optional `diagnostics` field
contains saved-input `watch` globs and optional `tools` declarations. Each tool
names its installed VS Code extension, a relative executable path, and an environment
variable through which the provider receives that path. The bridge resolves extension
locations using the public API without activating them. The provider owns the tool's
arguments and diagnostic interpretation. New providers require no bridge changes.

Each automatic check gets an isolated disposable `--channel` report/lock directory.
The Luau provider invokes the installed Luau analyzer, honoring the repository's
strict/lint configuration; illustrative rules snippets and declaration files are
not analyzed as application modules. The Cargo provider registers Clippy, preserving
compiler diagnostic payloads and source locations. Native language-server Problems
remain untouched. Missing tools and failed execution are visible findings. Compiler
checks can take time on cold caches; a static pass alone does not establish language
or compiler health. The `diagnostics` response reports every lane independently.

Workflow and test consumers discover children by their registration/document shape;
filenames are not component identities. The bridge activates for the workflow
folder and public dispatcher, and reports the actual open workspace path in its
session. Its installer packages the manifest entry module and reachable local
CommonJS dependencies, so adding or renaming a dependency needs no packaging list.


Validation children export a `Registration` declaration with stable `Id`, `Kind`
(`static` or `test`), and `Group`; optional `Parent` groups related suites.
Registration discovery reads the trusted checkout's saved child inventory, then
validates opted-in module exports before calling `Run`. Typed suites retain named
case selection. New conforming children require no registry or packaging list edit.
