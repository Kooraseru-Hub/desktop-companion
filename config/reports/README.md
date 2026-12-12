# Execution reports

The common report layout is `execution.md`. `style.json` selects organization badge slots; the actual theme comes from the organization's `.github/config/badges.json` and its selected theme. Each operation owns its job labels and repair instructions. Artifacts are linked only when available. The final report writes the Actions summary.

The shared resolver and report collectors are installed through the locked `tools.ciPackages` Git source dependency. All report jobs and generated README builds use that same revision. For local reporting tests, run `node dependencies/packages/core/dependencyLoader/index.ts --only tools.ciPackages` first.

PR feedback, manual preview and maintenance workflows use the same centered execution summary, status slots and conditional artifact links as validation and publication. A skipped-only run is not a pass; a failed preview never advertises an earlier deployment as current. The PR comment is maintained by trusted default-branch code; changes in a PR do not change that PR's trusted feedback renderer before merge.
