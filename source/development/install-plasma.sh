#!/usr/bin/env bash
set -euo pipefail
umask 077
source_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
project_dir=$(dirname -- "$source_dir")
: "${XDG_RUNTIME_DIR:?A user runtime directory is required}"
cmake -S "$source_dir/platform/linux/plasma" -B "$project_dir/build/temp/cmake/plasma" -DCMAKE_BUILD_TYPE=Debug
cmake --build "$project_dir/build/temp/cmake/plasma" -j 4
package="$project_dir/build/temp/cmake/plasma/package"
if kpackagetool6 --type Plasma/Applet --show org.kooraseru.desktopcompanion >/dev/null 2>&1; then
    kpackagetool6 --type Plasma/Applet --upgrade "$package"
else
    kpackagetool6 --type Plasma/Applet --install "$package"
fi
kwriteconfig6 --file desktop-companionrc --group Development --key Helper "$source_dir/development/dev.sh"
qdbus6 org.kde.plasmashell /PlasmaShell org.kde.PlasmaShell.evaluateScript '
var ps=panels();
for(var i=0;i<ps.length;i++) {
    var ws=ps[i].widgets();
    for(var j=0;j<ws.length;j++) {
        if(ws[j].type!=="org.kde.plasma.systemtray") continue;
        ws[j].currentConfigGroup=["General"];
        var items=String(ws[j].readConfig("extraItems", "")).split(",");
        if(items.indexOf("org.kooraseru.desktopcompanion")<0) {
            items.push("org.kooraseru.desktopcompanion");
            ws[j].writeConfig("extraItems",items.join(","));
        }
    }
}'
echo 'Installed Desktop Companion in the system tray. Reload plasmashell after native plugin updates.'
