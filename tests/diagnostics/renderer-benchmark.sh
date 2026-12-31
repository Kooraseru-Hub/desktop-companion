#!/usr/bin/env bash
set -euo pipefail
if [[ ${1:-} != --isolated-bus ]]; then
    exec dbus-run-session -- bash "$0" --isolated-bus
fi
repo=$(pwd)
binary=${DESKTOP_COMPANION_DIAGNOSTICS_BINARY:-"$repo/build/staging/linux-x64/payload/bin/desktop-companion"}
binary=$(realpath "$binary")
[[ -x "$binary" ]]
seconds=${DIAGNOSTICS_BENCHMARK_SECONDS:-60}
rounds=${DIAGNOSTICS_BENCHMARK_ROUNDS:-6}
[[ "$seconds" =~ ^[0-9]+$ && "$rounds" =~ ^[0-9]+$ ]] &&
    ((seconds >= 3 && seconds <= 90 && rounds >= 1 && rounds <= 12))
mkdir -p "$repo/build/tests/diagnostics"
logs=$(mktemp -d "$repo/build/tests/diagnostics/benchmark.XXXXXXXX")
work=$(mktemp -d /tmp/dc-overhead.XXXXXXXX)
mkdir -m 700 "$work/runtime" "$work/config" "$work/animations" "$work/bin"
original_binary="$binary"
factory="$(dirname "$original_binary")/../share/desktop-companion/resources"
if [[ -z ${DESKTOP_COMPANION_RESOURCES:-} && -f "$factory/manifest.json" ]]; then
    export DESKTOP_COMPANION_RESOURCES=$(realpath "$factory")
fi
cp --reflink=auto "$original_binary" "$work/bin/desktop-companion"
cursor=${DESKTOP_COMPANION_DIAGNOSTICS_CURSOR:-"$(dirname "$original_binary")/companion-cursor"}
if [[ -x "$cursor" ]]; then
    cp --reflink=auto "$cursor" "$work/bin/companion-cursor"
fi
binary="$work/bin/desktop-companion"
export XDG_RUNTIME_DIR="$work/runtime" XDG_CONFIG_HOME="$work/config" DESKTOP_COMPANION_ANIMATIONS="$work/animations"
export WAYLAND_DISPLAY=diagnostics-benchmark
unset DISPLAY DESKTOP_COMPANION_LIVE_DEBUG DESKTOP_COMPANION_LIVE_DEBUG_CONTROL
renderer= kwin=
cleanup() {
    for pid in "$renderer" "$kwin"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    rm -rf -- "$work"
    echo "Benchmark evidence: $logs"
}
trap cleanup EXIT
kwin_wayland --virtual --socket "$WAYLAND_DISPLAY" --width 960 --height 600     --no-lockscreen --no-kactivities --no-global-shortcuts >"$logs/kwin.log" 2>&1 &
kwin=$!
for ((attempt=0; attempt<100; attempt++)); do
    [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] && break
    kill -0 "$kwin"
    sleep .05
done
[[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]]
{
    uname -a
    printf 'Source executable: %s\n' "$original_binary"
    sha256sum "$binary"
    if [[ -x "$work/bin/companion-cursor" ]]; then sha256sum "$work/bin/companion-cursor"; fi
    printf 'Output: 960x600. No recorder runs during benchmarks.\n'
} >"$logs/host.txt"
orders=("disabled idle telemetry" "idle telemetry disabled" "telemetry disabled idle"
        "disabled telemetry idle" "telemetry idle disabled" "idle disabled telemetry")
for ((round=0; round<rounds; round++)); do
    read -r -a order <<<"${orders[round % 6]}"
    for mode in "${order[@]}"; do
        echo "Benchmark round $((round + 1))/$rounds: $mode"
        debug=1
        if [[ "$mode" == disabled ]]; then debug=0; fi
        data="$work/data-$round-$mode"
        DESKTOP_COMPANION_LIVE_DEBUG="$debug" DESKTOP_COMPANION_DATA="$data"             DESKTOP_COMPANION_BENCHMARK_OUTPUT="$logs/$round-$mode.json"             "$binary" --model "$repo/content/workshop/characters/demo.vrm"             --animation "$repo/content/workshop/animations/idle.vrma" --run-for "$((seconds + 8))" >"$logs/$round-$mode.log" 2>&1 &
        renderer=$!
        if [[ "$mode" == telemetry ]]; then
            instance=
            for ((attempt=0; attempt<100; attempt++)); do
                kill -0 "$renderer"
                instance=$("$binary" debug list | jq -r --argjson pid "$renderer" '.result.instances[] | select(.pid == $pid) | .id')
                [[ -n "$instance" ]] && break
                sleep .1
            done
            [[ -n "$instance" ]]
            node tests/diagnostics/host/benchmark-telemetry.cjs "$binary" "$instance" "$((seconds + 4))" >"$logs/$round-telemetry-reader.json"
        fi
        wait "$renderer"
        renderer=
        [[ -s "$logs/$round-$mode.json" ]]
    done
done
node "$repo/tests/diagnostics/host/compare-benchmarks.cjs" "$logs" "$rounds" "$seconds"
