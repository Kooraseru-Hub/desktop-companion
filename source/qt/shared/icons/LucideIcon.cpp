#include "LucideIcon.h"

#include <QFile>
#include <QPainter>
#include <QPixmap>
#include <QRectF>
#include <QSvgRenderer>

namespace LucideIcon {

QIcon icon(const QString &name, const QColor &color, int size)
{
    QFile file(QStringLiteral(":/lucide/%1.svg").arg(name));
    if (!file.open(QIODevice::ReadOnly))
        return {};

    QByteArray svg = file.readAll();
    svg.replace("currentColor", color.name(QColor::HexRgb).toUtf8());

    QSvgRenderer renderer(svg);
    if (!renderer.isValid())
        return {};

    QIcon result;
    for (int scale : {1, 2}) {
        const int px = size * scale;
        QPixmap pm(px, px);
        pm.fill(Qt::transparent);
        QPainter painter(&pm);
        painter.setRenderHint(QPainter::Antialiasing, true);
        renderer.render(&painter, QRectF(0, 0, px, px));
        pm.setDevicePixelRatio(static_cast<qreal>(scale));
        result.addPixmap(pm);
    }
    return result;
}

QIcon icon(const QString &name, const QPalette &palette, int size)
{
    return icon(name, palette.color(QPalette::WindowText), size);
}

} // namespace LucideIcon
