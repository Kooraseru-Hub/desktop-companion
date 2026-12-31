#pragma once

#include <QRegion>
#include <QString>

class QWidget;

namespace WindowEffects {

bool isBlurBehindSupported();
QString blurUnavailableReason();
void applyFrameShadow(QWidget *topLevelWindow, qreal cornerRadius);
void applyBlurBehind(QWidget *topLevelWindow, bool enabled, const QRegion &region = QRegion());

} // namespace WindowEffects
