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
            text: "WANDER AREA"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: wanderCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: wanderCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true

                    Text {
                        Layout.fillWidth: true
                        text: "Travel boundary"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }

                    ComboBox {
                        implicitWidth: 170
                        model: [
                            { value: "inArea", label: "Selected area" },
                            { value: "fullScreen", label: "Full screen" },
                            { value: "offScreen", label: "Unbounded" }
                        ]
                        textRole: "label"
                        valueRole: "value"
                        currentIndex: {
                            var mode = bridge.environment.wanderMode
                            if (mode === "fullScreen") return 1
                            if (mode === "offScreen") return 2
                            return 0
                        }
                        onActivated: function(index) {
                            var values = ["inArea", "fullScreen", "offScreen"]
                            bridge.updateEnvironment({ wanderMode: values[index] })
                        }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        Text {
                            text: "Active region"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSm
                            color: Theme.textPrimary
                        }

                        Text {
                            readonly property var area: bridge.environment.wanderArea || ({ x: 0, y: 0, width: 1920, height: 1080 })
                            text: area.width + " × " + area.height + " at (" + area.x + ", " + area.y + ")"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }

                    DcButton {
                        text: "Select Area…"
                        onClicked: bridge.updateEnvironment({
                            wanderArea: { x: 160, y: 100, width: 1600, height: 880 }
                        })
                    }
                }
            }
        }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "COLLISION SURFACES"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: collisionCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: collisionCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Text {
                            text: "Enable surface collisions"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontMd
                            color: Theme.textPrimary
                        }
                        Text {
                            text: "Allow characters to stand and walk on desktop surfaces"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }
                    DcSwitch {
                        checked: bridge.environment.collisionSurfaces === true
                        onToggled: function(val) { bridge.updateEnvironment({ collisionSurfaces: val }) }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    opacity: bridge.environment.collisionSurfaces ? 1.0 : 0.45
                    Text {
                        Layout.fillWidth: true
                        text: "Window titlebars & edges"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }
                    DcSwitch {
                        enabled: bridge.environment.collisionSurfaces === true
                        checked: bridge.environment.collideWindows === true
                        onToggled: function(val) { bridge.updateEnvironment({ collideWindows: val }) }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    opacity: bridge.environment.collisionSurfaces ? 1.0 : 0.45
                    Text {
                        Layout.fillWidth: true
                        text: "Desktop panels & taskbars"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }
                    DcSwitch {
                        enabled: bridge.environment.collisionSurfaces === true
                        checked: bridge.environment.collidePanels === true
                        onToggled: function(val) { bridge.updateEnvironment({ collidePanels: val }) }
                    }
                }
            }
        }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "SHARED BOUNDARIES"
        }

        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: sharedCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: sharedCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Text {
                            text: "Share environment across characters"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontMd
                            color: Theme.textPrimary
                        }
                        Text {
                            text: "All companions use this desktop space unless overridden"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }
                    DcSwitch {
                        checked: bridge.environment.sharedBoundaries === true
                        onToggled: function(val) { bridge.updateEnvironment({ sharedBoundaries: val }) }
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    Text {
                        Layout.fillWidth: true
                        text: "Allow per-character overrides"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontMd
                        color: Theme.textPrimary
                    }
                    DcSwitch {
                        checked: bridge.environment.allowPerCharacterOverride === true
                        onToggled: function(val) { bridge.updateEnvironment({ allowPerCharacterOverride: val }) }
                    }
                }
            }
        }

        Item { height: Theme.spaceLg }
    }
}
