#include "MaterialStyle.h"

#include "AccessibilityStyle.h"
#include "BackdropWidget.h"
#include "ColorContrast.h"

#include <QApplication>
#include <QCoreApplication>
#include <QEvent>
#include <algorithm>

#include <QAbstractButton>
#include <QAbstractItemView>
#include <QAbstractScrollArea>
#include <QAbstractSpinBox>
#include <QComboBox>
#include <QFrame>
#include <QHeaderView>
#include <QLineEdit>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QPlainTextEdit>
#include <QScrollArea>
#include <QSlider>
#include <QStyleOption>
#include <QTabBar>
#include <QTableView>
#include <QTextBrowser>

namespace {

QColor withAlpha(QColor color, qreal opacity)
{
    color.setAlphaF(qBound(0.0, opacity, 1.0));
    return color;
}

QColor mix(const QColor &a, const QColor &b, qreal amount)
{
    return QColor::fromRgbF(a.redF() + (b.redF() - a.redF()) * amount,
                            a.greenF() + (b.greenF() - a.greenF()) * amount,
                            a.blueF() + (b.blueF() - a.blueF()) * amount);
}

QPalette::ColorGroup colorGroup(const QStyleOption &option)
{
    if (!option.state.testFlag(QStyle::State_Enabled))
        return QPalette::Disabled;
    return option.state.testFlag(QStyle::State_Active) ? QPalette::Active : QPalette::Inactive;
}

bool supportsHover(const QWidget *widget)
{
    return qobject_cast<const QAbstractButton *>(widget) || qobject_cast<const QAbstractSpinBox *>(widget)
        || qobject_cast<const QComboBox *>(widget) || qobject_cast<const QLineEdit *>(widget)
        || qobject_cast<const QSlider *>(widget) || qobject_cast<const QTabBar *>(widget)
        || qobject_cast<const QHeaderView *>(widget);
}

bool needsReadableBacking(const QAbstractScrollArea *view)
{
    return qobject_cast<const QPlainTextEdit *>(view)
        || qobject_cast<const QTextBrowser *>(view)
        || qobject_cast<const QTableView *>(view);
}

} // namespace

MaterialStyle::MaterialStyle(QStyle *base)
    : ModernWidgetStyle(base)
{
    setObjectName(QStringLiteral("material"));
}

const MaterialStyle *MaterialStyle::fromStyle(const QStyle *style)
{
    while (style) {
        if (const auto *material = dynamic_cast<const MaterialStyle *>(style))
            return material;
        const auto *proxy = dynamic_cast<const QProxyStyle *>(style);
        style = proxy ? proxy->baseStyle() : nullptr;
    }
    return nullptr;
}

void MaterialStyle::setMaterial(const ThemeWidgetMaterial &material, const ResolvedBackground &background,
                                const QString &renderer, qreal edgeGloss, qreal hoverResponse)
{
    m_material = material;
    m_backingTint = background.solidColor;
    m_specularColor = background.specularColor.isValid() ? background.specularColor : QColor(Qt::white);
    m_controlOpacity = background.controlOpacity;
    m_gloss = material.specular;
    m_edgeGloss = qBound(0.0, edgeGloss, 1.0);
    m_hoverResponse = qBound(0.0, hoverResponse, 1.0);
    Q_UNUSED(renderer);
    m_optics.setBackend(OpticalTiles::Backend::Gpu);
    m_estimateContrast = background.compositorOwnsMaterial || background.opacity < 1
        || background.type != QStringLiteral("solid");
    for (auto *widget : QApplication::allWidgets())
        if (widget->style() == QApplication::style() && qobject_cast<QLineEdit *>(widget))
            updateInputPalette(widget);
}

void MaterialStyle::polish(QWidget *widget)
{
    ModernWidgetStyle::polish(widget);
    if (!widget)
        return;
    if (qobject_cast<QLineEdit *>(widget)) {
        widget->installEventFilter(this);
        updateInputPalette(widget);
    }
    if (auto *view = qobject_cast<QAbstractScrollArea *>(widget); view
        && view->window() && view->window()->windowType() != Qt::Popup
        && (widget->property("dcMaterialScrollPane").toBool()
            || qobject_cast<QAbstractItemView *>(widget)
            || qobject_cast<QScrollArea *>(widget)
            || qobject_cast<QPlainTextEdit *>(widget)
            || qobject_cast<QTextBrowser *>(widget))) {
        auto *viewport = view->viewport();
        if (viewport && !viewport->property("dcMaterialViewportRole").isValid()) {
            viewport->setProperty("dcMaterialViewportPalette", viewport->palette());
            viewport->setProperty("dcMaterialViewportRole", static_cast<int>(viewport->backgroundRole()));
            view->setProperty("dcMaterialFrameStyle", view->frameStyle());
            viewport->setProperty("dcMaterialViewportExplicitPalette", viewport->testAttribute(Qt::WA_SetPalette));
            viewport->setProperty("dcMaterialViewportAutoFill", viewport->autoFillBackground());
            if (auto *itemView = qobject_cast<QAbstractItemView *>(view)) {
                viewport->setProperty("dcMaterialViewportHover", viewport->testAttribute(Qt::WA_Hover));
                viewport->setAttribute(Qt::WA_Hover, true);
                itemView->setMouseTracking(true);
            }
            QPalette palette = viewport->palette();
            if (needsReadableBacking(view)) {
                // Keep dense text editors, article readers, and tables legible over translucent windows
                // without bright double-painted stripes.
                const QColor base = palette.color(QPalette::Base);
                palette.setColor(QPalette::Base, withAlpha(base, 0.22));
                palette.setColor(QPalette::AlternateBase, Qt::transparent);
                viewport->setAutoFillBackground(true);
                viewport->setPalette(palette);
                viewport->setBackgroundRole(QPalette::Base);
            } else {
                // Leave single-column lists and layout scroll areas clear so they inherit the window coat.
                palette.setColor(QPalette::AlternateBase, Qt::transparent);
                viewport->setAutoFillBackground(false);
                viewport->setPalette(palette);
                viewport->setBackgroundRole(QPalette::AlternateBase);
            }
            view->setFrameShape(QFrame::NoFrame);
        }
    }
    if (supportsHover(widget) && !widget->testAttribute(Qt::WA_Hover)) {
        widget->setProperty("dcMaterialHover", true);
        widget->setAttribute(Qt::WA_Hover);
    }
}

void MaterialStyle::unpolish(QWidget *widget)
{
    if (!widget)
        return;
    if (qobject_cast<QLineEdit *>(widget))
        widget->removeEventFilter(this);
    const auto inputPalette = widget->property("dcOriginalInputPalette");
    if (inputPalette.isValid()) {
        widget->setProperty("dcOriginalInputPalette", {});
        widget->setPalette(inputPalette.value<QPalette>());
    }
    if (widget->property("dcMaterialHover").toBool()) {
        widget->setAttribute(Qt::WA_Hover, false);
        widget->setProperty("dcMaterialHover", {});
    }
    if (auto *view = qobject_cast<QAbstractScrollArea *>(widget)) {
        auto *viewport = view->viewport();
        if (viewport) {
            const auto role = viewport->property("dcMaterialViewportRole");
            if (role.isValid()) {
                viewport->setBackgroundRole(static_cast<QPalette::ColorRole>(role.toInt()));
                viewport->setPalette(viewport->property("dcMaterialViewportExplicitPalette").toBool()
                    ? viewport->property("dcMaterialViewportPalette").value<QPalette>() : QPalette());
                viewport->setAutoFillBackground(viewport->property("dcMaterialViewportAutoFill").toBool());
                if (viewport->property("dcMaterialViewportHover").isValid()) {
                    viewport->setAttribute(Qt::WA_Hover, viewport->property("dcMaterialViewportHover").toBool());
                    viewport->setProperty("dcMaterialViewportHover", {});
                }
                viewport->setProperty("dcMaterialViewportExplicitPalette", {});
                viewport->setProperty("dcMaterialViewportAutoFill", {});
                viewport->setProperty("dcMaterialViewportPalette", {});
                viewport->setProperty("dcMaterialViewportRole", {});
                view->setFrameStyle(view->property("dcMaterialFrameStyle").toInt());
                view->setProperty("dcMaterialFrameStyle", {});
            }
        }
    }
    ModernWidgetStyle::unpolish(widget);
}

