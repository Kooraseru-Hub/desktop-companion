pragma ComponentBehavior: Bound

import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import "../backend" as Backend

PlasmoidItem {
    id: root
    property Item popup

    Plasmoid.status: popup ? PlasmaCore.Types.ActiveStatus : PlasmaCore.Types.PassiveStatus
    Plasmoid.icon: Qt.resolvedUrl("../icons/companion.png")
    toolTipMainText: i18n("Desktop Companion")
    Plasmoid.contextualActions: popup?.actions ?? []
    Plasmoid.preferredRepresentation: compactRepresentation
    compactRepresentation: Loader {
        sourceComponent: root.popup?.compact ?? null
    }

    Loader {
        id: backend
        visible: false
        sourceComponent: Backend.ManagementController {}
        onLoaded: {
            if (typeof item.createPopup === "function")
                root.popup = item.createPopup(Qt.resolvedUrl("popup-entry"), root)
            if (!root.popup)
                Qt.callLater(() => backend.active = false)
        }
    }
}
