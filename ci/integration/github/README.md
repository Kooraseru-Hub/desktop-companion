# GitHub configuration capabilities

GitHub-specific desired state lives in `.github/projects/`,
`.github/rulesets/`, and `.github/labels/`. The implementation is Luau,
invoked only through `ci/main.luau`.

```bash
bash ci/run.sh github projects validate
bash ci/run.sh github rulesets validate
bash ci/run.sh github labels validate
bash ci/run.sh github projects plan
bash ci/run.sh github projects apply
```

`validate` reads local TOML without credentials. `plan` reads GitHub's current
state, requires an authenticated `gh` CLI, and prints proposed changes.
`apply` performs safe additive reconciliation only; it does not remove fields,
projects, views, or rules. Existing incompatible data is reported as drift and
must be reviewed. No schema versions, hardcoded inventories or numeric IDs.

Each capability has a separate GitHub Actions maintenance workflow. PRs perform
read-only validation; source pushes can reconcile automatically only when
`GH_CONFIGURATION_ENABLED` repository variable is `true`. Manual workflow
dispatch can validate, plan, or apply. A newly created repository can bootstrap
with manual dispatch; GitHub does not guarantee an Actions event when a
repository is first created from a template.

Secrets and permissions:
- Projects: `GH_PROJECTS_TOKEN` with Projects read/write authority for the
  owning user or organization and access to this repository.
- Rulesets: `GH_RULESETS_TOKEN` with repository Administration write permission.
- Labels: the job's scoped `GITHUB_TOKEN` with Issues write permission.

Credentials are never checked into Git. Missing credentials fail plan/apply
rather than claiming success. Separate job permissions prevent PR validation from
obtaining write credentials. Running these workflows does not grant CI publication
or protected-branch bypass privileges.

Native project views are provisioned with their name and layout. More detailed
layout controls, including filter/group options, are not yet reconciled. Project
automations currently support labeled issue intake and PR intake without
editing a contributor's personal Workspace. GitHub project field statuses never
close the underlying issue.
