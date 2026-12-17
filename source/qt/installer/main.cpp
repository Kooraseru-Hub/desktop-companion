#include "InstallerWizard.h"

#include <QApplication>
#include <QIcon>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion Setup"));
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion.setup"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    InstallerWizard wizard;
    wizard.show();
    return app.exec();
}
