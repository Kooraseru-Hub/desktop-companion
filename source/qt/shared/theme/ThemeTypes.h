#pragma once

#include <QColor>
#include <QHash>
#include <QIcon>
#include <QString>
#include <QStringList>
#include <QVariant>
#include <QVariantMap>
#include <QVector>

struct ThemeParamOption {
    QString value;
    QString label;
};

enum class ControlColorSlot { Fill, Text, Selection, Focus };
enum class ElementResponse { Hover, Press };

enum class ElementState { Normal, Hovered, Pressed, Focused, Selected, Disabled, Inactive };
enum class ElementChannel { Background, Foreground, Border };

inline const QList<ElementState> elementStates{
    ElementState::Normal, ElementState::Hovered, ElementState::Pressed, ElementState::Focused,
    ElementState::Selected, ElementState::Disabled, ElementState::Inactive,
};
inline const QList<ElementChannel> elementChannels{
    ElementChannel::Background, ElementChannel::Foreground, ElementChannel::Border,
};

inline QString elementStateKey(const QString &role, ElementState state, ElementChannel channel)
{
    static const QStringList states{QStringLiteral("normal"), QStringLiteral("hovered"), QStringLiteral("pressed"),
        QStringLiteral("focused"), QStringLiteral("selected"), QStringLiteral("disabled"), QStringLiteral("inactive")};
    static const QStringList channels{QStringLiteral("background"), QStringLiteral("foreground"), QStringLiteral("border")};
    return QStringLiteral("element_%1_%2_%3").arg(role, states.at(int(state)), channels.at(int(channel)));
}

struct ThemeControlColor {
    QColor color;
    QString parameterId;
};

struct ThemeParameter {
    QString id;
    QString type;        // "bool", "int", "double", "enum", "color", "image"
    QString label;
    QString description;
    QString group;
    QString scope;
    QString controlColorRole;
    QString elementResponseRole;
    ElementResponse elementResponse = ElementResponse::Hover;
    ControlColorSlot controlColorSlot = ControlColorSlot::Fill;
    QString enabledBy;
    QStringList activeWhenAny;
    QString disabledReason;
    bool invertToggle = false;
    bool requiresOpticalWorker = false;
    bool compositorOwned = false;
    bool requiresManagedCompositor = false;
    bool requiresThemeForeground = false;
    QString enabledByValue;
    QString unit;
    double min = 0.0;
    double max = 100.0;
    double step = 1.0;
    QVariant defaultValue;
    QVector<ThemeParamOption> options;
    bool visible = true;
};

struct ThemeGradientStop {
    qreal pos = 0.0;
    QString colorRef;    // "#RRGGBB" or "$param:<id>"
};

struct ThemeBackgroundSpec {
    bool enabled = false;
    QString type;        // "solid", "linearGradient", "radialGradient", "image"
    QString colorRef;    // For "solid"
    QString tintRef;
    QString tintAmountRef;
    QString sheenRef;
    QString cornerRadiusRef;
    QString controlOpacityRef;
    QString compositorMaterial;
    QHash<QString, QString> compositorBindings;
    QString edgeMode = QStringLiteral("painted");
    QColor specularColor;
    qreal cornerRadius = 0.0;
    qreal controlOpacity = 1.0;
    qreal minimumCombinedOpacity = 0.0;
    qreal angle = 180.0; // For "linearGradient"
    QVector<ThemeGradientStop> stops;
    QString imageRef;    // Relative asset path or "$param:<id>"
    QString opacityRef;  // Number literal or "$param:<id>"
    QString blurRef;     // Number literal or "$param:<id>"
    QString scaleRef;    // "cover", "contain", "stretch", "tile" or "$param:<id>"
    QString alignment = QStringLiteral("center");
};

struct ThemeWindowEffectsSpec {
    bool enabled = false;
    QString translucentRef; // bool literal or "$param:<id>"
    QString blurBehindRef;  // bool literal or "$param:<id>"
    bool clientSideDecoration = false;
};

struct ThemeControlMaterial {
    QString enabledRef;
    QString opacityRef;
    QString radiusRef;
    QString finishRef;
    bool enabled = false;
    qreal opacity = 0.0;
    qreal radius = -1.0;
    QString finish;
};

struct ThemeWidgetMaterial {
    QHash<QString, ThemeControlMaterial> roles;
    QHash<QString, QHash<ControlColorSlot, ThemeControlColor>> colors;
    QHash<QString, QHash<ElementResponse, qreal>> responses;
    QHash<QString, ThemeControlColor> stateColors;
    bool enabled = false;
    QString rendererRef;
    QString cornerRadiusRef;
    QString inputOpacityRef;
    qreal cornerRadius = 7.0;
    qreal inputOpacity = 0.54;
    qreal selectionOpacity = 0.49;
    qreal edgeStrength = 0.62;
    QString lightAngleRef;
    qreal lightAngle = 0.0;
    QString highlightSpreadRef;
    QString edgeShadeRef;
    qreal highlightSpread = 0.2;
    qreal edgeShade = 0.75;
    QString specularRef;
    qreal specular = 0.0;
    QString edgeGlossRef;
    QString hoverResponseRef;
    qreal hoverResponse = 1.0;
    QString pressResponseRef;
    qreal pressResponse = 1.0;
};

struct ThemeEntry {
    int schemaVersion = 1;
    QString id;           // Stable unique ID: "system", "kde:<id>", "preset:<family>/<variant>", "qss:<slug>", "lucide", "icon:<id>"
    QString category;     // "System Themes", "Preset Themes", "Bundled Themes", "Imported Themes"
    QString subcategory;  // Optional subcategory (e.g., "Color Schemes", "Classic Desktop", "Experimental")
    QString family;       // Optional grouping key (only from metadata or explicit mapping)
    QString variant;      // Optional variant label (e.g., "Mocha", "Latte", "Dark")
    QString displayName;  // Human-readable name with no redundant source suffixes
    QString source;       // "system", "kde", "preset", "bundled", "imported"
    QString description;
    QString author;
    QString version;
    QString license;
    QString upstreamUrl;
    QString revision;
    QString baseStyle;    // Optional Qt style name from theme metadata
    QString widgetStyle;  // Opt-in widget chrome layer: "native" (default) or "modern"
    QString path;         // Local directory or QSS path
    QString qssResource;  // Optional embedded QSS template path for preset themes (uses /*@param:<id>*/)
    QString searchPath;   // Extra icon search path for imported icon themes
    QVector<QColor> swatches;
    QIcon previewIcon;
    QVector<ThemeParameter> parameters;
    ThemeBackgroundSpec background;
    ThemeWindowEffectsSpec windowEffects;
    ThemeWidgetMaterial widgetMaterial;
    bool isSystemDefault = false;
    bool followsSystemPalette = false;
    QString foregroundModeParam;
    QString foregroundColorParam;
    bool isDark = false;
};

struct AppearanceSelection {
    QString appThemeId = QStringLiteral("system");
    QString iconThemeId = QStringLiteral("system");
    // Scoped parameter overrides: themeId -> (paramId -> value).
    QHash<QString, QVariantMap> paramOverrides;

    QVariantMap overridesForTheme(const QString &themeId) const {
        return paramOverrides.value(themeId);
    }

    bool operator==(const AppearanceSelection &other) const {
        return appThemeId == other.appThemeId
            && iconThemeId == other.iconThemeId
            && paramOverrides == other.paramOverrides;
    }
    bool operator!=(const AppearanceSelection &other) const {
        return !(*this == other);
    }
};
