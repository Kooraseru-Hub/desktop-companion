#pragma once

#include <QColor>
#include <QIcon>
#include <QPalette>
#include <QString>

namespace LucideIcon {

/// Renders an embedded Lucide SVG icon from `:/lucide/<name>.svg` tinted to `color`.
QIcon icon(const QString &name, const QColor &color, int size = 20);

/// Convenience overload using `palette.color(QPalette::WindowText)`.
QIcon icon(const QString &name, const QPalette &palette, int size = 20);

} // namespace LucideIcon
