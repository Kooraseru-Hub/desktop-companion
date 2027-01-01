#pragma once

#include <QString>
#include <QStringList>
#include <QVector>

// Single source of truth for installer-selectable desktop components and their
// runtime dependencies. Build-time SDKs (such as extra-cmake-modules) never
// appear here.
struct RuntimeDependencyStatus {
    QString id;
    QString label;
    bool installed = false;
    QString archPackage;
    QString fedoraPackage;
    QString debianPackage;
    QString susePackage;
};

struct ComponentSelection {
    bool management = true;
    bool plasma = true;
    bool glass = true;
    bool spectacle = true;

    QStringList ownedIds() const;
};

namespace DesktopComponents {

bool payloadHasManagement(const QString &payloadDir);
bool payloadHasPlasma(const QString &payloadDir);
bool payloadHasGlass(const QString &payloadDir);

QVector<RuntimeDependencyStatus> runtimeDependencies(const ComponentSelection &selection);
QStringList missingDependencyLabels(const ComponentSelection &selection);
QString detectPackageManager();
// Returns argv for installing only the missing runtime packages via pkexec.
// Empty list means no supported package manager or nothing missing.
QStringList packageInstallCommand(const ComponentSelection &selection);

} // namespace DesktopComponents