bool MaterialStyle::eventFilter(QObject *object, QEvent *event)
{
    switch (event->type()) {
    case QEvent::FocusIn:
    case QEvent::FocusOut:
    case QEvent::Enter:
    case QEvent::Leave:
    case QEvent::EnabledChange:
        if (auto *edit = qobject_cast<QLineEdit *>(object))
            updateInputPalette(edit);
        break;
    default:
        break;
    }
    return ModernWidgetStyle::eventFilter(object, event);
}

void MaterialStyle::drawItemSelection(QPainter *painter, const QStyleOption &option) const
{
    const auto bounds = QRectF(option.rect).adjusted(1, 1, -1, -1);
    const auto group = colorGroup(option);
    const auto colors = surfaceColors(option, Surface::Selection, QStringLiteral("selection"));
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setBrush(withAlpha(colors.plate, colors.opacity));
    painter->setPen(Qt::NoPen);
    const auto border = borderColor(option, QStringLiteral("selection"));
    if (border.color.alpha() > 0)
        painter->setPen(QPen(border.color, 1.25));
    const qreal radius = m_material.cornerRadius * 0.65;
    painter->drawRoundedRect(bounds, radius, radius);
    painter->restore();
    AccessibilityStyle::drawSelectionMarker(painter, option);
}

void MaterialStyle::drawContainerBox(QPainter *painter, const QStyleOption &option, const QRectF &bounds,
                                     qreal cornerRadius, qreal fillAlpha) const
{
    if (!painter || bounds.isEmpty())
        return;
    const QRectF rect = bounds.adjusted(0.5, 0.5, -0.5, -0.5);
    const auto group = colorGroup(option);
    const QColor fg = option.palette.color(group, QPalette::WindowText);
    const QColor base = option.palette.color(group, QPalette::Base);
    const QColor mid = option.palette.color(group, QPalette::Mid);
    const qreal radius = qMin(cornerRadius, qMin(rect.width(), rect.height()) * 0.5);

    painter->save();
    painter->setRenderHint(QPainter::Antialiasing, true);
    painter->setBrush(withAlpha(mix(base, m_backingTint.isValid() ? m_backingTint : base, 0.25), fillAlpha));
    painter->setPen(QPen(withAlpha(mix(mid, fg, 0.14), 0.36), 1.0));
    painter->drawRoundedRect(rect, radius, radius);
    painter->restore();
}

ThemeControlColor MaterialStyle::stateColor(const QStyleOption &option, const QString &role,
                                             ElementChannel channel, const QString &action) const
{
    if (m_material.stateColors.isEmpty())
        return {};
    const auto state = option.state;
    const auto find = [&](ElementState candidate) -> ThemeControlColor {
        for (const auto &key : {action, role, QStringLiteral("all")}) {
            if (key.isEmpty())
                continue;
            const auto color = m_material.stateColors.constFind(elementStateKey(key, candidate, channel));
            if (color != m_material.stateColors.cend())
                return *color;
        }
        return {};
    };

    if (!state.testFlag(State_Enabled))
        return find(ElementState::Disabled);

    const std::pair<ElementState, bool> candidates[] = {
        {ElementState::Pressed, state.testFlag(State_Sunken)},
        {ElementState::Hovered, state.testFlag(State_MouseOver)},
        {ElementState::Focused, state.testFlag(State_HasFocus)},
        {ElementState::Selected, state.testAnyFlags(State_On | State_Selected)},
        {ElementState::Inactive, !state.testFlag(State_Active)},
        {ElementState::Normal, true},
    };
    for (const auto &[candidate, active] : candidates) {
        if (active) {
            const auto color = find(candidate);
            if (color.color.isValid())
                return color;
        }
    }
    return {};
}

ThemeControlColor MaterialStyle::borderColor(const QStyleOption &option, const QString &role,
                                              const QString &action) const
{
    const auto group = colorGroup(option);
    const bool focused = option.state.testFlags(State_Enabled | State_HasFocus | State_KeyboardFocusChange);
    if (focused) {
        QStyleOption focusedOption(option);
        focusedOption.state &= ~(State_MouseOver | State_Sunken);
        const auto border = stateColor(focusedOption, role, ElementChannel::Border, action);
        if (border.color.isValid() && !qApp->property("dcAlwaysFocus").toBool())
            return border;
        return controlColor(role, ControlColorSlot::Focus, option.palette.color(group, QPalette::Accent));
    }
    const auto border = stateColor(option, role, ElementChannel::Border, action);
    return border.color.isValid() ? border : ThemeControlColor{Qt::transparent, {}};
}

namespace {

QStyle::State sampleState(ElementState state)
{
    const auto normal = QStyle::State_Active | QStyle::State_Enabled;
    switch (state) {
    case ElementState::Normal: return normal;
    case ElementState::Hovered: return normal | QStyle::State_MouseOver;
    case ElementState::Pressed: return normal | QStyle::State_MouseOver | QStyle::State_Sunken;
    case ElementState::Focused: return normal | QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange;
    case ElementState::Selected: return normal | QStyle::State_On | QStyle::State_Selected;
    case ElementState::Disabled: return QStyle::State_Active;
    case ElementState::Inactive: return QStyle::State_Enabled;
    }
    return normal;
}

struct ElementKind {
    QString role;
    QString action;
    QPalette::ColorRole textRole;
    bool text;
};

ElementKind elementKind(const QString &key)
{
    if (key == QStringLiteral("primary") || key == QStringLiteral("destructive"))
        return {QStringLiteral("buttons"), key, QPalette::ButtonText, true};
    if (key == QStringLiteral("tabs") || key == QStringLiteral("selection"))
        return {key, {}, QPalette::WindowText, true};
    if (key == QStringLiteral("inputs") || key == QStringLiteral("menuSelection"))
        return {key, {}, QPalette::Text, true};
    if (key == QStringLiteral("toggles") || key == QStringLiteral("radio") || key == QStringLiteral("sliderTracks")
        || key == QStringLiteral("sliderThumbs"))
        return {key, {}, QPalette::Text, false};
    return {key, {}, QPalette::ButtonText, true};
}

} // namespace

ElementAppearance MaterialStyle::elementAppearance(const QString &key, ElementState state,
                                                    const QPalette &palette) const
{
    const auto kind = elementKind(key);
    const auto &role = kind.role;
    QStyleOption option;
    option.palette = palette;
    option.state = sampleState(state);
    const bool selected = state == ElementState::Selected || (role == QStringLiteral("menuSelection") && state == ElementState::Hovered) || (key == QStringLiteral("primary") && state != ElementState::Disabled);
    if (selected && role == QStringLiteral("selection"))
        option.state |= State_Selected;
    const auto surface = selected ? Surface::Selection : role == QStringLiteral("sliderThumbs") ? Surface::Thumb
        : (role == QStringLiteral("inputs") || !kind.text) ? Surface::Recess : Surface::Raised;
    const auto colors = surfaceColors(option, surface, role, kind.action);
    const auto border = borderColor(option, role, kind.action).color;
    const auto text = labelColor(option, surface, role, kind.textRole, kind.action).color;
    const auto backing = ColorContrast::over(colors.plate, colors.backing, colors.opacity);
    const bool indicator = role == QStringLiteral("toggles") || role == QStringLiteral("radio");
    const bool useText = kind.text || (indicator && selected);
    const auto ratio = useText ? ColorContrast::ratio(ColorContrast::over(text, backing), backing)
                               : ColorContrast::ratio(backing, colors.backing);
    return {colors.customFill.color.isValid() ? colors.customFill.color : colors.plate, text, border,
            ratio, state == ElementState::Disabled ? 0.0 : kind.text ? 4.5 : 3.0, m_estimateContrast};
}

