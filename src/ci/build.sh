#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd -- "$repo_root"
[[ "$(docker info --format '{{.OSType}}')" == linux ]] || {
    echo 'Application CI artifacts require Docker running Linux containers.' >&2
    exit 1
}
# BuildKit exports only the final distribution stage, preserving file modes.
docker build --progress=plain --file src/ci/Dockerfile --output type=local,dest=build src
