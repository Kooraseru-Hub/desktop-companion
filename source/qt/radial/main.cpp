#include "RadialWidget.h"
#include "AppDataLocation.h"
#include "RuntimeBridge.h"

#include <QApplication>
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QIcon>

int main(int argc, char *argv[])
{
    QApplication app(argc, argv);
    app.setApplicationName(QStringLiteral("Desktop Companion Radial"));
    app.setDesktopFileName(QStringLiteral("io.kooraseru.desktop-companion.radial"));
    app.setWindowIcon(QIcon(QStringLiteral(":/icons/icon.png")));

    QCommandLineParser parser;
    QCommandLineOption charOpt(QStringLiteral("character"), QStringLiteral("Target character ID"), QStringLiteral("id"));
    QCommandLineOption xOpt(QStringLiteral("x"), QStringLiteral("Anchor X coordinate"), QStringLiteral("px"));
    QCommandLineOption yOpt(QStringLiteral("y"), QStringLiteral("Anchor Y coordinate"), QStringLiteral("px"));
    QCommandLineOption followOpt(QStringLiteral("follow-stdin"), QStringLiteral("Read rig coordinates from stdin"));
    parser.addOption(charOpt);
    parser.addOption(xOpt);
    parser.addOption(yOpt);
    parser.addOption(followOpt);
    parser.process(app);

    const QString targetId = parser.value(charOpt);
    const bool hasAnchor = parser.isSet(xOpt) && parser.isSet(yOpt);
    const QPoint anchor(parser.value(xOpt).toInt(), parser.value(yOpt).toInt());
    const bool followStdin = parser.isSet(followOpt);

    initializeCompanionData();
    RuntimeBridge bridge;
    RadialWidget widget(&bridge, targetId, hasAnchor, anchor, followStdin);
    widget.show();

    return app.exec();
}
