#!/usr/bin/env bash
set -euo pipefail

workspace=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
export NO_AT_BRIDGE="${NO_AT_BRIDGE-1}"
export GTK_A11Y="${GTK_A11Y-none}"
if [[ ${1:-} == --sync-widget ]]; then
    shift
    if ! bash "$workspace/hosts/linux/runtime/plasma/sync-workbench-widget.sh" "$workspace/build/temp/cmake/plasma/package"; then
        echo 'Continuing with the available Desktop Companion tray integration.' >&2
    fi
fi

if [[ -x "$workspace/build/open-desktop-companion" ]]; then
    exec "$workspace/build/open-desktop-companion" "$@"
fi

export DESKTOP_COMPANION_RUNTIME="${DESKTOP_COMPANION_RUNTIME-$workspace/build/temp/cargo/release/desktop-companion}"
exec "$workspace/build/temp/management/debug/desktop-companion-management" "$@"
