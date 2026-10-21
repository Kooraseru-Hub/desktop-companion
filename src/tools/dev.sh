#!/usr/bin/env bash
set -euo pipefail
umask 077

source_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
project_dir=$(dirname -- "$source_dir")
: "${XDG_RUNTIME_DIR:?A per-user XDG_RUNTIME_DIR is required}"
[[ -d "$XDG_RUNTIME_DIR" && -O "$XDG_RUNTIME_DIR" ]] || { echo 'Runtime directory must exist and belong to the current user' >&2; exit 1; }
runtime_dir="$XDG_RUNTIME_DIR/desktop-companion"
mkdir -p -- "$runtime_dir"
[[ -O "$runtime_dir" && ! -L "$runtime_dir" ]] || { echo 'Invalid companion runtime directory' >&2; exit 1; }
exec 9>"$runtime_dir/control.lock"
flock 9
binary="$runtime_dir/desktop-companion"
pid_file="$runtime_dir/process.pid"
log_file="$runtime_dir/process.log"

running() {
    [[ -f "$pid_file" ]] || return 1
    read -r process_pid < "$pid_file"
    [[ "$process_pid" =~ ^[0-9]+$ ]] || return 1
    local executable
    executable=$(readlink -- "/proc/$process_pid/exe") || return 1
    [[ "$executable" == "$binary" || "$executable" == "$binary (deleted)" ]]
}

stop() {
    if running; then
        kill -TERM "$process_pid"
        local deadline=$((SECONDS + 10))
        while running; do
            (( SECONDS < deadline )) || { echo 'Process has not stopped yet; startup rendering can defer shutdown. Try again shortly.' >&2; return 1; }
            sleep 0.1
        done
        echo 'Stopped desktop companion'
    fi
    rm -f -- "$pid_file"
}

case "${1:-restart}" in
    status)
        if running; then
            echo "Running: PID $process_pid"
            echo "Runtime: $runtime_dir"
        else
            echo 'Desktop companion is stopped'
        fi
        ;;
    stop) stop ;;
    start|restart|rebuild)
        # Build before touching the running instance; failed builds leave it visible.
        if [[ "${1:-restart}" == start ]] && running; then
            echo "Running: PID $process_pid"
            exit 0
        fi
        if [[ "${1:-restart}" != start ]]; then
            (cd -- "$project_dir" && CARGO_TARGET_DIR="$project_dir/build/target" cargo --config src/cargo/config.toml build --locked --manifest-path src/cargo/Cargo.toml --bin desktop-companion -j 4)
        fi
        cmake -S "$source_dir/plasma" -B "$project_dir/build/plasma" -DCMAKE_BUILD_TYPE=Debug
        cmake --build "$project_dir/build/plasma" --target companion-cursor -j 4
        install -m 700 -- "$project_dir/build/plasma/companion-cursor" "$runtime_dir/companion-cursor"
        install -m 700 -- "$project_dir/build/target/debug/desktop-companion" "$runtime_dir/desktop-companion.next"
        stop
        mv -f -- "$runtime_dir/desktop-companion.next" "$binary"
        : > "$log_file"
        (
            cd -- "$runtime_dir"
            exec setsid "$binary" --model "$project_dir/mambo.vrm" </dev/null >"$log_file" 2>&1 9>&-
        ) &
        process_pid=$!
        echo "$process_pid" > "$pid_file"
        deadline=$((SECONDS + 100))
        until rg -q 'Desktop ready' "$log_file"; do
            if ! kill -0 "$process_pid" 2>/dev/null; then cat -- "$log_file" >&2; exit 1; fi
            if (( SECONDS >= deadline )); then echo "Startup is still pending; inspect $log_file" >&2; exit 1; fi
            sleep 0.1
        done
        running || { echo 'Runtime process identity check failed' >&2; exit 1; }
        echo "Running: PID $process_pid"
        echo "Runtime: $runtime_dir"
        echo "Log: $log_file"
        ;;
    *) echo "Usage: $0 [start|restart|rebuild|stop|status]" >&2; exit 2 ;;
esac
