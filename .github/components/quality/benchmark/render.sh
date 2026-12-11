#!/usr/bin/env bash
set -euo pipefail
component="$(cd "$(dirname "$0")" && pwd)"
workspace="$(cd "$component/../../../.." && pwd)"
node "$workspace/dependencies/packages/core/dependencyLoader/index.ts" --only workspace.npm,tools.benchmarkTheme
export NODE_PATH="$workspace/dependencies/managed/npm/node_modules"
theme="$workspace/dependencies/managed/packages/benchmark-theme/benchmark-theme.json"
test -f "$theme"
if [[ "${2:-full}" == extra ]]; then
  node "$component/render-extra.cjs" "$1" "$theme"
else
  node "$component/render.cjs" "$1" "$theme" "${2:-full}"
fi
