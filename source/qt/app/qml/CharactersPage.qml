import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import DesktopCompanion

ScrollView {
    id: root
    contentWidth: availableWidth

    property bool showAddForm: false
    property string newModelPath: ""

    FileDialog {
        id: modelDialog
        title: "Select VRM Character Model"
        nameFilters: ["VRM models (*.vrm)", "All files (*)"]
        onAccepted: {
            root.newModelPath = selectedFile.toString().replace(/^file:\/\//, "")
            if (nameField.text.trim().length === 0) {
                var parts = root.newModelPath.split("/")
                var file = parts[parts.length - 1] || ""
                nameField.text = file.replace(/\.vrm$/i, "")
            }
        }
    }

    ColumnLayout {
        width: root.availableWidth
        spacing: Theme.spaceMd

        Item { height: Theme.spaceXs }

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg

            DcSectionLabel {
                Layout.fillWidth: true
                text: "COMPANIONS (" + bridge.enabledCount + "/" + bridge.totalCount + ")"
            }

            DcButton {
                variant: "primary"
                text: root.showAddForm ? "Cancel" : "+ Add Character"
                onClicked: root.showAddForm = !root.showAddForm
            }
        }

        // Setup New Character Form
        DcCard {
            visible: root.showAddForm
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: addCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: addCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceSm

                Text {
                    text: "Setup New Character"
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontMd
                    font.weight: Font.DemiBold
                    color: Theme.textPrimary
                }

                TextField {
                    id: nameField
                    Layout.fillWidth: true
                    placeholderText: "Character name"
                }

                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        Layout.fillWidth: true
                        text: root.newModelPath.length > 0 ? root.newModelPath : "No model selected (uses demo VRM)"
                        elide: Text.ElideMiddle
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontXs
                        color: Theme.textMuted
                    }
                    DcButton {
                        text: "Browse VRM…"
                        onClicked: modelDialog.open()
                    }
                }

                DcButton {
                    Layout.fillWidth: true
                    variant: "primary"
                    text: "Create Companion"
                    enabled: nameField.text.trim().length > 0
                    onClicked: {
                        bridge.addCharacter(nameField.text, root.newModelPath)
                        nameField.text = ""
                        root.newModelPath = ""
                        root.showAddForm = false
                    }
                }
            }
        }

        // Character Roster
        Repeater {
            model: bridge.companions

            delegate: DcCard {
                required property var modelData

                Layout.fillWidth: true
                Layout.leftMargin: Theme.spaceLg
                Layout.rightMargin: Theme.spaceLg
                implicitHeight: charRow.implicitHeight + Theme.spaceMd * 2

                RowLayout {
                    id: charRow
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    spacing: Theme.spaceMd

                    Rectangle {
                        width: 10
                        height: 10
                        radius: 5
                        color: modelData.enabled ? Theme.success : Theme.textMuted
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Text {
                            text: modelData.name
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontMd
                            font.weight: Font.Medium
                            color: Theme.textPrimary
                        }

                        Text {
                            text: (modelData.enabled ? "On desktop" : "Disabled") + " · " + modelData.model
                            elide: Text.ElideRight
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }

                    DcButton {
                        variant: "ghost"
                        text: "Reset"
                        onClicked: bridge.resetCharacterPosition(modelData.id)
                    }

                    DcButton {
                        variant: "danger"
                        text: "Remove"
                        onClicked: bridge.removeCharacter(modelData.id)
                    }

                    DcSwitch {
                        checked: modelData.enabled === true
                        onToggled: function(val) { bridge.setCharacterEnabled(modelData.id, val) }
                    }
                }
            }
        }

        Item { height: Theme.spaceLg }
    }
}
