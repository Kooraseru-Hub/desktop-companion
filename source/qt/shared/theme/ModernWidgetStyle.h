#pragma once

#include <QProxyStyle>

class QStyleOptionSlider;

/// Reusable opt-in modern widget style layer.
///
/// Provides VS Code-like native QSplitter sash rendering (1 logical px idle,
/// 4 logical px hovered/dragging, 6 logical px hit target, muted disabled) and
/// hit-test-verified minimalist scrollbars (horizontal/vertical, RTL, fractional DPR,
/// minimum thumb size, track-click paging).
///
/// Themes opt in explicitly via `"widgetStyle": "modern"` or by using a
/// `MaterialStyle` profile (which subclasses this style). System Theme and
/// classic/retro themes never receive this layer automatically.
class ModernWidgetStyle : public QProxyStyle
{
public:
    explicit ModernWidgetStyle(QStyle *base);

    void polish(QWidget *widget) override;
    void unpolish(QWidget *widget) override;

    int pixelMetric(PixelMetric metric, const QStyleOption *option = nullptr,
                    const QWidget *widget = nullptr) const override;
    QRect subControlRect(ComplexControl control, const QStyleOptionComplex *option,
                         SubControl subControl, const QWidget *widget = nullptr) const override;
    SubControl hitTestComplexControl(ComplexControl control, const QStyleOptionComplex *option,
                                     const QPoint &pos, const QWidget *widget = nullptr) const override;

    void drawPrimitive(PrimitiveElement element, const QStyleOption *option, QPainter *painter,
                       const QWidget *widget = nullptr) const override;
    void drawControl(ControlElement element, const QStyleOption *option, QPainter *painter,
                     const QWidget *widget = nullptr) const override;
    void drawComplexControl(ComplexControl control, const QStyleOptionComplex *option, QPainter *painter,
                            const QWidget *widget = nullptr) const override;

protected:
    static QPalette::ColorGroup effectiveColorGroup(const QStyleOption &option);
    static QColor effectiveAccentColor(const QPalette &palette, QPalette::ColorGroup group);
    static QColor blendColor(const QColor &a, const QColor &b, qreal amount);
    static QColor withAlpha(QColor color, qreal alpha);

    virtual bool isTranslucentSurface() const { return false; }

    void drawModernSplitter(QPainter *painter, const QStyleOption &option) const;
    void drawModernScrollBar(QPainter *painter, const QStyleOptionSlider &option, const QWidget *widget) const;
    void drawModernLine(QPainter *painter, const QStyleOption &option, bool horizontal) const;

private:
    QRect computeScrollBarSubControl(const QStyleOptionSlider &sb, SubControl subControl,
                                     const QWidget *widget) const;
};
