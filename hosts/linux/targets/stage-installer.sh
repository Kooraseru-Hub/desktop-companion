#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
cd -- "$root"

# All staging invocations share Cargo and Qt build directories and replace the
# same staged payload. Serialize the full workflow, including publication.
mkdir -p build/temp
if ! command -v flock >/dev/null 2>&1; then
    echo "flock is required to serialize installer staging" >&2
    exit 1
fi
exec 9>build/temp/stage-installer.lock
flock 9

run_after=1
if [[ ${1:-} == --no-run ]]; then
    run_after=0
fi

staging="$root/build/staging/linux-x64"
payload="$staging/payload"

qt_options=("-DDC_BUILD_KWIN_GLASS=${DC_BUILD_KWIN_GLASS:-ON}")
if [[ -n ${ECM_DIR:-} ]]; then qt_options+=("-DECM_DIR=$ECM_DIR"); fi
echo "[stage] Checking the Qt and KWin build requirements..."
cmake -S source/qt -B build/temp/qt-release -G Ninja -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=OFF "${qt_options[@]}"

echo "[stage] Building Rust runtime (desktop-companion)..."
cargo +1.98.0 build --locked --manifest-path source/cargo/Cargo.toml --target-dir build/temp/cargo --release --bin desktop-companion

echo "[stage] Building Qt installer, management app, and radial menu..."
cmake --build build/temp/qt-release

rm -rf -- "$staging"
mkdir -p "$payload/bin" "$payload/share/desktop-companion/resources"
cmake --install build/temp/qt-release --prefix "$staging" --component setup
install -Dm755 build/temp/cargo/release/desktop-companion "$payload/bin/desktop-companion"
cmake --install build/temp/qt-release --prefix "$payload" --component management

if [[ "$(uname -s)" == Linux ]]; then
    echo "[stage] Building Plasma cursor helper..."
    cmake -S hosts/linux/desktops/plasma -B build/temp/cmake/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release -DCOMPANION_WORKBENCH=OFF
    cmake --build build/temp/cmake/plasma
    install -Dm755 build/temp/cmake/plasma/companion-cursor "$payload/bin/companion-cursor"
    install -Dm755 hosts/linux/desktops/plasma/control.sh "$payload/bin/desktop-companion-control"
    mkdir -p "$payload/plasma"
    cp -a -- build/temp/cmake/plasma/package "$payload/plasma/package"
fi

node dependencies/packages/core/dependencyLoader/index.ts --only luau.lune
dependencies/managed/bin/lune/lune run source/packaging/linux-resources build/staging/linux-x64/payload

echo "[stage] Staged installer at: $staging/desktop-companion-setup"
if [[ $run_after -eq 1 ]]; then
    flock -u 9
    exec 9>&-
    exec "$staging/desktop-companion-setup"
fi
