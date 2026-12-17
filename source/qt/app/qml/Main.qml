import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import DesktopCompanion

ApplicationWindow {
    id: window

    width: 520
    height: 600
    minimumWidth: 400
    minimumHeight: 460
    visible: true
    title: "Desktop Companion"
    color: Theme.windowBg

    property string currentRoute: "home"

    function titleForRoute(route) {
        switch (route) {
        case "emotes": return "Emotes"
        case "environment": return "Environment"
        case "characters": return "Characters"
        case "settings": return "Settings"
        default: return "Desktop Companion"
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        DcHeader {
            Layout.fillWidth: true
            title: window.titleForRoute(window.currentRoute)
            showBack: window.currentRoute !== "home"
            onBackClicked: window.currentRoute = "home"
        }

        Loader {
            id: pageLoader
            Layout.fillWidth: true
            Layout.fillHeight: true
            source: {
                switch (window.currentRoute) {
                case "emotes": return "EmotesPage.qml"
                case "environment": return "EnvironmentPage.qml"
                case "characters": return "CharactersPage.qml"
                case "settings": return "SettingsPage.qml"
                default: return "HomePage.qml"
                }
            }

            onLoaded: {
                if (item && item.hasOwnProperty("navigate")) {
                    item.navigate.connect(function(route) {
                        window.currentRoute = route
                    })
                }
            }
        }
    }
}
