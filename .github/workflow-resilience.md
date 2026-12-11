# Workflow resilience contract

## Validation and draft PRs

Draft, ready, reopened and synchronized PRs run the same read-only validation and build graph. A newer PR validation may cancel an older validation; it must never cancel publication. The required gate depends only on validation/build, not optional report rendering. Require **CI Required** on the protected source branch, with no ordinary bypass, and check the current revision before merging. This is a repository settings requirement, not something a workflow can enforce when GitHub never schedules it.

## Write admission

Accepted pushes run Source: validate the exact commit before publishing the configured GitHub targets. Manual production dispatches default to rehearsal. Manual releases, branches, Pages and storage require explicit confirmation and the exact current source SHA; Roblox and DevForum retain their separate external confirmation, record controls and existing post/asset protections. Maintenance requires its own confirmation and revision. Check current source immediately before the writer. A branch advance during a remote operation is not atomic with GitHub's ref check: existing provider idempotency, compare-and-set or durable reservations remain necessary. A lost write response is ambiguous, never permission to replay blindly.

## Retry and recovery

Read-only GitHub requests use bounded exponential backoff for transient transport or selected HTTP failures. Do not retry mutations blindly. If validation succeeded but summary feedback is stale/missing, run **Manual → repair-pr-feedback** on the default branch with the PR number and exact completed Pull Request run ID for its current head. It uses trusted source, does not execute candidate scripts, and does not deploy previews or run builds again. Retry a failed independent job rather than repeating completed build or measurement stages. Preserve artifacts and record identifiers. No workflow can self-heal while GitHub is not scheduling runners.

## Concurrency

Read-only validation is latest-wins per PR. Production writes share a repository-local group, and preview creation/retirement plus summary updates share a group per PR (manual and automatic paths). Write jobs do not cancel an active writer; queue up to GitHub's supported 100 pending operations. Queue ordering is based on arrival at the group, not commit chronology, so current-revision verification remains essential. A full queue can still cancel new runs. Shared cross-repository provider state requires its own provider-side isolation, not a repository-local Actions lock.

## Fault tests and rollout

Run the resilience and existing publication journal/summary tests in ordinary CI. Inspect failed checks, recovery path, artifact availability, draft transitions, superseded revisions, and duplicate-operation handling before propagating the contract to downstream repositories. Live fault injection against external services is deliberately excluded; test failures using mocks. Credential compromise handling and changing repository protection settings are outside this change.

## Live diagnostics

PR review reconciles the entire current diagnostic inventory on each completed CI revision. Native inline comments cover added and visible context lines; native file-level threads cover other findings in changed files; findings in unchanged files remain in CI reports and the quality gate, rather than PR conversation comments. Legacy marked rolling comments are removed after complete successful publication. The trusted PR Follow-up workflow initializes the single summary in pending status when Pull Request starts, then consumes completed CI review reports, updates the single summary, then replaces native review threads in the same job. Start notifications are checked against the exact current PR head and run identity; delayed notifications cannot regress completed results. Pending notifications do not publish review comments or previews. Manual recovery dispatches the same workflow with a completed run ID; review failures update the same summary. After a complete scan of a new PR head, prior-revision bot-only review comments are deleted before replacement, including previously resolved threads. Reruns of the same revision reuse current findings. Human discussions are retained. Missing/incomplete reports cannot clear old findings. Accepted-source commit-comment publication is retired; normal check annotations and artifacts remain. The PR blocking policy is unchanged. Legacy historical commit comments are not mass-deleted by this change.

## Required completion and publication rehearsal

Validate every workflow's lockfile coverage and online provenance, including non-PR workflows, reusable workflows and local composite action dependencies. A missing workflow entry fails. Required reusable workflows export positive completion proof only after all required jobs succeed; absent proof, skips, cancellations or failure block CI. Hostless builds execute explicit no-op jobs instead of returning skipped success. Rehearse staged release, branch, Pages and enabled external artifacts in every CI build without write credentials. This does not prove remote write authorization or provider availability. Publication Required checks the selected live jobs; unselected manual targets are explicitly outside the execution plan. Full provider integration must be verified with mocks and trusted read-only preflights. A GitHub Enterprise Cloud lockfile enforcement policy and required checks must be enabled in repository/organization settings independently of candidate code.

PR validation and accepted-source validation block compiler and rule errors across the entire repository, including installed organization rules. PR annotations remain scoped to changed files; expected rule fixtures remain excluded from the gate.
