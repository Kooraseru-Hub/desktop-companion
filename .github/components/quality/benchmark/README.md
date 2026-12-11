# Benchmark Access

Template supplies one GitHub Actions check with a **Continue** or **Block** summary and the exact
base/head pair. There is no benchmark workload in Template. A downstream workflow can use the
`allowed` output to decide whether to run its existing benchmark for that pair.

- Automatic: an open, non-draft, same-repository PR with CI Required and Code Warnings green.
  The human who opened the PR and initiated its exact-head CI needs effective Triage or higher
  on the repository, or an independent reviewer with Triage or higher must have approved that head.
  A reviewer can also submit a review with the exact body `/benchmark approve`.
  Access is evaluated when that head's CI finishes; rerun the PR CI if an approval arrives later.
- Manual: use **Manual → pr-benchmark** on the default branch, with the PR number and exact head
  SHA. The dispatcher and any rerun actor need effective Write or higher.
- Actions, configuration, CI dependencies, and CODEOWNERS changes block both paths until accepted.

Roles granted through the organization are reflected in GitHub's effective repository role.
There is no team lookup, custom token, environment, service, or execution mode. The job uses only
the built-in read-only GitHub token and checks out only the accepted source. It does not run or
fetch executable PR code. This check is not a merge requirement or a benchmark result.
