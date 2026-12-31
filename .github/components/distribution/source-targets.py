"""Resolve the GitHub publication targets approved by the accepted source."""
import json
import os
import tomllib
import subprocess
from pathlib import Path


def resolve(config):
    targets = config.get("github", {}).get("source_publication", {}).get("targets")
    allowed = ("releases", "branches", "pages")
    if not isinstance(targets, list) or any(item not in allowed for item in targets):
        raise ValueError("github.source_publication.targets must select releases, branches, or pages")
    if len(set(targets)) != len(targets):
        raise ValueError("github.source_publication.targets contains a duplicate")
    return targets


def capabilities(config):
    defaults = {"tests": True, "documentation": True, "branches": True, "releases": True}
    selected = config.get("ci", {}).get("capabilities", {})
    if not isinstance(selected, dict) or any(key not in defaults or type(value) is not bool
                                             for key, value in selected.items()):
        raise ValueError("ci.capabilities accepts boolean tests, documentation, branches and releases")
    enabled = {**defaults, **selected}
    previews = config.get("github", {}).get("previews", {}).get("enabled", False)
    if type(previews) is not bool:
        raise ValueError("github.previews.enabled must be a boolean")
    for target in resolve(config):
        capability = "documentation" if target == "pages" else target
        if not enabled[capability]:
            raise ValueError(f"GitHub publication target {target} requires ci.capabilities.{capability}")
    if previews and not enabled["documentation"]:
        raise ValueError("GitHub previews require ci.capabilities.documentation")
    return {**enabled, "previews": previews}


if __name__ == "__main__":
    resolver = Path(__file__).resolve().parents[1] / "quality/setup/config-path.cjs"
    record = subprocess.check_output(["node", str(resolver), "targets.toml"], text=True).strip()
    config = tomllib.loads(Path(record).read_text(encoding="utf-8"))
    targets = resolve(config)
    enabled = capabilities(config)
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        output.write("targets=" + json.dumps(targets, separators=(",", ":")) + "\n")
        for name, value in enabled.items():
            output.write(f"{name}={json.dumps(value)}\n")
