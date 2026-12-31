# Starting a package

Use Template's authored default branch as the starting point. Keep product changes separate from reusable CI implementation.

## First commit

1. Create the repository from Template in the organization. Clone it and run the dependency loader and readiness commands from the root README.
2. Replace the demonstration source and tests. For a pure Luau library, remove the Windows host folders under `source/hosts/`, `source/main.c`, the matching demo folders in `config/publishing/packages/`, and the sample release (or set its asset globs to `[]`). Keep `config/publishing/packages/settings.toml`. Native compile/test jobs then skip automatically; validation, documentation, generated branches and release staging still run. Do not edit the workflow merely to remove a host.
3. Author the public README in `content/docs/repository/README.md`, documentation in `content/docs/`, and badges in `content/images/badges/sources.json`. Remove irrelevant examples, release records and distribution records; do not copy another project's IDs.
4. Set publication targets and generated branch records in `config/`. Keep Roblox and DevForum disabled until their destinations are configured. [External publication](../publishing/EXTERNAL.md) describes the opt-in adapters and credentials.
5. Run preflight and open a PR. Confirm the required CI gate, generated branch artifact, documentation artifact and preview link.

## Repository settings

- Configure the `source` branch ruleset from `config/rulesets/source-gate.json` in GitHub Settings. Required check: `CI Required`. The native pipeline does not administer protections.
- Grant the organization App and selected organization credentials access to the new repository. For shared previews: `APP_ID` (or `APP_CLIENT_ID`), `APP_PRIVATE_KEY`, `CLOUDFLARE_ACCOUNT_ID`, `CLOUDFLARE_PAGES_API_TOKEN`; use the shared Pages project variable if configured.
- Protect credential-bearing publication environments and restrict them to the authored default branch. Configure GitHub Pages to use Actions if publishing a site.
- For persistent storage, grant access to `RCLONE_OAUTH`, `RCLONE_CLIENT_SECRET`, and `RCLONE_CLIENT_ID`. Run Publish → storage and inspect its verified receipt.
- Rehearse publication before dispatching any external write. Verify the first generated branch and documentation deployment separately.

## Acceptance

A green PR demonstrates validation and build behavior, not external publication. Verify each enabled integration with an actual receipt or published output. Do not claim an unconfigured integration works merely because its schema exists.

The CI configuration job also builds an isolated, hostless consumer specimen under a different repository identity. It verifies actual package and release staging and a generated themed README; no GitHub repository or publication destination is created.
