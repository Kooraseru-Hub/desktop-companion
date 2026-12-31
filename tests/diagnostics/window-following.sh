#!/usr/bin/env bash
set -euo pipefail

if [[ ${1:-} != --isolated-bus ]]; then
    exec dbus-run-session -- bash "$0" --isolated-bus
fi
repo=$(pwd)
mode=${DIAGNOSTICS_RENDER_MODE:-sharedWorld}
[[ "$mode" == sharedWorld || "$mode" == perCharacter ]]
mkdir -p "$repo/build/tests/diagnostics"
binary=${DESKTOP_COMPANION_DIAGNOSTICS_BINARY:-"$repo/build/staging/linux-x64/payload/bin/desktop-companion"}
cursor=${DESKTOP_COMPANION_DIAGNOSTICS_CURSOR:-"$(dirname "$binary")/companion-cursor"}
[[ -x "$binary" && -x "$cursor" ]] || { echo "Provide the runtime and companion-cursor from the Linux installation" >&2; exit 1; }
binary=$(realpath "$binary")
cursor=$(realpath "$cursor")
factory="$(dirname "$binary")/../share/desktop-companion/resources"
if [[ -z ${DESKTOP_COMPANION_RESOURCES:-} && -f "$factory/manifest.json" ]]; then
    export DESKTOP_COMPANION_RESOURCES=$(realpath "$factory")
fi
logs=$(mktemp -d "$repo/build/tests/diagnostics/window-following.XXXXXXXX")
printf '%s\n' "$mode" >"$logs/mode"
sha256sum "$binary" "$cursor" >"$logs/runtime.sha256"
work=$(mktemp -d /tmp/dc-window-follow.XXXXXXXX)
mkdir -m 700 "$work/runtime" "$work/config" "$work/data" "$work/animations"
mkdir "$work/bin"
ln -s "$cursor" "$work/bin/companion-cursor"
# Copy the executable name into the fixture environment so current_exe resolves its companion-cursor sidecar.
cp --reflink=auto "$binary" "$work/bin/desktop-companion"
binary="$work/bin/desktop-companion"
export XDG_RUNTIME_DIR="$work/runtime" XDG_CONFIG_HOME="$work/config" DESKTOP_COMPANION_DATA="$work/data"
export WAYLAND_DISPLAY=diagnostics-nested DESKTOP_COMPANION_LIVE_DEBUG=1 DESKTOP_COMPANION_ANIMATIONS="$work/animations"
unset DISPLAY DESKTOP_COMPANION_LIVE_DEBUG_CONTROL QT_QPA_PLATFORM
export LC_ALL=C.UTF-8 PIPEWIRE_RUNTIME_DIR="$XDG_RUNTIME_DIR" PIPEWIRE_REMOTE=pipewire-0
pipewire_pid= policy= kwin= fixture= capture= sampler=
manage() { DESKTOP_COMPANION_MANAGE_RENDERER=1 "$binary" --management-request; }
cleanup() {
    for dir in "$work/data/managed-renderers/"*; do
        if [[ -f "$dir/managed-renderer.log" ]]; then cp "$dir/managed-renderer.log" "$logs/renderer-${dir##*/}.log"; fi
    done
    printf '%s' '{"action":"shutdown"}' | manage >"$logs/shutdown.json" 2>>"$logs/shutdown.log" || true
    for pid in "$sampler" "$capture" "$fixture" "$kwin" "$policy" "$pipewire_pid"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
    done
    rm -rf -- "$work"
    echo "Window-following evidence: $logs"
}
trap cleanup EXIT
protocol=${DIAGNOSTICS_XDG_SHELL_XML:-$(pkg-config --variable=pkgdatadir wayland-protocols || true)/stable/xdg-shell/xdg-shell.xml}
[[ -f "$protocol" ]] || { echo "Install wayland-protocols or set DIAGNOSTICS_XDG_SHELL_XML" >&2; exit 1; }
wayland-scanner client-header "$protocol" "$work/xdg-shell-client.h"
wayland-scanner private-code "$protocol" "$work/xdg-shell.c"
cc -c "$work/xdg-shell.c" -o "$work/xdg-shell.o"
c++ -std=c++17 -I"$work" "$repo/tests/diagnostics/host/window.cpp" "$work/xdg-shell.o" -o "$work/window" $(pkg-config --cflags --libs wayland-client)
plasma_protocols=${DIAGNOSTICS_PLASMA_PROTOCOLS:-$(pkg-config --variable=pkgdatadir plasma-wayland-protocols || true)}
[[ -f "$plasma_protocols/fake-input.xml" && -f "$plasma_protocols/zkde-screencast-unstable-v1.xml" ]] ||
    { echo "Install plasma-wayland-protocols or set DIAGNOSTICS_PLASMA_PROTOCOLS" >&2; exit 1; }
