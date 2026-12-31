#!/usr/bin/env bash
set -euo pipefail
umask 077

bin=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
state="${XDG_STATE_HOME:-$HOME/.local/state}/desktop-companion/kwin-glass"
config="${XDG_CONFIG_HOME:-$HOME/.config}/kwinrc"
profile="$bin/kwin-glass.conf"
module="$bin/kwin-glass.so"
elevate=sudo
if [[ ${1:-} == --graphical ]]; then elevate=pkexec; shift; fi
command=${1:-}
[[ $# == 1 && $command =~ ^(enable|activate|disable)$ ]] || exit 2

fail() { printf '%s\n' "$*" >&2; exit 1; }
effects() { timeout 5 qdbus6 org.kde.KWin /Effects "org.kde.kwin.Effects.$1" "${@:2}"; }
reconfigure() { timeout 5 qdbus6 org.kde.KWin /KWin org.kde.KWin.reconfigure; }
loaded() { [[ $(effects isEffectLoaded "$1") == true ]]; }
digest() { sha256sum -- "$1" | cut -d' ' -f1; }

[[ ${XDG_SESSION_TYPE:-} == wayland ]] || fail 'Liquid Glass requires a KDE Wayland session.'
mkdir -p -- "$state"
exec 9>"$state.lock"
flock 9
plugin_dir=$(qtpaths6 --query QT_INSTALL_PLUGINS)
[[ $plugin_dir == /* ]] || fail 'Cannot locate the Qt plugin directory.'
destination="$plugin_dir/kwin/effects/plugins/glass.so"

confirm_owned() {
    [[ -f $state/owned && -f $state/module.sha256 ]] || fail 'Glass is not managed by this installation.'
    if [[ -e $destination ]] && [[ $(digest "$destination") != "$(cat "$state/module.sha256")" ]]; then
        fail 'The installed Glass module has changed. Existing compositor settings were preserved.'
    fi
}

restore() {
    confirm_owned
    if loaded glass; then effects unloadEffect glass || return 1; fi
    [[ $(effects isEffectLoaded glass) == false ]] || return 1
    if [[ -e $destination ]]; then "$elevate" /usr/bin/rm -- "$destination" || return 1; fi
    # Remove only the keys reserved by this transaction. Keep intervening unrelated changes.
    while IFS='=' read -r key value; do
        kwriteconfig6 --file "$config" --group Effect-blurplus --key "$key" --delete || return 1
    done < <(tail -n +2 "$state/profile")
    for key in blurEnabled glassEnabled; do
        value=$(cat "$state/$key")
        if [[ $value == absent ]]; then
            kwriteconfig6 --file "$config" --group Plugins --key "$key" --delete || return 1
        else
            kwriteconfig6 --file "$config" --group Plugins --key "$key" "$value" || return 1
        fi
    done
    reconfigure || return 1
    if ! loaded blur; then effects loadEffect blur || return 1; fi
    loaded blur || return 1
    rm -- "$state/owned"
}

if [[ $command == disable ]]; then
    restore
    exit
fi

[[ -r $module && -r $profile && -r $bin/kwin-glass.version && -x $bin/qt-material-worker ]] ||
    fail 'This package has no compatible Liquid Glass components.'
read -r _ version _ < <(kwin_wayland --version)
[[ $version == "$(cat "$bin/kwin-glass.version")" ]] || fail 'Glass and the running KWin version differ.'
timeout 5 "$bin/qt-material-worker" --check || fail 'The optical worker could not initialize a hardware graphics device.'

if [[ $command == activate ]]; then
    confirm_owned
    [[ -f $destination ]] || fail 'The managed Glass module is missing.'
    blur_was_loaded=false
    if loaded blur; then
        blur_was_loaded=true
        effects unloadEffect blur
    fi
    if ! loaded glass && ! effects loadEffect glass; then
        if $blur_was_loaded; then effects loadEffect blur; fi
        fail 'KWin could not activate Glass.'
    fi
    loaded glass && ! loaded blur
    exit
fi

[[ ! -e $state/owned && ! -e $destination ]] || fail 'An existing Glass installation was preserved.'
loaded blur && ! loaded glass || fail 'Setup requires stock Blur and an inactive Glass effect.'
if [[ -f $config ]] && grep -q '^\[Effect-blurplus\]' "$config"; then
    fail 'An existing Glass profile was preserved.'
fi
for key in blurEnabled glassEnabled; do
    kreadconfig6 --file "$config" --group Plugins --key "$key" --default absent > "$state/$key"
done
cp -- "$profile" "$state/profile"
digest "$module" > "$state/module.sha256"
touch "$state/owned"
rollback() {
    local status=$?
    if (( status != 0 )); then restore || printf '%s\n' 'Glass rollback needs attention. Retry disable.' >&2; fi
}
trap rollback EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
"$elevate" /usr/bin/install -D -m 0644 -- "$module" "$destination"
while IFS='=' read -r key value; do
    kwriteconfig6 --file "$config" --group Effect-blurplus --key "$key" "$value"
done < <(tail -n +2 "$profile")
kwriteconfig6 --file "$config" --group Plugins --key blurEnabled false
kwriteconfig6 --file "$config" --group Plugins --key glassEnabled true
reconfigure
if loaded blur; then effects unloadEffect blur; fi
if ! loaded glass; then effects loadEffect glass; fi
loaded glass && ! loaded blur
