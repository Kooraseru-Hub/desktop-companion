#!/usr/bin/env bash
# Build/stage development artifacts, then use the same lifecycle controller as an installation.
set -euo pipefail
umask 077
project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
controller="$project_dir/source/platform/linux/plasma/control.sh"
: "${XDG_RUNTIME_DIR:?A private user runtime directory is required}"
runtime_dir="$XDG_RUNTIME_DIR/desktop-companion"
export DESKTOP_COMPANION_EXECUTABLE="$runtime_dir/desktop-companion"
case "${1:-restart}" in
    status|stop) exec "$controller" "$1" ;;
    start)
        if [[ -x "$DESKTOP_COMPANION_EXECUTABLE" ]]; then exec "$controller" start; fi
        ;;
    restart|rebuild) ;;
    *) echo 'Usage: dev.sh start|stop|restart|rebuild|status' >&2; exit 2 ;;
esac
mkdir -p -- "$runtime_dir"
[[ -O "$runtime_dir" && ! -L "$runtime_dir" ]] || exit 1
# Serialize deployments independently of controller start/stop requests.
exec 8>"$runtime_dir/deployment.lock"
flock 8
(cd -- "$project_dir"; cargo --config source/cargo/config.toml build --locked --manifest-path source/cargo/Cargo.toml --bin desktop-companion -j4)
cmake -S "$project_dir/source/platform/linux/plasma" -B "$project_dir/build/temp/cmake/plasma" -DCMAKE_BUILD_TYPE=Debug
cmake --build "$project_dir/build/temp/cmake/plasma" --target companion-cursor -j4
install -m700 -- "$project_dir/build/temp/cmake/plasma/companion-cursor" "$runtime_dir/companion-cursor.next"
install -m700 -- "$project_dir/build/temp/cargo/debug/desktop-companion" "$runtime_dir/desktop-companion.next"
python3 "$project_dir/source/packaging/resources.py" --destination "$runtime_dir/resources"
"$runtime_dir/desktop-companion.next" --initialize-primary "$project_dir/mambo.vrm"
"$controller" stop
mv -f -- "$runtime_dir/desktop-companion.next" "$runtime_dir/desktop-companion"
mv -f -- "$runtime_dir/companion-cursor.next" "$runtime_dir/companion-cursor"
exec 8>&-
exec "$controller" start
