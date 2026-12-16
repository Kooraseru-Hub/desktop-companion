#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusInterface>
#include <QDBusReply>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSocketNotifier>
#include <QTemporaryFile>
#include <QTimer>
#include <cstdio>
#include <unistd.h>

class CursorReceiver final : public QObject {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.desktopcompanion.Cursor")
public:
    double x = 0, y = 0;
    bool valid = false;
public slots:
    void update(int nx, int ny) { x = nx; y = ny; valid = true; }
};
int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const QString service = QStringLiteral("org.desktopcompanion.Cursor.p%1").arg(app.applicationPid());
    auto bus = QDBusConnection::sessionBus();
    CursorReceiver receiver;
    if (!bus.registerService(service) || !bus.registerObject("/Cursor", &receiver, QDBusConnection::ExportAllSlots)) return 1;
    QTemporaryFile script;
    const QString code = QStringLiteral(
        "var sent=0;function publish(){var now=Date.now();if(now-sent<33)return;sent=now;var p=workspace.cursorPos;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','update',p.x,p.y);}\n"
        "workspace.cursorPosChanged.connect(publish);publish();\n").arg(service);
    const QByteArray source = code.toUtf8();
    if (!script.open() || script.write(source) != source.size() || !script.flush()) {
        qWarning() << "Could not write KWin cursor script:" << script.errorString();
        return 1;
    }
    QDBusInterface scripting("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", bus);
    const QString name = QStringLiteral("desktop-companion-cursor-%1").arg(app.applicationPid());
    QDBusReply<int> loaded = scripting.call("loadScript", script.fileName(), name);
    if (!loaded.isValid() || loaded.value() < 0) {
        qWarning() << "Could not load KWin cursor script:" << loaded.error().message();
        return 1;
    }
    QDBusInterface instance("org.kde.KWin", QStringLiteral("/Scripting/Script%1").arg(loaded.value()), "org.kde.kwin.Script", bus);
    const auto started = instance.call("run");
    // KWin versions that assign IDs by script count can reuse an occupied object
    // path when another companion's script is unloaded. In that case run()
    // addresses the existing script, while Scripting.start() starts pending scripts.
    QTimer::singleShot(500, &app, [&] {
        if (receiver.valid)
            return;
        const auto retry = scripting.call("start");
        if (retry.type() == QDBusMessage::ErrorMessage)
            qWarning() << "Could not start KWin cursor script:" << retry.errorMessage();
    });
    if (started.type() == QDBusMessage::ErrorMessage)
        qWarning() << "Direct KWin cursor script start failed:" << started.errorMessage();
    QObject::connect(&app, &QCoreApplication::aboutToQuit, [&] { scripting.call("unloadScript", name); });
    QSocketNotifier input(STDIN_FILENO, QSocketNotifier::Read);
    QObject::connect(&input, &QSocketNotifier::activated, [&] { char c; if (::read(STDIN_FILENO, &c, 1) <= 0 || c == 'q') app.quit(); });
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&] {
        if (!receiver.valid) return;
        const auto json = QJsonDocument(QJsonObject{{"x", receiver.x}, {"y", receiver.y}}).toJson(QJsonDocument::Compact);
        std::fwrite(json.constData(), 1, static_cast<size_t>(json.size()), stdout);
        std::fputc('\n', stdout); std::fflush(stdout);
    });
    timer.start(33);
    return app.exec();
}
#include "cursor.moc"
