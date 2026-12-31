#pragma once

#include "ModernWidgetStyle.h"
#include "ThemeTypes.h"
#include "OpticalTiles.h"

#include <QStyleOption>

struct ResolvedBackground;

struct ThemeContrastIssue {
    QString scope;
    QString pair;
    QStringList parameterIds;
    qreal ratio;
    qreal minimum;
    bool estimated;
    QColor foreground;
    QColor background;
};

struct ElementAppearance {
    QColor background;
    QColor foreground;
    QColor border;
    qreal contrast = 0;
    qreal minimum = 4.5;
    bool estimated = false;
};

class MaterialStyle final : public ModernWidgetStyle
{
public:
    explicit MaterialStyle(QStyle *base);
    static const MaterialStyle *fromStyle(const QStyle *style);

    void setMaterial(const ThemeWidgetMaterial &material, const ResolvedBackground &background,
                     const QString &renderer, qreal edgeGloss, qreal hoverResponse);
    void setAccessibleContrast(qreal ratio) { m_accessibleContrast = ratio; }
    QVector<ThemeContrastIssue> contrastIssues(const QPalette &palette, bool includeDefaults = false) const;
    ElementAppearance elementAppearance(const QString &role, ElementState state, const QPalette &palette) const;
    void drawElementSample(QPainter *painter, const QString &role, ElementState state, const QWidget *widget) const;
    QColor effectiveElementColor(const ThemeParameter &parameter, const QPalette &palette) const;
    qreal elementResponse(const QString &role, ElementResponse state, const QString &action = {}) const;
    void setPreferredGuiGpu(const QString &adapterId) { m_optics.setPreferredAdapter(adapterId); }
    QVariantMap guiGpuStatus() const { return m_optics.activeStatus(); }
    OpticalTiles *opticalTiles() const { return &m_optics; }
    int gpuTiles() const { return m_optics.gpuTiles(); }
    qint64 opticalWorkerPid() const { return m_optics.workerPid(); }
    bool opticalWorkerAvailable() const { return m_optics.gpuAvailable(); }
    void drawItemSelection(QPainter *painter, const QStyleOption &option) const;

    void polish(QWidget *widget) override;
    void unpolish(QWidget *widget) override;
    bool eventFilter(QObject *object, QEvent *event) override;
    void drawPrimitive(PrimitiveElement element, const QStyleOption *option, QPainter *painter,
                       const QWidget *widget = nullptr) const override;
    void drawControl(ControlElement element, const QStyleOption *option, QPainter *painter,
                     const QWidget *widget = nullptr) const override;
    void drawComplexControl(ComplexControl control, const QStyleOptionComplex *option, QPainter *painter,
                            const QWidget *widget = nullptr) const override;

protected:
    bool isTranslucentSurface() const override { return true; }

private:
    enum class Surface { Raised, Recess, Thumb, Selection };

    struct SurfaceColors {
        QColor plate;
        QColor accent;
        QColor foreground;
        QColor backing;
        ThemeControlColor customFill;
        qreal opacity;
    };

    ThemeControlColor stateColor(const QStyleOption &option, const QString &role, ElementChannel channel,
                                 const QString &action = {}) const;
    ThemeControlColor borderColor(const QStyleOption &option, const QString &role, const QString &action = {}) const;
    ThemeControlColor controlColor(const QString &role, ControlColorSlot slot, const QColor &fallback,
                                   const QString &action = {}) const;
    SurfaceColors surfaceColors(const QStyleOption &option, Surface surface, const QString &role,
                                const QString &action = {}) const;
    ThemeControlColor labelColor(const QStyleOption &option, Surface surface, const QString &role,
                                 QPalette::ColorRole paletteRole, const QString &action = {}) const;
    QColor selectedInputText(const QColor &text, const ThemeControlColor &selection, const QColor &backing) const;
    void updateInputPalette(QWidget *widget) const;
    void drawSurface(QPainter *painter, const QStyleOption &option, const QRectF &bounds,
                     Surface surface, qreal cornerRadius, const QString &role, const QString &action = {}) const;
    void drawContainerBox(QPainter *painter, const QStyleOption &option, const QRectF &bounds,
                          qreal cornerRadius, qreal fillAlpha) const;
    void drawIndicator(QPainter *painter, const QStyleOption &option, bool radio) const;
    void drawSlider(QPainter *painter, const QStyleOptionSlider &option, const QWidget *widget) const;
    void drawSpinBox(QPainter *painter, const QStyleOptionSpinBox &option, const QWidget *widget) const;
    void drawToolButton(QPainter *painter, const QStyleOptionToolButton &option, const QWidget *widget) const;

    ThemeWidgetMaterial m_material;
    mutable OpticalTiles m_optics;
    QColor m_backingTint;
    QColor m_specularColor;
    qreal m_controlOpacity = 1.0;
    qreal m_gloss = 0.0;
    qreal m_edgeGloss = 1.0;
    qreal m_hoverResponse = 1.0;
    qreal m_accessibleContrast = 0;
    bool m_estimateContrast = false;
};
