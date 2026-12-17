import QtQuick
import QtQuick.Layouts

Rectangle {
    id: root

    property string text: ""
    property string subtext: ""
    property string leadingGlyph: ""
    property string trailingGlyph: ""
    property string variant: "secondary" // "primary" | "secondary" | "ghost" | "danger"
    property int horizontalAlignment: Qt.AlignHCenter

    signal clicked()

    implicitHeight: subtext.length > 0 ? 54 : 38
    implicitWidth: row.implicitWidth + Theme.spaceLg * 2
    radius: Theme.radiusSm
    opacity: root.enabled ? 1.0 : 0.45

    color: {
        if (variant === "primary") {
            if (mouseArea.pressed) return Qt.darker(Theme.accent, 1.12)
            if (mouseArea.containsMouse) return Qt.lighter(Theme.accent, 1.08)
            return Theme.accent
        }
        if (variant === "danger") {
            if (mouseArea.pressed) return Qt.rgba(Theme.danger.r, Theme.danger.g, Theme.danger.b, 0.28)
            if (mouseArea.containsMouse) return Qt.rgba(Theme.danger.r, Theme.danger.g, Theme.danger.b, 0.18)
            return Qt.rgba(Theme.danger.r, Theme.danger.g, Theme.danger.b, 0.10)
        }
        if (variant === "ghost") {
            if (mouseArea.pressed) return Theme.surfacePressed
            if (mouseArea.containsMouse) return Theme.surfaceHover
            return "transparent"
        }
        if (mouseArea.pressed) return Theme.surfacePressed
        if (mouseArea.containsMouse) return Theme.surfaceHover
        return Theme.surface
    }

    border.width: variant === "ghost" ? 0 : 1
    border.color: variant === "primary"
        ? Theme.accent
        : (variant === "danger" ? Theme.danger : (mouseArea.containsMouse ? Theme.borderStrong : Theme.border))

    Behavior on color { ColorAnimation { duration: Theme.animFast } }
    Behavior on border.color { ColorAnimation { duration: Theme.animFast } }

    RowLayout {
        id: row
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceMd
        anchors.rightMargin: Theme.spaceMd
        spacing: Theme.spaceSm

        Text {
            visible: root.leadingGlyph.length > 0
            text: root.leadingGlyph
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontLg
            color: root.variant === "primary" ? Theme.accentText : (root.variant === "danger" ? Theme.danger : Theme.textPrimary)
        }

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1

            Text {
                Layout.fillWidth: true
                text: root.text
                horizontalAlignment: root.horizontalAlignment
                elide: Text.ElideRight
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontMd
                font.weight: Font.Medium
                color: root.variant === "primary" ? Theme.accentText : (root.variant === "danger" ? Theme.danger : Theme.textPrimary)
            }

            Text {
                visible: root.subtext.length > 0
                Layout.fillWidth: true
                text: root.subtext
                horizontalAlignment: root.horizontalAlignment
                elide: Text.ElideRight
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontXs
                color: root.variant === "primary" ? Qt.rgba(Theme.accentText.r, Theme.accentText.g, Theme.accentText.b, 0.8) : Theme.textMuted
            }
        }

        Text {
            visible: root.trailingGlyph.length > 0
            text: root.trailingGlyph
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontMd
            color: root.variant === "primary" ? Theme.accentText : Theme.textMuted
        }
    }

    MouseArea {
        id: mouseArea
        anchors.fill: parent
        enabled: root.enabled
        hoverEnabled: root.enabled
        cursorShape: root.enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: root.clicked()
    }
}
