#!/usr/bin/env bash
set -euo pipefail
case "${1:?Select prepare, build or test}" in
    prepare)
        [[ $(uname -m) == x86_64 ]]
        node dependencies/packages/core/dependencyLoader/index.ts --bridges-only
        destination="$RUNNER_TEMP/lune"
        mkdir -p -- "$destination"
        curl --fail --location --retry 3 \
            https://github.com/lune-org/lune/releases/download/v0.10.5/lune-0.10.5-linux-x86_64.zip \
            -o "$destination/lune.zip"
        printf '%s  %s\n' 1fb5dee6a1afa1d300092805c6e660fe06144d29dd68c45cf6956f040667f791 \
            "$destination/lune.zip" | sha256sum -c -
        unzip -oq "$destination/lune.zip" -d "$destination"
        printf '%s\n' "$destination" >> "$GITHUB_PATH"
        ;;
    build)
        lune run source/packaging/linux-ci
        stage=build/results/builds/local
        cp -- hosts/linux/runtime/plasma/install.sh "$stage/install.sh"
        mkdir -p -- "$(dirname -- "$CI_HOST_ARTIFACT")"
        tar -czf "$CI_HOST_ARTIFACT" -C "$stage" bin share plasma install.sh
        ;;
    test)
        destination=$(mktemp -d)
        trap 'rm -rf -- "$destination"' EXIT
        tar -xzf "build/downloaded-native/$CI_HOST_FILE" -C "$destination"
        for name in bin/desktop-companion bin/companion-cursor plasma/package/contents/backend/libcompanionbackend.so; do
            file -b -- "$destination/$name" | grep -Eq '^ELF 64-bit.*x86-64'
        done
        test -x "$destination/bin/desktop-companion-control"
        test -f "$destination/plasma/package/metadata.json"
        test -f "$destination/plasma/package/contents/ui/main.qml"
        bash -n "$destination/install.sh"
        jq -r '.files | to_entries[] | "\(.value.sha256)  \(.key)"' \
            "$destination/share/desktop-companion/resources/manifest.json" > "$destination/factory.sha256"
        (cd "$destination/share/desktop-companion/resources" && sha256sum -c "$destination/factory.sha256")
        image=$(awk 'NR==2 && $1=="FROM" {print $2}' hosts/linux/Dockerfile)
        docker run --rm -v "$destination:/package:ro" "$image" bash -euc '
            dnf -qy install qt6-qtdeclarative kf6-kconfig libwayland-client mesa-libEGL libxkbcommon jq
            for file in /package/bin/desktop-companion /package/bin/companion-cursor \
                /package/plasma/package/contents/backend/libcompanionbackend.so; do
                dependencies=$(ldd "$file")
                printf "%s\n" "$dependencies"
                if grep -q "not found" <<< "$dependencies"; then exit 1; fi
            done
            cd /tmp
            export DESKTOP_COMPANION_DATA=/tmp/companion-data XDG_RUNTIME_DIR=/tmp/companion-runtime
            mkdir -m 700 -p "$XDG_RUNTIME_DIR"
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
