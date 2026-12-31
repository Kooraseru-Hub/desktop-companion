#pragma once

#include "ThemeTypes.h"
#include <QVector>

namespace KdeColorScheme {

bool isAvailable();
QVector<ThemeEntry> listSchemes();
bool activateScheme(const QString &schemeId);
void clearOverride();

} // namespace KdeColorScheme
