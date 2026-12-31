#pragma once

#include <QProxyStyle>

class AccessibilityStyle : public QProxyStyle
{
public:
    explicit AccessibilityStyle(QStyle *base) : QProxyStyle(base) {}
    void drawControl(ControlElement element, const QStyleOption *option, QPainter *painter,
                     const QWidget *widget = nullptr) const override;
    static void drawSelectionMarker(QPainter *painter, const QStyleOption &option);
    QRect subElementRect(SubElement element, const QStyleOption *option,
                         const QWidget *widget = nullptr) const override;
    int pixelMetric(PixelMetric metric, const QStyleOption *option = nullptr,
                    const QWidget *widget = nullptr) const override;
    QSize sizeFromContents(ContentsType type, const QStyleOption *option, const QSize &contents,
                           const QWidget *widget = nullptr) const override;
};