for spec in fake-input screencast; do
    xml=$spec.xml
    if [[ "$spec" == screencast ]]; then xml=zkde-screencast-unstable-v1.xml; fi
    wayland-scanner client-header "$plasma_protocols/$xml" "$work/$spec-client.h"
    wayland-scanner private-code "$plasma_protocols/$xml" "$work/$spec.c"
    cc -c "$work/$spec.c" -o "$work/$spec.o"
done
c++ -std=c++17 -I"$work" "$repo/tests/diagnostics/host/pointer.cpp" "$work/fake-input.o" -o "$work/pointer" $(pkg-config --cflags --libs wayland-client)
c++ -std=c++17 -I"$work" "$repo/tests/diagnostics/host/record.cpp" "$work/screencast.o" -o "$work/record"     $(pkg-config --cflags --libs wayland-client gstreamer-app-1.0 gstreamer-video-1.0)
export DESKTOP_COMPANION_DIAGNOSTICS_COMPOSITOR_RECORDER="$work/record"
node "$repo/tests/diagnostics/host/seat-motion.cjs" "$repo/content/workshop/animations/idle.vrma" "$work/seat.vrma"
pipewire >"$logs/pipewire.log" 2>&1 &
pipewire_pid=$!
for ((attempt=0; attempt<100; attempt++)); do
    [[ -S "$PIPEWIRE_RUNTIME_DIR/pipewire-0" ]] && break
    kill -0 "$pipewire_pid"
    sleep .05
