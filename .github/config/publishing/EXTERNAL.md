# Optional external publication

Pull Request checks remain publication-credential-free. Manual publication runs the same validation and build stages, then performs an external rehearsal only for the explicitly selected `roblox` or `devforum` target. Both are disabled in a fresh Template. The optional record input identifies a JSON filename without its extension; if omitted, exactly one enabled record must exist. A rehearsal writes an Actions artifact, not a remote post or asset.

## Roblox models

Configure `config/publishing/roblox/<name>.json` with an enabled model and tracked Luau file or module tree. Rehearsal builds an RBXM from the dispatch commit; an asset ID is not required for this build. For live updates adopt an existing model ID, set mode to publish, protect the `roblox-publish` environment, grant `ROBLOX_API_KEY` and the existing storage credentials, then dispatch Manual → roblox with confirm_external selected. The key must have the necessary read and write access. No assets are created automatically.

The workflow-level publication concurrency group serializes writers. Before a live request, a durable reservation is written to the shared storage journal (initialized empty only if absent for a new project). An accepted operation and verified revision are recorded there. A matching previously verified content digest skips an unnecessary upload. A pending or ambiguous reservation blocks subsequent writes; inspect the operation and reconcile the journal rather than deleting a pending reservation or blindly retrying. Existing projects with legacy state must migrate it before enabling this adapter.

## DevForum

Configure `config/publishing/devforum/<name>.json` with an enabled existing public topic/first-post destination and authored topic.md. The current schema also requires delivery configuration for adopted destinations; do not use it as a claim that reply delivery is enabled. The rehearsal inspects the public post and returns its snapshot digest. Review that snapshot and candidate content, then dispatch Manual → devforum with confirm_external and the exact snapshot. Protect the `ci-devforum` environment and grant `DEVFORUM_USER_API_KEY` and `DEVFORUM_USER_API_CLIENT_ID`.

The shared publisher validates the existing post, rechecks the digest, updates only changed content and verifies anonymous accessibility. Images must already be valid native DevForum upload references. Image upload/rendering, topic creation, native composer drafts, and release reply delivery are not wired by this adapter. Never use external image URLs or bypass approval to make publication succeed.

Both live paths additionally verify that the dispatch commit is still the current default-branch head. No live endpoint is called by PR validation. Initial live operation still requires real credential and destination verification.
