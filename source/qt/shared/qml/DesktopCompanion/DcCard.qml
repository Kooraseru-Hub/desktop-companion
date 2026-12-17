import QtQuick

Rectangle {
    id: root

    property bool interactive: false
    property bool active: false
    signal clicked()

    radius: Theme.radiusMd
    color: {
        if (interactive && mouseArea.pressed)
            return Theme.surfacePressed
        if (interactive && mouseArea.containsMouse)
            return Theme.surfaceHover
        if (active)
            return Theme.accentSoft
        return Theme.surface
    }
    border.width: 1
    border.color: active ? Theme.accent : (interactive && mouseArea.containsMouse ? Theme.borderStrong : Theme.border)

    scale: interactive && mouseArea.pressed ? 0.985 : 1.0

    Behavior on color { ColorAnimation { duration: Theme.animFast } }
    Behavior on border.color { ColorAnimation { duration: Theme.animFast } }
    Behavior on scale { NumberAnimation { duration: Theme.animFast; easing.type: Easing.OutCubic } }

    MouseArea {
        id: mouseArea
        anchors.fill: parent
        enabled: root.interactive
        hoverEnabled: root.interactive
        cursorShape: root.interactive ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: root.clicked()
    }
}
