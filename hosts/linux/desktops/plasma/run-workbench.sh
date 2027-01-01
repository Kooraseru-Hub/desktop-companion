#!/usr/bin/env bash
set -euo pipefail

workspace=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
export NO_AT_BRIDGE="${NO_AT_BRIDGE-1}"
export GTK_A11Y="${GTK_A11Y-none}"
if [[ ${1:-} == --sync-widget ]]; then
    shift
    if ! bash "$workspace/hosts/linux/desktops/plasma/sync-workbench-widget.sh" "$workspace/build/temp/cmake/plasma/package"; then
        echo 'Continuing with the available Desktop Companion tray integration.' >&2
    fi
fi

app="$workspace/build/staging/linux-x64/payload/bin/desktop-companion-management"
if [[ ! -x "$app" ]]; then
    echo 'Use Run Installer to stage the Qt application.' >&2
    exit 1
fi
exec "$app" "$@"
