#include "ModernWidgetStyle.h"

#include <QAbstractSlider>
#include <QApplication>
#include <QFrame>
#include <QPainter>
#include <QScrollBar>
#include <QStyleOption>
#include <QStyleOptionSlider>
#include <QWidget>

namespace {

constexpr int kSplitterHitWidth = 6;
constexpr qreal kSplitterIdleThickness = 1.0;
constexpr qreal kSplitterActiveThickness = 4.0;

constexpr int kScrollBarExtent = 10;
constexpr int kScrollBarMinSliderLength = 24;
constexpr qreal kScrollBarTrackMargin = 2.0;

bool isSplitterHandle(const QWidget *widget)
{
    return widget && widget->inherits("QSplitterHandle");
}

qreal uiScaleFactor()
{
    const QVariant value = qApp ? qApp->property("dcUiScale") : QVariant();
    return (value.isValid() && value.toReal() > 0.0) ? value.toReal() : 1.0;
}

} // namespace

ModernWidgetStyle::ModernWidgetStyle(QStyle *base)
    : QProxyStyle(base)
{
    setObjectName(QStringLiteral("modern"));
}

QPalette::ColorGroup ModernWidgetStyle::effectiveColorGroup(const QStyleOption &option)
{
    if (!option.state.testFlag(State_Enabled))
        return QPalette::Disabled;
    return option.state.testFlag(State_Active) ? QPalette::Active : QPalette::Inactive;
}

QColor ModernWidgetStyle::effectiveAccentColor(const QPalette &palette, QPalette::ColorGroup group)
{
    const QColor accent = palette.color(group, QPalette::Accent);
    if (accent.isValid() && accent.alpha() > 0)
        return accent;
    return palette.color(group, QPalette::Highlight);
}

QColor ModernWidgetStyle::blendColor(const QColor &a, const QColor &b, qreal amount)
{
    const qreal t = qBound(0.0, amount, 1.0);
    return QColor::fromRgbF(
        a.redF() + (b.redF() - a.redF()) * t,
        a.greenF() + (b.greenF() - a.greenF()) * t,
        a.blueF() + (b.blueF() - a.blueF()) * t,
        a.alphaF() + (b.alphaF() - a.alphaF()) * t);
}

QColor ModernWidgetStyle::withAlpha(QColor color, qreal alpha)
{
    color.setAlphaF(qBound(0.0, alpha, 1.0));
    return color;
}

void ModernWidgetStyle::polish(QWidget *widget)
{
    QProxyStyle::polish(widget);
    if (!widget)
        return;
    if (isSplitterHandle(widget) && !widget->testAttribute(Qt::WA_Hover)) {
        widget->setProperty("dcModernSplitterHover", true);
        widget->setAttribute(Qt::WA_Hover, true);
    }
    if (qobject_cast<QScrollBar *>(widget) && !widget->testAttribute(Qt::WA_Hover)) {
        widget->setProperty("dcModernScrollHover", true);
        widget->setAttribute(Qt::WA_Hover, true);
    }
}

void ModernWidgetStyle::unpolish(QWidget *widget)
{
    if (!widget)
        return;
    if (widget->property("dcModernSplitterHover").toBool()) {
        widget->setAttribute(Qt::WA_Hover, false);
        widget->setProperty("dcModernSplitterHover", {});
    }
    if (widget->property("dcModernScrollHover").toBool()) {
        widget->setAttribute(Qt::WA_Hover, false);
        widget->setProperty("dcModernScrollHover", {});
    }
    QProxyStyle::unpolish(widget);
}

int ModernWidgetStyle::pixelMetric(PixelMetric metric, const QStyleOption *option,
                                   const QWidget *widget) const
{
    switch (metric) {
    case PM_SplitterWidth:
        return kSplitterHitWidth;
    case PM_ScrollBarExtent:
        return kScrollBarExtent;
    case PM_ScrollBarSliderMin:
        return kScrollBarMinSliderLength;
    default:
        break;
    }
    return QProxyStyle::pixelMetric(metric, option, widget);
}

