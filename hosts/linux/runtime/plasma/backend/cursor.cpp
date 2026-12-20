#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusInterface>
#include <QDBusReply>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonArray>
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
    bool windowsReady = false;
    bool alwaysOnTop = false;
    QJsonArray windows;
public slots:
    void update(int nx, int ny) { x = nx; y = ny; valid = true; }
    bool getAlwaysOnTop() const { return alwaysOnTop; }
    void setAlwaysOnTop(bool enabled) { alwaysOnTop = enabled; }
    void updateWindows(const QString &json) {
        const auto document = QJsonDocument::fromJson(json.toUtf8());
        if (document.isArray()) { windows = document.array(); windowsReady = true; }
    }
};
int main(int argc, char **argv) {
    QCoreApplication app(argc, argv);
    const QString service = QStringLiteral("org.desktopcompanion.Cursor.p%1").arg(app.applicationPid());
    auto bus = QDBusConnection::sessionBus();
    CursorReceiver receiver;
    if (!bus.registerService(service) || !bus.registerObject("/Cursor", &receiver, QDBusConnection::ExportAllSlots)) {
        qWarning() << "Could not register the KWin cursor bridge:" << bus.lastError().message();
        return 1;
    }
    QTemporaryFile script;
    const QString code = QStringLiteral(
        "var sent=0,windowsSent=0,closed=new Set();function publish(){var now=Date.now();if(now-sent<33)return;sent=now;var p=workspace.cursorPos;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','update',p.x,p.y);if(now-windowsSent>=100){windowsSent=now;publishWindows();}}\n"
        "workspace.cursorPosChanged.connect(publish);publish();\n"
        "var layerState=null,layerPollAt=0,layerPollPending=false;"
        "function syncLayerState(){var now=Date.now();if(layerPollPending||now-layerPollAt<250)return;layerPollAt=now;layerPollPending=true;"
        "callDBus('%1','/Cursor','org.desktopcompanion.Cursor','getAlwaysOnTop',function(above){layerPollPending=false;above=!!above;if(layerState===above)return;layerState=above;"
        "workspace.windowList().forEach(function(w){if(w.resourceClass==='desktop-companion'&&w.windowType===2&&w.keepAbove!==above)w.keepAbove=above;});});}"
        "function publishWindows() {"
        "var activity=workspace.currentActivity;"
        "var windows=workspace.stackingOrder.filter(function(w) {"
        "return (w.normalWindow || w.dialog) && !closed.has(String(w.internalId));"
        "}).map(function(w) {var g=w.frameGeometry;"
        "var desktopVisible=!w.desktops.length || w.desktops.includes(workspace.currentDesktopForScreen(w.output));"
        "var activityVisible=!w.activities.length || w.activities.indexOf(activity)!==-1;"
        "var visible=!w.minimized&&!w.hidden&&desktopVisible&&activityVisible;"
        "return {id:String(w.internalId),x:g.x,y:g.y,width:g.width,height:g.height,visible:visible,snapEligible:visible&&!w.fullScreen};});"
        "callDBus('%1','/Cursor','org.desktopcompanion.Cursor','updateWindows',JSON.stringify(windows));"
        "syncLayerState();"
        "}\n"
        "function connect(signal, fn){if(signal)signal.connect(fn);}"
        "var tracked=[];"
        "function watchWindows(){"
        "var current=workspace.stackingOrder;"
        "closed.forEach(function(id){if(!current.some(function(w){return String(w.internalId)===id;}))closed.delete(id);});"
        "current.forEach(function(w){if(w.resourceClass==='desktop-companion'&&w.windowType===2&&layerState!==null&&w.keepAbove!==layerState)w.keepAbove=layerState;"
        "if(!(w.normalWindow || w.dialog) || tracked.indexOf(w)!==-1)return;"
        "tracked.push(w);connect(w.frameGeometryChanged,publishWindows);"
        "connect(w.minimizedChanged,publishWindows);connect(w.desktopsChanged,publishWindows);"
        "connect(w.activitiesChanged,publishWindows);connect(w.fullScreenChanged,publishWindows);"
        "connect(w.hiddenChanged,publishWindows);"
        "var id=String(w.internalId);connect(w.closed,function(){closed.add(id);publishWindows();});});"
        "publishWindows();}"
        "workspace.windowAdded.connect(watchWindows);"
        "workspace.windowRemoved.connect(function(w){closed.add(String(w.internalId));tracked=tracked.filter(function(item){return item!==w;});publishWindows();});"
        "connect(workspace.stackingOrderChanged,publishWindows);"
        "connect(workspace.currentDesktopChanged,publishWindows);"
        "connect(workspace.currentActivityChanged,publishWindows);watchWindows();\n").arg(service);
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
        if (receiver.valid && receiver.windowsReady)
            return;
        const auto retry = scripting.call("start");
        if (retry.type() == QDBusMessage::ErrorMessage)
            qWarning() << "Could not start KWin cursor script:" << retry.errorMessage();
    });
    if (started.type() == QDBusMessage::ErrorMessage)
        qWarning() << "Direct KWin cursor script start failed:" << started.errorMessage();
    QObject::connect(&app, &QCoreApplication::aboutToQuit, [&] { scripting.call("unloadScript", name); });
    QByteArray inputBuffer;
    QSocketNotifier input(STDIN_FILENO, QSocketNotifier::Read);
    QObject::connect(&input, &QSocketNotifier::activated, [&] {
        char bytes[256];
        const auto count = ::read(STDIN_FILENO, bytes, sizeof(bytes));
        if (count <= 0) { app.quit(); return; }
        inputBuffer.append(bytes, static_cast<qsizetype>(count));
        qsizetype newline = -1;
        while ((newline = inputBuffer.indexOf('\n')) >= 0) {
            const auto line = inputBuffer.left(newline);
            inputBuffer.remove(0, newline + 1);
            const auto document = QJsonDocument::fromJson(line);
            if (document.isObject() && document.object().contains(QStringLiteral("alwaysOnTop")))
                receiver.setAlwaysOnTop(document.object().value(QStringLiteral("alwaysOnTop")).toBool());
        }
    });
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&] {
        if (!receiver.valid && !receiver.windowsReady) return;
        QJsonObject sample;
        if (receiver.valid) {
            sample.insert("x", receiver.x);
            sample.insert("y", receiver.y);
        }
        if (receiver.windowsReady) {
            sample.insert("windows", receiver.windows);
        }
        const auto json = QJsonDocument(sample).toJson(QJsonDocument::Compact);
        std::fwrite(json.constData(), 1, static_cast<size_t>(json.size()), stdout);
        std::fputc('\n', stdout); std::fflush(stdout);
    });
    timer.start(33);
    return app.exec();
}
#include "cursor.moc"
