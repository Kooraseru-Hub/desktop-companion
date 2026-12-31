#pragma once

#include <QIcon>
#include <QColor>
#include <QSize>

class QAbstractButton;
class QLabel;
#include <QString>

namespace DesktopIcon {

enum class Role {
    Characters,
    Emotes,
    Environment,
    Appearance,
    RigAndPhysics,
    Settings,
    About,
    Help,
    GettingStarted,
    Back,
    Forward,
};

QSize scaledSize(QSize base);
QColor correctedColor(const QColor &color, int deficiency, qreal amount);
QIcon adaptive(const QIcon &base, bool symbolic = false);
void setButtonSize(QAbstractButton *button, QSize base);
void setLabelIcon(QLabel *label, const QIcon &icon, QSize base);
void refreshAccessibilityIcons();
void refreshThemeIcons();

QIcon icon(const QString &name);
QIcon icon(Role role);
QString nameForRole(Role role);

void setUseBundledLucide(bool enabled);
bool useBundledLucide();

} // namespace DesktopIcon
