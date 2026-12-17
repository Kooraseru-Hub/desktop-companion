pragma Singleton
import QtQuick

QtObject {
    id: theme

    readonly property SystemPalette activePalette: SystemPalette {
        colorGroup: SystemPalette.Active
    }
    readonly property SystemPalette disabledPalette: SystemPalette {
        colorGroup: SystemPalette.Disabled
    }

    readonly property bool isDark: activePalette.window.hslLightness < 0.5

    // OS-derived surfaces & typography
    readonly property color windowBg: activePalette.window
    readonly property color surface: isDark
        ? Qt.lighter(activePalette.window, 1.18)
        : Qt.lighter(activePalette.base, 1.02)
    readonly property color surfaceHover: isDark
        ? Qt.lighter(activePalette.window, 1.30)
        : Qt.darker(activePalette.base, 1.04)
    readonly property color surfacePressed: isDark
        ? Qt.lighter(activePalette.window, 1.40)
        : Qt.darker(activePalette.base, 1.08)
    readonly property color surfaceSubtle: isDark
        ? Qt.darker(activePalette.window, 1.10)
        : Qt.darker(activePalette.window, 1.03)

    readonly property color textPrimary: activePalette.windowText
    readonly property color textMuted: disabledPalette.windowText
    readonly property color accent: activePalette.highlight
    readonly property color accentText: activePalette.highlightedText
    readonly property color accentSoft: Qt.rgba(accent.r, accent.g, accent.b, isDark ? 0.22 : 0.14)
    readonly property color border: Qt.rgba(textPrimary.r, textPrimary.g, textPrimary.b, isDark ? 0.14 : 0.12)
    readonly property color borderStrong: Qt.rgba(textPrimary.r, textPrimary.g, textPrimary.b, isDark ? 0.24 : 0.22)
    readonly property color success: isDark ? "#66bb6a" : "#2e7d32"
    readonly property color danger: isDark ? "#ef5350" : "#c62828"

    // Typography (inherits system font family & scaling)
    readonly property string fontFamily: Qt.application.font.family
    readonly property int fontXs: 11
    readonly property int fontSm: 12
    readonly property int fontMd: 13
    readonly property int fontLg: 15
    readonly property int fontXl: 18

    // Spacing & radii
    readonly property int spaceXs: 4
    readonly property int spaceSm: 8
    readonly property int spaceMd: 12
    readonly property int spaceLg: 16
    readonly property int spaceXl: 24

    readonly property int radiusSm: 6
    readonly property int radiusMd: 10
    readonly property int radiusLg: 14

    // Animation timings
    readonly property int animFast: 120
    readonly property int animNormal: 200
    readonly property int animSpring: 280
}
