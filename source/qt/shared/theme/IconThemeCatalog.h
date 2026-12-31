#pragma once

#include "ThemeTypes.h"
#include <QStringList>
#include <QVector>

namespace IconThemeCatalog {

QVector<ThemeEntry> discover(const QString &importedRoot, const QStringList &systemSearchPaths);
bool validateIconThemeDir(const QString &dirPath, QString *displayNameOut = nullptr, QString *errorOut = nullptr);
bool importIconThemeFolder(const QString &sourceDir, const QString &importedRoot,
                           QString *importedIdOut = nullptr, QString *errorOut = nullptr);

} // namespace IconThemeCatalog
