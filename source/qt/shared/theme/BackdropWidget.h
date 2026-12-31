#pragma once

#include <QColor>
#include <QImage>
#include <QPixmap>
#include <QRegion>
#include <QSize>
#include <QString>
#include <QVector>
#include <QWidget>

struct ResolvedBackground {
    bool enabled = false;
    QString type; // "solid", "linearGradient", "radialGradient", "image"
    QColor solidColor;
    qreal angle = 180.0;
    QVector<QPair<qreal, QColor>> stops;
    QString imagePath;
    qreal opacity = 1.0; // 0.0 .. 1.0
    int blurRadius = 0;  // 0 .. 32
    qreal glossIntensity = 0.0;
    bool paintDecorativeEdge = true;
    bool compositorOwnsMaterial = false;
    QColor readabilityColor;
    qreal readabilityOpacity = 0.0;
    QColor specularColor;
    qreal cornerRadius = 0.0;
    qreal controlOpacity = 1.0;
    QString scale = QStringLiteral("cover");
    QString alignment = QStringLiteral("center");
};

class BackdropWidget : public QWidget
{
    Q_OBJECT

public:
    explicit BackdropWidget(QWidget *parent = nullptr);

    void setBackground(const ResolvedBackground &bg);
    void clearBackground();
    void setRounded(bool rounded);
    QRegion blurRegion() const;
    bool hasBackground() const { return m_bg.enabled; }
    qreal cornerRadius() const { return m_bg.cornerRadius; }

    static bool validateImageFile(const QString &path, QString *errorOut = nullptr);

protected:
    void paintEvent(QPaintEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;

private:
    void ensureImageCache();
    void invalidateCache();

    ResolvedBackground m_bg;
    bool m_rounded = false;
    QString m_cachedSourcePath;
    QImage m_decodedImage;
    QPixmap m_cachedPixmap;
    QSize m_cachedLogicalSize;
    qreal m_cachedDpr = 0.0;
    int m_cachedBlur = -1;
    QString m_cachedScale;
    QString m_cachedAlignment;
};
