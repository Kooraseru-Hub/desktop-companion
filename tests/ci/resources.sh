#!/usr/bin/env bash
set -euo pipefail
node dependencies/packages/core/dependencyLoader/index.ts --only luau.lune --exec luau.lune run tests/ci/resources
