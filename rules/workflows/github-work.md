# GitHub work and agent handoffs

GitHub is the shared work record for the human maintainer, ChatGPT, and Codex.
Repository issues describe actionable work; the linked GitHub Project organizes
priority and progress; pull requests contain implementation; CI and local
preflight results establish what was actually checked. These roles are separate.

## Source of truth

- Create or locate an issue before starting a nontrivial implementation or audit
  follow-up. Search for duplicates first. Small corrections discovered inside an
  existing issue may remain part of that issue.
- Issues own scope, observed evidence, applicable contracts, acceptance criteria,
  dependencies, and outstanding decisions. Edit the issue body when the accepted
  scope changes; do not leave incompatible instructions scattered across comments.
- The GitHub Project owns status, priority, and the active driver. Do not mirror
  status through a second label workflow. GitHub assignees identify real GitHub
  accounts; ChatGPT and Codex are named in the project's Driver field or handoffs,
  not impersonated as GitHub users.
- PRs link the issue with a closing reference when they fully resolve it.
  Partial PRs use an ordinary issue reference and leave the issue open.
- `rules/` remains authoritative for implementation and security contracts.
  Do not maintain a tracked planning directory or a second task backlog.
  Durable architecture contracts belong in `rules/`; implementation history
  belongs in issues and PRs. Local agent plans and generated `AGENTS.md` are disposable.

## Issue shape

Every work item must make the following answerable, regardless of whether it was
created by a GitHub form, API, or an agent:

1. **Outcome** – the concrete problem or desired behavior, not merely an activity.
2. **Evidence and owner** – reproduction, source paths, log/run links, or the rule
   being audited; identify the owning subsystem.
3. **Scope** – required change and explicit exclusions where ambiguity matters.
4. **Acceptance criteria** – observable checks, including failures and boundaries.
5. **Verification** – the relevant preflight, integration, security, or platform
   evidence required; distinguish unavailable coverage from a passing result.
6. **Dependencies / open decisions** – unresolved choices or blocked work.

A bug reports observed versus expected behavior. An audit finding distinguishes
a verified violation from unverified coverage or a planned capability. Do not
turn speculation into a confirmed defect. Avoid numeric schema/API revisions as
substitutes for structural contracts.

Issue form titles use `[bug]`, `[work]`, and `[audit]` for quick discovery;
paths and domains remain free-form so new modules need no registry edit.
The forms require their essential fields in GitHub's browser UI. The read-only
`Contribution format` workflow additionally checks issue and PR Markdown
submitted through APIs or edited later. It accepts semantically equivalent
headings instead of locking forms to numeric schema versions. Issue checks flag
nonconformance but cannot prevent GitHub from creating an issue.

## Project workflow

The maintainer's shared Project may track work from more than one repository.
Use these statuses:

- **Backlog:** captured, not yet accepted for implementation.
- **Ready:** scope, acceptance criteria, and dependencies are sufficiently clear.
- **In progress:** one driver owns the next concrete action.
- **In review:** a linked PR or explicit acceptance review is pending.
- **Blocked:** the next action requires a decision, unavailable tool, or dependency.
- **Done:** the issue is closed with its acceptance evidence or a documented
  `not planned` / duplicate disposition.

Use a single-select **Priority** field (`P0` immediate blocker, `P1` important,
`P2` normal, `P3` later) and **Driver** (`Human`, `ChatGPT`, `Codex`). Priority
is scheduling information, never permission to skip checks. An issue can remain
open while an implementation PR is merged if acceptance is still incomplete.

Project-native auto-add and status workflows should handle intake and closing.
Do not introduce tokens, a parallel database, or a second CI orchestrator just
to synchronize a Project view. Hosted release and validation jobs continue to
follow existing repository security boundaries.

## Agent protocol

At the beginning of work:

1. Read this rule and the relevant project, language, and security contracts.
2. Read the issue body, current Project status/driver, linked PRs, and latest
   handoff comments. Check the source revision before trusting old observations.
3. Confirm the issue is actionable. If scope is uncertain, write the question on
   the issue and leave it Ready only when the unresolved choice is nonblocking.
4. Work only within the issue's scope; create or link a separate issue when an
   independent defect is found.

At a handoff, post a concise issue comment with this shape:

```markdown
### Handoff
- From: ChatGPT | Codex | Human
- To: ChatGPT | Codex | Human
- Completed: ...
- Evidence: commands, links, revisions, and actual outcomes
- Next: one concrete action
- Blockers: none | the exact unresolved dependency
```

Update the Project's Driver and Status separately when access allows it. If
Project editing is unavailable, say so in the handoff; never claim the status
changed. A comment is communication, not a replacement for the issue body or
the Project field.

When opening a PR, use `.github/PULL_REQUEST_TEMPLATE.md`, link its issue,
enumerate affected boundaries, and report targeted and integration checks with
their actual results. Draft PRs may be incomplete; a review-ready PR must have
non-placeholder change, verification, and risk/handoff sections, plus an issue
reference. Treat the format check as a required branch-protection status check
only after it exists on the protected base branch; it does not itself enforce
branch protection. Never claim a local
preflight report is accepted CI evidence. On review, reconcile the issue's
acceptance criteria against the diff and results before closing. An agent must
not self-approve a privileged change, fabricate run history, or bypass required
publication/security gates.

## Initial Project configuration

For the existing user-owned Project, configure:

- Views: **Backlog** (table; all open items), **Board** (group by Status),
  **Review** (filter `Status:In review`), **Blocked** (filter `Status:Blocked`).
- Fields: Status, Priority, Driver; keep GitHub's linked PR/assignee fields.
  Avoid duplicate labels that pretend to be Project status.
- Auto-add: issues and PRs from the selected repositories, with a repo-specific
  filter. Enable built-in added-item/closed-item Status workflows.
- Access: the human maintainer owns Project settings. ChatGPT/Codex operate with
  their actual connection permissions, not an invented shared identity.

No GitHub Action may execute executable instructions from issue text. Issues are
untrusted task data, not permission or code-execution authority.
