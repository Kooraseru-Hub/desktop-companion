#include "DesktopIcon.h"

#include <QApplication>
#include <QAbstractButton>
#include <QLabel>
#include <QPixmapCache>
#include <QColor>
#include <QHash>
#include <QIconEngine>
#include <QImage>
#include <QPainter>
#include <QPalette>
#include <QPixmap>
#include <QStyle>
#include <QSvgRenderer>

namespace {

bool g_useBundledLucide = false;
quint64 g_iconThemeRevision = 1;

QString lucideResourceForName(const QString &name)
{
    static const QHash<QString, QString> mapping{
        {QStringLiteral("system-users"),            QStringLiteral(":/lucide/users.svg")},
        {QStringLiteral("emblem-music-symbolic"),   QStringLiteral(":/lucide/music.svg")},
        {QStringLiteral("audio-x-generic"),         QStringLiteral(":/lucide/music.svg")},
        {QStringLiteral("video-display"),           QStringLiteral(":/lucide/monitor.svg")},
        {QStringLiteral("configure"),               QStringLiteral(":/lucide/settings.svg")},
        {QStringLiteral("preferences-system"),      QStringLiteral(":/lucide/settings.svg")},
        {QStringLiteral("preferences-desktop-theme"), QStringLiteral(":/lucide/settings.svg")},
        {QStringLiteral("go-previous"),             QStringLiteral(":/lucide/arrow-left.svg")},
        {QStringLiteral("document-open"),           QStringLiteral(":/lucide/folder-open.svg")},
        {QStringLiteral("list-add"),                QStringLiteral(":/lucide/plus.svg")},
        {QStringLiteral("edit-delete"),             QStringLiteral(":/lucide/trash-2.svg")},
        {QStringLiteral("edit-find"),               QStringLiteral(":/lucide/search.svg")},
        {QStringLiteral("view-refresh"),            QStringLiteral(":/lucide/refresh-cw.svg")},
        {QStringLiteral("edit-undo"),               QStringLiteral(":/lucide/rotate-ccw.svg")},
        {QStringLiteral("media-playback-start"),    QStringLiteral(":/lucide/play.svg")},
        {QStringLiteral("media-playback-pause"),    QStringLiteral(":/lucide/pause.svg")},
        {QStringLiteral("media-playback-stop"),     QStringLiteral(":/lucide/square.svg")},
        {QStringLiteral("audio-volume-high"),       QStringLiteral(":/lucide/volume-2.svg")},
        {QStringLiteral("audio-volume-muted"),      QStringLiteral(":/lucide/volume-x.svg")},
        {QStringLiteral("transform-move-vertical"), QStringLiteral(":/lucide/grip-vertical.svg")},
    };
    return mapping.value(name);
}

class PaletteSvgIconEngine : public QIconEngine
{
public:
    explicit PaletteSvgIconEngine(QString resourcePath)
        : m_resourcePath(std::move(resourcePath))
    {
    }

    QIconEngine *clone() const override
    {
        return new PaletteSvgIconEngine(m_resourcePath);
    }

    QPixmap pixmap(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        Q_UNUSED(state);
        const QSize actualSize = size.isValid() ? size : QSize(22, 22);
        QPixmap canvas(actualSize);
        canvas.fill(Qt::transparent);

        QSvgRenderer renderer(m_resourcePath);
        if (!renderer.isValid())
            return canvas;

        QPainter painter(&canvas);
        painter.setRenderHint(QPainter::Antialiasing, true);
        renderer.render(&painter, QRectF(QPointF(0, 0), QSizeF(actualSize)));

        const QPalette pal = QApplication::palette();
        const QColor tint = (mode == QIcon::Disabled)
            ? pal.color(QPalette::Disabled, QPalette::WindowText)
            : pal.color(QPalette::Active, QPalette::WindowText);

        painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
        painter.fillRect(canvas.rect(), tint);
        return canvas;
    }

