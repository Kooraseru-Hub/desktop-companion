# Repository ruleset expectations

The JSON records document desired native GitHub branch protection. Manage actual rulesets in GitHub Settings; ordinary CI has no administration credential and does not reconcile protection. `source-gate.json` requires pull requests and the `CI Required` check on source. `source-admin.json` is a disabled historical record. Do not disable protection to force a merge. Verify the active ruleset in each new consumer.
