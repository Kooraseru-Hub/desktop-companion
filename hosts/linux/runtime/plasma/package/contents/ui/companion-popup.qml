pragma ComponentBehavior: Bound

import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.kirigami as Kirigami
import "../backend" as Backend

Item {
    id: popup
    required property PlasmoidItem root
    required property Backend.ManagementController controller

    property list<QtObject> actions: controller.companionActions.concat([startAction, openEditor, addCompanion, quitAction])

    PlasmaCore.Action {
        id: startAction
        text: popup.controller.busy ? i18n("Starting Desktop Companion…") : i18n("Start Desktop Companion")
        visible: !popup.controller.available
        enabled: !popup.controller.busy
        onTriggered: popup.controller.start()
    }
    PlasmaCore.Action {
        id: openEditor
        text: i18n("Open Desktop Companion")
        visible: popup.controller.available
        enabled: !popup.controller.busy
        onTriggered: popup.controller.openEditor("home", "")
    }
    PlasmaCore.Action {
        id: addCompanion
        text: i18n("Add companion…")
        visible: popup.controller.available
        enabled: !popup.controller.busy
        onTriggered: popup.controller.openEditor("setup", "")
    }
    PlasmaCore.Action {
        id: quitAction
        text: i18n("Quit")
        visible: popup.controller.available
        enabled: !popup.controller.busy
        onTriggered: popup.controller.quit()
    }

    Connections {
        target: popup.root
        function onExpandedChanged() {
            if (popup.root.expanded)
                popup.root.expanded = false
        }
    }

    property Component compact: Item {
        implicitWidth: Kirigami.Units.iconSizes.smallMedium
        implicitHeight: Kirigami.Units.iconSizes.smallMedium
        Accessible.name: popup.root.toolTipMainText

        Kirigami.Icon {
            anchors.centerIn: parent
            width: Kirigami.Units.iconSizes.smallMedium
            height: Kirigami.Units.iconSizes.smallMedium
            source: Qt.resolvedUrl("../icons/companion.png")
        }
    }
}
