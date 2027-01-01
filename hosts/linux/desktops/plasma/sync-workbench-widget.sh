#!/usr/bin/env bash
set -euo pipefail

package=$1
applet=org.kooraseru.desktopcompanion
installed="${XDG_DATA_HOME:-$HOME/.local/share}/plasma/plasmoids/$applet"
state="${XDG_STATE_HOME:-$HOME/.local/state}/desktop-companion/plasma-workbench"
plugin=contents/backend/libcompanionbackend.so
helper_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)

if [[ ${XDG_CURRENT_DESKTOP:-} != *KDE* ]]; then exit 0; fi
if [[ ! -f "$package/metadata.json" || ! -f "$package/$plugin" ]]; then
    echo 'Plasma widget build is missing. Run Desktop: Build to create it.' >&2
    exit 1
fi

mkdir -p -- "$state"
exec 9>"$state/lock"
flock 9

session_bus() {
    busctl --user --no-pager call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus "$@"
}

shell_owner=$(session_bus GetNameOwner s org.kde.plasmashell 2>/dev/null) || exit 0
shell_session="$(session_bus GetId) $shell_owner"
if [[ -f "$state/restart" && $(<"$state/restart") != "$shell_session" ]]; then
    rm -- "$state/restart"
fi

applet_owner() {
    session_bus GetNameOwner s io.kooraseru.DesktopCompanion.Plasma 2>/dev/null
}

evaluate() {
    busctl --user --no-pager --timeout=5s call org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell evaluateScript s "$1"
}

tray_script=$(cat "$helper_dir/workbench-tray.js")

# KPackage may remove the tray entry before announcing its replacement.
restore_trays() {
    local snapshot=$1 restore= match
    while [[ $snapshot =~ companion-tray-([0-9]+)-([01]{3}) ]]; do
        match=${BASH_REMATCH[0]}
        restore+=$'\n'"restoreCompanionTray(${BASH_REMATCH[1]}, '${BASH_REMATCH[2]}');"
        snapshot=${snapshot#*"$match"}
    done
    if [[ -n "$restore" ]]; then
        evaluate "$tray_script$restore" >/dev/null
    fi
}

old_owner=$(applet_owner || :)
needs_restart=false

if ! diff -qr -- "$package" "$installed" >/dev/null 2>&1; then
    action=--install
    native_update=false
    tray_snapshot=
    backup=$(mktemp -d "$state/backup.XXXXXX")
    trap 'rm -rf -- "$backup"' EXIT
    if kpackagetool6 --type Plasma/Applet --show "$applet" >/dev/null 2>&1; then
        action=--upgrade
        tray_snapshot=$(evaluate "$tray_script"$'\n'"readCompanionTrays();")
        if [[ -d "$installed" ]]; then
            cp -a -- "$installed" "$backup/package"
            if ! cmp -s -- "$package/$plugin" "$installed/$plugin"; then native_update=true; fi
        fi
    fi
    if ! kpackagetool6 --type Plasma/Applet "$action" "$package"; then
        if [[ -d "$backup/package" ]] && ! diff -qr -- "$backup/package" "$installed" >/dev/null 2>&1; then
            rm -rf -- "$installed"
            cp -a -- "$backup/package" "$installed"
            busctl --user emit /KPackage/Plasma/Applet org.kde.plasma.kpackage packageInstalled s "$applet" || :
        fi
        restore_trays "$tray_snapshot" || :
        echo 'Could not install the workspace Plasma widget.' >&2
        exit 1
    fi
    restore_trays "$tray_snapshot"

    if $native_update; then
        printf '%s\n' "$shell_session" >"$state/restart"
    elif [[ -n "$old_owner" && ! -f "$state/restart" ]]; then
        # Plasma reloads enabled widgets in response to KPackage's packageUpdated signal.
        for attempt in {1..20}; do
            current_owner=$(applet_owner || :)
            if [[ -n "$current_owner" && "$current_owner" != "$old_owner" ]]; then break; fi
            sleep .1
        done
        if [[ -z "$current_owner" || "$current_owner" == "$old_owner" ]]; then
            needs_restart=true
        fi
    fi
fi

if [[ ! -f "$state/enabled" ]]; then
    if [[ -z "$old_owner" ]]; then
        # A recently started Plasma shell can retain the package list it read at startup.
        # Re-announce the package after its metadata becomes visible to that shell.
        for attempt in {1..24}; do
            result=$(evaluate "print(knownWidgetTypes.includes('$applet'));") || exit 1
            if [[ "$result" == 's "true"' ]]; then break; fi
            if [[ "$attempt" == 1 ]]; then
                echo 'Waiting for Plasma to discover the new Desktop Companion widget.'
            fi
            sleep 1
        done
        if [[ "$result" != 's "true"' ]]; then
            echo 'Plasma has not discovered the Desktop Companion widget yet.' >&2
            exit 1
        fi
        busctl --user emit /KPackage/Plasma/Applet org.kde.plasma.kpackage packageInstalled s "$applet"
        result=$(evaluate "$tray_script"$'\n'"enableCompanionTray();")
        if [[ "$result" != *companion-enabled* ]]; then
            echo 'Desktop Companion could not find an existing Plasma System Tray. The app can use its own tray icon.' >&2
            exit 1
        fi
    fi
    for attempt in {1..30}; do
        if applet_owner >/dev/null; then
            touch "$state/enabled"
            break
        fi
        sleep .1
    done
    if [[ ! -f "$state/enabled" ]]; then
        echo 'Plasma did not load the Desktop Companion widget. The app can use its own tray icon.' >&2
    fi
fi

restart_plasma() {
    if command -v systemctl >/dev/null 2>&1 && systemctl --user restart plasma-plasmashell.service; then
        rm -f -- "$state/restart"
        for attempt in {1..50}; do
            if session_bus GetNameOwner s org.kde.plasmashell >/dev/null 2>&1; then
                break
            fi
            sleep .1
        done
        for attempt in {1..30}; do
            if applet_owner >/dev/null; then
                break
            fi
            sleep .1
        done
        return 0
    fi
    return 1
}

if [[ -f "$state/restart" ]] || $needs_restart; then
    echo 'Desktop Companion widget updated; restarting Plasma (plasma-plasmashell.service)...'
    if ! restart_plasma; then
        echo 'Could not restart plasma-plasmashell.service. Restart Plasma manually to load the updated widget.' >&2
    fi
fi