void MaterialStyle::drawElementSample(QPainter *painter, const QString &key, ElementState state,
                                      const QWidget *widget) const
{
    const auto kind = elementKind(key);
    const auto &role = kind.role;
    const bool selected = state == ElementState::Selected || (role == QStringLiteral("menuSelection") && state == ElementState::Hovered) || (key == QStringLiteral("primary") && state != ElementState::Disabled);
    const auto surface = selected ? Surface::Selection : role == QStringLiteral("sliderThumbs") ? Surface::Thumb
        : (role == QStringLiteral("inputs") || !kind.text) ? Surface::Recess : Surface::Raised;
    QStyleOption option;
    option.initFrom(widget);
    option.state = sampleState(state);
    if (selected && role == QStringLiteral("selection"))
        option.state |= State_Selected;
    option.rect = widget->rect().adjusted(3, 2, -3, -2);
    if (role == QStringLiteral("selection")) {
        QStyleOptionViewItem item;
        static_cast<QStyleOption &>(item) = option;
        item.text = widget->accessibleName();
        item.features |= QStyleOptionViewItem::HasDisplay;
        item.displayAlignment = Qt::AlignCenter;
        drawControl(CE_ItemViewItem, &item, painter, widget);
        return;
    } else if (role == QStringLiteral("radio") || role == QStringLiteral("toggles")) {
        if (state == ElementState::Selected)
            option.state |= State_On;
        drawIndicator(painter, option, role == QStringLiteral("radio"));
    } else {
        drawSurface(painter, option, option.rect, surface, m_material.cornerRadius, role, kind.action);
    }
    if (kind.text) {
        const auto text = labelColor(option, surface, role, kind.textRole, kind.action);
        painter->setPen(text.color);
        painter->drawText(option.rect, Qt::AlignCenter, widget->accessibleName());
    }
}

ThemeControlColor MaterialStyle::controlColor(const QString &role, ControlColorSlot slot,
                                               const QColor &fallback, const QString &action) const
{
    for (const auto &key : {action, role, QStringLiteral("all")}) {
        const auto category = m_material.colors.constFind(key);
        if (category == m_material.colors.cend())
            continue;
        const auto value = category->constFind(slot);
        if (value != category->cend())
            return *value;
    }
    return {fallback, {}};
}

qreal MaterialStyle::elementResponse(const QString &role, ElementResponse state, const QString &action) const
{
    for (const auto &key : {action, role}) {
        const auto category = m_material.responses.constFind(key);
        if (category == m_material.responses.cend())
            continue;
        const auto value = category->constFind(state);
        if (value != category->cend())
            return *value;
    }
    return state == ElementResponse::Hover ? m_hoverResponse : m_material.pressResponse;
}

QColor MaterialStyle::effectiveElementColor(const ThemeParameter &parameter, const QPalette &palette) const
{
    const auto key = parameter.controlColorRole;
    const auto action = key == QStringLiteral("primary") || key == QStringLiteral("destructive") ? key : QString();
    const auto role = action.isEmpty() ? key : QStringLiteral("buttons");
    const auto slot = parameter.controlColorSlot;
    const bool input = role == QStringLiteral("inputs");
    const bool slider = role == QStringLiteral("sliderTracks");
    const bool toggle = role == QStringLiteral("toggles") || role == QStringLiteral("radio");
    const bool selected = role == QStringLiteral("selection") || role == QStringLiteral("menuSelection")
        || !action.isEmpty() || (slot == ControlColorSlot::Selection && !input && !slider && role != QStringLiteral("all"));
    const Surface surface = selected ? Surface::Selection : role == QStringLiteral("sliderThumbs") ? Surface::Thumb
        : (input || slider || toggle) ? Surface::Recess : Surface::Raised;
    QStyleOption option;
    option.palette = palette;
    option.state = State_Active | State_Enabled;
    if (slot == ControlColorSlot::Text)
        return labelColor(option, surface, role, input || toggle || role == QStringLiteral("menuSelection")
            ? QPalette::Text : role == QStringLiteral("selection") || role == QStringLiteral("tabs")
                ? QPalette::WindowText : QPalette::ButtonText, action).color;
    if (slot == ControlColorSlot::Focus || (slot == ControlColorSlot::Selection
        && (input || slider || role == QStringLiteral("all"))))
        return controlColor(role, slot, palette.color(input ? QPalette::Highlight : QPalette::Accent), action).color;
    const auto colors = surfaceColors(option, surface, role, action);
    return colors.customFill.color.isValid() ? colors.customFill.color : colors.plate;
}

MaterialStyle::SurfaceColors MaterialStyle::surfaceColors(const QStyleOption &option, Surface surface,
                                                          const QString &role, const QString &action) const
{
    const auto group = colorGroup(option);
    const auto &palette = option.palette;
    const bool enabled = group != QPalette::Disabled;
    const auto hoverAmount = elementResponse(role, ElementResponse::Hover, action);
    const auto pressAmount = elementResponse(role, ElementResponse::Press, action);
    const bool hovered = enabled && hoverAmount > 0 && option.state.testFlag(State_MouseOver);
    const bool pressed = enabled && pressAmount > 0 && option.state.testFlag(State_Sunken);
    const auto paletteAccent = palette.color(group, QPalette::Accent);
    const auto accent = controlColor(role, ControlColorSlot::Selection, paletteAccent).color;
    const auto foreground = palette.color(group, QPalette::WindowText);
    const auto window = ColorContrast::over(palette.color(group, QPalette::Window), QColor(Qt::black));
    const auto base = ColorContrast::over(palette.color(group, QPalette::Base), window);
    const auto backing = m_backingTint.isValid() ? ColorContrast::over(m_backingTint, window) : base;
    const auto button = palette.color(group, QPalette::Button);

    QColor fill;
    switch (surface) {
    case Surface::Recess: fill = mix(base, backing, 0.10); break;
    case Surface::Thumb: fill = mix(button, accent, 0.39); break;
    case Surface::Selection: fill = mix(button, accent, 0.31); break;
    case Surface::Raised: fill = mix(button, backing, 0.17); break;
    }
    auto customFill = controlColor(role, ControlColorSlot::Fill, {}, action);
    if (surface == Surface::Selection && action.isEmpty()) {
        // A category's selected color takes precedence over its ordinary fill.
        const auto category = m_material.colors.constFind(role);
        const auto selected = category == m_material.colors.cend()
            ? ThemeControlColor{} : category->value(ControlColorSlot::Selection);
        if (selected.color.isValid())
            customFill = selected;
        else if (category == m_material.colors.cend() || !category->contains(ControlColorSlot::Fill)) {
            const auto shared = controlColor(role, ControlColorSlot::Selection, {});
            if (shared.color.isValid())
                customFill = shared;
        }
    }
    const auto explicitFill = stateColor(option, role, ElementChannel::Background, action);
    const bool exactStateFill = explicitFill.color.isValid()
        && !explicitFill.parameterId.endsWith(QStringLiteral("_normal_background"));
    if (explicitFill.color.isValid())
        customFill = explicitFill;
    if (customFill.color.isValid())
        fill = mix(backing, customFill.color, customFill.color.alphaF());
    if (hovered && !exactStateFill)
        fill = mix(fill, foreground, 0.10 * hoverAmount);
    if (pressed && !exactStateFill) {
        const auto pressTint = customFill.color.isValid() ? foreground : accent;
        fill = mix(fill, pressTint, 0.30 * pressAmount);
    }

    const auto material = m_material.roles.constFind(role);
    qreal opacity = material != m_material.roles.cend() && material->enabled ? material->opacity : m_controlOpacity;
    if (!enabled && !explicitFill.color.isValid()) {
        fill = mix(fill, base, 0.52);
        opacity *= 0.63;
    }
    QColor plate = customFill.color.isValid() ? fill : mix(backing, fill, surface == Surface::Thumb ? 0.57 : 0.36);
    if (role == QStringLiteral("selection") && surface == Surface::Selection && !customFill.color.isValid()) {
        plate = mix(backing, ColorContrast::bestForeground(backing), 0.29);
        if (material == m_material.roles.cend() || !material->enabled)
            opacity = qMax(opacity, 0.82);
    }
    if (!customFill.color.isValid() && surface == Surface::Raised && foreground.lightnessF() > base.lightnessF())
        plate = mix(plate, foreground, 0.10 + (hovered ? 0.05 * hoverAmount : 0));
    return {plate, customFill.color.isValid() ? plate : accent, foreground, backing, customFill,
            qBound(0.0, opacity, 1.0)};
}

