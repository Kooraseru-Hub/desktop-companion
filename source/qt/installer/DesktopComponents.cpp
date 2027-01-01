#include "DesktopComponents.h"

#include <QDir>
#include <QFileInfo>
#include <QStandardPaths>

QStringList ComponentSelection::ownedIds() const
{
    QStringList ids{QStringLiteral("core")};
    if (management)
        ids.append(QStringLiteral("management"));
    if (plasma)
        ids.append(QStringLiteral("plasma"));
    if (glass)
        ids.append(QStringLiteral("glass"));
    if (spectacle)
        ids.append(QStringLiteral("spectacle"));
    return ids;
}

namespace {

bool hasExecutable(const QString &program)
{
    return !QStandardPaths::findExecutable(program).isEmpty();
}

QString packageForManager(const RuntimeDependencyStatus &dep, const QString &manager)
{
    if (manager == QStringLiteral("pacman"))
        return dep.archPackage;
    if (manager == QStringLiteral("dnf"))
        return dep.fedoraPackage;
    if (manager == QStringLiteral("apt-get"))
        return dep.debianPackage;
    if (manager == QStringLiteral("zypper"))
        return dep.susePackage;
    return {};
}

} // namespace

namespace DesktopComponents {

bool payloadHasManagement(const QString &payloadDir)
{
    return QFileInfo::exists(QDir(payloadDir).filePath(QStringLiteral("bin/desktop-companion-management")));
}

bool payloadHasPlasma(const QString &payloadDir)
{
    return QFileInfo::exists(QDir(payloadDir).filePath(QStringLiteral("plasma/package/metadata.json")));
}

bool payloadHasGlass(const QString &payloadDir)
{
    const QDir bin(QDir(payloadDir).filePath(QStringLiteral("bin")));
    return QFileInfo::exists(bin.filePath(QStringLiteral("kwin-glass.so")))
        && QFileInfo::exists(bin.filePath(QStringLiteral("desktop-companion-glass")));
}

QVector<RuntimeDependencyStatus> runtimeDependencies(const ComponentSelection &selection)
{
    QVector<RuntimeDependencyStatus> deps;

    // Qt runtime is required by the installer and management UI (already running
    // if this wizard opened).
    deps.append({
        QStringLiteral("qt"),
        QStringLiteral("Qt runtime"),
        true,
        QStringLiteral("qt6-base"),
        QStringLiteral("qt6-qtbase"),
        QStringLiteral("libqt6widgets6"),
        QStringLiteral("libQt6Widgets6"),
    });

    if (selection.glass) {
        deps.append({
            QStringLiteral("kwin"),
            QStringLiteral("KWin"),
            hasExecutable(QStringLiteral("kwin_wayland")),
            QStringLiteral("kwin"),
            QStringLiteral("kwin"),
            QStringLiteral("kwin-wayland"),
            QStringLiteral("kwin6"),
        });
    }

    if (selection.plasma) {
        deps.append({
            QStringLiteral("plasma"),
            QStringLiteral("Plasma package tools"),
            hasExecutable(QStringLiteral("kpackagetool6")),
            QStringLiteral("kpackage"),
            QStringLiteral("kf6-kpackage"),
            QStringLiteral("kpackagetool6"),
            QStringLiteral("kf6-kpackage"),
        });
    }

    if (selection.spectacle) {
        deps.append({
            QStringLiteral("spectacle"),
            QStringLiteral("Spectacle"),
            hasExecutable(QStringLiteral("spectacle")),
            QStringLiteral("spectacle"),
            QStringLiteral("spectacle"),
            QStringLiteral("kde-spectacle"),
            QStringLiteral("spectacle"),
        });
    }

    return deps;
}

QStringList missingDependencyLabels(const ComponentSelection &selection)
{
    QStringList missing;
    for (const auto &dep : runtimeDependencies(selection)) {
        if (!dep.installed)
            missing.append(dep.label);
    }
    return missing;
}

QString detectPackageManager()
{
    for (const QString &candidate : {
             QStringLiteral("pacman"),
             QStringLiteral("dnf"),
             QStringLiteral("apt-get"),
             QStringLiteral("zypper"),
         }) {
        if (hasExecutable(candidate))
            return candidate;
    }
    return {};
}

QStringList packageInstallCommand(const ComponentSelection &selection)
{
    const QString manager = detectPackageManager();
    if (manager.isEmpty())
        return {};
    QStringList packages;
    for (const auto &dep : runtimeDependencies(selection)) {
        if (dep.installed)
            continue;
        const QString pkg = packageForManager(dep, manager);
        if (!pkg.isEmpty() && !packages.contains(pkg))
            packages.append(pkg);
    }
    if (packages.isEmpty())
        return {};

    QStringList argv{QStringLiteral("pkexec"), manager};
    if (manager == QStringLiteral("pacman")) {
        argv << QStringLiteral("-S") << QStringLiteral("--needed") << QStringLiteral("--noconfirm");
    } else if (manager == QStringLiteral("dnf")) {
        argv << QStringLiteral("install") << QStringLiteral("-y");
    } else if (manager == QStringLiteral("apt-get")) {
        argv << QStringLiteral("install") << QStringLiteral("-y");
    } else if (manager == QStringLiteral("zypper")) {
        argv << QStringLiteral("install") << QStringLiteral("-y");
    }
    argv << packages;
    return argv;
}

} // namespace DesktopComponents
