#!/usr/bin/env bash
set -euo pipefail
case "${1:?Select prepare, build or test}" in
    prepare)
        [[ $(uname -m) == x86_64 ]]
        node dependencies/packages/core/dependencyLoader/index.ts --only luau.lune --exec luau.lune --version
        printf '%s\n' "$PWD/dependencies/managed/bin/lune" >> "$GITHUB_PATH"
        ;;
    build)
        stage=build/results/builds/linux
        rm -rf -- "$stage"
        lune run hosts/linux/targets/ci
        cp -- hosts/linux/desktops/plasma/install.sh "$stage/install.sh"
        mkdir -p -- "$(dirname -- "$CI_HOST_ARTIFACT")"
        tar -czf "$CI_HOST_ARTIFACT" -C "$stage" bin share plasma install.sh desktop-companion-setup
        ;;
    test)
        destination=$(mktemp -d)
        trap 'rm -rf -- "$destination"' EXIT
        tar -xzf "build/downloaded-native/$CI_HOST_FILE" -C "$destination"
        for name in desktop-companion-setup bin/desktop-companion bin/desktop-companion-management bin/desktop-companion-radial bin/qt-material-worker bin/kwin-glass.so bin/companion-cursor plasma/package/contents/backend/libcompanionbackend.so; do
            file -b -- "$destination/$name" | grep -Eq '^ELF 64-bit.*x86-64'
        done
        test -x "$destination/bin/desktop-companion-control"
        test -f "$destination/plasma/package/metadata.json"
        test -f "$destination/plasma/package/contents/ui/main.qml"
        test -f "$destination/plasma/package/contents/icons/companion.png"
        test -x "$destination/bin/desktop-companion-glass"
        test -s "$destination/bin/kwin-glass.version"
        test -s "$destination/share/desktop-companion/help/index.md"
        bash -n "$destination/install.sh" "$destination/bin/desktop-companion-glass"
        jq -r '.files | to_entries[] | "\(.value.sha256)  \(.key)"' \
            "$destination/share/desktop-companion/resources/manifest.json" > "$destination/factory.sha256"
        (cd "$destination/share/desktop-companion/resources" && sha256sum -c "$destination/factory.sha256")
        image=$(awk '$1=="FROM" {print $2; exit}' hosts/linux/targets/Dockerfile)
        docker run --rm -v "$destination:/package:ro" "$image" bash -euc '
            dnf -qy install qt6-qtdeclarative qt6-qtsvg libwayland-client mesa-libEGL libxkbcommon jq kwin layer-shell-qt kf6-kcolorscheme kf6-kwindowsystem yaml-cpp
            for file in /package/desktop-companion-setup /package/bin/desktop-companion /package/bin/desktop-companion-management /package/bin/desktop-companion-radial /package/bin/qt-material-worker /package/bin/kwin-glass.so /package/bin/companion-cursor \
                /package/plasma/package/contents/backend/libcompanionbackend.so; do
                dependencies=$(ldd "$file")
                printf "%s\n" "$dependencies"
                if grep -q "not found" <<< "$dependencies"; then exit 1; fi
            done
            cd /tmp
            export DESKTOP_COMPANION_DATA=/tmp/companion-data XDG_RUNTIME_DIR=/tmp/companion-runtime
            mkdir -m 700 -p "$XDG_RUNTIME_DIR"
            QT_QPA_PLATFORM=offscreen timeout 10 /package/bin/desktop-companion-management --version
            /package/bin/desktop-companion --library-state > /tmp/state.json
            cat /tmp/state.json
            resources=/package/share/desktop-companion/resources
            model=$(jq -er ".defaults.model" "$resources/manifest.json")
            factory=$(jq -er ".selection | select(.failure == null and .factory_default.path == .desired.path) | .factory_default.path" /tmp/state.json)
            test "$(realpath -e -- "$factory")" = "$(realpath -e -- "$resources/$model")"
            /package/bin/desktop-companion --preference-set mouse_tracking false
            /package/bin/desktop-companion --preference-get mouse_tracking | jq -e ".value == false"
        ' > "$destination/verification.log" 2>&1 || {
            cat "$destination/verification.log"
            exit 1
        }
        cat "$destination/verification.log"
        ;;
    *) exit 2 ;;
esac
