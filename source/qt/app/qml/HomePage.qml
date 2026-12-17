import QtQuick
import QtQuick.Layouts
import DesktopCompanion

Item {
    id: root
    signal navigate(string route)

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Theme.spaceLg
        spacing: Theme.spaceLg

        // Top 2-box configuration: Emotes & Environment
        GridLayout {
            Layout.fillWidth: true
            columns: 2
            columnSpacing: Theme.spaceMd
            rowSpacing: Theme.spaceMd

            DcCard {
                Layout.fillWidth: true
                implicitHeight: 132
                interactive: true
                active: bridge.emoteSession.playing === true
                onClicked: root.navigate("emotes")

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    spacing: Theme.spaceXs

                    Text {
                        text: "♫"
                        font.family: Theme.fontFamily
                        font.pixelSize: 24
                        color: bridge.emoteSession.playing ? Theme.accent : Theme.textPrimary
                    }

                    Item { Layout.fillHeight: true }

                    Text {
                        Layout.fillWidth: true
                        text: "Emotes"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontLg
                        font.weight: Font.DemiBold
                        color: Theme.textPrimary
                    }

                    Text {
                        Layout.fillWidth: true
                        text: bridge.emoteSession.playing
                            ? "Playing synced session"
                            : "Group dances & combined audio"
                        elide: Text.ElideRight
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontXs
                        color: Theme.textMuted
                    }
                }
            }

            DcCard {
                Layout.fillWidth: true
                implicitHeight: 132
                interactive: true
                onClicked: root.navigate("environment")

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    spacing: Theme.spaceXs

                    Text {
                        text: "⬚"
                        font.family: Theme.fontFamily
                        font.pixelSize: 24
                        color: Theme.textPrimary
                    }

                    Item { Layout.fillHeight: true }

                    Text {
                        Layout.fillWidth: true
                        text: "Environment"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontLg
                        font.weight: Font.DemiBold
                        color: Theme.textPrimary
                    }

                    Text {
                        Layout.fillWidth: true
                        text: bridge.environment.collisionSurfaces
                            ? "Wander area & collisions on"
                            : "Wander area & boundaries"
                        elide: Text.ElideRight
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontXs
                        color: Theme.textMuted
                    }
                }
            }
        }

        // Primary navigation buttons underneath
        ColumnLayout {
            Layout.fillWidth: true
            spacing: Theme.spaceSm

            DcButton {
                Layout.fillWidth: true
                text: "Characters"
                subtext: bridge.enabledCount + " of " + bridge.totalCount + " active on desktop"
                trailingGlyph: "›"
                horizontalAlignment: Qt.AlignLeft
                onClicked: root.navigate("characters")
            }

            DcButton {
                Layout.fillWidth: true
                text: "Settings"
                subtext: "Runtime, defaults, and desktop behavior"
                trailingGlyph: "›"
                horizontalAlignment: Qt.AlignLeft
                onClicked: root.navigate("settings")
            }
        }

        Item { Layout.fillHeight: true }

        // Subtle footer status
        RowLayout {
            Layout.fillWidth: true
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
                font.pixelSize: Theme.fontXs
                color: Theme.textMuted
            }
        }
    }
}
