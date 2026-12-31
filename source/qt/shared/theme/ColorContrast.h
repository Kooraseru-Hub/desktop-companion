#pragma once

#include <QColor>
#include <QString>
#include <cmath>

namespace ColorContrast {

inline QColor over(const QColor &foreground, const QColor &opaqueBackground, qreal opacity = 1)
{
    const qreal a = qBound(0.0, foreground.alphaF() * opacity, 1.0);
    return QColor::fromRgbF(
        opaqueBackground.redF() + (foreground.redF() - opaqueBackground.redF()) * a,
        opaqueBackground.greenF() + (foreground.greenF() - opaqueBackground.greenF()) * a,
        opaqueBackground.blueF() + (foreground.blueF() - opaqueBackground.blueF()) * a);
}

inline qreal luminance(const QColor &color)
{
    const auto linear = [](qreal value) {
        return value <= 0.04045 ? value / 12.92 : std::pow((value + 0.055) / 1.055, 2.4);
    };
    return 0.2126 * linear(color.redF()) + 0.7152 * linear(color.greenF()) + 0.0722 * linear(color.blueF());
}

inline qreal ratio(const QColor &a, const QColor &b)
{
    const auto x = luminance(a);
    const auto y = luminance(b);
    return (qMax(x, y) + 0.05) / (qMin(x, y) + 0.05);
}

inline QString displayRatio(qreal ratio)
{
    return QString::number(std::floor(ratio * 100.0) / 100.0, 'f', 2);
}

inline QColor bestForeground(const QColor &background)
{
    const QColor white(Qt::white);
    const QColor black(Qt::black);
    return ratio(white, background) >= ratio(black, background) ? white : black;
}

} // namespace ColorContrast