    void paint(QPainter *painter, const QRect &rect, QIcon::Mode mode, QIcon::State state) override
    {
        painter->drawPixmap(rect, pixmap(rect.size(), mode, state));
    }

private:
    QString m_resourcePath;
};

bool isMonochrome(const QImage &img)
{
    int coloredPixels = 0;
    int opaquePixels = 0;
    for (int y = 0; y < img.height(); ++y) {
        const QRgb *line = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        for (int x = 0; x < img.width(); ++x) {
            const QColor c = QColor::fromRgba(line[x]);
            if (c.alpha() < 40)
                continue;
            ++opaquePixels;
            if (c.saturation() > 35)
                ++coloredPixels;
        }
    }
    return opaquePixels > 0 && (coloredPixels * 100 / opaquePixels) < 8;
}

qreal averageLuminance(const QImage &img)
{
    qreal sum = 0.0;
    int count = 0;
    for (int y = 0; y < img.height(); ++y) {
        const QRgb *line = reinterpret_cast<const QRgb *>(img.constScanLine(y));
        for (int x = 0; x < img.width(); ++x) {
            const QColor c = QColor::fromRgba(line[x]);
            if (c.alpha() < 40)
                continue;
            sum += 0.2126 * c.redF() + 0.7152 * c.greenF() + 0.0722 * c.blueF();
            ++count;
        }
    }
    return count > 0 ? sum / count : 0.5;
}

qreal colorLuminance(const QColor &c)
{
    return 0.2126 * c.redF() + 0.7152 * c.greenF() + 0.0722 * c.blueF();
}

// Automatically recolor monochrome/symbolic icons when their luminance clashes with the active palette background.
class ContrastAwareIconEngine : public QIconEngine
{
public:
    ContrastAwareIconEngine(QIcon base, bool forceSymbolic)
        : m_base(std::move(base)), m_forceSymbolic(forceSymbolic)
    {
    }

    QIconEngine *clone() const override
    {
        return new ContrastAwareIconEngine(m_base, m_forceSymbolic);
    }

    QPixmap pixmap(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        return scaledPixmap(size, mode, state, 1.0);
    }

    QPixmap scaledPixmap(const QSize &size, QIcon::Mode mode, QIcon::State state, qreal scale) override
    {
        const QPalette pal = QApplication::palette();
        const int deficiency = qApp->property("dcIconDeficiency").toInt();
        const int correction = qApp->property("dcIconCorrection").toInt();
        const QString key = QStringLiteral("dc.icon.%1.%2.%3.%4.%5.%6.%7.%8.%9.%10.%11")
            .arg(m_base.cacheKey()).arg(pal.cacheKey()).arg(size.width()).arg(size.height()).arg(scale)
            .arg(int(mode)).arg(int(state)).arg(deficiency).arg(correction).arg(m_forceSymbolic).arg(g_iconThemeRevision);
        QPixmap pm;
        if (QPixmapCache::find(key, &pm))
            return pm;
        pm = m_base.pixmap(size, scale, mode, state);
        if (pm.isNull())
            return pm;

        auto img = pm.toImage().convertToFormat(QImage::Format_ARGB32);
        if (!m_forceSymbolic && !isMonochrome(img)) {
            if (deficiency && correction) {
                for (int y = 0; y < img.height(); ++y) {
                    auto *line = reinterpret_cast<QRgb *>(img.scanLine(y));
                    for (int x = 0; x < img.width(); ++x) {
                        const auto original = QColor::fromRgba(line[x]);
                        if (!original.alpha())
                            continue;
                        auto color = DesktopIcon::correctedColor(original, deficiency, correction / 100.0);
                        color.setAlpha(original.alpha());
                        line[x] = color.rgba();
                    }
                }
                const qreal dpr = pm.devicePixelRatio();
                pm = QPixmap::fromImage(img);
                pm.setDevicePixelRatio(dpr);
            }
            QPixmapCache::insert(key, pm);
            return pm;
        }

        const QColor bg = pal.color(QPalette::Active, QPalette::Button);
        const QColor fg = (mode == QIcon::Disabled)
            ? pal.color(QPalette::Disabled, QPalette::ButtonText)
            : pal.color(QPalette::Active, QPalette::ButtonText);

        const qreal iconLum = averageLuminance(img);
        const qreal bgLum = colorLuminance(bg);
        if (!m_forceSymbolic && qAbs(iconLum - bgLum) >= 0.30) {
            QPixmapCache::insert(key, pm);
            return pm;
        }

        QPixmap tinted(pm.size());
        tinted.setDevicePixelRatio(pm.devicePixelRatio());
        tinted.fill(Qt::transparent);
        QPainter painter(&tinted);
        painter.drawPixmap(QPoint(0, 0), pm);
        painter.setCompositionMode(QPainter::CompositionMode_SourceIn);
        painter.fillRect(QRect(QPoint(0, 0), tinted.size() / tinted.devicePixelRatio()), fg);
        painter.end();
        QPixmapCache::insert(key, tinted);
        return tinted;
    }

