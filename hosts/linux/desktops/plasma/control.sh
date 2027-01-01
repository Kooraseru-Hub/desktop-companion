#!/usr/bin/env bash
# Installed Linux lifecycle controller. Never compiles code or requires a checkout.
set -euo pipefail
umask 077
: "${XDG_RUNTIME_DIR:?A private user runtime directory is required}"
[[ -d "$XDG_RUNTIME_DIR" && -O "$XDG_RUNTIME_DIR" ]] || exit 1
runtime_dir="$XDG_RUNTIME_DIR/desktop-companion"
mkdir -p -- "$runtime_dir"
[[ -O "$runtime_dir" && ! -L "$runtime_dir" ]] || exit 1
exec 9>"$runtime_dir/control.lock"
flock 9
binary=${DESKTOP_COMPANION_EXECUTABLE:-}
if [[ -z "$binary" ]]; then
    sibling="$(dirname -- "$(realpath -- "${BASH_SOURCE[0]}")")/desktop-companion"
    if [[ -x "$sibling" ]]; then binary=$sibling; else binary=$(command -v desktop-companion || true); fi
fi
if [[ -z "$binary" && -x "$runtime_dir/desktop-companion" ]]; then binary="$runtime_dir/desktop-companion"; fi
if [[ -n "$binary" ]]; then binary=$(realpath -- "$binary"); fi
pid_file="$runtime_dir/process.pid"
log_file="$runtime_dir/process.log"
running() {
    [[ -f "$pid_file" ]] || return 1
    read -r process_pid < "$pid_file"
    [[ "$process_pid" =~ ^[0-9]+$ ]] || return 1
    local executable
    executable=$(readlink -- "/proc/$process_pid/exe") || return 1
    [[ "$executable" == "$binary" || "$executable" == "$binary (deleted)" || "$executable" == "$runtime_dir/desktop-companion" || "$executable" == "$runtime_dir/desktop-companion (deleted)" ]]
}
stop() {
    if running; then
        kill -TERM "$process_pid"
        local deadline=$((SECONDS + 10))
        while running; do
            (( SECONDS < deadline )) || { echo 'Shutdown is still pending; try again shortly.' >&2; return 1; }
            sleep 0.1
        done
        echo 'Stopped desktop companion'
    fi
    rm -f -- "$pid_file"
}
case "${1:-status}" in
    status) if running; then echo "Running: PID $process_pid"; else echo 'Desktop companion is stopped'; fi ;;
    stop) stop ;;
    restart) stop; exec 9>&-; exec "$0" start ;;
    start)
        if running; then echo "Running: PID $process_pid"; exit 0; fi
        [[ -n "$binary" && -x "$binary" ]] || { echo 'Desktop Companion executable is unavailable; repair the installation.' >&2; exit 1; }
        : > "$log_file"
        (cd -- "$runtime_dir"; exec setsid "$binary" </dev/null >"$log_file" 2>&1 9>&-) &
        process_pid=$!
        echo "$process_pid" > "$pid_file"
        deadline=$((SECONDS + 100))
        until grep -q 'Desktop ready' "$log_file"; do
            if ! kill -0 "$process_pid" 2>/dev/null; then cat -- "$log_file" >&2; exit 1; fi
            if (( SECONDS >= deadline )); then echo "Startup pending; inspect $log_file" >&2; exit 1; fi
            sleep 0.1
        done
        running || exit 1
        echo "Running: PID $process_pid"
        echo "Runtime: $runtime_dir"
        echo "Log: $log_file"
        ;;
    *) echo 'Usage: desktop-companion-control start|stop|restart|status' >&2; exit 2 ;;
esac
