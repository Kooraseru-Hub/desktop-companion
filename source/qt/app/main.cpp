#include "AppearanceManager.h"
#include "AppDataLocation.h"
#include <cstdio>
#ifdef DC_ENABLE_APPEARANCE_PROBE
#include "AppearanceProbe.h"
#endif
#include "MainWindow.h"
#include "RuntimeBridge.h"
#ifdef DC_ENABLE_PLASMA
#include "PlasmaManagement.h"
#endif

#include <QApplication>
#include <QFileInfo>
#include <QSettings>
#include <QIcon>
#include <QMessageBox>
#include <QPushButton>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion"));
    app.setOrganizationName(QStringLiteral("Kooraseru"));
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    QString previewSnapshotPath;
    const QStringList arguments = app.arguments();
    if (arguments.contains(QStringLiteral("--version"))) {
        std::puts("Desktop Companion " DC_BUILD_REVISION);
        return 0;
    }
    const bool interactivePreview = arguments.contains(QStringLiteral("--ui-preview"));
    if (interactivePreview && qEnvironmentVariableIsEmpty("DESKTOP_COMPANION_DATA")) {
        QMessageBox::critical(nullptr, QStringLiteral("Desktop Companion"),
                              QStringLiteral("Set an isolated DESKTOP_COMPANION_DATA directory for the UI probe."));
        return 2;
    }
    const int previewArg = arguments.indexOf(QStringLiteral("--preview-snapshot"));
    if (previewArg >= 0) {
        if (previewArg + 1 >= arguments.size() || !QFileInfo::exists(arguments.at(previewArg + 1))) {
            QMessageBox::critical(nullptr, QStringLiteral("Desktop Companion"),
                                  QStringLiteral("The preview snapshot file could not be opened."));
            return 2;
        }
        previewSnapshotPath = arguments.at(previewArg + 1);
    }

    initializeCompanionData();
    const int importIndex = arguments.indexOf(QStringLiteral("--import-appearance"));
    if (importIndex >= 0) {
        AppearanceManager appearance(app);
        QString error;
        if (!appearance.importPreferences(arguments.value(importIndex + 1), &error)) {
            std::fprintf(stderr, "%s\n", qPrintable(error));
            return 2;
        }
        return 0;
    }

#ifdef DC_ENABLE_PLASMA
    if (!interactivePreview && previewSnapshotPath.isEmpty() && PlasmaManagement::activateExisting())
        return 0;
#endif

    if (interactivePreview) {
        QSettings::setDefaultFormat(QSettings::IniFormat);
        QSettings::setPath(QSettings::IniFormat, QSettings::UserScope,
                           qEnvironmentVariable("DESKTOP_COMPANION_DATA"));
    }

    const bool safeAppearance = arguments.contains(QStringLiteral("--safe-appearance"));
    AppearanceManager appearance(app);
    appearance.applySaved(safeAppearance);

    RuntimeBridge bridge(nullptr, previewSnapshotPath);
    MainWindow window(&bridge, &appearance);
    QObject::connect(&appearance, &AppearanceManager::materialBackendUnavailable, &window,
        [&window, &appearance](const QString &message) {
            auto *dialog = new QMessageBox(QMessageBox::Warning, QObject::tr("Appearance"), message,
                QMessageBox::Ok, &window);
            auto *recover = dialog->addButton(QObject::tr("Use System Appearance"), QMessageBox::ActionRole);
            QObject::connect(recover, &QPushButton::clicked, &appearance, [&appearance, &window] {
                auto selection = appearance.activeSelection();
                selection.appThemeId = QStringLiteral("system");
                QString error;
                if (!appearance.commit(selection, &error))
                    QMessageBox::warning(&window, QObject::tr("Appearance"), error);
            });
            dialog->setAttribute(Qt::WA_DeleteOnClose);
            dialog->open();
        });
#ifdef DC_ENABLE_PLASMA
    PlasmaManagement plasma(bridge, window, !interactivePreview && previewSnapshotPath.isEmpty());
#endif
    const int probeIndex = arguments.indexOf(QStringLiteral("--appearance-probe"));
#ifdef DC_ENABLE_APPEARANCE_PROBE
    if (interactivePreview && probeIndex > 0 && probeIndex + 1 < arguments.size()
        && QFileInfo(arguments.at(probeIndex + 1)).isDir()) {
        startAppearanceProbe(window, appearance, arguments.at(probeIndex + 1));
    }
#else
    Q_UNUSED(probeIndex);
#endif
    window.show();

    return app.exec();
}