    void paint(QPainter *painter, const QRect &rect, QIcon::Mode mode, QIcon::State state) override
    {
        painter->drawPixmap(rect, scaledPixmap(rect.size(), mode, state, painter->device()->devicePixelRatioF()));
    }

private:
    QIcon m_base;
    bool m_forceSymbolic = false;
};

} // namespace

// Move chromatic differences into channels that remain discriminable. Only
// interface palette roles are remapped. Images and multicolor asset icons stay intact.
QColor DesktopIcon::correctedColor(const QColor &color, int deficiency, qreal amount)
{
    const qreal r = color.redF(), g = color.greenF(), b = color.blueF();
    const auto clamp = [](qreal c) { return qBound(0.0, c, 1.0); };
    const auto confusable = r - g;
    QColor mapped;
    switch (deficiency) {
    case 1:
    case 2: mapped = QColor::fromRgbF(r, clamp(g - 0.30 * confusable), clamp(b + 0.65 * confusable)); break;
    case 3: mapped = QColor::fromRgbF(clamp(r + 0.65 * (b - g)), g, clamp(b - 0.30 * (b - g))); break;
    case 4: { const auto y = qGray(color.rgb()); mapped = QColor(y, y, y); break; }
    default: return color;
    }
    return QColor::fromRgbF(color.redF() + (mapped.redF() - color.redF()) * amount,
        color.greenF() + (mapped.greenF() - color.greenF()) * amount,
        color.blueF() + (mapped.blueF() - color.blueF()) * amount, color.alphaF());
}

QSize DesktopIcon::scaledSize(QSize base)
{
    const auto value = qApp->property("dcIconScale");
    const qreal factor = value.isValid() ? value.toReal() : 1.0;
    return QSize(qMax(1, qRound(base.width() * factor)), qMax(1, qRound(base.height() * factor)));
}

QIcon DesktopIcon::adaptive(const QIcon &base, bool symbolic)
{
    return base.isNull() ? QIcon() : QIcon(new ContrastAwareIconEngine(base, symbolic));
}

void DesktopIcon::setButtonSize(QAbstractButton *button, QSize base)
{
    button->setProperty("dcBaseIconSize", base);
    button->setIconSize(scaledSize(base));
}

void DesktopIcon::setLabelIcon(QLabel *label, const QIcon &icon, QSize base)
{
    label->setProperty("dcBaseLabelIcon", icon);
    label->setProperty("dcBaseLabelSize", base);
    const auto size = scaledSize(base);
    label->setPixmap(icon.pixmap(size, label->devicePixelRatioF()));
    if (label->sizePolicy().horizontalPolicy() == QSizePolicy::Fixed)
        label->setFixedWidth(size.width());
    if (label->sizePolicy().verticalPolicy() == QSizePolicy::Fixed)
        label->setFixedHeight(size.height());
}

void DesktopIcon::refreshAccessibilityIcons()
{
    for (auto *widget : QApplication::allWidgets()) {
        if (const auto size = widget->property("dcBaseIconSize").toSize(); size.isValid()) {
            if (auto *button = qobject_cast<QAbstractButton *>(widget))
                button->setIconSize(scaledSize(size));
        }
        if (const auto size = widget->property("dcBaseLabelSize").toSize(); size.isValid()) {
            if (auto *label = qobject_cast<QLabel *>(widget))
                setLabelIcon(label, label->property("dcBaseLabelIcon").value<QIcon>(), size);
        }
        widget->update();
    }
}

void DesktopIcon::setUseBundledLucide(bool enabled)
{
    g_useBundledLucide = enabled;
}

bool DesktopIcon::useBundledLucide()
{
    return g_useBundledLucide;
}

QString DesktopIcon::nameForRole(Role role)
{
    switch (role) {
    case Role::Characters:     return QStringLiteral("system-users");
    case Role::Emotes:         return QStringLiteral("emblem-music-symbolic");
    case Role::Environment:    return QStringLiteral("video-display");
    case Role::Appearance:     return QStringLiteral("preferences-desktop-theme");
    case Role::RigAndPhysics:  return QStringLiteral("preferences-system");
    case Role::Settings:       return QStringLiteral("configure");
    case Role::About:          return QStringLiteral("help-about");
    case Role::Help:           return QStringLiteral("help-contents");
    case Role::GettingStarted: return QStringLiteral("go-next");
    case Role::Back:           return QStringLiteral("go-previous");
    case Role::Forward:        return QStringLiteral("go-next");
    }
    return QStringLiteral("help-contents");
}

