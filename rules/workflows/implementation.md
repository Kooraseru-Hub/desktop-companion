# Implementation workflow

1. Identify the owner and contract of each changed behavior.
2. Make the smallest cohesive change, without introducing a parallel command route.
3. Run focused checks and the applicable GitHub Actions jobs.
4. Preserve staged security and publication gates.
5. Record deferred migrations explicitly; do not claim an unfinished refactor is complete.

Before step 1, locate the GitHub issue and read its latest handoff. Keep the issue's
acceptance criteria current and use the shared Project for progress. See
[GitHub work and agent handoffs](github-work.md). Implementation without an issue
is limited to an obvious correction already within a linked issue or urgent
maintenance, which must be recorded afterward.