QRect ModernWidgetStyle::computeScrollBarSubControl(const QStyleOptionSlider &sb, SubControl subControl,
                                                    const QWidget *widget) const
{
    // Collapse step arrow buttons so the entire scrollbar length is usable track.
    if (subControl == SC_ScrollBarAddLine || subControl == SC_ScrollBarSubLine)
        return {};

    const QRect rect = sb.rect;
    if (rect.isEmpty())
        return {};

    if (subControl == SC_ScrollBarGroove)
        return rect;

    const bool horizontal = sb.orientation == Qt::Horizontal;
    const int totalLen = horizontal ? rect.width() : rect.height();
    const int minSlider = qMax(12, qMin(totalLen, pixelMetric(PM_ScrollBarSliderMin, &sb, widget)));
    const qint64 span = qint64(sb.maximum) - qint64(sb.minimum);
    int sliderLen = totalLen;
    int sliderStart = 0;

    if (span > 0 && totalLen > 0) {
        const qreal ratio = qreal(sb.pageStep) / qreal(span + sb.pageStep);
        sliderLen = qBound(minSlider, qRound(totalLen * ratio), totalLen);
        const int maxOffset = qMax(0, totalLen - sliderLen);
        const int rawPos = sliderPositionFromValue(sb.minimum, sb.maximum, sb.sliderPosition,
                                                   maxOffset, sb.upsideDown);
        sliderStart = qBound(0, rawPos, maxOffset);
    }

    QRect slider;
    QRect subPage;
    QRect addPage;
    if (horizontal) {
        slider = QRect(rect.left() + sliderStart, rect.top(), sliderLen, rect.height());
        if (sb.upsideDown) {
            subPage = QRect(slider.right() + 1, rect.top(), qMax(0, rect.right() - slider.right()), rect.height());
            addPage = QRect(rect.left(), rect.top(), qMax(0, slider.left() - rect.left()), rect.height());
        } else {
            subPage = QRect(rect.left(), rect.top(), qMax(0, slider.left() - rect.left()), rect.height());
            addPage = QRect(slider.right() + 1, rect.top(), qMax(0, rect.right() - slider.right()), rect.height());
        }
        // Respect RTL layout direction for horizontal scrollbars.
        slider = visualRect(sb.direction, rect, slider);
        subPage = visualRect(sb.direction, rect, subPage);
        addPage = visualRect(sb.direction, rect, addPage);
    } else {
        slider = QRect(rect.left(), rect.top() + sliderStart, rect.width(), sliderLen);
        if (sb.upsideDown) {
            subPage = QRect(rect.left(), slider.bottom() + 1, rect.width(), qMax(0, rect.bottom() - slider.bottom()));
            addPage = QRect(rect.left(), rect.top(), rect.width(), qMax(0, slider.top() - rect.top()));
        } else {
            subPage = QRect(rect.left(), rect.top(), rect.width(), qMax(0, slider.top() - rect.top()));
            addPage = QRect(rect.left(), slider.bottom() + 1, rect.width(), qMax(0, rect.bottom() - slider.bottom()));
        }
    }

    switch (subControl) {
    case SC_ScrollBarSlider:
        return slider;
    case SC_ScrollBarSubPage:
        return subPage.isValid() && !subPage.isEmpty() ? subPage : QRect();
    case SC_ScrollBarAddPage:
        return addPage.isValid() && !addPage.isEmpty() ? addPage : QRect();
    default:
        break;
    }
    return QProxyStyle::subControlRect(CC_ScrollBar, &sb, subControl, widget);
}

QRect ModernWidgetStyle::subControlRect(ComplexControl control, const QStyleOptionComplex *option,
                                        SubControl subControl, const QWidget *widget) const
{
    if (control == CC_ScrollBar) {
        if (const auto *sb = qstyleoption_cast<const QStyleOptionSlider *>(option))
            return computeScrollBarSubControl(*sb, subControl, widget);
    }
    return QProxyStyle::subControlRect(control, option, subControl, widget);
}

