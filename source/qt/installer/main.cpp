#include "InstallerWizard.h"

#include <QApplication>
#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QIcon>
#include <QProcessEnvironment>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion Setup"));
    // The installer belongs to the application and does not install a separate
    // setup desktop entry. Use the application's registered desktop identity.
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    bool previewMode = QCoreApplication::arguments().contains(QStringLiteral("--preview"));
    QString payloadDir = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_PAYLOAD"));
    if (payloadDir.isEmpty()) {
        const QString siblingPayload = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("payload"));
        payloadDir = QFileInfo::exists(siblingPayload + QStringLiteral("/bin/desktop-companion"))
            ? siblingPayload : QCoreApplication::applicationDirPath();
    }
    if (payloadDir.isEmpty() || !QFileInfo::exists(payloadDir + QStringLiteral("/bin/desktop-companion")))
        previewMode = true;

    InstallerWizard wizard(previewMode, payloadDir);
    wizard.show();
    return app.exec();
}
