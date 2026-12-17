import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import DesktopCompanion

ScrollView {
    id: root
    contentWidth: availableWidth

    ColumnLayout {
        width: root.availableWidth
        spacing: Theme.spaceMd

        Item { height: Theme.spaceXs }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "GENERAL"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: genCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: genCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        Layout.fillWidth: true
                        text: "Interface language"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }
                    ComboBox {
                        implicitWidth: 180
                        model: ["System default", "English"]
                        currentIndex: bridge.language === "en" ? 1 : 0
                        onActivated: function(idx) {
                            bridge.setLanguage(idx === 1 ? "en" : "system")
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        Layout.fillWidth: true
                        text: "Drag hit area"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }
                    ComboBox {
                        implicitWidth: 180
                        model: ["Character silhouette", "Bounding box"]
                        currentIndex: bridge.dragHitArea === "bounds" ? 1 : 0
                        onActivated: function(idx) {
                            bridge.setDragHitArea(idx === 1 ? "bounds" : "silhouette")
                        }
                    }
                }
            }
        }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "PAUSE RENDERING FOR APPS"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: pauseCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: pauseCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceSm

                RowLayout {
                    Layout.fillWidth: true
                    TextField {
                        id: procField
                        Layout.fillWidth: true
                        placeholderText: "Process name (e.g. flameshot)"
                    }
                    DcButton {
                        text: "Add"
                        enabled: procField.text.trim().length > 0
                        onClicked: {
                            bridge.addPauseProcess(procField.text)
                            procField.text = ""
                        }
                    }
                }

                Repeater {
                    model: bridge.pauseProcesses
                    delegate: RowLayout {
                        required property string modelData
                        Layout.fillWidth: true
                        Text {
                            Layout.fillWidth: true
                            text: modelData
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSm
                            color: Theme.textPrimary
                        }
                        DcButton {
                            variant: "ghost"
                            text: "Remove"
                            onClicked: bridge.removePauseProcess(modelData)
                        }
                    }
                }
            }
        }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "RUNTIME"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: 48

            RowLayout {
                anchors.fill: parent
                anchors.margins: Theme.spaceMd
                spacing: Theme.spaceSm

                Rectangle {
                    width: 8
                    height: 8
                    radius: 4
                    color: bridge.runtimeAvailable ? Theme.success : Theme.accent
                }

                Text {
                    Layout.fillWidth: true
                    text: bridge.runtimeStatusText
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSm
                    color: Theme.textPrimary
                }

                DcButton {
                    variant: "ghost"
                    text: "Refresh"
                    onClicked: bridge.refresh()
                }
            }
        }

        Item { height: Theme.spaceLg }
    }
}