ThemeControlColor MaterialStyle::labelColor(const QStyleOption &option, Surface surface, const QString &role,
                                             QPalette::ColorRole paletteRole, const QString &action) const
{
    const auto group = colorGroup(option);
    const auto fallback = option.palette.color(group, paletteRole);
    auto text = m_accessibleContrast > 0 ? ThemeControlColor{}
        : stateColor(option, role, ElementChannel::Foreground, action);
    if (!text.color.isValid()) {
        if (group == QPalette::Disabled)
            return {fallback, {}};
        text = controlColor(role, ControlColorSlot::Text, fallback, action);
    }
    if (m_accessibleContrast > 0) {
        const auto colors = surfaceColors(option, surface, role, action);
        const auto background = ColorContrast::over(colors.plate, colors.backing, colors.opacity);
        if ((!text.parameterId.isEmpty() || colors.customFill.color.isValid()) && ColorContrast::ratio(ColorContrast::over(text.color, background), background) < m_accessibleContrast) {
            text = {ColorContrast::bestForeground(background), {}};
        }
    }
    return text;
}

QVector<ThemeContrastIssue> MaterialStyle::contrastIssues(const QPalette &palette, bool includeDefaults) const
{
    QVector<ThemeContrastIssue> issues;
    if (m_material.colors.isEmpty() && !includeDefaults)
        return issues;

    const auto add = [&](const QString &scope, const QString &pair, const ThemeControlColor &foreground,
                         const QColor &background, const QString &backgroundId, qreal minimum, bool estimate) {
        QStringList ids;
        if (!foreground.parameterId.isEmpty())
            ids.append(foreground.parameterId);
        if (!backgroundId.isEmpty() && !ids.contains(backgroundId))
            ids.append(backgroundId);
        if (ids.isEmpty() && !includeDefaults)
            return;
        const auto composited = ColorContrast::over(foreground.color, background);
        const auto ratio = ColorContrast::ratio(composited, background);
        if (ratio >= minimum && !includeDefaults)
            return;
        const auto existing = std::find_if(issues.begin(), issues.end(), [&](const auto &issue) {
            return issue.scope == scope && issue.pair == pair && issue.parameterIds == ids;
        });
        if (existing != issues.end()) {
            if (ratio < existing->ratio) {
                existing->ratio = ratio;
                existing->foreground = composited;
                existing->background = background;
            }
            return;
        }
        issues.append({scope, pair, ids, ratio, minimum, estimate, composited, background});
    };

    const auto tr = [](const char *text) { return QCoreApplication::translate("MaterialStyle", text); };
    const auto inspect = [&](const char *scope, const QString &role, Surface surface,
                             QPalette::ColorRole textRole, qreal textMinimum, const QString &action = {}) {
        for (auto interaction : {State_None, State_MouseOver, State_Sunken}) {
            QStyleOption option;
            option.palette = palette;
            option.state = State_Enabled | State_Active | interaction;
            const auto colors = surfaceColors(option, surface, role, action);
            const auto backing = ColorContrast::over(colors.plate, colors.backing, colors.opacity);
            if (textMinimum > 0) {
                const auto text = labelColor(option, surface, role, textRole, action);
                add(tr(scope), textMinimum == 3.0 ? tr("indicator and fill") : tr("text and fill"),
                    text, backing, colors.customFill.parameterId, textMinimum, m_estimateContrast);
            } else if (!colors.customFill.parameterId.isEmpty()) {
                add(tr(scope), tr("control and surrounding surface"), {backing, colors.customFill.parameterId},
                    colors.backing, {}, 3.0, m_estimateContrast);
            }
            if (role == QStringLiteral("sliderTracks")) {
                const auto progress = controlColor(role, ControlColorSlot::Selection, palette.color(QPalette::Accent));
                add(tr(scope), tr("progress and track"), {withAlpha(progress.color, 0.86 * progress.color.alphaF()),
                    progress.parameterId}, backing, colors.customFill.parameterId, 3.0, m_estimateContrast);
            }
            const auto focus = controlColor(role, ControlColorSlot::Focus, palette.color(QPalette::Accent));
            if (interaction == State_None && role != QStringLiteral("sliderTracks")
                && role != QStringLiteral("menuSelection")) {
                add(tr(scope), tr("focus outline and surrounding surface"), focus, colors.backing, {}, 3.0, m_estimateContrast);
            }
        }
    };
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Buttons"), QStringLiteral("buttons"), Surface::Raised, QPalette::ButtonText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Buttons"), QStringLiteral("buttons"), Surface::Selection, QPalette::ButtonText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Primary Actions"), QStringLiteral("buttons"), Surface::Selection, QPalette::ButtonText, 4.5, QStringLiteral("primary"));
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Destructive Actions"), QStringLiteral("buttons"), Surface::Selection, QPalette::ButtonText, 4.5, QStringLiteral("destructive"));
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Navigation Buttons"), QStringLiteral("navigation"), Surface::Raised, QPalette::ButtonText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Navigation Buttons"), QStringLiteral("navigation"), Surface::Selection, QPalette::ButtonText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Tabs"), QStringLiteral("tabs"), Surface::Raised, QPalette::WindowText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Tabs"), QStringLiteral("tabs"), Surface::Selection, QPalette::WindowText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Text Inputs"), QStringLiteral("inputs"), Surface::Recess, QPalette::Text, 4.5);
    const auto inputs = QStringLiteral("inputs");
    QStyleOption inputOption;
    inputOption.palette = palette;
    inputOption.state = State_Enabled | State_Active;
    const auto inputSurface = surfaceColors(inputOption, Surface::Recess, inputs);
    const auto inputBacking = ColorContrast::over(inputSurface.plate, inputSurface.backing, inputSurface.opacity);
    add(tr("Text Inputs"), tr("placeholder and fill"), {palette.color(QPalette::PlaceholderText), {}}, inputBacking,
        inputSurface.customFill.parameterId, 4.5, m_estimateContrast);

    const auto selection = controlColor(inputs, ControlColorSlot::Selection, palette.color(QPalette::Highlight));
    const auto selectionBacking = ColorContrast::over(selection.color, inputBacking);
    const auto selectedText = selectedInputText(palette.color(QPalette::HighlightedText), selection, inputBacking);
    add(tr("Text Inputs"), tr("selected text and selection"), {selectedText, {}}, selectionBacking,
        selection.parameterId, 4.5, m_estimateContrast && selection.color.alpha() != 255);
    const auto arrow = labelColor(inputOption, Surface::Recess, inputs, QPalette::ButtonText);
    add(tr("Text Inputs"), tr("arrow and fill"), arrow, inputBacking, inputSurface.customFill.parameterId, 3.0, m_estimateContrast);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Selection Indicators"), QStringLiteral("selection"), Surface::Selection, QPalette::WindowText, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Menu Selection"), QStringLiteral("menuSelection"), Surface::Selection, QPalette::Text, 4.5);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Checkboxes"), QStringLiteral("toggles"), Surface::Selection, QPalette::Text, 3.0);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Checkboxes"), QStringLiteral("toggles"), Surface::Recess, QPalette::Text, 0);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Radio Buttons"), QStringLiteral("radio"), Surface::Selection, QPalette::Text, 3.0);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Radio Buttons"), QStringLiteral("radio"), Surface::Recess, QPalette::Text, 0);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Slider Thumbs"), QStringLiteral("sliderThumbs"), Surface::Thumb, QPalette::Text, 0);
    inspect(QT_TRANSLATE_NOOP("MaterialStyle", "Slider Tracks"), QStringLiteral("sliderTracks"), Surface::Recess, QPalette::Text, 0);
    return issues;
}