done
[[ -S "$PIPEWIRE_RUNTIME_DIR/pipewire-0" ]]
wireplumber --profile=policy >"$logs/pipewire-policy.log" 2>&1 &
policy=$!
QT_FORCE_STDERR_LOGGING=1 kwin_wayland --virtual --socket "$WAYLAND_DISPLAY" --width 960 --height 600     --no-lockscreen --no-kactivities --no-global-shortcuts >"$logs/kwin.log" 2>&1 &
kwin=$!
for ((attempt=0; attempt<100; attempt++)); do [[ -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" ]] && break; kill -0 "$kwin"; sleep .05; done
"$work/window" >"$logs/window.log" 2>&1 &
fixture=$!
# Centered at x=270,y=182 on the controlled 960x600 output. Move the native fixture
# lower before spawning the character so the whole seated pose is visible.
sleep .4
printf 'move 480 270\nwait 100\ndown\nwait 100\nmove 480 362\nwait 150\nup\n' | "$work/pointer" >"$logs/setup-input.txt"
printf '%s' '{"action":"setLanguage","language":"en"}' | manage >"$logs/setup.json"
printf '%s' '{"action":"setDragHitArea","mode":"bounds"}' | manage >/dev/null
jq -cn --arg mode "$mode" '{action:"setRenderMode",mode:$mode}' | manage >/dev/null
character=$(jq -cn --arg model "$repo/content/workshop/characters/demo.vrm"     '{action:"save",identity:{name:"Window-following fixture",model:$model,provider:"org.desktop-companion.vrm"}}'     | manage | jq -er '.companions[0].id')
jq -cn --arg id "$character" --arg seat "$work/seat.vrma"     '{action:"update",id:$id,overrides:{sitPlaylist:{clips:[$seat],weights:[1]}}}' | manage >"$logs/character.json"
instance=
for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$kwin"
    instance=$("$binary" debug list | jq -r --arg mode "$mode" '.result.instances[] | select(.mode == $mode) | .id')
    [[ -n "$instance" ]] && break
    sleep .1
done
[[ -n "$instance" ]]
args=$(jq -cn --arg id "$character" '{characterId:$id}')
call() { "$binary" debug call "$1" --target "$instance" --params "$2"; }
for ((attempt=0; attempt<100; attempt++)); do
    kill -0 "$kwin"
    call desktop.inspect '{}' >"$logs/desktop.json"
    call character.inspect "$args" >"$logs/standing.json" || true
    if jq -e '.result.windows | length == 1' "$logs/desktop.json" >/dev/null &&
       jq -e '.result.visible and .result.position != null' "$logs/standing.json" >/dev/null &&
       call character.list '{}' | jq -e '.result.characters[0].rigReady' >/dev/null; then break; fi
    sleep .1
done
read -r wx wy ww wh < <(jq -er '.result.windows[0].bounds.value | map(round) | @tsv' "$logs/desktop.json")
read -r cx cy < <(jq -er '.result.position.value | map(round) | @tsv' "$logs/standing.json")
echo "Window $wx,$wy ${ww}x${wh}; character origin $cx,$cy"
# Read KWin's composited output through its own PipeWire node.
sleep .25
timeout 8 "$work/record" "$logs/standing.rgb" "$logs/standing.frames" 1
printf 'move %d %d\nwait 100\ndown\nwait 100\nmove %d %d\nwait 150\nup\n'     "$((cx + 240))" "$((cy + 280))" "$((wx + ww / 4))" "$wy" | "$work/pointer" >"$logs/seat-input.txt"
for ((attempt=0; attempt<40; attempt++)); do
    call behavior.inspect "$args" >"$logs/seated.json"
    if jq -e '.result.supportState == "seated" and .result.source == "normal"' "$logs/seated.json" >/dev/null; then break; fi
    sleep .1
done
jq -e '.result.supportState == "seated" and .result.source == "normal"' "$logs/seated.json"
call animation.inspect "$args" >"$logs/seat-animation.json"
jq -e '.result.supportPose == "sit" and .result.source == "normal"' "$logs/seat-animation.json"
sleep 1
call occlusion.inspect "$args" >"$logs/seated-occlusion.json"
if [[ "$mode" == sharedWorld ]]; then mask_mode=depthPanes; else mask_mode=surfaceMask; fi
window_id=$(jq -er '.result.windows[0].id' "$logs/desktop.json")
jq -e --arg mode "$mask_mode" --arg target "$window_id" '
    .result.mode == $mode and .result.attachmentWindowId == $target and
    .result.sample.windowRevision != null and
    (.result.rectangles | any(.space == "desktopLogicalPx" and .value[2] > 0 and .value[3] > 0))
' "$logs/seated-occlusion.json"
timeout 8 "$work/record" "$logs/seated.rgb" "$logs/seated.frames" 1
stream=$(call telemetry.open '{"events":["rendererUpdate","presented","discarded","windowRevision","runtimeError"],"capacity":4096}' |
    jq -er '.result.streamId')
(
    for ((index=0; index<35; index++)); do
        call behavior.inspect "$args"
        sleep .065
    done
) >"$logs/behavior.jsonl" &
sampler=$!
# Hold a real compositor move grab, with reversals large enough to distinguish
# separate updates from a final-position correction. The PipeWire recording
# starts before the pointer moves and writes unencoded pixels.
timeout 12 "$work/record" "$logs/movement.rgb" "$logs/movement.frames" 70 >"$logs/record.log" 2>&1 &
capture=$!
for ((attempt=0; attempt<100; attempt++)); do
    [[ -s "$logs/movement.frames" ]] && break
    kill -0 "$capture"
    sleep .03
done
[[ -s "$logs/movement.frames" ]]
grab_x=$((wx + ww - 24))
grab_y=$((wy + 140))
{
    printf 'move %d %d\nwait 70\ndown\nwait 100\n' "$grab_x" "$grab_y"
    for delta in 12 24 36 48 60 72 84 96 84 72 60 48 36 24 12 0; do
        printf 'move %d %d\nwait 105\n' "$((grab_x + delta))" "$grab_y"
    done
    printf 'up\n'
} | "$work/pointer" >"$logs/movement-input.txt"
wait "$capture"
capture=
wait "$sampler"
sampler=
cursor_after=0
for ((page=0; page<20; page++)); do
    response=$(call telemetry.read "$(jq -cn --arg stream "$stream" --argjson after "$cursor_after"         '{streamId:$stream,after:$after,limit:200,waitMs:0}')")
    printf '%s\n' "$response" >>"$logs/telemetry.jsonl"
    next=$(jq -er '.result.nextAfter' <<<"$response")
    [[ "$next" != "$cursor_after" ]] || break
    cursor_after=$next
done
call telemetry.close "$(jq -cn --arg stream "$stream" '{streamId:$stream}')" >/dev/null
call animation.inspect "$args" >"$logs/final-animation.json"
jq -e '.result.supportPose == "sit" and .result.source == "normal"' "$logs/final-animation.json"
call instance.capabilities '{}' >"$logs/capabilities.json"
jq -e '.result.captureSources | index("compositorOutput") != null' "$logs/capabilities.json"
output=$(jq -er '.result.outputs[0].id' "$logs/desktop.json")
submission=$(jq -er '.result.sample.submission' "$logs/final-animation.json")
call evidence.capture "$(jq -cn --arg output "$output" --argjson submission "$submission"     '{source:"compositorOutput",outputId:$output,afterSubmission:$submission}')" >"$logs/compositor-artifact.json"
jq -e '.result.artifact.source == "compositorOutput" and .result.artifact.correlation == "observedAfter"' "$logs/compositor-artifact.json"
artifact=$(jq -er '.result.artifact.id' "$logs/compositor-artifact.json")
"$binary" debug call artifact.read --params "$(jq -cn --arg id "$artifact" '{artifactId:$id,offset:0,maxBytes:8}')"     | jq -e '.ok and .result.dataBase64 == "iVBORw0KGgo="'
status=0
node "$repo/tests/diagnostics/host/tracking.cjs" "$logs" || status=$?
# Lossless video is generated after every timed sample. Per-frame timestamps
# remain in the sidecar metadata, independent of the container frame rate.
for take in standing seated movement; do
    ffmpeg -nostdin -v error -f rawvideo -pixel_format rgb24 -video_size 960x600 \
        -i "$logs/$take.rgb" -c:v ffv1 -pix_fmt bgr0 -y "$logs/$take.mkv"
    rm -- "$logs/$take.rgb"
done
exit "$status"