QStyle::SubControl ModernWidgetStyle::hitTestComplexControl(ComplexControl control,
                                                            const QStyleOptionComplex *option,
                                                            const QPoint &pos,
                                                            const QWidget *widget) const
{
    if (control == CC_ScrollBar) {
        if (const auto *sb = qstyleoption_cast<const QStyleOptionSlider *>(option)) {
            if (!sb->rect.contains(pos))
                return SC_None;
            const QRect slider = computeScrollBarSubControl(*sb, SC_ScrollBarSlider, widget);
            if (!slider.isEmpty() && slider.contains(pos))
                return SC_ScrollBarSlider;
            const QRect subPage = computeScrollBarSubControl(*sb, SC_ScrollBarSubPage, widget);
            if (!subPage.isEmpty() && subPage.contains(pos))
                return SC_ScrollBarSubPage;
            const QRect addPage = computeScrollBarSubControl(*sb, SC_ScrollBarAddPage, widget);
            if (!addPage.isEmpty() && addPage.contains(pos))
                return SC_ScrollBarAddPage;
            return SC_ScrollBarGroove;
        }
    }
    return QProxyStyle::hitTestComplexControl(control, option, pos, widget);
}

void ModernWidgetStyle::drawModernSplitter(QPainter *painter, const QStyleOption &option) const
{
    if (!painter || option.rect.isEmpty())
        return;

    const bool enabled = option.state.testFlag(State_Enabled);
    // In Qt, QSplitterHandle sets State_Horizontal when the *QSplitter* is horizontal
    // (i.e. side-by-side panes separated by a vertical divider bar).
    const bool verticalBar = option.state.testFlag(State_Horizontal);
    const bool hovered = enabled && option.state.testFlag(State_MouseOver);
    const bool dragging = enabled && option.state.testFlag(State_Sunken);
    const bool active = hovered || dragging;

    const auto group = effectiveColorGroup(option);
    const qreal scale = uiScaleFactor();
    const qreal thickness = (active ? kSplitterActiveThickness : kSplitterIdleThickness) * qMax(1.0, scale >= 1.0 ? 1.0 : scale);

    QColor color;
    if (!enabled) {
        color = withAlpha(option.palette.color(QPalette::Disabled, QPalette::Mid),
                          isTranslucentSurface() ? 0.35 : 0.65);
    } else if (active) {
        color = effectiveAccentColor(option.palette, group);
        color.setAlphaF(group == QPalette::Inactive ? 0.72 : 1.0);
    } else {
        const QColor mid = option.palette.color(group, QPalette::Mid);
        color = isTranslucentSurface() ? withAlpha(mid, 0.45) : mid;
    }

    const QRectF bounds(option.rect);
    const qreal clampedThickness = verticalBar
        ? qMin(thickness, bounds.width())
        : qMin(thickness, bounds.height());
    const QRectF sash = verticalBar
        ? QRectF(bounds.center().x() - clampedThickness * 0.5, bounds.top(), clampedThickness, bounds.height())
        : QRectF(bounds.left(), bounds.center().y() - clampedThickness * 0.5, bounds.width(), clampedThickness);

    painter->save();
    painter->setRenderHint(QPainter::Antialiasing, false);
    painter->fillRect(sash, color);
    painter->restore();
}

