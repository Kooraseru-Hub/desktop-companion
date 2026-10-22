#!/usr/bin/env bash
set -euo pipefail

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
operation=${1:-start}
if (( $# )); then shift; fi

usage() {
    cat <<'HELP'
Usage: bash source/development/windows.sh [start|check|test|preview|decode|unity-check|help] [arguments]
  start [app arguments]    Build current source and launch the Windows companion.
  check                   Build and run hidden native checks, without visible UI.
  test                    Run formatting, workspace tests and Clippy.
  preview                 Save offscreen flyout and synthetic area-selector PNGs.
  unity-check MODEL.vrm   Build and check the installed live Unity plugin, no GPU.
  decode FILE.anim [TIME]  Build and inspect Unity curves, not skeletal playback.

Exit an existing companion from its tray menu before rebuilding its executable.
This helper never kills an existing instance. Native Windows Rust/MSVC and the
Visual Studio C++ build tools are required. No PowerShell is used.
HELP
}

case "$operation" in
    help|-h|--help) usage; exit 0 ;;
    start|check|test|preview|decode|unity-check) ;;
    *) usage >&2; exit 2 ;;
esac
case "$(uname -s)" in
    *MINGW*|*MSYS*|*CYGWIN*) ;;
    *) echo 'Run this helper inside Windows MSYS2 or Git Bash.' >&2; exit 1 ;;
esac
if [[ "$operation" == decode && ( $# -lt 1 || $# -gt 2 ) ]]; then
    usage >&2; exit 2
fi
if [[ "$operation" == unity-check && $# -ne 1 ]]; then
    usage >&2; exit 2
fi
if [[ "$operation" != start && "$operation" != decode && "$operation" != unity-check && $# -ne 0 ]]; then
    usage >&2; exit 2
fi

cd -- "$project_dir"
command -v cygpath >/dev/null || { echo 'cygpath is required.' >&2; exit 1; }
cargo_command=''
if [[ -n "${USERPROFILE:-}" ]]; then
    candidate="$(cygpath -u "$USERPROFILE")/.cargo/bin/cargo.exe"
    if [[ -x "$candidate" ]]; then cargo_command=$candidate; fi
fi
if [[ -z "$cargo_command" ]]; then
    cargo_command=$(command -v cargo.exe || command -v cargo || true)
fi
[[ -n "$cargo_command" ]] || { echo 'Install native Windows Rust/MSVC first.' >&2; exit 1; }
host=$("$cargo_command" -vV | sed -n 's/^host: //p' | tr -d '\r')
[[ "$host" == *-pc-windows-msvc ]] || {
    echo "Expected native Windows MSVC Cargo; found host: $host" >&2
    exit 1
}
export CARGO_TARGET_DIR="$(cygpath -am "$project_dir/build/temp/cargo")"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
binary="$project_dir/build/temp/cargo/debug/desktop-companion.exe"

build_current() {
    if ! "$cargo_command" --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --bin desktop-companion; then
        echo 'Build failed. If Windows reports a locked executable, use Exit in the tray menu and retry.' >&2
        return 1
    fi
}

case "$operation" in
    test)
        "$cargo_command" --config source/cargo/config.toml fmt --manifest-path source/cargo/Cargo.toml --all --check
        "$cargo_command" --config source/cargo/config.toml test --locked --manifest-path source/cargo/Cargo.toml --workspace
        "$cargo_command" clippy --config source/cargo/config.toml --locked --manifest-path source/cargo/Cargo.toml --workspace --all-targets -- -D warnings
        ;;
    start)
        build_current
        exec "$binary" "$@"
        ;;
    check)
        build_current
        "$binary" --windows-host-check
        echo 'Hidden Windows host check passed.'
        ;;
    preview)
        build_current
        mkdir -p build/debug/reports/windows-controls
        "$binary" --windows-controls-preview build/debug/reports/windows-controls/flyout.png
        "$binary" --windows-selection-preview build/debug/reports/windows-controls/selection.png
        echo 'Saved flyout.png and selection.png under build/debug/reports/windows-controls/'
        ;;
    unity-check)
        build_current
        exec "$binary" --check-live-motion "$@"
        ;;
    decode)
        build_current
        exec "$binary" --decode-animation "$@"
        ;;
esac