QColor MaterialStyle::selectedInputText(const QColor &text, const ThemeControlColor &selection,
                                        const QColor &backing) const
{
    const auto target = m_accessibleContrast > 0 ? m_accessibleContrast : selection.parameterId.isEmpty() ? 4.5 : 0.0;
    const auto background = ColorContrast::over(selection.color, backing);
    if (ColorContrast::ratio(ColorContrast::over(text, background), background) < target)
        return ColorContrast::bestForeground(background);
    return text;
}

void MaterialStyle::updateInputPalette(QWidget *widget) const
{
    const auto original = widget->property("dcOriginalInputPalette");
    const auto explicitPalette = original.isValid() ? original.value<QPalette>() : widget->palette().resolve(QPalette());
    auto palette = explicitPalette.resolve(QApplication::palette(widget));
    bool changed = false;
    const auto role = QStringLiteral("inputs");
    for (const auto group : {QPalette::Active, QPalette::Inactive, QPalette::Disabled}) {
        QStyleOption option;
        option.palette = palette;
        option.state = group == QPalette::Disabled ? State_None : State_Enabled;
        if (group == QPalette::Active)
            option.state |= State_Active;
        if (widget->underMouse())
            option.state |= State_MouseOver;
        if (widget->hasFocus())
            option.state |= State_HasFocus;
        if (!widget->isEnabled())
            option.state &= ~State_Enabled;
        const auto text = labelColor(option, Surface::Recess, role, QPalette::Text);
        const auto selection = controlColor(role, ControlColorSlot::Selection, palette.color(group, QPalette::Highlight));
        const auto surface = surfaceColors(option, Surface::Recess, role);
        const auto backing = ColorContrast::over(surface.plate, surface.backing, surface.opacity);
        const auto selectedText = selectedInputText(palette.color(group, QPalette::HighlightedText), selection, backing);
        changed |= text.color != palette.color(group, QPalette::Text) || !selection.parameterId.isEmpty()
            || selectedText != palette.color(group, QPalette::HighlightedText);
        palette.setColor(group, QPalette::Text, text.color);
        palette.setColor(group, QPalette::Highlight, selection.color);
        palette.setColor(group, QPalette::HighlightedText, selectedText);
    }
    if (changed) {
        if (!original.isValid()) {
            auto saved = explicitPalette;
            if (!widget->testAttribute(Qt::WA_SetPalette))
                saved = QPalette();
            widget->setProperty("dcOriginalInputPalette", saved);
        }
        // Keep inherited roles live when the application palette changes.
        QPalette overrides = widget->property("dcOriginalInputPalette").value<QPalette>();
        const auto inherited = overrides.resolve(QApplication::palette(widget));
        for (const auto group : {QPalette::Active, QPalette::Inactive, QPalette::Disabled})
            for (const auto colorRole : {QPalette::Text, QPalette::Highlight, QPalette::HighlightedText})
                if (palette.color(group, colorRole) != inherited.color(group, colorRole))
                    overrides.setColor(group, colorRole, palette.color(group, colorRole));
        widget->setPalette(overrides);
    } else if (original.isValid()) {
        widget->setProperty("dcOriginalInputPalette", {});
        widget->setPalette(original.value<QPalette>());
    }
}

void MaterialStyle::drawSurface(QPainter *painter, const QStyleOption &option, const QRectF &bounds,
                                Surface surface, qreal cornerRadius, const QString &role, const QString &action) const
{
    const QRectF rect = bounds.adjusted(0.6, 0.6, -0.6, -0.6);
    if (rect.isEmpty())
        return;

    const auto group = colorGroup(option);
    const bool hovered = group != QPalette::Disabled && option.state.testFlag(State_MouseOver)
        && elementResponse(role, ElementResponse::Hover, action) > 0;
    const bool pressed = group != QPalette::Disabled && option.state.testFlag(State_Sunken)
        && elementResponse(role, ElementResponse::Press, action) > 0;
    const auto colors = surfaceColors(option, surface, role, action);
    const auto base = option.palette.color(group, QPalette::Base);
    const qreal activity = group == QPalette::Inactive ? 0.72 : 1.0;
    const auto overrides = m_material.roles.constFind(role);
    const bool custom = overrides != m_material.roles.cend() && overrides->enabled;
    if (custom && overrides->radius >= 0.0)
        cornerRadius = overrides->radius;

    const qreal radius = qMin(cornerRadius, qMin(rect.width(), rect.height()) * 0.5);
    QPainterPath shape;
    shape.addRoundedRect(rect, radius, radius);
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);

    {
        auto finish = surface == Surface::Selection ? OpticalTiles::Finish::Tinted
            : surface == Surface::Thumb || hovered ? OpticalTiles::Finish::Clear : OpticalTiles::Finish::Regular;
        if (custom) {
            if (overrides->finish == QStringLiteral("regular")) finish = OpticalTiles::Finish::Regular;
            else if (overrides->finish == QStringLiteral("clear")) finish = OpticalTiles::Finish::Clear;
            else if (overrides->finish == QStringLiteral("tinted")) finish = OpticalTiles::Finish::Tinted;
        }
        const auto dark = colors.foreground.lightnessF() > base.lightnessF();
        OpticalTiles::Track track;
        if (surface == Surface::Thumb) {
            if (const auto *slider = qstyleoption_cast<const QStyleOptionSlider *>(&option)) {
                track.orientation = slider->orientation;
                track.inverted = slider->upsideDown;
                track.thickness = qBound(4.0, bounds.height() * 0.27, 7.0);
                track.unfilled = mix(colors.plate, base, m_material.inputOpacity);
                track.filled = mix(track.unfilled, controlColor(QStringLiteral("sliderTracks"), ControlColorSlot::Selection, colors.accent).color, 0.86);
            }
        }
        const qreal scale = painter->device()->devicePixelRatioF();
        const QSize size(qRound(rect.width() * scale), qRound(rect.height() * scale));
        const auto tile = m_optics.tile(size, scale, radius, colors.plate, colors.accent, finish, dark, pressed,
            qBound(0.0, m_gloss * activity, 1.0),
            qBound(0.0, m_material.edgeStrength * m_edgeGloss * activity, 1.0),
            m_material.lightAngle, m_material.highlightSpread, m_material.edgeShade,
            qobject_cast<QWidget *>(option.styleObject), track);
        if (!tile.isNull()) {
            painter->setOpacity(painter->opacity() * colors.opacity);
            painter->drawImage(rect, tile);
        } else if (role == QStringLiteral("inputs")) {
            // Keep the editable field boundary visible during the optical renderer's asynchronous update.
            painter->setPen(Qt::NoPen);
            painter->setBrush(withAlpha(colors.plate, colors.opacity));
            painter->drawPath(shape);
        }
    }
    painter->restore();
    const auto border = borderColor(option, role, action);
    if (border.color.alpha() > 0) {
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing);
        painter->strokePath(shape, QPen(border.color, 1.25));
        painter->restore();
    }
}

