#include "PresetCatalog.h"
#include "PaletteBuilder.h"

#include <QDebug>
#include <QDir>
#include <QFile>
#include <QHash>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <algorithm>
#include <cmath>

namespace {

struct PresetRecord {
    ThemeEntry entry;
    QPalette palette;
};

QColor resolveToken(const QJsonObject &tokens, const QJsonObject &mapping, const char *key, const QColor &fallback = {})
{
    const QString ref = mapping.value(QLatin1String(key)).toString();
    if (ref.isEmpty())
        return fallback;
    if (ref.startsWith(u'#'))
        return QColor(ref);
    const QString hex = tokens.value(ref).toString();
    return hex.isEmpty() ? fallback : QColor(hex);
}

QVector<ThemeParameter> parseParameters(const QJsonArray &arr)
{
    static const QRegularExpression idRe(QStringLiteral("^[A-Za-z_][A-Za-z0-9_]*$"));
    QVector<ThemeParameter> params;
    for (const QJsonValue &val : arr) {
        if (!val.isObject())
            continue;
        const QJsonObject obj = val.toObject();
        const QString id = obj.value(QStringLiteral("id")).toString().trimmed();
        const QString type = obj.value(QStringLiteral("type")).toString().trimmed();
        const QString label = obj.value(QStringLiteral("label")).toString().trimmed();
        if (!idRe.match(id).hasMatch() || label.isEmpty())
            continue;
        if (type != QStringLiteral("bool") && type != QStringLiteral("int")
            && type != QStringLiteral("double") && type != QStringLiteral("enum")
            && type != QStringLiteral("color") && type != QStringLiteral("image")) {
            continue;
        }
        ThemeParameter p;
        p.id = id;
        p.type = type;
        p.label = label;
        p.description = obj.value(QStringLiteral("description")).toString().trimmed();
        p.group = obj.value(QStringLiteral("group")).toString().trimmed();
        p.requiresManagedCompositor = obj.value(QStringLiteral("requiresManagedCompositor")).toBool();
        p.compositorOwned = obj.value(QStringLiteral("compositorOwned")).toBool();
        p.scope = obj.value(QStringLiteral("scope")).toString().trimmed();
        p.enabledBy = obj.value(QStringLiteral("enabledBy")).toString();
        p.enabledByValue = obj.value(QStringLiteral("enabledByValue")).toString();
        p.requiresThemeForeground = obj.value(QStringLiteral("requiresThemeForeground")).toBool();
        for (const auto &dependency : obj.value(QStringLiteral("activeWhenAny")).toArray())
            if (idRe.match(dependency.toString()).hasMatch())
                p.activeWhenAny.append(dependency.toString());
        p.disabledReason = obj.value(QStringLiteral("disabledReason")).toString();
        p.invertToggle = obj.value(QStringLiteral("invertToggle")).toBool();
        p.requiresOpticalWorker = obj.value(QStringLiteral("requiresOpticalWorker")).toBool();
        p.unit = obj.value(QStringLiteral("unit")).toString().trimmed();
        const double minV = obj.value(QStringLiteral("min")).toDouble(0.0);
        const double maxV = obj.value(QStringLiteral("max")).toDouble(100.0);
        const double stepV = obj.value(QStringLiteral("step")).toDouble(type == QStringLiteral("double") ? 0.1 : 1.0);
        if (std::isfinite(minV) && std::isfinite(maxV) && minV <= maxV) {
            p.min = minV;
            p.max = maxV;
        }
        if (std::isfinite(stepV) && stepV > 0.0)
            p.step = stepV;
        p.defaultValue = obj.value(QStringLiteral("default")).toVariant();
        if (obj.contains(QStringLiteral("controlColor"))) {
            static const QHash<QString, ControlColorSlot> slotsByName{
                {QStringLiteral("fill"), ControlColorSlot::Fill},
                {QStringLiteral("text"), ControlColorSlot::Text},
                {QStringLiteral("selection"), ControlColorSlot::Selection},
                {QStringLiteral("focus"), ControlColorSlot::Focus},
            };
            const auto binding = obj.value(QStringLiteral("controlColor")).toObject();
            const auto role = binding.value(QStringLiteral("role")).toString();
            const auto slot = slotsByName.constFind(binding.value(QStringLiteral("slot")).toString());
            const auto duplicate = std::any_of(params.cbegin(), params.cend(), [&](const auto &other) {
                return other.id == id || (slot != slotsByName.cend() && other.controlColorRole == role
                    && other.controlColorSlot == *slot);
            });
            if (type != QStringLiteral("color") || !idRe.match(role).hasMatch()
                || slot == slotsByName.cend() || p.defaultValue.toString() != QStringLiteral("inherit") || duplicate) {
                qWarning().noquote() << "Invalid or duplicate control color parameter" << id;
                continue;
            }
            p.controlColorRole = role;
            p.controlColorSlot = *slot;
        }
        if (obj.contains(QStringLiteral("elementResponse"))) {
            const auto binding = obj.value(QStringLiteral("elementResponse")).toObject();
            const auto role = binding.value(QStringLiteral("role")).toString();
            const auto state = binding.value(QStringLiteral("state")).toString();
            if (p.type != QStringLiteral("int") || !idRe.match(role).hasMatch()
                || (state != QStringLiteral("hover") && state != QStringLiteral("press"))
                || p.min != -1 || p.max != 100 || p.defaultValue.toInt() != -1) {
                qWarning().noquote() << "Invalid element response parameter" << id;
                continue;
            }
            p.elementResponseRole = role;
            p.elementResponse = state == QStringLiteral("hover") ? ElementResponse::Hover : ElementResponse::Press;
            if (std::any_of(params.cbegin(), params.cend(), [&](const auto &other) {
                return other.id == id || (other.elementResponseRole == role && other.elementResponse == p.elementResponse);
            })) {
                qWarning().noquote() << "Duplicate element response parameter" << id;
                continue;
            }
        }
        p.visible = !obj.value(QStringLiteral("hidden")).toBool(false);
        if (type == QStringLiteral("enum")) {
            for (const QJsonValue &optVal : obj.value(QStringLiteral("options")).toArray()) {
                const QJsonObject opt = optVal.toObject();
                const QString value = opt.value(QStringLiteral("value")).toString();
                const QString optLabel = opt.value(QStringLiteral("label")).toString(value);
                if (!value.isEmpty())
                    p.options.append({value, optLabel});
            }
            if (p.options.isEmpty())
                continue;
        }
        params.append(std::move(p));
    }
    return params;
}

ThemeBackgroundSpec parseBackground(const QJsonObject &obj)
{
    ThemeBackgroundSpec bg;
    if (obj.isEmpty())
        return bg;
    const QString type = obj.value(QStringLiteral("type")).toString().trimmed();
    if (type != QStringLiteral("solid") && type != QStringLiteral("linearGradient")
        && type != QStringLiteral("radialGradient") && type != QStringLiteral("image")) {
        return bg;
    }
    bg.enabled = true;
    bg.compositorMaterial = obj.value(QStringLiteral("compositorMaterial")).toString();
    const auto bindings = obj.value(QStringLiteral("compositorBindings")).toObject();
    for (auto it = bindings.constBegin(); it != bindings.constEnd(); ++it) {
        if (it->isString() && it->toString().startsWith(QStringLiteral("$param:")))
            bg.compositorBindings.insert(it.key(), it->toString().mid(7));
    }
    bg.type = type;
    bg.colorRef = obj.value(QStringLiteral("color")).toString();
    bg.tintRef = obj.value(QStringLiteral("tint")).toString();
    const auto tintAmount = obj.value(QStringLiteral("tintAmount"));
    bg.tintAmountRef = tintAmount.toString(QString::number(tintAmount.toDouble(0.0)));
    const auto sheen = obj.value(QStringLiteral("sheen"));
    bg.sheenRef = sheen.toString(QString::number(sheen.toDouble(0.0)));
    const auto radius = obj.value(QStringLiteral("cornerRadius"));
    bg.cornerRadiusRef = radius.isString() ? radius.toString() : QString::number(radius.toDouble(0.0));
    const auto controlOpacity = obj.value(QStringLiteral("controlOpacity"));
    bg.controlOpacityRef = controlOpacity.isString() ? controlOpacity.toString()
        : QString::number(controlOpacity.toDouble(1.0));
    const auto edgeMode = obj.value(QStringLiteral("edgeMode")).toString(QStringLiteral("painted")).trimmed();
    if (edgeMode == QStringLiteral("transmitted") || edgeMode == QStringLiteral("painted"))
        bg.edgeMode = edgeMode;
    bg.specularColor = QColor(obj.value(QStringLiteral("specularColor")).toString());
    bg.cornerRadius = qBound(0.0, radius.toDouble(), 36.0);
    bg.controlOpacity = qBound(0.0, controlOpacity.toDouble(1.0), 1.0);
    bg.minimumCombinedOpacity = qBound(0.0, obj.value(QStringLiteral("minimumCombinedOpacity")).toDouble(), 1.0);
    bg.angle = obj.value(QStringLiteral("angle")).toDouble(180.0);
    bg.imageRef = obj.value(QStringLiteral("image")).toString();
    if (obj.contains(QStringLiteral("opacity"))) {
        const auto v = obj.value(QStringLiteral("opacity"));
        bg.opacityRef = v.isString() ? v.toString() : QString::number(v.toDouble(1.0));
    }
    if (obj.contains(QStringLiteral("blurRadius"))) {
        const auto v = obj.value(QStringLiteral("blurRadius"));
        bg.blurRef = v.isString() ? v.toString() : QString::number(v.toDouble(0.0));
    }
    if (obj.contains(QStringLiteral("scale")))
        bg.scaleRef = obj.value(QStringLiteral("scale")).toString();
    bg.alignment = obj.value(QStringLiteral("alignment")).toString(QStringLiteral("center"));
    for (const QJsonValue &sv : obj.value(QStringLiteral("stops")).toArray()) {
        const QJsonObject s = sv.toObject();
        bg.stops.append({s.value(QStringLiteral("pos")).toDouble(0.0), s.value(QStringLiteral("color")).toString()});
    }
    return bg;
}

ThemeWindowEffectsSpec parseWindowEffects(const QJsonObject &obj)
{
    ThemeWindowEffectsSpec fx;
    if (obj.isEmpty())
        return fx;
    fx.enabled = true;
    if (obj.contains(QStringLiteral("translucentWindow"))) {
        const auto v = obj.value(QStringLiteral("translucentWindow"));
        fx.translucentRef = v.isString() ? v.toString() : (v.toBool() ? QStringLiteral("true") : QStringLiteral("false"));
    }
    if (obj.contains(QStringLiteral("blurBehind"))) {
        const auto v = obj.value(QStringLiteral("blurBehind"));
        fx.blurBehindRef = v.isString() ? v.toString() : (v.toBool() ? QStringLiteral("true") : QStringLiteral("false"));
    }
    fx.clientSideDecoration = obj.value(QStringLiteral("clientSideDecoration")).toBool(false);
    return fx;
}

ThemeWidgetMaterial parseWidgetMaterial(const QJsonValue &value, const QString &id)
{
    ThemeWidgetMaterial material;
    if (value.isUndefined() || value.isNull())
        return material;

    const auto profile = value.toObject();
    const auto radius = profile.value(QStringLiteral("cornerRadius"));
    const auto inputs = profile.value(QStringLiteral("inputOpacity"));
    const auto selection = profile.value(QStringLiteral("selectionOpacity"));
    const auto edges = profile.value(QStringLiteral("edgeStrength"));
    const auto lightAngle = profile.value(QStringLiteral("lightAngle"));
    const auto specular = profile.value(QStringLiteral("specular"));
    const auto edgeGloss = profile.value(QStringLiteral("edgeGloss"));
    const auto hoverResponse = profile.value(QStringLiteral("hoverResponse"));
    const auto renderer = profile.value(QStringLiteral("renderer"));
    const auto opacity = [](const QJsonValue &number) {
        return number.isUndefined() || (number.isDouble() && number.toDouble() >= 0.0 && number.toDouble() <= 1.0)
            || (number.isString() && number.toString().startsWith(QStringLiteral("$param:")));
    };
    const bool hoverValid = hoverResponse.isUndefined()
        || (hoverResponse.isDouble() && hoverResponse.toDouble() >= 0.0 && hoverResponse.toDouble() <= 100.0)
        || (hoverResponse.isString() && hoverResponse.toString().startsWith(QStringLiteral("$param:")));
    const bool lightAngleValid = lightAngle.isUndefined()
        || (lightAngle.isDouble() && lightAngle.toDouble() >= 0.0 && lightAngle.toDouble() <= 360.0)
        || (lightAngle.isString() && lightAngle.toString().startsWith(QStringLiteral("$param:")));
    if (!value.isObject() || !lightAngleValid
        || (!radius.isUndefined() && !(radius.isDouble() && radius.toDouble() >= 0.0 && radius.toDouble() <= 36.0)
            && !(radius.isString() && radius.toString().startsWith(QStringLiteral("$param:"))))
        || !opacity(specular) || !opacity(inputs) || !opacity(selection) || !opacity(edges)
        || (!edgeGloss.isUndefined() && !edgeGloss.isString())
        || !hoverValid
        || (!renderer.isUndefined() && !renderer.isString())) {
        qWarning().noquote() << "Invalid widget material profile in" << id;
        return material;
    }
    material.enabled = true;
    material.rendererRef = renderer.toString();
    material.cornerRadiusRef = radius.isString() ? radius.toString() : QString::number(radius.toDouble(material.cornerRadius));
    material.inputOpacityRef = inputs.isString() ? inputs.toString() : QString::number(inputs.toDouble(material.inputOpacity));
    material.cornerRadius = radius.toDouble(material.cornerRadius);
    material.inputOpacity = inputs.toDouble(material.inputOpacity);
    material.selectionOpacity = selection.toDouble(material.selectionOpacity);
    material.edgeStrength = edges.toDouble(material.edgeStrength);
    material.lightAngleRef = lightAngle.isDouble() ? QString::number(lightAngle.toDouble()) : lightAngle.toString();
    material.highlightSpreadRef = profile.value(QStringLiteral("highlightSpread")).toString();
    material.edgeShadeRef = profile.value(QStringLiteral("edgeShade")).toString();
    material.specularRef = specular.isDouble() ? QString::number(specular.toDouble()) : specular.toString();
    material.edgeGlossRef = edgeGloss.toString();
    material.hoverResponseRef = hoverResponse.toString();
    material.hoverResponse = hoverResponse.toDouble(material.hoverResponse * 100.0) / 100.0;
    material.pressResponseRef = profile.value(QStringLiteral("pressResponse")).toString();
    const auto roles = profile.value(QStringLiteral("roles")).toObject();
    for (auto it = roles.constBegin(); it != roles.constEnd(); ++it) {
        const auto role = it->toObject();
        const auto ref = [&role](const QString &key) {
            const auto value = role.value(key).toString();
            return value.startsWith(QStringLiteral("$param:")) ? value : QString();
        };
        ThemeControlMaterial overrides;
        overrides.enabledRef = ref(QStringLiteral("enabled"));
        overrides.opacityRef = ref(QStringLiteral("opacity"));
        overrides.radiusRef = ref(QStringLiteral("cornerRadius"));
        overrides.finishRef = ref(QStringLiteral("variant"));
        if (!overrides.enabledRef.isEmpty())
            material.roles.insert(it.key(), overrides);
    }
    return material;
}

QVector<PresetRecord> loadAllRecords()
{
    static QVector<PresetRecord> s_records;
    static bool s_loaded = false;
    if (s_loaded)
        return s_records;
    s_loaded = true;

    QDir dir(QStringLiteral(":/theme-presets"));
    const QStringList files = dir.entryList({QStringLiteral("*.json")}, QDir::Files, QDir::Name);
    for (const QString &fileName : files) {
        QFile file(dir.filePath(fileName));
        if (!file.open(QIODevice::ReadOnly))
            continue;
        const QJsonDocument doc = QJsonDocument::fromJson(file.readAll());
        if (!doc.isObject())
            continue;
        const QJsonObject root = doc.object();
        const int schemaVersion = root.value(QStringLiteral("schemaVersion")).toInt(1);
        if (schemaVersion != 1)
            continue;

        const QString family = root.value(QStringLiteral("family")).toString().trimmed();
        const QString subcategory = root.value(QStringLiteral("subcategory")).toString(QStringLiteral("Color Schemes")).trimmed();
        const QString rootBaseStyle = root.value(QStringLiteral("baseStyle")).toString(QStringLiteral("Fusion")).trimmed();
        const QString rootWidgetStyle = root.value(QStringLiteral("widgetStyle")).toString(QStringLiteral("native")).trimmed().toLower();
        const bool followsSystemPalette = root.value(QStringLiteral("paletteSource")).toString() == QStringLiteral("system");
        const QString rootQssResource = root.value(QStringLiteral("qssResource")).toString().trimmed();
        const QJsonObject upstream = root.value(QStringLiteral("upstream")).toObject();
        const QString repo = upstream.value(QStringLiteral("repository")).toString();
        const QString license = upstream.value(QStringLiteral("license")).toString();
        const QString revision = upstream.value(QStringLiteral("revision")).toString();
        const QString attribution = upstream.value(QStringLiteral("attribution")).toString();
        const QVector<ThemeParameter> rootParams = parseParameters(root.value(QStringLiteral("parameters")).toArray());
        const ThemeBackgroundSpec rootBg = parseBackground(root.value(QStringLiteral("background")).toObject());
        const ThemeWindowEffectsSpec rootFx = parseWindowEffects(root.value(QStringLiteral("windowEffects")).toObject());
        const auto widgetMaterialKey = QStringLiteral("widgetMaterial");
        const auto rootWidgetMaterial = parseWidgetMaterial(root.value(widgetMaterialKey), fileName);

        const QJsonArray variants = root.value(QStringLiteral("variants")).toArray();
        for (const QJsonValue &val : variants) {
            const QJsonObject v = val.toObject();
            const QString id = v.value(QStringLiteral("id")).toString().trimmed();
            const QString variantName = v.value(QStringLiteral("variant")).toString().trimmed();
            const bool isDark = v.value(QStringLiteral("isDark")).toBool(true);
            const QJsonObject tokens = v.value(QStringLiteral("tokens")).toObject();
            const QJsonObject mapping = v.value(QStringLiteral("mapping")).toObject();
            if (id.isEmpty() || (!followsSystemPalette && (tokens.isEmpty() || mapping.isEmpty())))
                continue;

            PaletteTokens pt;
            pt.isDark = isDark;
            pt.window = resolveToken(tokens, mapping, "window");
            pt.windowText = resolveToken(tokens, mapping, "windowText");
            pt.base = resolveToken(tokens, mapping, "base");
            pt.alternateBase = resolveToken(tokens, mapping, "alternateBase");
            pt.surface = resolveToken(tokens, mapping, "surface");
            pt.text = resolveToken(tokens, mapping, "text");
            pt.subtext = resolveToken(tokens, mapping, "subtext");
            pt.button = resolveToken(tokens, mapping, "button");
            pt.buttonText = resolveToken(tokens, mapping, "buttonText");
            pt.accent = resolveToken(tokens, mapping, "accent");
            pt.highlightedText = resolveToken(tokens, mapping, "highlightedText");
            pt.link = resolveToken(tokens, mapping, "link");
            pt.toolTipBase = resolveToken(tokens, mapping, "toolTipBase");
            pt.toolTipText = resolveToken(tokens, mapping, "toolTipText");
            pt.border = resolveToken(tokens, mapping, "border");
            pt.disabledText = resolveToken(tokens, mapping, "disabledText");

            ThemeEntry entry;
            entry.schemaVersion = schemaVersion;
            entry.id = id;
            entry.category = QStringLiteral("Preset Themes");
            entry.subcategory = subcategory;
            entry.source = QStringLiteral("preset");
            if (variants.size() > 1) {
                entry.family = family;
                entry.variant = variantName;
                entry.displayName = variantName.isEmpty() ? family : variantName;
            } else {
                entry.displayName = family;
            }
            entry.license = license;
            entry.upstreamUrl = repo;
            entry.revision = revision;
            entry.author = attribution;
            entry.isDark = isDark;
            entry.followsSystemPalette = followsSystemPalette;
            entry.baseStyle = v.value(QStringLiteral("baseStyle")).toString(rootBaseStyle).trimmed();
            entry.widgetStyle = v.value(QStringLiteral("widgetStyle")).toString(rootWidgetStyle).trimmed().toLower();
            entry.qssResource = v.value(QStringLiteral("qssResource")).toString(rootQssResource).trimmed();
            entry.description = QStringLiteral("%1 (%2)").arg(
                variants.size() > 1 ? family + QStringLiteral(" ") + variantName : family,
                license.isEmpty() ? QStringLiteral("Upstream palette") : license);
            if (!followsSystemPalette)
                entry.swatches = {pt.window, pt.surface, pt.accent, pt.text};
            else {
                const auto systemPalette = QGuiApplication::palette();
                entry.swatches = {systemPalette.color(QPalette::Window), systemPalette.color(QPalette::Base),
                                  systemPalette.color(QPalette::Accent), systemPalette.color(QPalette::Text)};
            }
            const auto previewSwatches = root.value(QStringLiteral("previewSwatches")).toArray();
            if (!previewSwatches.isEmpty() && previewSwatches.size() <= 6) {
                QVector<QColor> colors;
                for (const auto &value : previewSwatches) {
                    if (const QColor color(value.toString()); color.isValid())
                        colors.append(color);
                }
                if (colors.size() == previewSwatches.size())
                    entry.swatches = colors;
            }
            const auto foreground = root.value(QStringLiteral("foreground")).toObject();
            entry.foregroundModeParam = foreground.value(QStringLiteral("modeParam")).toString();
            entry.foregroundColorParam = foreground.value(QStringLiteral("colorParam")).toString();
            entry.parameters = v.contains(QStringLiteral("parameters"))
                ? parseParameters(v.value(QStringLiteral("parameters")).toArray())
                : rootParams;
            entry.background = v.contains(QStringLiteral("background"))
                ? parseBackground(v.value(QStringLiteral("background")).toObject())
                : rootBg;
            entry.windowEffects = v.contains(QStringLiteral("windowEffects"))
                ? parseWindowEffects(v.value(QStringLiteral("windowEffects")).toObject())
                : rootFx;
            entry.widgetMaterial = v.contains(widgetMaterialKey)
                ? parseWidgetMaterial(v.value(widgetMaterialKey), id)
                : rootWidgetMaterial;

            s_records.append({std::move(entry), followsSystemPalette ? QPalette() : PaletteBuilder::build(pt)});
        }
    }
    return s_records;
}

} // namespace

QVector<ThemeEntry> PresetCatalog::listPresets()
{
    const auto records = loadAllRecords();
    QVector<ThemeEntry> out;
    out.reserve(records.size());
    for (const auto &r : records)
        out.append(r.entry);
    return out;
}

bool PresetCatalog::buildPalette(const QString &presetId, QPalette *paletteOut, bool *isDarkOut)
{
    const auto records = loadAllRecords();
    for (const auto &r : records) {
        if (r.entry.id == presetId) {
            if (paletteOut)
                *paletteOut = r.entry.followsSystemPalette ? QPalette() : r.palette;
            if (isDarkOut)
                *isDarkOut = r.entry.isDark;
            return true;
        }
    }
    return false;
}
