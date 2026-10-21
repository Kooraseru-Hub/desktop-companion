#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
cd -- "$repo_root"
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        bash src/tools/windows.sh test
        cargo_bin=$(command -v cargo.exe || command -v cargo)
        if [[ -n "${USERPROFILE:-}" ]]; then
            preferred="$(cygpath -u "$USERPROFILE")/.cargo/bin/cargo.exe"
            [[ ! -x "$preferred" ]] || cargo_bin="$preferred"
        fi
        export CARGO_TARGET_DIR="$(cygpath -am "$repo_root/build/target")"
        export CARGO_BUILD_JOBS=2
        "$cargo_bin" --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml --release --bin desktop-companion
        executable="$repo_root/build/target/release/desktop-companion.exe"
        "$executable" --windows-host-check
        mkdir -p build/distribution/bin
        cp "$executable" build/distribution/bin/desktop-companion.exe
        ;;
    *)
        [[ "$(docker info --format '{{.OSType}}')" == linux ]] || {
            echo 'Application CI requires Docker with Linux containers.' >&2
            exit 1
        }
        docker build --progress=plain --file src/ci/Dockerfile --output type=local,dest=build/distribution src
        ;;
esac
