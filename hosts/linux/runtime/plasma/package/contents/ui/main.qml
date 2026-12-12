pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Dialogs as QtDialogs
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
            text: controller.running ? i18n("Stop companion") : i18n("Start companion")
            icon.name: controller.running ? "media-playback-stop" : "media-playback-start"
            enabled: !controller.busy
            onTriggered: controller.setRunning(!controller.running)
        },
        PlasmaCore.Action {
            text: i18n("Choose roaming area…")
            icon.name: "edit-select"
            enabled: !controller.selecting
            onTriggered: controller.chooseArea()
        }
    ]
    Backend.FrameController { id: controller }
    QtDialogs.FileDialog {
        id: primaryDialog
        title: i18n("Choose primary model")
        nameFilters: [i18n("Models (*.vrm *.glb *.gltf *.fbx *.pmx *.pmd *.me)"), i18n("All files (*)")]
        onAccepted: controller.setPrimaryModel(selectedFile)
    }
    compactRepresentation: PlasmaCore.ToolTipArea {
        mainText: root.toolTipMainText
        subText: root.toolTipSubText
        implicitWidth: Kirigami.Units.iconSizes.smallMedium
        implicitHeight: implicitWidth
        Kirigami.Icon { anchors.fill: parent; source: "user-identity" }
        TapHandler { onTapped: root.expanded = !root.expanded }
    }
    fullRepresentation: ColumnLayout {
        implicitWidth: Kirigami.Units.gridUnit * 24
        implicitHeight: Math.min(settingsColumn.implicitHeight + runToggle.implicitHeight + spacing, Kirigami.Units.gridUnit * 36)
        Layout.preferredWidth: implicitWidth
        Layout.preferredHeight: implicitHeight
        PlasmaComponents.Switch {
            id: runToggle
            text: i18n("Companion")
            checked: controller.running
            enabled: !controller.busy
            onToggled: controller.setRunning(checked)
        }
        PlasmaComponents.ScrollView {
        id: settingsScroll
        Layout.fillWidth: true
        Layout.fillHeight: true
        contentWidth: availableWidth
        contentHeight: settingsColumn.implicitHeight
        ColumnLayout {
            id: settingsColumn
            width: settingsScroll.availableWidth
            spacing: Kirigami.Units.largeSpacing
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
            PlasmaComponents.Label {
                Layout.fillWidth: true
                text: controller.primaryModel.length > 0 ? i18n("Primary model: %1", controller.primaryModel) : i18n("No primary model selected")
                wrapMode: Text.WrapAnywhere
            }
            PlasmaComponents.Button {
                text: i18n("Choose primary model…")
                icon.name: "document-open"
                onClicked: primaryDialog.open()
            }
            PlasmaComponents.Button {
                text: i18n("Restore packaged resources to Workshop")
                icon.name: "edit-undo"
                onClicked: controller.restoreFactory()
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
            RowLayout {
                PlasmaComponents.Label { text: i18n("Avatar size:") }
                PlasmaComponents.SpinBox {
                    from: 25; to: 200; stepSize: 5; editable: true
                    value: Math.round(controller.avatarScale * 100)
                    textFromValue: function(value, locale) { return i18n("%1%", value); }
                    onValueModified: controller.setAvatarScale(value / 100)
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
            RowLayout {
                PlasmaComponents.Label {text: i18n("Roaming speed (px/s):")}
                PlasmaComponents.SpinBox {
                    from: 1; to: 2000; stepSize: 10; editable: true
                    value: controller.roamingSpeed
                    onValueModified: controller.setRoamingSpeed(value)
                }
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: controller.notice.length > 0
                type: Kirigami.MessageType.Information
                text: controller.notice
            }
            Kirigami.Separator { Layout.fillWidth: true }
            Kirigami.Heading { text: i18n("Debugging"); level: 3 }
            PlasmaComponents.CheckBox {
                text: i18n("Foot IK joints and targets")
                checked: controller.debugIk
                onToggled: controller.setDebugIk(checked)
            }
            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: controller.debugIk
                wrapMode: Text.WordWrap
                text: i18n("Blue: authored legs · Green: solved joints · Amber: targets · Red: target error")
            }
            PlasmaComponents.CheckBox {
                text: i18n("Humanoid skeleton (purple)")
                checked: controller.debugSkeleton
                onToggled: controller.setDebugSkeleton(checked)
            }
            PlasmaComponents.CheckBox {
                text: i18n("Gaze target and direction")
                checked: controller.debugGaze
                onToggled: controller.setDebugGaze(checked)
            }
            PlasmaComponents.Label {
                Layout.fillWidth: true
                visible: controller.debugGaze
                wrapMode: Text.WordWrap
                text: i18n("Amber: cursor target · Cyan: head direction")
            }
            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: controller.error.length > 0
                type: Kirigami.MessageType.Error
                text: controller.error
            }
        }
        }
    }
}
