#include "RadialWidget.h"
#include "RuntimeBridge.h"

#include <QApplication>
#include <QIcon>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion Radial Preview"));
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion.radial"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    RuntimeBridge bridge;
    RadialWidget widget(&bridge);
    widget.show();

    return app.exec();
}
