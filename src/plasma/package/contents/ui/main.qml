pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.kirigami as Kirigami
import "../backend" as Backend

PlasmoidItem {
    id: root
    Plasmoid.status: PlasmaCore.Types.ActiveStatus
    toolTipMainText: i18n("Desktop Companion")
    toolTipSubText: controller.running ? i18n("Mambo is running") : i18n("Mambo is stopped")
    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Choose roaming area…")
            icon.name: "edit-select"
            enabled: !controller.selecting
            onTriggered: controller.chooseArea()
        }
    ]
    Backend.FrameController { id: controller }
    compactRepresentation: PlasmaCore.ToolTipArea {
        mainText: root.toolTipMainText
        subText: root.toolTipSubText
        implicitWidth: Kirigami.Units.iconSizes.smallMedium
        implicitHeight: implicitWidth
        Kirigami.Icon { anchors.fill: parent; source: "user-identity" }
        TapHandler { onTapped: root.expanded = !root.expanded }
    }
    fullRepresentation: ColumnLayout {
        implicitWidth: Kirigami.Units.gridUnit * 20
        spacing: Kirigami.Units.largeSpacing
        PlasmaComponents.Switch {
            text: i18n("Mambo")
            checked: controller.running
            enabled: !controller.busy
            onToggled: controller.setRunning(checked)
        }
        PlasmaComponents.Button {
            Layout.fillWidth: true
            text: i18n("Choose roaming area…")
            icon.name: "edit-select"
            enabled: !controller.selecting
            onClicked: { root.expanded = false; controller.chooseArea(); }
        }
        PlasmaComponents.Label {
            Layout.fillWidth: true
            text: controller.area.width > 0 ? i18n("Roaming area (logical pixels)") : i18n("Choose an area to start roaming.")
            wrapMode: Text.WordWrap
        }
        GridLayout {
            columns: 2
            visible: controller.area.width > 0
            PlasmaComponents.Label { text: i18n("Width:") }
            PlasmaComponents.SpinBox {
                from: 160; to: 8192; editable: true
                value: controller.area.width
                onValueModified: controller.setArea(Qt.rect(controller.area.x, controller.area.y, value, controller.area.height))
            }
            PlasmaComponents.Label { text: i18n("Height:") }
            PlasmaComponents.SpinBox {
                from: 180; to: 8192; editable: true
                value: controller.area.height
                onValueModified: controller.setArea(Qt.rect(controller.area.x, controller.area.y, controller.area.width, value))
            }
        }
        PlasmaComponents.Switch {
            text: i18n("Follow mouse while idle")
            checked: controller.mouseTracking
            onToggled: controller.setMouseTracking(checked)
        }
        RowLayout {
            enabled: controller.mouseTracking
            PlasmaComponents.Label { text: i18n("Look transition:") }
            PlasmaComponents.SpinBox {
                from: 2; to: 30; stepSize: 1
                value: Math.round(controller.lookTransition * 10)
                textFromValue: function(value, locale) { return i18n("%1 s", Number(value / 10).toLocaleString(locale, 'f', 1)); }
                onValueModified: controller.setLookTransition(value / 10)
            }
        }
        PlasmaComponents.Switch {
            text: i18n("Foot ground IK")
            checked: controller.footIk
            onToggled: controller.setFootIk(checked)
            PlasmaComponents.ToolTip.text: i18n("Apply ground correction after the walking animation")
            PlasmaComponents.ToolTip.visible: hovered
        }
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: controller.error.length > 0
            type: Kirigami.MessageType.Error
            text: controller.error
        }
    }
}
