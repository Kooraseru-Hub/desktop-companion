#include "WindowEffects.h"

#include <QGuiApplication>
#include <QTransform>
#include <QWidget>
#include <QWindow>

#ifdef DC_HAVE_KF6_WINDOWSYSTEM
#include <KWindowEffects>
#include <KWindowShadow>
#include <array>
#include <cmath>

namespace {

qreal waylandSurfaceScale()
{
    // Qt's global override converts widget coordinates to Wayland surface
    // coordinates. KWindowEffects sends its region directly to the protocol.
    // The compositor's output scale belongs to the buffer and is applied there.
    if (!QGuiApplication::platformName().startsWith(QStringLiteral("wayland")))
        return 1.0;
    static const qreal scale = [] {
        bool valid = false;
        const auto value = qEnvironmentVariable("QT_SCALE_FACTOR").toDouble(&valid);
        return valid && std::isfinite(value) && value > 0.0 ? value : 1.0;
    }();
    return scale;
}

// Eight cached image tiles are sampled by KWin outside the client surface.
std::array<KWindowShadowTile::Ptr, 8> buildShadowTiles(int radius, int padding)
{
    const int side = padding + radius;
    QImage corner(side, side, QImage::Format_ARGB32_Premultiplied);
    QImage edge(1, padding, QImage::Format_ARGB32_Premultiplied);
    const auto pixel = [padding](qreal distance) {
        // The corner tiles extend beneath the client rectangle. Remove their
        // coverage inside the glass so their square inner edges cannot show through.
        const qreal contact = qBound(0.0, distance / 1.5, 1.0);
        const qreal falloff = qBound(0.0, 1.0 - distance / padding, 1.0);
        return qRgba(0, 0, 0, qRound(83 * contact * falloff * falloff));
    };
    for (int y = 0; y < side; ++y) {
        auto *row = reinterpret_cast<QRgb *>(corner.scanLine(y));
        for (int x = 0; x < side; ++x)
            row[x] = pixel(std::hypot(side - x - 0.5, side - y - 0.5) - radius);
    }
    for (int y = 0; y < padding; ++y)
        edge.setPixel(0, y, pixel(padding - y - 0.5));
    const QTransform clockwise(0, 1, -1, 0, 0, 0);
    const QTransform counterclockwise(0, -1, 1, 0, 0, 0);
    const auto mirror = [](const QImage &image, bool horizontal, bool vertical) {
        QTransform transform;
        transform.scale(horizontal ? -1 : 1, vertical ? -1 : 1);
        return image.transformed(transform);
    };
    const auto tile = [](const QImage &image) {
        auto result = KWindowShadowTile::Ptr::create();
        result->setImage(image);
        return result;
    };
    return {tile(corner), tile(edge), tile(mirror(corner, true, false)),
        tile(edge.transformed(clockwise)), tile(mirror(corner, true, true)),
        tile(mirror(edge, false, true)), tile(mirror(corner, false, true)),
        tile(edge.transformed(counterclockwise))};
}

} // namespace

void WindowEffects::applyFrameShadow(QWidget *widget, qreal cornerRadius)
{
    auto *window = widget ? widget->windowHandle() : nullptr;
    if (!window)
        return;

    const auto key = QStringLiteral("managementMaterialShadow");
    auto *shadow = window->findChild<KWindowShadow *>(key, Qt::FindDirectChildrenOnly);
    const qreal scale = waylandSurfaceScale();
    const int radius = qRound(cornerRadius * scale);
    const int padding = qMax(1, qRound(15 * scale));
    if (radius <= 0) {
        delete shadow;
        return;
    }
    if (shadow && shadow->property("cornerRadius").toInt() == radius) {
        if (!shadow->isCreated())
            shadow->create();
        return;
    }
    delete shadow;
    shadow = new KWindowShadow(window);
    shadow->setObjectName(key);
    shadow->setProperty("cornerRadius", radius);
    shadow->setWindow(window);
    shadow->setPadding(QMargins(padding, padding, padding, padding));
    const auto tiles = buildShadowTiles(radius, padding);
    shadow->setTopLeftTile(tiles[0]);
    shadow->setTopTile(tiles[1]);
    shadow->setTopRightTile(tiles[2]);
    shadow->setRightTile(tiles[3]);
    shadow->setBottomRightTile(tiles[4]);
    shadow->setBottomTile(tiles[5]);
    shadow->setBottomLeftTile(tiles[6]);
    shadow->setLeftTile(tiles[7]);
    shadow->create();
}

bool WindowEffects::isBlurBehindSupported()
{
    return KWindowEffects::isEffectAvailable(KWindowEffects::BlurBehind);
}

QString WindowEffects::blurUnavailableReason()
{
    if (isBlurBehindSupported())
        return QString();
    return QStringLiteral("Desktop blur is not supported by the current compositor.");
}

void WindowEffects::applyBlurBehind(QWidget *topLevelWindow, bool enabled, const QRegion &region)
{
    if (!topLevelWindow)
        return;
    // Do NOT gate on isEffectAvailable() here: on Plasma 6 Wayland,
    // ext_background_effect_manager_v1 delivers capabilities(1) asynchronously
    // after the first showEvent/resizeEvent. KWindowEffects caches and commits it.
    QWindow *handle = topLevelWindow->windowHandle();
    if (!handle) {
        if (!enabled)
            return;
        topLevelWindow->winId();
        handle = topLevelWindow->windowHandle();
    }
    if (handle) {
        const qreal scale = waylandSurfaceScale();
        const auto surfaceRegion = enabled && scale != 1.0
            ? QTransform::fromScale(scale, scale).map(region) : region;
        KWindowEffects::enableBlurBehind(handle, enabled, surfaceRegion);
    }
}

#else

bool WindowEffects::isBlurBehindSupported()
{
    return false;
}

QString WindowEffects::blurUnavailableReason()
{
    return QStringLiteral("Desktop blur support is not enabled in this build.");
}

void WindowEffects::applyFrameShadow(QWidget *, qreal)
{
}

void WindowEffects::applyBlurBehind(QWidget *, bool, const QRegion &)
{
}

#endif
