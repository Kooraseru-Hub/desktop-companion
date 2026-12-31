#!/usr/bin/env bash
# This verifies the installed live client. It is not the compositor acceptance test.
set -euo pipefail

if [[ ${1:-} != --isolated-bus ]]; then
    exec dbus-run-session -- bash "$0" --isolated-bus
fi

repo=$(pwd)
binary=${DESKTOP_COMPANION_DIAGNOSTICS_BINARY:-"$repo/build/staging/linux-x64/payload/bin/desktop-companion"}
[[ -x "$binary" ]] || { echo "Set DESKTOP_COMPANION_DIAGNOSTICS_BINARY to the installed runtime" >&2; exit 1; }
binary=$(realpath "$binary")
work=$(mktemp -d /tmp/dc-live-client.XXXXXXXX)
logs="$repo/build/tests/diagnostics"
mkdir -p "$logs" "$work/runtime" "$work/config" "$work/data"
chmod 700 "$work/runtime"
export XDG_RUNTIME_DIR="$work/runtime" XDG_CONFIG_HOME="$work/config" DESKTOP_COMPANION_DATA="$work/data"
export WAYLAND_DISPLAY=diag-test DESKTOP_COMPANION_LIVE_DEBUG=1 DESKTOP_COMPANION_LIVE_DEBUG_CONTROL=1
unset DISPLAY
kwin_wayland --virtual --socket "$WAYLAND_DISPLAY" --width 1280 --height 720     --no-lockscreen --no-kactivities --no-global-shortcuts >"$logs/kwin.log" 2>&1 &
kwin=$!
manage() {
    DESKTOP_COMPANION_MANAGE_RENDERER=1 "$binary" --management-request
}
cleanup() {
    printf '%s' '{"action":"shutdown"}' | manage >"$logs/shutdown.json" 2>>"$logs/shutdown.log" || true
    kill "$kwin" 2>/dev/null || true
    wait "$kwin" 2>/dev/null || true
    rm -rf -- "$work"
}
trap cleanup EXIT
for ((attempt=0; attempt<100; attempt++)); do
    [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] && break
    kill -0 "$kwin"
    sleep .1
done
[[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]
printf '%s' '{"action":"setLanguage","language":"en"}' | manage >"$logs/setup.json"
character=$(jq -cn --arg model "$repo/content/workshop/characters/demo.vrm"     '{action:"save",identity:{name:"Diagnostics fixture",model:$model,provider:"org.desktop-companion.vrm"}}'     | manage | jq -er '.companions[0].id')
for mode in perCharacter sharedWorld; do
    if [[ "$mode" == sharedWorld ]]; then
        printf '%s' '{"action":"setRenderMode","mode":"sharedWorld"}' | manage >"$logs/shared-world.json"
    fi
    instance=
    for ((attempt=0; attempt<200; attempt++)); do
        instance=$("$binary" debug list | jq -r --arg mode "$mode" '.result.instances[] | select(.mode == $mode) | .id')
        [[ -n "$instance" ]] && break
        sleep .1
    done
    [[ -n "$instance" ]]
    "$binary" debug run tests/diagnostics/fixtures/live-client.json --target "$instance" --character "$character" >"$logs/$mode.json"
    jq -e '[.bindings.trace.records[] | select(.event == "presented" and
        .sample.submission != null and .sample.presentationTime != null)] | length > 0' "$logs/$mode.json"
    artifact=$(jq -er '.bindings.capture.artifact.id' "$logs/$mode.json")
    "$binary" debug call artifact.read --params "$(jq -cn --arg id "$artifact" '{artifactId:$id,offset:0,maxBytes:8}')"         | jq -e '.ok and .result.dataBase64 == "iVBORw0KGgo="'
    if "$binary" debug run tests/diagnostics/fixtures/failed-control.json --target "$instance" --character "$character"         >"$logs/$mode-failure.json" 2>"$logs/$mode-failure.log"; then
        echo "The intentional failure unexpectedly passed" >&2
        exit 1
    fi
    jq -e '(.passed | not) and .completedSteps == 1 and .cleanupErrors == []' "$logs/$mode-failure.json"
    "$binary" debug call animation.inspect --target "$instance"         --params "$(jq -cn --arg id "$character" '{characterId:$id}')" | jq -e '.result.source == "normal"'
    node tests/diagnostics/mcp-client.cjs "$binary" "$instance" "$character" "$mode"
done
