#pragma once

#include "ThemeTypes.h"
#include <QPalette>
#include <QVector>

namespace PresetCatalog {

QVector<ThemeEntry> listPresets();
bool buildPalette(const QString &presetId, QPalette *paletteOut, bool *isDarkOut = nullptr);

} // namespace PresetCatalog
