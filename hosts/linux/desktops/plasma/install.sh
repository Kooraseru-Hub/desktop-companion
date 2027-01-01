#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo 'Usage: bash hosts/linux/desktops/plasma/install.sh [--package EXTRACTED_PACKAGE]' >&2
    exit 2
}
package=
case "${1:-}" in
    '') (( $# == 0 )) || usage ;;
    --package) (( $# == 2 )) || usage; package=$(realpath -e -- "$2") ;;
    *) usage ;;
esac
[[ ${XDG_SESSION_TYPE:-} == wayland && "${XDG_CURRENT_DESKTOP:-}" == *KDE* ]] || {
    echo 'Run this in your KDE Plasma Wayland session.' >&2
    exit 1
}
for tool in kpackagetool6 spectacle; do
    command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }
done

data="${DESKTOP_COMPANION_DATA:-${XDG_DATA_HOME:-$HOME/.local/share}/desktop-companion}"
destination="$data/installation"
mkdir -p -- "$data"
exec 8>"$data/.install.lock"
flock 8

native_stage=
pending=
previous=
trap '[[ -z "$native_stage" ]] || rm -rf -- "$native_stage"; [[ -z "$pending" ]] || rm -rf -- "$pending"' EXIT
if [[ -z "$package" ]]; then
    root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
    cd -- "$root"
    for tool in cargo cmake ninja node; do
        command -v "$tool" >/dev/null || { echo "Install $tool first." >&2; exit 1; }
    done
    mkdir -p build/results
    native_stage=$(mktemp -d build/results/plasma-native.XXXXXX)
    package=$native_stage
    rust_target="$root/build/temp/cargo"
    cmake_target="$root/build/temp/cmake/plasma"
    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
    node dependencies/packages/core/dependencyLoader/index.ts --only luau.lune
    cargo +1.98.0 build --locked --manifest-path source/cargo/Cargo.toml --target-dir "$rust_target" --release --bin desktop-companion
    qt_target="$root/build/temp/qt-release"
    qt_options=("-DDC_BUILD_KWIN_GLASS=${DC_BUILD_KWIN_GLASS:-ON}")
    if [[ -n ${ECM_DIR:-} ]]; then qt_options+=("-DECM_DIR=$ECM_DIR"); fi
    cmake -S source/qt -B "$qt_target" -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF "${qt_options[@]}"
    cmake --build "$qt_target" --parallel "$CARGO_BUILD_JOBS"
    cmake --install "$qt_target" --prefix "$package" --component management
    cmake -S hosts/linux/desktops/plasma -B "$cmake_target" -G Ninja -DCMAKE_BUILD_TYPE=Release -DCOMPANION_WORKBENCH=OFF
    cmake --build "$cmake_target" --parallel "$CARGO_BUILD_JOBS"
    install -Dm755 "$rust_target/release/desktop-companion" "$package/bin/desktop-companion"
    install -Dm755 "$cmake_target/companion-cursor" "$package/bin/companion-cursor"
    install -Dm755 hosts/linux/desktops/plasma/control.sh "$package/bin/desktop-companion-control"
    mkdir -p "$package/plasma"
    cp -a -- "$cmake_target/package" "$package/plasma/package"
    dependencies/managed/bin/lune/lune run source/packaging/linux-resources "$package"
fi

for file in bin/desktop-companion bin/desktop-companion-management bin/desktop-companion-radial bin/qt-material-worker bin/companion-cursor bin/desktop-companion-control \
    plasma/package/contents/backend/libcompanionbackend.so \
    plasma/package/metadata.json plasma/package/contents/icons/companion.png share/desktop-companion/resources/manifest.json share/desktop-companion/help/index.md; do
    [[ -f "$package/$file" ]] || { echo "Missing package file: $file" >&2; exit 1; }
done
pending=$(mktemp -d "$data/.installation.XXXXXX")
cp -a -- "$package/bin" "$package/share" "$pending/"
if [[ -x "$destination/bin/desktop-companion-control" ]]; then
    DESKTOP_COMPANION_DATA="$data" "$destination/bin/desktop-companion-control" stop
fi
if [[ -e "$destination" ]]; then
    previous="$pending.previous"
    mv -T -- "$destination" "$previous"
fi
mv -T -- "$pending" "$destination" || {
    [[ -z "$previous" ]] || mv -T -- "$previous" "$destination"
    exit 1
}
pending=
applet=org.kooraseru.desktopcompanion
if kpackagetool6 --type Plasma/Applet --show "$applet" >/dev/null 2>&1; then
    action=--upgrade
else
    action=--install
fi
if ! kpackagetool6 --type Plasma/Applet "$action" "$package/plasma/package"; then
    rm -rf -- "$destination"
    [[ -z "$previous" ]] || mv -T -- "$previous" "$destination"
    exit 1
fi
[[ -z "$previous" ]] || rm -rf -- "$previous"
echo 'Open System Tray Settings → Entries and enable Desktop Companion.'
echo 'Right-click the tray icon and choose Start Desktop Companion.'
echo 'The management app requires Qt 6 Widgets and SVG.'
