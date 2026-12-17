import QtQuick
import QtQuick.Layouts

Rectangle {
    id: root

    property string title: ""
    property bool showBack: false
    signal backClicked()

    implicitHeight: 46
    color: Theme.surfaceSubtle

    Rectangle {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: 1
        color: Theme.border
    }

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceMd
        anchors.rightMargin: Theme.spaceMd
        spacing: Theme.spaceSm

        DcButton {
            visible: root.showBack
            variant: "ghost"
            text: "←"
            implicitWidth: 32
            implicitHeight: 32
            onClicked: root.backClicked()
        }

        Text {
            Layout.fillWidth: true
            text: root.title
            elide: Text.ElideRight
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontLg
            font.weight: Font.DemiBold
            color: Theme.textPrimary
        }
    }
}
