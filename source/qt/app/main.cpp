#include "MainWindow.h"
#include "RuntimeBridge.h"

#include <QApplication>
#include <QIcon>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion"));
    app.setOrganizationName(QStringLiteral("Kooraseru"));
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    RuntimeBridge bridge;
    MainWindow window(&bridge);
    window.show();

    return app.exec();
}