void ModernWidgetStyle::drawModernScrollBar(QPainter *painter, const QStyleOptionSlider &sb,
                                            const QWidget *widget) const
{
    if (!painter || sb.rect.isEmpty())
        return;

    const auto group = effectiveColorGroup(sb);
    const bool enabled = group != QPalette::Disabled;
    const bool horizontal = sb.orientation == Qt::Horizontal;
    const bool hovered = enabled && sb.state.testFlag(State_MouseOver);
    const bool dragging = enabled && sb.state.testFlag(State_Sunken)
        && sb.activeSubControls.testFlag(SC_ScrollBarSlider);
    const bool thumbHovered = hovered && sb.activeSubControls.testFlag(SC_ScrollBarSlider);

    const QColor fg = sb.palette.color(group, QPalette::WindowText);
    const QColor mid = sb.palette.color(group, QPalette::Mid);
    const QColor accent = effectiveAccentColor(sb.palette, group);

    painter->save();
    painter->setRenderHint(QPainter::Antialiasing, true);

    // Subtle track only appears on hover/drag so resting panes stay quiet.
    if (hovered || dragging) {
        const QRectF groove = computeScrollBarSubControl(sb, SC_ScrollBarGroove, widget);
        const qreal inset = 1.0;
        const QRectF trackRect = groove.adjusted(inset, inset, -inset, -inset);
        const qreal trackRadius = qMin(trackRect.width(), trackRect.height()) * 0.5;
        painter->setPen(Qt::NoPen);
        painter->setBrush(withAlpha(mid, isTranslucentSurface() ? 0.14 : 0.18));
        painter->drawRoundedRect(trackRect, trackRadius, trackRadius);
    }

    const QRect sliderRect = computeScrollBarSubControl(sb, SC_ScrollBarSlider, widget);
    if (!sliderRect.isEmpty() && sb.maximum > sb.minimum) {
        const qreal crossMargin = hovered || dragging ? 1.5 : kScrollBarTrackMargin;
        const QRectF thumb = horizontal
            ? QRectF(sliderRect).adjusted(1.0, crossMargin, -1.0, -crossMargin)
            : QRectF(sliderRect).adjusted(crossMargin, 1.0, -crossMargin, -1.0);
        if (thumb.width() > 1.0 && thumb.height() > 1.0) {
            QColor thumbColor;
            if (!enabled) {
                thumbColor = withAlpha(mid, 0.25);
            } else if (dragging) {
                thumbColor = withAlpha(accent, group == QPalette::Inactive ? 0.70 : 0.92);
            } else if (thumbHovered) {
                thumbColor = withAlpha(blendColor(mid, fg, 0.45), group == QPalette::Inactive ? 0.60 : 0.78);
            } else if (hovered) {
                thumbColor = withAlpha(blendColor(mid, fg, 0.30), group == QPalette::Inactive ? 0.48 : 0.62);
            } else {
                thumbColor = withAlpha(blendColor(mid, fg, 0.20), group == QPalette::Inactive ? 0.32 : 0.44);
            }
            const qreal radius = qMin(thumb.width(), thumb.height()) * 0.5;
            painter->setPen(Qt::NoPen);
            painter->setBrush(thumbColor);
            painter->drawRoundedRect(thumb, radius, radius);
        }
    }

    painter->restore();
}

void ModernWidgetStyle::drawModernLine(QPainter *painter, const QStyleOption &option, bool horizontal) const
{
    if (!painter || option.rect.isEmpty())
        return;
    const auto group = effectiveColorGroup(option);
    const QColor color = withAlpha(option.palette.color(group, QPalette::Mid),
                                   isTranslucentSurface() ? 0.45 : 0.75);
    const QRectF bounds(option.rect);
    const QRectF line = horizontal
        ? QRectF(bounds.left(), bounds.center().y() - 0.5, bounds.width(), 1.0)
        : QRectF(bounds.center().x() - 0.5, bounds.top(), 1.0, bounds.height());
    painter->save();
    painter->fillRect(line, color);
    painter->restore();
}

void ModernWidgetStyle::drawPrimitive(PrimitiveElement element, const QStyleOption *option,
                                      QPainter *painter, const QWidget *widget) const
{
    if (option && element == PE_Frame) {
        if (const auto *frame = qstyleoption_cast<const QStyleOptionFrame *>(option)) {
            if (const auto *f = qobject_cast<const QFrame *>(widget)) {
                if (f->frameShape() == QFrame::HLine) {
                    drawModernLine(painter, *frame, true);
                    return;
                }
                if (f->frameShape() == QFrame::VLine) {
                    drawModernLine(painter, *frame, false);
                    return;
                }
            }
        }
    }
    QProxyStyle::drawPrimitive(element, option, painter, widget);
}

void ModernWidgetStyle::drawControl(ControlElement element, const QStyleOption *option,
                                    QPainter *painter, const QWidget *widget) const
{
    if (option && element == CE_Splitter) {
        drawModernSplitter(painter, *option);
        return;
    }
    QProxyStyle::drawControl(element, option, painter, widget);
}

void ModernWidgetStyle::drawComplexControl(ComplexControl control, const QStyleOptionComplex *option,
                                           QPainter *painter, const QWidget *widget) const
{
    if (option && control == CC_ScrollBar) {
        if (const auto *sb = qstyleoption_cast<const QStyleOptionSlider *>(option)) {
            drawModernScrollBar(painter, *sb, widget);
            return;
        }
    }
    QProxyStyle::drawComplexControl(control, option, painter, widget);
}