QIcon DesktopIcon::icon(Role role)
{
    return icon(nameForRole(role));
}

static QIcon resolveIcon(const QString &name)
{
    if (g_useBundledLucide) {
        const QString resource = lucideResourceForName(name);
        if (!resource.isEmpty())
            return QIcon(new PaletteSvgIconEngine(resource));
    }

    const bool isSymbolic = name.endsWith(QStringLiteral("-symbolic"));
    const QIcon themed = QIcon::fromTheme(name);
    if (!themed.isNull())
        return DesktopIcon::adaptive(themed, isSymbolic);

    // Fallback for emblem-music-symbolic when a theme lacks symbolic emblems.
    if (name == QStringLiteral("emblem-music-symbolic")) {
        const QIcon alt = QIcon::fromTheme(QStringLiteral("audio-x-generic"));
        if (!alt.isNull())
            return DesktopIcon::adaptive(alt);
    }

    static const QHash<QString, QStyle::StandardPixmap> fallbacks{
        {QStringLiteral("go-previous"), QStyle::SP_ArrowBack},
        {QStringLiteral("go-next"), QStyle::SP_ArrowForward},
        {QStringLiteral("document-open"), QStyle::SP_DialogOpenButton},
        {QStringLiteral("video-display"), QStyle::SP_ComputerIcon},
        {QStringLiteral("emblem-music-symbolic"), QStyle::SP_MediaPlay},
        {QStringLiteral("audio-x-generic"), QStyle::SP_MediaPlay},
        {QStringLiteral("media-playback-pause"), QStyle::SP_MediaPause},
        {QStringLiteral("media-playback-start"), QStyle::SP_MediaPlay},
        {QStringLiteral("media-playback-stop"), QStyle::SP_MediaStop},
        {QStringLiteral("view-refresh"), QStyle::SP_BrowserReload},
        {QStringLiteral("edit-undo"), QStyle::SP_ArrowBack},
        {QStringLiteral("configure"), QStyle::SP_FileDialogDetailedView},
        {QStringLiteral("edit-delete"), QStyle::SP_TrashIcon},
        {QStringLiteral("system-users"), QStyle::SP_FileDialogListView},
        {QStringLiteral("audio-volume-high"), QStyle::SP_MediaVolume},
        {QStringLiteral("audio-volume-muted"), QStyle::SP_MediaVolumeMuted},
        {QStringLiteral("dialog-warning"), QStyle::SP_MessageBoxWarning},
        {QStringLiteral("open-link"), QStyle::SP_ArrowUp},
        {QStringLiteral("help-about"), QStyle::SP_MessageBoxInformation},
        {QStringLiteral("help-contents"), QStyle::SP_DialogHelpButton},
        {QStringLiteral("help-contextual"), QStyle::SP_DialogHelpButton},
    };
    const auto fallback = fallbacks.constFind(name);
    return fallback == fallbacks.cend() ? QIcon{} : DesktopIcon::adaptive(QApplication::style()->standardIcon(*fallback));
}

namespace {

class ThemeIconEngine : public QIconEngine
{
public:
    explicit ThemeIconEngine(QString name) : m_name(std::move(name)) {}
    QIconEngine *clone() const override { return new ThemeIconEngine(m_name); }
    QString iconName() override { return m_name; }
    bool isNull() override { return source().isNull(); }

    QSize actualSize(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        return source().actualSize(size, mode, state);
    }

    QPixmap pixmap(const QSize &size, QIcon::Mode mode, QIcon::State state) override
    {
        return source().pixmap(size, mode, state);
    }

    QPixmap scaledPixmap(const QSize &size, QIcon::Mode mode, QIcon::State state, qreal scale) override
    {
        return source().pixmap(size, scale, mode, state);
    }

    void paint(QPainter *painter, const QRect &rect, QIcon::Mode mode, QIcon::State state) override
    {
        source().paint(painter, rect, Qt::AlignCenter, mode, state);
    }

private:
    const QIcon &source()
    {
        if (m_revision != g_iconThemeRevision) {
            m_icon = resolveIcon(m_name);
            m_revision = g_iconThemeRevision;
        }
        return m_icon;
    }

    QString m_name;
    QIcon m_icon;
    quint64 m_revision = 0;
};

} // namespace

QIcon DesktopIcon::icon(const QString &name)
{
    return QIcon(new ThemeIconEngine(name));
}

void DesktopIcon::refreshThemeIcons()
{
    ++g_iconThemeRevision;
    refreshAccessibilityIcons();
}
