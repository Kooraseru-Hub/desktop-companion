# GitHub configuration capabilities

Declarations under `.github/projects/`, `.github/rulesets/`, and
`.github/labels/` are discovered and validated by Luau.

## Authentication and approval

No custom repository secrets, personal access tokens, or stored credentials are
required by hosted workflows. The built-in ephemeral `github.token` is used.

- **Labels:** GitHub Actions can plan/apply with `issues: write`. A manual
  dispatch to apply runs behind the `github-governance` environment.
- **Projects and rulesets:** Actions validate declarations and run preflight.
  A manually dispatched approval job records that a privileged operation was
  requested, but does **not** claim to apply it. Environment approval does not
  grant the reviewer’s API identity or expand the job token's permissions.
  Run `bash ci/run.sh github projects plan|apply` or
  `bash ci/run.sh github rulesets plan|apply` from an authenticated local
  `gh` session with the necessary permissions.
- **PRs:** validation and preflight never use write credentials.

Create an environment named `github-governance` and configure required
reviewers if the repository plan and visibility permit it. Approval is a
human gate, **not** a credential escalation mechanism.

## Preflight

All three workflows run `bash ci/run.sh preflight run --all` before
submitting a governance request. Failures remain failures; they are never
treated as successful validation.

## Template conformance

`.github/workflows/template.yml` is an independent, advisory report.
The job continues past drift and checker errors and cannot gate promotion.
Reports and diagnostics remain visible; no failed assessment is represented
as a successful conformance result.

No numerical schema versions or centralized capability registries are used.
