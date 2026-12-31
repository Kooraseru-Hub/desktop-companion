#!/usr/bin/env bash
set -u
status=0
for mode in sharedWorld perCharacter; do
    printf 'Verifying window following in %s\n' "$mode"
    DIAGNOSTICS_RENDER_MODE="$mode" bash tests/diagnostics/window-following.sh || status=1
done
exit "$status"
