# Repository rulesets

Each TOML file is a distinct GitHub repository ruleset. Folder type is the GitHub
target (`branches` or `tags`); file names are lowercase local identities.
Only declared, supported rules are submitted. Existing rulesets are never deleted
or loosened automatically. New policies start disabled until reviewed and enabled
in the definition. Plan compares against GitHub; apply creates missing rulesets
and reports drift requiring manual review.
