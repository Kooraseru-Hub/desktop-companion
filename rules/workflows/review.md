# Review workflow

- Identify new entry points, new dependencies, and changes in privilege boundaries.
- Verify that every repository operation still has one command path.
- Confirm that optional Rust or C++ application support is not a prerequisite for repository validation.
- Check generated files and configuration discovery before approving path moves.
- Separate successful test evidence from merely proposed changes.

Review the linked GitHub issue's acceptance criteria and latest handoff against
the PR diff and reported evidence. Distinguish incomplete platform coverage
from failure and success. Follow [the GitHub work protocol](github-work.md);
do not close partially completed issues merely because one PR merged.
