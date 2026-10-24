# Editor automation

Agents must not move the pointer, simulate keystrokes, change editor focus, or use
GUI automation to run development tasks. Use supported editor-host commands through
a non-GUI adapter. Do not inject task history or present an external process as an
editor-owned task. If the required adapter is unavailable, report that limitation.

Adapters must be explicit about which operations they expose, avoid arbitrary
command execution, preserve workspace trust, and refuse overlapping runs. Keep
session credentials and machine-specific discovery data in ignored runtime state.
Installation must not modify another extension's implementation or private storage.

Read editor Problems through `bash ci/run.sh local-actions diagnostics` before
and after fixing reported diagnostics. This returns the active language providers'
messages, file paths, severities and one-based positions; it does not clear or
filter errors. Compiler and analyzer execution remains necessary verification.

Targeted checks and named test cases may run through `lune run ci/main.luau preflight`.
These results are local verification of saved files, not accepted CI evidence.
Application integration builds and smoke tests use extension-owned workflows.
Disable automatic editor build/configure jobs that bypass these entry points;
retain language-server diagnostics and compiler checks. Explicit formatters are editing tools.

The repository bridge may schedule static checks and provider-declared compiler/
analyzer diagnostics through the existing preflight dispatcher on
trusted repository load and saved input changes. It must debounce changes, discard
superseded results, avoid generated-output feedback, and defer checks during Local
Actions workflows. Publish only its own findings; tool invocation and interpretation remain owned by their check providers, and native
DiagnosticCollections remain owned by installed extensions. These automatic checks
are advisory local results and must not start integration workflows or publication.
