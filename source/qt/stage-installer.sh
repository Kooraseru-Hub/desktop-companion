#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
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
rm -rf -- "$staging"
mkdir -p "$payload/bin" "$payload/share/desktop-companion/resources"

echo "[stage] Building Rust runtime (desktop-companion)..."
cargo build --locked --manifest-path source/cargo/Cargo.toml --target-dir build/temp/cargo --release --bin desktop-companion

echo "[stage] Building Qt installer, management app, and radial menu..."
cmake -S source/qt -B build/temp/qt-release -G Ninja -DCMAKE_BUILD_TYPE=Release
cmake --build build/temp/qt-release --target dc-installer-preview dc-app-preview dc-radial-preview

install -Dm755 build/temp/qt-release/installer/dc-installer-preview "$staging/desktop-companion-setup"
install -Dm755 build/temp/cargo/release/desktop-companion "$payload/bin/desktop-companion"
install -Dm755 build/temp/qt-release/app/dc-app-preview "$payload/bin/desktop-companion-management"
install -Dm755 build/temp/qt-release/radial/dc-radial-preview "$payload/bin/desktop-companion-radial"

if [[ "$(uname -s)" == Linux ]]; then
    echo "[stage] Building Plasma cursor helper..."
    cmake -S hosts/linux/runtime/plasma -B build/temp/cmake/plasma -G Ninja -DCMAKE_BUILD_TYPE=Release -DCOMPANION_WORKBENCH=OFF
    cmake --build build/temp/cmake/plasma --target companion-cursor
    install -Dm755 build/temp/cmake/plasma/companion-cursor "$payload/bin/companion-cursor"
fi

if [[ -x dependencies/managed/bin/lune/lune ]]; then
    echo "[stage] Staging factory resources..."
    dependencies/managed/bin/lune/lune run source/packaging/linux-resources "build/staging/linux-x64/payload"
fi

echo "[stage] Staged installer at: $staging/desktop-companion-setup"
if [[ $run_after -eq 1 ]]; then
    flock -u 9
    exec 9>&-
    exec "$staging/desktop-companion-setup"
fi
