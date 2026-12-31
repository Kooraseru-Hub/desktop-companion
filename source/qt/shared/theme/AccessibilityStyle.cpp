#include "AccessibilityStyle.h"
#include "DesktopIcon.h"

#include <QApplication>
#include <QPainter>
#include <QStyleOption>
#include <QTabBar>

namespace {
qreal uiScale()
{
    const auto value = qApp->property("dcUiScale");
    return value.isValid() ? value.toReal() : 1.0;
}
}

int AccessibilityStyle::pixelMetric(PixelMetric metric, const QStyleOption *option,
                                    const QWidget *widget) const
{
    const int value = QProxyStyle::pixelMetric(metric, option, widget);
    switch (metric) {
    case PM_LayoutLeftMargin: case PM_LayoutTopMargin:
    case PM_LayoutRightMargin: case PM_LayoutBottomMargin:
    case PM_LayoutHorizontalSpacing: case PM_LayoutVerticalSpacing:
    case PM_SmallIconSize: case PM_LargeIconSize: case PM_ButtonIconSize: case PM_ToolBarIconSize:
        return value > 0 ? DesktopIcon::scaledSize(QSize(value, value)).width() : value;
    case PM_IndicatorWidth: case PM_IndicatorHeight:
        return qMax(1, qRound(uiScale() * qMin(QProxyStyle::pixelMetric(PM_IndicatorWidth, option, widget),
                                               QProxyStyle::pixelMetric(PM_IndicatorHeight, option, widget))));
    case PM_ExclusiveIndicatorWidth: case PM_ExclusiveIndicatorHeight:
        return qMax(1, qRound(uiScale() * qMin(QProxyStyle::pixelMetric(PM_ExclusiveIndicatorWidth, option, widget),
                                               QProxyStyle::pixelMetric(PM_ExclusiveIndicatorHeight, option, widget))));
    case PM_ScrollBarExtent: case PM_ScrollBarSliderMin:
    case PM_SliderThickness: case PM_SliderLength:
    case PM_SplitterWidth:
    case PM_ButtonMargin: case PM_HeaderMargin:
        return value > 0 ? qMax(1, qRound(value * uiScale())) : value;
    default:
        return value;
    }
}

QRect AccessibilityStyle::subElementRect(SubElement element, const QStyleOption *option,
                                          const QWidget *widget) const
{
    const auto native = QProxyStyle::subElementRect(element, option, widget);
    if (!option || !qstyleoption_cast<const QStyleOptionButton *>(option))
        return native;

    const bool check = element == SE_CheckBoxContents || element == SE_CheckBoxIndicator;
    const bool radio = element == SE_RadioButtonContents || element == SE_RadioButtonIndicator;
    if (!check && !radio)
        return native;

    const auto area = option->rect;
    const int desired = pixelMetric(check ? PM_IndicatorWidth : PM_ExclusiveIndicatorWidth, option, widget);
    const int side = qMin(desired, qMin(area.width(), area.height()));
    const QRect indicator(area.left(), area.top() + (area.height() - side) / 2, side, side);
    if (element == SE_CheckBoxIndicator || element == SE_RadioButtonIndicator)
        return visualRect(option->direction, area, indicator);

    const int gap = qMax(4, pixelMetric(check ? PM_CheckBoxLabelSpacing : PM_RadioButtonLabelSpacing, option, widget));
    QRect contents = area;
    contents.setLeft(qMin(area.right() + 1, indicator.right() + gap + 1));
    return visualRect(option->direction, area, contents);
}

QSize AccessibilityStyle::sizeFromContents(ContentsType type, const QStyleOption *option,
                                           const QSize &contents, const QWidget *widget) const
{
    const auto native = QProxyStyle::sizeFromContents(type, option, contents, widget);
    switch (type) {
    case CT_TabBarTab: {
        const auto *tab = qstyleoption_cast<const QStyleOptionTab *>(option);
        if (!tab || (tab->shape != QTabBar::RoundedNorth && tab->shape != QTabBar::RoundedSouth))
            return native;
        const int padding = qRound(14 * uiScale());
        const int glyph = tab->icon.isNull() ? 0 : tab->iconSize.width() + 6;
        return native.expandedTo(QSize(tab->fontMetrics.horizontalAdvance(tab->text) + padding * 2 + glyph,
                                       tab->fontMetrics.height() + qRound(10 * uiScale())));
    }
    case CT_CheckBox: case CT_RadioButton: {
        const bool check = type == CT_CheckBox;
        const int side = pixelMetric(check ? PM_IndicatorWidth : PM_ExclusiveIndicatorWidth, option, widget);
        const int gap = qMax(4, pixelMetric(check ? PM_CheckBoxLabelSpacing : PM_RadioButtonLabelSpacing, option, widget));
        return native.expandedTo(QSize(contents.width() + side + gap, qMax(contents.height(), side) + 4));
    }
    case CT_PushButton: case CT_ToolButton: case CT_ComboBox: case CT_SpinBox: case CT_LineEdit:
        // Scale the control's minimum hit area independently of text metrics.
        return native.expandedTo(QSize(native.width(), qRound(24 * uiScale())));
    default:
        return native;
    }
}

void AccessibilityStyle::drawSelectionMarker(QPainter *painter, const QStyleOption &option)
{
    if (!qApp->property("dcDifferentiate").toBool() || !option.state.testFlag(State_Selected))
        return;
    const bool rtl = option.direction == Qt::RightToLeft;
    const int x = rtl ? option.rect.right() - 2 : option.rect.left() + 2;
    const int top = option.rect.top() + option.rect.height() / 4;
    const int bottom = option.rect.bottom() - option.rect.height() / 4;
    painter->save();
    painter->setPen(QPen(Qt::black, 3));
    painter->drawLine(x, top, x, bottom);
    painter->setPen(QPen(Qt::white, 1));
    painter->drawLine(x, top, x, bottom);
    painter->restore();
}

void AccessibilityStyle::drawControl(ControlElement element, const QStyleOption *option,
                                     QPainter *painter, const QWidget *widget) const
{
    if (element == CE_CheckBox || element == CE_RadioButton)
        QCommonStyle::drawControl(element, option, painter, widget);
    else
        QProxyStyle::drawControl(element, option, painter, widget);
    if (element == CE_ItemViewItem && option)
        drawSelectionMarker(painter, *option);
}