void MaterialStyle::drawIndicator(QPainter *painter, const QStyleOption &option, bool radio) const
{
    const bool selected = option.state.testAnyFlags(State_On | State_NoChange);
    QRectF bounds(option.rect);
    bounds.adjust(0.5, 0.5, -0.5, -0.5);
    const auto side = qMin(bounds.width(), bounds.height());
    bounds = QRectF(bounds.center() - QPointF(side / 2, side / 2), QSizeF(side, side));
    drawSurface(painter, option, bounds, selected ? Surface::Selection : Surface::Recess,
                radio ? side / 2 : m_material.cornerRadius * 0.47,
                radio ? QStringLiteral("radio") : QStringLiteral("toggles"));
    if (!selected)
        return;

    const auto color = labelColor(option, Surface::Selection,
        radio ? QStringLiteral("radio") : QStringLiteral("toggles"), QPalette::Text).color;
    const auto center = bounds.center();
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing);
    painter->setPen(QPen(color, qMax(1.35, side * 0.11), Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
    if (radio) {
        painter->setPen(Qt::NoPen);
        painter->setBrush(color);
        painter->drawEllipse(center, side * 0.22, side * 0.22);
    } else if (option.state.testFlag(State_NoChange)) {
        painter->drawLine(center - QPointF(side * 0.24, 0), center + QPointF(side * 0.24, 0));
    } else {
        QPainterPath check(center + QPointF(-side * 0.25, 0));
        check.lineTo(center + QPointF(-side * 0.055, side * 0.20));
        check.lineTo(center + QPointF(side * 0.28, -side * 0.21));
        painter->drawPath(check);
    }
    painter->restore();
}

void MaterialStyle::drawPrimitive(PrimitiveElement element, const QStyleOption *option,
                                  QPainter *painter, const QWidget *widget) const
{
    if (option) {
        switch (element) {
        case PE_PanelLineEdit:
        case PE_FrameLineEdit:
            if (const auto *edit = qobject_cast<const QLineEdit *>(widget)) {
                if (element == PE_PanelLineEdit && edit->hasFrame()
                    && !qobject_cast<const QAbstractSpinBox *>(edit->parentWidget())
                    && !qobject_cast<const QComboBox *>(edit->parentWidget()))
                    drawSurface(painter, *option, option->rect, Surface::Recess, m_material.cornerRadius, QStringLiteral("inputs"));
                return;
            }
            break;
        case PE_IndicatorCheckBox:
        case PE_IndicatorItemViewItemCheck:
            drawIndicator(painter, *option, false);
            return;
        case PE_IndicatorRadioButton:
            drawIndicator(painter, *option, true);
            return;
        case PE_FrameTabWidget:
            drawContainerBox(painter, *option, option->rect, m_material.cornerRadius, 0.22);
            return;
        case PE_FrameTabBarBase:
            drawModernLine(painter, *option, true);
            return;
        case PE_FrameGroupBox:
            drawContainerBox(painter, *option, option->rect, m_material.cornerRadius, 0.16);
            return;
        case PE_Frame:
            if (const auto *f = qobject_cast<const QFrame *>(widget)) {
                if (f->frameShape() == QFrame::HLine) {
                    drawModernLine(painter, *option, true);
                    return;
                }
                if (f->frameShape() == QFrame::VLine) {
                    drawModernLine(painter, *option, false);
                    return;
                }
                if (f->frameShape() == QFrame::StyledPanel) {
                    drawContainerBox(painter, *option, option->rect, m_material.cornerRadius, 0.20);
                    return;
                }
            }
            break;
        case PE_PanelItemViewRow:
            if (const auto *item = qstyleoption_cast<const QStyleOptionViewItem *>(option);
                item && item->features.testFlag(QStyleOptionViewItem::Alternate)
                && !item->state.testAnyFlags(State_Selected | State_MouseOver)) {
                const QColor fg = item->palette.color(colorGroup(*item), QPalette::WindowText);
                painter->fillRect(item->rect, withAlpha(fg, 0.04));
            }
            return;
        case PE_PanelItemViewItem:
            return;
        case PE_PanelMenu: {
            const auto group = colorGroup(*option);
            const QColor base = option->palette.color(group, QPalette::Window);
            painter->save();
            painter->fillRect(option->rect, withAlpha(base, 0.94));
            painter->restore();
            return;
        }
        case PE_FrameMenu: {
            const auto group = colorGroup(*option);
            const QColor border = option->palette.color(group, QPalette::Mid);
            painter->save();
            painter->setPen(QPen(withAlpha(border, 0.65), 1.0));
            painter->setBrush(Qt::NoBrush);
            painter->drawRect(QRectF(option->rect).adjusted(0.5, 0.5, -0.5, -0.5));
            painter->restore();
            return;
        }
        default:
            break;
        }
    }
    ModernWidgetStyle::drawPrimitive(element, option, painter, widget);
}

void MaterialStyle::drawControl(ControlElement element, const QStyleOption *option,
                                QPainter *painter, const QWidget *widget) const
{
    switch (element) {
    case CE_PushButton:
        if (const auto *button = qstyleoption_cast<const QStyleOptionButton *>(option)) {
            const bool flat = button->features.testFlag(QStyleOptionButton::Flat);
            const bool selected = button->features.testFlag(QStyleOptionButton::DefaultButton)
                || option->state.testFlag(State_On);
            const auto intent = widget ? widget->property("dcButtonRole").toString() : QString();
            const bool navigation = intent == QStringLiteral("navigation");
            const auto role = navigation ? intent : QStringLiteral("buttons");
            const auto action = intent == QStringLiteral("primary") || intent == QStringLiteral("destructive")
                ? intent : QString();
            const bool emphasized = button->state.testFlag(State_Enabled)
                && (selected || intent == QStringLiteral("primary")
                    || (!action.isEmpty() && m_material.colors.contains(action)));
            const auto surface = emphasized ? Surface::Selection : Surface::Raised;
            if (!flat || emphasized || option->state.testAnyFlags(State_Sunken | State_HasFocus | State_MouseOver)) {
                const auto radius = m_material.cornerRadius * (navigation ? 1.35 : 1.0);
                drawSurface(painter, *button, button->rect, surface, radius, role, action);
            }
            QStyleOptionButton label(*button);
            label.rect = subElementRect(SE_PushButtonContents, button, widget);
            label.palette.setColor(colorGroup(label), QPalette::ButtonText,
                labelColor(label, surface, role, QPalette::ButtonText, action).color);
            QProxyStyle::drawControl(CE_PushButtonLabel, &label, painter, widget);
            if (button->features.testFlag(QStyleOptionButton::HasMenu)) {
                QStyleOption arrow(*button);
                const int extent = pixelMetric(PM_MenuButtonIndicator, button, widget);
                arrow.rect = visualRect(button->direction, button->rect,
                    QRect(button->rect.right() - extent - 4, button->rect.center().y() - extent / 2, extent, extent));
                QProxyStyle::drawPrimitive(PE_IndicatorArrowDown, &arrow, painter, widget);
            }
            return;
        }
        break;
    case CE_ComboBoxLabel:
        if (const auto *combo = qstyleoption_cast<const QStyleOptionComboBox *>(option)) {
            auto label = *combo;
            const auto text = labelColor(label, Surface::Recess, QStringLiteral("inputs"), QPalette::ButtonText);
            label.palette.setColor(colorGroup(label), QPalette::ButtonText, text.color);
            label.palette.setColor(colorGroup(label), QPalette::Text, text.color);
            QProxyStyle::drawControl(element, &label, painter, widget);
            return;
        }
        break;
    case CE_CheckBox:
    case CE_RadioButton:
        // The common layout routes its indicator through the proxy and retains native label metrics.
        QCommonStyle::drawControl(element, option, painter, widget);
        return;
    case CE_TabBarTab:
        if (const auto *tab = qstyleoption_cast<const QStyleOptionTab *>(option)) {
            const bool selected = tab->state.testFlag(State_Selected);
            const auto role = QStringLiteral("tabs");
            const auto surface = selected ? Surface::Selection : Surface::Raised;
            if (selected || tab->state.testAnyFlags(State_MouseOver | State_HasFocus)) {
                const QRect bounds = tab->rect.adjusted(2, 2, -2, -2);
                drawSurface(painter, *tab, bounds, surface, m_material.cornerRadius, role);
            }
            auto label = *tab;
            const auto text = labelColor(label, surface, role, QPalette::WindowText);
            if (!text.parameterId.isEmpty() || text.color != tab->palette.color(colorGroup(*tab), QPalette::WindowText)) {
                for (const auto colorRole : {QPalette::WindowText, QPalette::ButtonText, QPalette::Text})
                    label.palette.setColor(colorGroup(label), colorRole, text.color);
            }
            QCommonStyle::drawControl(CE_TabBarTabLabel, &label, painter, widget);
            return;
        }
        break;
    case CE_MenuItem:
        if (const auto *item = qstyleoption_cast<const QStyleOptionMenuItem *>(option);
            item && (item->menuItemType == QStyleOptionMenuItem::Normal
                || item->menuItemType == QStyleOptionMenuItem::SubMenu)) {
            const auto role = QStringLiteral("menuSelection");
            const bool selected = item->state.testFlags(State_Selected | State_Enabled);
            const auto surface = selected ? Surface::Selection : Surface::Raised;
            const bool styled = selected || stateColor(*item, role, ElementChannel::Background).color.isValid()
                || stateColor(*item, role, ElementChannel::Border).color.isValid();
            const auto textOverride = stateColor(*item, role, ElementChannel::Foreground);
            if (!styled && !textOverride.color.isValid())
                break;
            if (styled)
                drawSurface(painter, *item, item->rect.adjusted(3, 1, -3, -1), surface,
                            m_material.cornerRadius * 0.72, role);
            auto label = *item;
            const auto text = labelColor(label, surface, role, QPalette::Text);
            label.state &= ~State_Selected;
            label.palette.setColor(colorGroup(label), QPalette::Text, text.color);
            label.palette.setColor(colorGroup(label), QPalette::WindowText, text.color);
            QProxyStyle::drawControl(element, &label, painter, widget);
            return;
        }
        break;
    case CE_HeaderSection:
        if (const auto *header = qstyleoption_cast<const QStyleOptionHeader *>(option)) {
            const auto group = colorGroup(*header);
            const QColor base = header->palette.color(group, QPalette::Base);
            const QColor fg = header->palette.color(group, QPalette::WindowText);
            const QColor mid = header->palette.color(group, QPalette::Mid);
            const bool hovered = header->state.testFlag(State_MouseOver) && header->state.testFlag(State_Enabled);
            painter->save();
            painter->fillRect(header->rect, withAlpha(mix(base, fg, hovered ? 0.14 : 0.08), 0.52));
            painter->setPen(QPen(withAlpha(mid, 0.38), 1.0));
            if (header->orientation == Qt::Horizontal) {
                painter->drawLine(header->rect.left(), header->rect.bottom(), header->rect.right(), header->rect.bottom());
                painter->drawLine(header->rect.right(), header->rect.top() + 3, header->rect.right(), header->rect.bottom() - 3);
            } else {
                painter->drawLine(header->rect.right(), header->rect.top(), header->rect.right(), header->rect.bottom());
                painter->drawLine(header->rect.left() + 3, header->rect.bottom(), header->rect.right() - 3, header->rect.bottom());
            }
            painter->restore();
            return;
        }
        break;
    case CE_HeaderEmptyArea:
        if (const auto *header = qstyleoption_cast<const QStyleOptionHeader *>(option)) {
            const auto group = colorGroup(*header);
            const QColor base = header->palette.color(group, QPalette::Base);
            const QColor mid = header->palette.color(group, QPalette::Mid);
            painter->save();
            painter->fillRect(header->rect, withAlpha(base, 0.30));
            painter->setPen(QPen(withAlpha(mid, 0.35), 1.0));
            painter->drawLine(header->rect.left(), header->rect.bottom(), header->rect.right(), header->rect.bottom());
            painter->restore();
            return;
        }
        break;
    case CE_ItemViewItem:
        if (const auto *viewItem = qstyleoption_cast<const QStyleOptionViewItem *>(option)) {
            auto label = *viewItem;
            if (label.backgroundBrush.style() != Qt::NoBrush)
                painter->fillRect(label.rect, label.backgroundBrush);
            label.backgroundBrush = Qt::NoBrush;
            const auto group = colorGroup(label);
            const auto role = QStringLiteral("selection");
            if (label.state.testFlag(State_Selected)) {
                label.state &= ~(State_MouseOver | State_Sunken);
                drawItemSelection(painter, label);
            } else {
                const auto custom = stateColor(label, role, ElementChannel::Background);
                const auto border = borderColor(label, role);
                if (custom.color.isValid() || border.color.alpha() > 0) {
                    drawSurface(painter, label, label.rect, Surface::Raised, m_material.cornerRadius * 0.55, role);
                } else if (label.state.testFlags(State_MouseOver | State_Enabled)) {
                    const auto fg = label.palette.color(group, QPalette::WindowText);
                    painter->save();
                    painter->setRenderHint(QPainter::Antialiasing);
                    painter->setPen(Qt::NoPen);
                    const auto response = elementResponse(role, ElementResponse::Hover);
                    painter->setBrush(withAlpha(fg, 0.10 * response));
                    const qreal radius = m_material.cornerRadius * 0.55;
                    painter->drawRoundedRect(QRectF(label.rect).adjusted(1, 1, -1, -1), radius, radius);
                    painter->restore();
                }
            }
            if (label.state.testFlag(State_Selected) || stateColor(label, role, ElementChannel::Foreground).color.isValid()) {
                const auto color = labelColor(label, label.state.testFlag(State_Selected)
                    ? Surface::Selection : Surface::Raised, role, QPalette::WindowText);
                label.palette.setColor(group, QPalette::Text, color.color);
            }
            label.state &= ~(State_Selected | State_MouseOver | State_HasFocus);
            QCommonStyle::drawControl(element, &label, painter, widget);
            return;
        }
        break;
    default:
        break;
    }
    ModernWidgetStyle::drawControl(element, option, painter, widget);
}

void MaterialStyle::drawSlider(QPainter *painter, const QStyleOptionSlider &option, const QWidget *widget) const
{
    const QRectF handle = subControlRect(CC_Slider, &option, SC_SliderHandle, widget);
    const QRectF groove = subControlRect(CC_Slider, &option, SC_SliderGroove, widget);
    const bool horizontal = option.orientation == Qt::Horizontal;
    const qreal diameter = qMin(handle.width(), handle.height());
    const qreal thickness = qBound(4.0, diameter * 0.27, 7.0);

    if (option.subControls.testFlag(SC_SliderTickmarks)) {
        QStyleOptionSlider ticks(option);
        ticks.subControls = SC_SliderTickmarks;
        QProxyStyle::drawComplexControl(CC_Slider, &ticks, painter, widget);
    }
    if (option.subControls.testFlag(SC_SliderGroove) && !groove.isEmpty()) {
        QRectF track = horizontal
            ? QRectF(groove.left(), groove.center().y() - thickness / 2, groove.width(), thickness)
            : QRectF(groove.center().x() - thickness / 2, groove.top(), thickness, groove.height());
        drawSurface(painter, option, track, Surface::Recess, thickness / 2, QStringLiteral("sliderTracks"));

        QRectF fill = track.adjusted(0.9, 0.9, -0.9, -0.9);
        if (horizontal) {
            if (option.upsideDown) fill.setLeft(handle.center().x());
            else fill.setRight(handle.center().x());
        } else {
            if (option.upsideDown) fill.setTop(handle.center().y());
            else fill.setBottom(handle.center().y());
        }
        if (!fill.isEmpty()) {
            painter->save();
            painter->setRenderHint(QPainter::Antialiasing);
            painter->setPen(Qt::NoPen);
            const auto progress = controlColor(QStringLiteral("sliderTracks"), ControlColorSlot::Selection,
                option.palette.color(colorGroup(option), QPalette::Accent));
            painter->setBrush(withAlpha(progress.color, 0.86 * progress.color.alphaF()));
            painter->drawRoundedRect(fill, thickness / 2, thickness / 2);
            painter->restore();
        }
    }
    if (option.subControls.testFlag(SC_SliderHandle) && diameter > 0) {
        auto thumb = option;
        if (!option.activeSubControls.testFlag(SC_SliderHandle))
            thumb.state &= ~(State_MouseOver | State_Sunken);
        const QRectF button(handle.center() - QPointF(diameter / 2, diameter / 2),
                            QSizeF(diameter, diameter));
        drawSurface(painter, thumb, button, Surface::Thumb, diameter / 2, QStringLiteral("sliderThumbs"));
    }
}

void MaterialStyle::drawSpinBox(QPainter *painter, const QStyleOptionSpinBox &option, const QWidget *widget) const
{
    if (option.frame && option.subControls.testFlag(SC_SpinBoxFrame))
        drawSurface(painter, option, option.rect, Surface::Recess, m_material.cornerRadius, QStringLiteral("inputs"));

    if (option.buttonSymbols == QAbstractSpinBox::NoButtons)
        return;
    const bool plusMinus = option.buttonSymbols == QAbstractSpinBox::PlusMinus;
    for (const auto sub : {SC_SpinBoxUp, SC_SpinBoxDown}) {
        if (!option.subControls.testFlag(sub))
            continue;
        const bool up = sub == SC_SpinBoxUp;
        const bool enabled = option.stepEnabled.testFlag(up ? QAbstractSpinBox::StepUpEnabled
                                                            : QAbstractSpinBox::StepDownEnabled);
        QStyleOption indicator(option);
        const QRect bounds = subControlRect(CC_SpinBox, &option, sub, widget);
        indicator.rect = QRect(bounds.center() - QPoint(4, 4), QSize(9, 9));
        if (!enabled)
            indicator.state &= ~State_Enabled;
        if (enabled && option.activeSubControls.testFlag(sub) && option.state.testFlag(State_MouseOver))
            drawSurface(painter, indicator, bounds.adjusted(1, 0, -1, 0), Surface::Raised, 4, QStringLiteral("inputs"));
        const auto glyph = plusMinus ? (up ? PE_IndicatorSpinPlus : PE_IndicatorSpinMinus)
                                     : (up ? PE_IndicatorArrowUp : PE_IndicatorArrowDown);
        const auto group = colorGroup(indicator);
        const auto arrow = labelColor(indicator, Surface::Recess, QStringLiteral("inputs"), QPalette::ButtonText);
        indicator.palette.setColor(group, QPalette::ButtonText, arrow.color);
        indicator.palette.setColor(group, QPalette::Text, arrow.color);
        indicator.palette.setColor(group, QPalette::WindowText, arrow.color);
        QProxyStyle::drawPrimitive(glyph, &indicator, painter, widget);
    }
}

void MaterialStyle::drawToolButton(QPainter *painter, const QStyleOptionToolButton &option, const QWidget *widget) const
{
    const auto role = QStringLiteral("buttons");
    const auto intent = widget ? widget->property("dcButtonRole").toString() : QString();
    const auto action = intent == QStringLiteral("primary") || intent == QStringLiteral("destructive")
        ? intent : QString();
    const auto main = subControlRect(CC_ToolButton, &option, SC_ToolButton, widget);
    const auto surface = option.state.testFlag(State_On) ? Surface::Selection : Surface::Raised;
    if (!option.state.testFlag(State_AutoRaise) || (!action.isEmpty() && m_material.colors.contains(action))
        || option.state.testAnyFlags(State_HasFocus | State_MouseOver | State_Sunken | State_On)) {
        drawSurface(painter, option, option.rect, surface, m_material.cornerRadius, role, action);
    }
    QStyleOptionToolButton label(option);
    label.rect = main;
    label.palette.setColor(colorGroup(label), QPalette::ButtonText,
        labelColor(label, surface, role, QPalette::ButtonText, action).color);
    QProxyStyle::drawControl(CE_ToolButtonLabel, &label, painter, widget);

    if (option.features.testAnyFlags(QStyleOptionToolButton::HasMenu | QStyleOptionToolButton::MenuButtonPopup)) {
        QStyleOption menu(option);
        menu.rect = subControlRect(CC_ToolButton, &option, SC_ToolButtonMenu, widget);
        if (menu.rect.isEmpty()) {
            const int width = pixelMetric(PM_MenuButtonIndicator, &option, widget);
            menu.rect = visualRect(option.direction, option.rect, QRect(main.right() - width + 1,
                                                                        main.bottom() - width + 1, width, width));
        }
        QProxyStyle::drawPrimitive(PE_IndicatorArrowDown, &menu, painter, widget);
    }
}

void MaterialStyle::drawComplexControl(ComplexControl control, const QStyleOptionComplex *option,
                                       QPainter *painter, const QWidget *widget) const
{
    switch (control) {
    case CC_Slider:
        if (const auto *slider = qstyleoption_cast<const QStyleOptionSlider *>(option)) {
            drawSlider(painter, *slider, widget);
            return;
        }
        break;
    case CC_ComboBox:
        if (const auto *combo = qstyleoption_cast<const QStyleOptionComboBox *>(option)) {
            if (combo->frame || !combo->editable)
                drawSurface(painter, *combo, combo->rect, Surface::Recess, m_material.cornerRadius, QStringLiteral("inputs"));
            if (combo->subControls.testFlag(SC_ComboBoxArrow)) {
                QStyleOption arrow(*combo);
                const auto center = subControlRect(CC_ComboBox, combo, SC_ComboBoxArrow, widget).center();
                arrow.rect = QRect(center - QPoint(5, 5), QSize(11, 11));
                const auto group = colorGroup(arrow);
                const auto text = labelColor(arrow, Surface::Recess, QStringLiteral("inputs"), QPalette::ButtonText);
                arrow.palette.setColor(group, QPalette::ButtonText, text.color);
                arrow.palette.setColor(group, QPalette::Text, text.color);
                arrow.palette.setColor(group, QPalette::WindowText, text.color);
                QProxyStyle::drawPrimitive(PE_IndicatorArrowDown, &arrow, painter, widget);
            }
            return;
        }
        break;
    case CC_SpinBox:
        if (const auto *spin = qstyleoption_cast<const QStyleOptionSpinBox *>(option)) {
            drawSpinBox(painter, *spin, widget);
            return;
        }
        break;
    case CC_ToolButton:
        if (const auto *button = qstyleoption_cast<const QStyleOptionToolButton *>(option)) {
            drawToolButton(painter, *button, widget);
            return;
        }
        break;
    case CC_GroupBox:
        if (const auto *box = qstyleoption_cast<const QStyleOptionGroupBox *>(option);
            box && box->subControls.testFlag(SC_GroupBoxFrame)
            && !box->features.testFlag(QStyleOptionFrame::Flat)) {
            const QRect frameRect = subControlRect(CC_GroupBox, box, SC_GroupBoxFrame, widget);
            drawContainerBox(painter, *box, frameRect, m_material.cornerRadius, 0.16);
            auto label = *box;
            label.subControls &= ~SC_GroupBoxFrame;
            QProxyStyle::drawComplexControl(control, &label, painter, widget);
            return;
        }
        break;
    default:
        break;
    }
    ModernWidgetStyle::drawComplexControl(control, option, painter, widget);
}
