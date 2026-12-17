import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import DesktopCompanion

ScrollView {
    id: root
    contentWidth: availableWidth

    function formatTime(sec) {
        var whole = Math.max(0, Math.floor(sec || 0))
        var m = Math.floor(whole / 60)
        var s = whole % 60
        return m + ":" + (s < 10 ? "0" : "") + s
    }

    function labelForClip(clipId) {
        var list = bridge.availableEmotes
        for (var i = 0; i < list.length; ++i) {
            if (list[i].id === clipId)
                return list[i].label
        }
        return clipId || "Unassigned"
    }

    FileDialog {
        id: audioDialog
        title: "Select Combined Audio Track"
        nameFilters: ["Audio files (*.wav *.mp3 *.ogg *.flac)", "All files (*)"]
        onAccepted: {
            var path = selectedFile.toString().replace(/^file:\/\//, "")
            bridge.setEmoteAudio(path)
        }
    }

    ColumnLayout {
        width: root.availableWidth
        spacing: Theme.spaceMd

        Item { height: Theme.spaceXs }

        // Combined Audio + Shared Transport Card
        DcCard {
            Layout.fillWidth: true
            Layout.leftMargin: Theme.spaceLg
            Layout.rightMargin: Theme.spaceLg
            implicitHeight: transportCol.implicitHeight + Theme.spaceLg * 2

            ColumnLayout {
                id: transportCol
                anchors.fill: parent
                anchors.margins: Theme.spaceLg
                spacing: Theme.spaceMd

                RowLayout {
                    Layout.fillWidth: true

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2

                        DcSectionLabel { text: "COMBINED AUDIO" }

                        Text {
                            Layout.fillWidth: true
                            text: bridge.emoteSession.audioName || "No audio track selected"
                            elide: Text.ElideRight
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontMd
                            font.weight: Font.Medium
                            color: Theme.textPrimary
                        }
                    }

                    DcButton {
                        text: "Choose Audio…"
                        onClicked: audioDialog.open()
                    }
                }

                // Timeline
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceXs

                    Slider {
                        Layout.fillWidth: true
                        from: 0
                        to: Math.max(1, bridge.emoteSession.durationSeconds || 1)
                        value: bridge.emoteSession.positionSeconds || 0
                        onMoved: bridge.emoteControl("seek", value)
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Text {
                            text: root.formatTime(bridge.emoteSession.positionSeconds)
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                        Item { Layout.fillWidth: true }
                        Text {
                            text: root.formatTime(bridge.emoteSession.durationSeconds)
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }
                }

                // Transport buttons + Volume
                RowLayout {
                    Layout.fillWidth: true
                    spacing: Theme.spaceSm

                    DcButton {
                        variant: "primary"
                        text: bridge.emoteSession.playing ? "Pause" : "Play in Sync"
                        onClicked: bridge.emoteControl(bridge.emoteSession.playing ? "pause" : "play")
                    }

                    DcButton {
                        text: "Stop"
                        onClicked: bridge.emoteControl("stop")
                    }

                    Item { Layout.fillWidth: true }

                    Text {
                        text: "Vol"
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontXs
                        color: Theme.textMuted
                    }

                    Slider {
                        implicitWidth: 96
                        from: 0
                        to: 1
                        value: bridge.emoteSession.volume !== undefined ? bridge.emoteSession.volume : 0.8
                        onMoved: bridge.emoteControl("setVolume", value)
                    }
                }
            }
        }

        DcSectionLabel {
            Layout.leftMargin: Theme.spaceLg
            text: "CHARACTER ASSIGNMENTS"
        }

        // Per-character emote assignment list
        Repeater {
            model: bridge.companions

            delegate: DcCard {
                required property var modelData
                readonly property var assignments: bridge.emoteSession.assignments || ({})
                readonly property string assignedClip: assignments[modelData.id] || ""

                Layout.fillWidth: true
                Layout.leftMargin: Theme.spaceLg
                Layout.rightMargin: Theme.spaceLg
                implicitHeight: assignRow.implicitHeight + Theme.spaceMd * 2

                RowLayout {
                    id: assignRow
                    anchors.fill: parent
                    anchors.margins: Theme.spaceMd
                    spacing: Theme.spaceMd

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
                            text: modelData.enabled ? "Active on desktop" : "Disabled (will join when enabled)"
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontXs
                            color: Theme.textMuted
                        }
                    }

                    ComboBox {
                        id: clipCombo
                        implicitWidth: 210
                        model: bridge.availableEmotes
                        textRole: "label"
                        valueRole: "id"
                        currentIndex: {
                            for (var i = 0; i < bridge.availableEmotes.length; ++i) {
                                if (bridge.availableEmotes[i].id === assignedClip)
                                    return i
                            }
                            return 0
                        }
                        onActivated: function(index) {
                            var entry = bridge.availableEmotes[index]
                            if (entry)
                                bridge.assignEmoteClip(modelData.id, entry.id)
                        }
                    }
                }
            }
        }

        Item { height: Theme.spaceLg }
    }
}
