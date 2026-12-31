#include "BackdropWidget.h"

#include <QFileInfo>
#include <QImageReader>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QRadialGradient>
#include <QtMath>
#include <algorithm>

namespace {

constexpr qint64 kMaxImageBytes = 16 * 1024 * 1024; // 16 MB compressed limit
constexpr int kMaxImageDimension = 8192;

// Lightweight separable box blur applied only on cache miss (never per repaint).
QImage blurImageFast(const QImage &src, int radius)
{
    if (radius <= 0 || src.isNull())
        return src;
    const int r = std::clamp(radius, 1, 32);
    // Downscale slightly for smooth, fast large-radius blurs.
    const qreal factor = r > 12 ? 0.25 : (r > 6 ? 0.5 : 1.0);
    const QSize smallSize(qMax(1, qRound(src.width() * factor)), qMax(1, qRound(src.height() * factor)));
    QImage img = src.scaled(smallSize, Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                     .convertToFormat(QImage::Format_ARGB32_Premultiplied);
    const int effR = qMax(1, qRound(r * factor));
    const int w = img.width();
    const int h = img.height();

    QImage temp(w, h, QImage::Format_ARGB32_Premultiplied);
    // Horizontal pass
    for (int y = 0; y < h; ++y) {
        const QRgb *in = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        QRgb *out = reinterpret_cast<QRgb *>(temp.scanLine(y));
        for (int x = 0; x < w; ++x) {
            int sr = 0, sg = 0, sb = 0, sa = 0, count = 0;
            const int x0 = qMax(0, x - effR);
            const int x1 = qMin(w - 1, x + effR);
            for (int kx = x0; kx <= x1; ++kx) {
                const QRgb p = in[kx];
                sa += qAlpha(p);
                sr += qRed(p);
                sg += qGreen(p);
                sb += qBlue(p);
                ++count;
            }
            out[x] = qRgba(sr / count, sg / count, sb / count, sa / count);
        }
    }
    // Vertical pass
    QImage result(w, h, QImage::Format_ARGB32_Premultiplied);
    for (int x = 0; x < w; ++x) {
        for (int y = 0; y < h; ++y) {
            int sr = 0, sg = 0, sb = 0, sa = 0, count = 0;
            const int y0 = qMax(0, y - effR);
            const int y1 = qMin(h - 1, y + effR);
            for (int ky = y0; ky <= y1; ++ky) {
                const QRgb p = reinterpret_cast<const QRgb *>(temp.constScanLine(ky))[x];
                sa += qAlpha(p);
                sr += qRed(p);
                sg += qGreen(p);
                sb += qBlue(p);
                ++count;
            }
            reinterpret_cast<QRgb *>(result.scanLine(y))[x] = qRgba(sr / count, sg / count, sb / count, sa / count);
        }
    }
    return result.scaled(src.size(), Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
}

Qt::Alignment parseAlignment(const QString &align)
{
    if (align == QStringLiteral("top"))
        return Qt::AlignTop | Qt::AlignHCenter;
    if (align == QStringLiteral("bottom"))
        return Qt::AlignBottom | Qt::AlignHCenter;
    if (align == QStringLiteral("left"))
        return Qt::AlignLeft | Qt::AlignVCenter;
    if (align == QStringLiteral("right"))
        return Qt::AlignRight | Qt::AlignVCenter;
    return Qt::AlignCenter;
}

} // namespace

BackdropWidget::BackdropWidget(QWidget *parent)
    : QWidget(parent)
{
    setAttribute(Qt::WA_TransparentForMouseEvents, true);
    setFocusPolicy(Qt::NoFocus);
    hide();
}

bool BackdropWidget::validateImageFile(const QString &path, QString *errorOut)
{
    const QFileInfo fi(path);
    if (!fi.exists() || !fi.isFile() || fi.isSymLink()) {
        if (errorOut)
            *errorOut = QStringLiteral("Background image must be a regular local file.");
        return false;
    }
    if (fi.size() > kMaxImageBytes) {
        if (errorOut)
            *errorOut = QStringLiteral("Background image exceeds the 16 MB limit.");
        return false;
    }
    QImageReader reader(fi.canonicalFilePath());
    const QSize dim = reader.size();
    if (!reader.canRead() || !dim.isValid() || dim.width() > kMaxImageDimension || dim.height() > kMaxImageDimension) {
        if (errorOut)
            *errorOut = QStringLiteral("Background image could not be decoded or exceeds 8192x8192 px.");
        return false;
    }
    return true;
}

void BackdropWidget::invalidateCache()
{
    m_cachedPixmap = QPixmap();
    m_cachedLogicalSize = QSize();
    m_cachedDpr = 0.0;
    m_cachedBlur = -1;
    m_cachedScale.clear();
    m_cachedAlignment.clear();
}

void BackdropWidget::setBackground(const ResolvedBackground &bg)
{
    const bool imageChanged = (m_bg.imagePath != bg.imagePath);
    const bool geometryDirty = (m_bg.blurRadius != bg.blurRadius)
        || (m_bg.scale != bg.scale)
        || (m_bg.alignment != bg.alignment);
    m_bg = bg;
    if (imageChanged) {
        m_decodedImage = QImage();
        m_cachedSourcePath.clear();
        invalidateCache();
    } else if (geometryDirty) {
        invalidateCache();
    }
    if (m_bg.enabled) {
        lower();
        show();
        update();
    } else {
        clearBackground();
    }
}

void BackdropWidget::clearBackground()
{
    m_bg = ResolvedBackground{};
    m_decodedImage = QImage();
    m_cachedSourcePath.clear();
    invalidateCache();
    hide();
}

void BackdropWidget::setRounded(bool rounded)
{
    if (m_rounded == rounded)
        return;
    m_rounded = rounded;
    update();
}

QRegion BackdropWidget::blurRegion() const
{
    if (rect().isEmpty())
        return {};
    if (!m_rounded || m_bg.cornerRadius <= 0)
        return QRegion(rect());
    constexpr qreal inset = 1.5;
    const auto radius = qMax(0.0, m_bg.cornerRadius - inset);
    QPainterPath path;
    path.addRoundedRect(QRectF(rect()).adjusted(inset, inset, -inset, -inset), radius, radius);
    return QRegion(path.toFillPolygon().toPolygon());
}

void BackdropWidget::resizeEvent(QResizeEvent *event)
{
    QWidget::resizeEvent(event);
    if (m_bg.enabled && m_bg.type == QStringLiteral("image"))
        update();
}

void BackdropWidget::ensureImageCache()
{
    if (m_bg.imagePath.isEmpty())
        return;
    const qreal dpr = devicePixelRatioF();
    const QSize logical = size();
    if (logical.isEmpty())
        return;

    if (m_cachedSourcePath != m_bg.imagePath) {
        if (!validateImageFile(m_bg.imagePath))
            return;
        m_decodedImage = QImage(m_bg.imagePath);
        m_cachedSourcePath = m_bg.imagePath;
        invalidateCache();
    }
    if (m_decodedImage.isNull())
        return;

    if (!m_cachedPixmap.isNull()
        && m_cachedLogicalSize == logical
        && qFuzzyCompare(m_cachedDpr, dpr)
        && m_cachedBlur == m_bg.blurRadius
        && m_cachedScale == m_bg.scale
        && m_cachedAlignment == m_bg.alignment) {
        return;
    }

    const QSize targetPx(qMax(1, qRound(logical.width() * dpr)), qMax(1, qRound(logical.height() * dpr)));
    QImage scaled;
    if (m_bg.scale == QStringLiteral("tile")) {
        scaled = m_decodedImage;
    } else if (m_bg.scale == QStringLiteral("stretch")) {
        scaled = m_decodedImage.scaled(targetPx, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
    } else if (m_bg.scale == QStringLiteral("contain")) {
        scaled = m_decodedImage.scaled(targetPx, Qt::KeepAspectRatio, Qt::SmoothTransformation);
    } else {
        scaled = m_decodedImage.scaled(targetPx, Qt::KeepAspectRatioByExpanding, Qt::SmoothTransformation);
    }

    if (m_bg.blurRadius > 0)
        scaled = blurImageFast(scaled, m_bg.blurRadius);

    m_cachedPixmap = QPixmap::fromImage(scaled);
    m_cachedPixmap.setDevicePixelRatio(dpr);
    m_cachedLogicalSize = logical;
    m_cachedDpr = dpr;
    m_cachedBlur = m_bg.blurRadius;
    m_cachedScale = m_bg.scale;
    m_cachedAlignment = m_bg.alignment;
}

void BackdropWidget::paintEvent(QPaintEvent *)
{
    if (!m_bg.enabled)
        return;
    QPainter p(this);
    // Clear backing store before drawing translucent layers so prior frames never ghost through.
    p.setCompositionMode(QPainter::CompositionMode_Source);
    p.fillRect(rect(), Qt::transparent);
    p.setCompositionMode(QPainter::CompositionMode_SourceOver);
    if (m_bg.compositorOwnsMaterial) {
        if (m_bg.readabilityOpacity > 0.0) {
            p.setRenderHint(QPainter::Antialiasing, true);
            p.setOpacity(m_bg.readabilityOpacity);
            p.setPen(Qt::NoPen);
            p.setBrush(m_bg.readabilityColor);
            const qreal radius = m_rounded ? m_bg.cornerRadius : 0.0;
            p.drawRoundedRect(QRectF(rect()), radius, radius);
        }
        return;
    }
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setOpacity(std::clamp(m_bg.opacity, 0.0, 1.0));

    if (m_bg.type == QStringLiteral("solid")) {
        const qreal radius = m_rounded ? m_bg.cornerRadius : 0.0;
        const auto surface = QRectF(rect());
        QPainterPath silhouette;
        silhouette.addRoundedRect(surface, radius, radius);
        p.fillPath(silhouette, m_bg.solidColor);

        // A transmitted window surface has no local content buffer for the
        // liquid-rust renderer. Do not fake its reflection with a broad Qt fill.
        // The actual liquid-rust specular setting is applied to widget materials.
        if (!m_bg.paintDecorativeEdge)
            return;

        if (!m_bg.specularColor.isValid() || m_bg.glossIntensity <= 0.0)
            return;

        // Legacy profiles can still request their painted bevel.
        const auto specular = [this](qreal alpha) {
            QColor color = m_bg.specularColor;
            color.setAlphaF(alpha);
            return color;
        };
        const QPointF lightOrigin(width() * 0.08, -height() * 0.06);
        const QPointF lightEnd(width() * 0.85, height() * 0.92);
        const auto edge = [&](qreal inset, qreal width, const QBrush &brush) {
            QPainterPath contour;
            const auto r = qMax(0.0, radius - inset);
            contour.addRoundedRect(surface.adjusted(inset, inset, -inset, -inset), r, r);
            p.strokePath(contour, QPen(brush, width));
        };

        QLinearGradient outer(lightOrigin, lightEnd);
        outer.setColorAt(0.0, specular(0.92));
        outer.setColorAt(0.32, specular(0.53));
        outer.setColorAt(0.65, specular(0.13));
        outer.setColorAt(1.0, specular(0.51));
        edge(0.6, 1.2, outer);

        QLinearGradient shade(lightOrigin, lightEnd);
        shade.setColorAt(0.0, QColor(0, 0, 0, 25));
        shade.setColorAt(0.6, QColor(0, 0, 0, 120));
        shade.setColorAt(1.0, QColor(0, 0, 0, 58));
        edge(2.8, 3.0, shade);

        QRadialGradient catchlight(QPointF(width() * 0.16, 0), width() * 0.64);
        catchlight.setColorAt(0.0, specular(0.50));
        catchlight.setColorAt(0.5, specular(0.19));
        catchlight.setColorAt(1.0, specular(0.0));
        edge(2.25, 1.5, catchlight);

        QRadialGradient returnLight(QPointF(width() * 0.91, height()), width() * 0.46);
        returnLight.setColorAt(0.0, specular(0.38));
        returnLight.setColorAt(1.0, specular(0.0));
        edge(4.5, 1.15, returnLight);
        return;
    }

    if (m_bg.type == QStringLiteral("linearGradient") && m_bg.stops.size() >= 2) {
        const qreal rad = qDegreesToRadians(m_bg.angle);
        const QPointF center(width() * 0.5, height() * 0.5);
        const qreal halfLen = 0.5 * (qAbs(width() * qCos(rad)) + qAbs(height() * qSin(rad)));
        const QPointF delta(qCos(rad) * halfLen, qSin(rad) * halfLen);
        QLinearGradient grad(center - delta, center + delta);
        for (const auto &s : m_bg.stops)
            grad.setColorAt(std::clamp(s.first, 0.0, 1.0), s.second);
        p.fillRect(rect(), grad);
        return;
    }

    if (m_bg.type == QStringLiteral("radialGradient") && m_bg.stops.size() >= 2) {
        const QPointF center(width() * 0.5, height() * 0.35);
        const qreal radius = qMax(width(), height()) * 0.75;
        QRadialGradient grad(center, radius);
        for (const auto &s : m_bg.stops)
            grad.setColorAt(std::clamp(s.first, 0.0, 1.0), s.second);
        p.fillRect(rect(), grad);
        return;
    }

    if (m_bg.type == QStringLiteral("image")) {
        ensureImageCache();
        if (m_cachedPixmap.isNull())
            return;
        if (m_bg.scale == QStringLiteral("tile")) {
            p.drawTiledPixmap(rect(), m_cachedPixmap);
            return;
        }
        const QSizeF drawSize = QSizeF(m_cachedPixmap.size()) / m_cachedPixmap.devicePixelRatio();
        const Qt::Alignment align = parseAlignment(m_bg.alignment);
        qreal x = (width() - drawSize.width()) * 0.5;
        qreal y = (height() - drawSize.height()) * 0.5;
        if (align & Qt::AlignLeft) x = 0;
        else if (align & Qt::AlignRight) x = width() - drawSize.width();
        if (align & Qt::AlignTop) y = 0;
        else if (align & Qt::AlignBottom) y = height() - drawSize.height();
        p.drawPixmap(QPointF(x, y), m_cachedPixmap);
    }
}
