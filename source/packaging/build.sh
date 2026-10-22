#!/usr/bin/env bash
set -euo pipefail
repo_root=$(cd -- "$(dirname -- "$0")/../.." && pwd -P)
cd -- "$repo_root"
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*)
        # Git Bash prepends /usr/bin to PATH, where MSYS ships its own link.exe.
        # MSVC rustc must never call that linker; select the exact Visual Studio
        # linker for the already-configured host/target architecture.
        [[ -n "${VCToolsInstallDir:-}" && -n "${VSCMD_ARG_HOST_ARCH:-}" && -n "${VSCMD_ARG_TGT_ARCH:-}" ]] || {
            echo 'Initialize the Visual Studio MSVC developer environment first.' >&2
            exit 1
        }

        vc_tools=$(cygpath -am "$VCToolsInstallDir")
        host_arch=${VSCMD_ARG_HOST_ARCH^^}
        target_arch=${VSCMD_ARG_TGT_ARCH,,}
        msvc_linker="$vc_tools/bin/Host$host_arch/$target_arch/link.exe"
        [[ -f "$(cygpath -u "$msvc_linker")" ]] || {
            echo "MSVC linker not found: $msvc_linker" >&2
            exit 1
        }

        case "$target_arch" in
            x64) export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$msvc_linker" ;;
            arm64) export CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER="$msvc_linker" ;;
            *) echo "Unsupported MSVC target architecture: $target_arch" >&2; exit 1 ;;
        esac

        # The branch smoke test checks the exact toolchain path without
        # compiling or publishing an application.
        if [[ "${1:-}" == "--toolchain-check" ]]; then
            echo "MSVC linker: $msvc_linker"
            exit 0
        fi

        bash source/development/windows.sh test
        cargo_bin=$(command -v cargo.exe || command -v cargo)
        if [[ -n "${USERPROFILE:-}" ]]; then
            preferred="$(cygpath -u "$USERPROFILE")/.cargo/bin/cargo.exe"
            [[ ! -x "$preferred" ]] || cargo_bin="$preferred"
        fi
        export CARGO_TARGET_DIR="$(cygpath -am "$repo_root/build/temp/cargo")"
        export CARGO_BUILD_JOBS=2
        "$cargo_bin" --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --release --bin desktop-companion
        executable="$repo_root/build/temp/cargo/release/desktop-companion.exe"
        "$executable" --windows-host-check
        mkdir -p build/results/builds/local/bin
        cp "$executable" build/results/builds/local/bin/desktop-companion.exe
        python source/packaging/test_resources.py
        python source/packaging/resources.py --destination build/results/builds/local/share/desktop-companion/resources
        ;;
    *)
        [[ "$(docker info --format '{{.OSType}}')" == linux ]] || {
            echo 'Application CI requires Docker with Linux containers.' >&2
            exit 1
        }
        # BuildKit honors the Dockerfile-specific ignore file under config/.
        # Refuse legacy fallback, which could send personal assets as context.
        docker buildx version >/dev/null 2>&1 || {
            echo 'Application packaging requires the Docker Buildx plugin.' >&2
            exit 1
        }
        docker buildx build --progress=plain --file config/docker/companion.Dockerfile --output type=local,dest=build/results/builds/local .
        ;;
esac
