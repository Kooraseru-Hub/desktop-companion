#include <QCoreApplication>
#include <QDateTime>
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
    QString experimentalAttachmentJson = QStringLiteral("{\"active\":false}");
    QJsonArray windows;
    qint64 windowsUpdatedAt = 0;
    qint64 windowsReceivedAt = 0;
    quint64 windowsRevision = 0;
public slots:
    void update(int nx, int ny) { x = nx; y = ny; valid = true; }
    bool getAlwaysOnTop() const { return alwaysOnTop; }
    void setAlwaysOnTop(bool enabled) { alwaysOnTop = enabled; }
    QString getExperimentalAttachment() const { return experimentalAttachmentJson; }
    void ackExperimentalAttachment(const QString &appId, int seq) {
        QJsonObject ack;
        ack.insert("appId", appId);
        ack.insert("seq", static_cast<qint64>(seq));
        QJsonObject out;
        out.insert("attachedAck", ack);
        const auto json = QJsonDocument(out).toJson(QJsonDocument::Compact);
        std::fwrite(json.constData(), 1, static_cast<size_t>(json.size()), stdout);
        std::fputc('\n', stdout);
        std::fflush(stdout);
    }
    void updateWindows(const QString &json) {
        const auto document = QJsonDocument::fromJson(json.toUtf8());
        if (!document.isObject()) return;
        const auto object = document.object();
        const auto revision = object.value("revision").toVariant().toULongLong();
        if (revision <= windowsRevision) return;
        const auto receivedAt = QDateTime::currentMSecsSinceEpoch();
        if (object.value("full").toBool()) {
            if (!object.value("windows").isArray()) return;
            windows = object.value("windows").toArray();
            for (qsizetype index = 0; index < windows.size(); ++index) {
                auto window = windows[index].toObject();
                window.insert("updatedAt", window.value("updatedAt").toString().toLongLong());
                window.insert("receivedAt", receivedAt);
                windows[index] = window;
            }
        } else {
            if (!object.value("changes").isArray()) return;
            const auto changes = object.value("changes").toArray();
            for (const auto &changeValue : changes) {
                const auto change = changeValue.toObject();
                const auto id = change.value("id").toString();
                if (id.isEmpty()) continue;
                for (qsizetype index = 0; index < windows.size(); ++index) {
                    auto window = windows[index].toObject();
                    if (window.value("id").toString() != id) continue;
                    for (const auto key : {"x", "y", "width", "height", "panelEdge", "visible", "snapEligible"}) {
                        if (change.contains(QLatin1String(key))) window.insert(QLatin1String(key), change.value(QLatin1String(key)));
                    }
                    window.insert("updatedAt", change.value("updatedAt").toString().toLongLong());
                    window.insert("receivedAt", receivedAt);
                    windows[index] = window;
                    break;
                }
            }
        }
        windowsUpdatedAt = object.value("updatedAt").toString().toLongLong();
        windowsReceivedAt = receivedAt;
        windowsRevision = revision;
        windowsReady = true;
        QJsonObject sample;
        sample.insert("windows", windows);
        sample.insert("windowsUpdatedAt", windowsUpdatedAt);
        sample.insert("windowsReceivedAt", windowsReceivedAt);
        sample.insert("windowsRevision", static_cast<qint64>(windowsRevision));
        const auto output = QJsonDocument(sample).toJson(QJsonDocument::Compact);
        std::fwrite(output.constData(), 1, static_cast<size_t>(output.size()), stdout);
        std::fputc('\n', stdout);
        std::fflush(stdout);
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
        "var sent=0,windowsSent=0,closed=new Set(),windowsRevision=0,windowsInFlight=false,pendingFull=null,pendingChanges={};"
        "function isPanel(w){return w.dock&&(String(w.resourceClass)==='plasmashell'||String(w.resourceClass)==='org.kde.plasmashell'||w.desktopFileName==='org.kde.plasmashell');}"
        "function isExperimentalCompanion(w){var rc=String(w.resourceClass);return rc==='desktop-companion-experimental'||rc==='io.kooraseru.DesktopCompanion.Experimental'||rc.indexOf('desktop-companion-attached-')===0;}"
        "function trackedWindow(w){if(isExperimentalCompanion(w))return false;return w.normalWindow||w.dialog||isPanel(w);}"
        "function panelEdge(w,g){var o=w.output;if(!isPanel(w)||!o)return null;var s=o.geometry;if(!s)return null;return g.width>=g.height?(g.y+g.height/2<s.y+s.height/2?'top':'bottom'):(g.x+g.width/2<s.x+s.width/2?'left':'right');}"
        "function visibleWindow(w,g){var o=w.output,desktopVisible=!w.desktops.length||(o&&w.desktops.includes(workspace.currentDesktopForScreen(o)));var activityVisible=!w.activities.length||w.activities.indexOf(workspace.currentActivity)!==-1;if(w.minimized||w.hidden||!desktopVisible||!activityVisible)return false;if(!isPanel(w)||!o)return true;var s=o.geometry;return w.readyForPainting!==false&&(!s||(g.x<s.x+s.width&&g.x+g.width>s.x&&g.y<s.y+s.height&&g.y+g.height>s.y));}"
        "function makeFull(){var now=String(Date.now());var windows=workspace.stackingOrder.filter(function(w){return trackedWindow(w)&&!closed.has(String(w.internalId));}).map(function(w){var g=w.frameGeometry,visible=visibleWindow(w,g),panel=isPanel(w);return {id:String(w.internalId),x:g.x,y:g.y,width:g.width,height:g.height,visible:visible,snapEligible:visible&&!panel&&!w.fullScreen,panelEdge:panelEdge(w,g),updatedAt:now};});return {full:true,updatedAt:now,windows:windows};}"
        "function mergeGeometry(change){pendingChanges[change.id]=change;}"
        "function flushWindows(){if(windowsInFlight)return;var payload;if(pendingFull){payload=pendingFull;pendingFull=null;pendingChanges={};}else{var changes=Object.keys(pendingChanges).map(function(id){return pendingChanges[id];});if(!changes.length)return;pendingChanges={};payload={full:false,updatedAt:changes.reduce(function(latest,change){return change.updatedAt>latest?change.updatedAt:latest;},changes[0].updatedAt),changes:changes};}payload.revision=++windowsRevision;windowsInFlight=true;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','updateWindows',JSON.stringify(payload),function(){windowsInFlight=false;flushWindows();});}"
        "function publishWindows(){var snapshot=makeFull();if(windowsInFlight){pendingFull=snapshot;pendingChanges={};}else{pendingFull=snapshot;flushWindows();}syncLayerState();syncExperimentalState(false);}"
        "function publishGeometry(w){var g=w.frameGeometry,change={id:String(w.internalId),x:g.x,y:g.y,width:g.width,height:g.height,updatedAt:String(Date.now())};if(isPanel(w)){change.panelEdge=panelEdge(w,g);change.visible=visibleWindow(w,g);}if(windowsInFlight){if(pendingFull){pendingFull=makeFull();pendingChanges={};}else{mergeGeometry(change);}}else{pendingChanges={};mergeGeometry(change);flushWindows();}}"
        "function publish(){var now=Date.now();if(now-sent>=16){sent=now;var p=workspace.cursorPos;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','update',p.x,p.y);}if(now-windowsSent>=100){windowsSent=now;publishWindows();}syncExperimentalState(false);}\n"
        "workspace.cursorPosChanged.connect(publish);publish();\n"
        "var layerState=null,layerPollAt=0,layerPollPending=false;"
        "function syncLayerState(){var now=Date.now();if(layerPollPending||now-layerPollAt<250)return;layerPollAt=now;layerPollPending=true;"
        "callDBus('%1','/Cursor','org.desktopcompanion.Cursor','getAlwaysOnTop',function(above){layerPollPending=false;above=!!above;if(layerState===above)return;layerState=above;"
        "workspace.windowList().forEach(function(w){if(w.resourceClass==='desktop-companion'&&w.windowType===2&&w.keepAbove!==above)w.keepAbove=above;});});}"
        "var lastNonCompanionActive=(workspace.activeWindow&&!isExperimentalCompanion(workspace.activeWindow)&&trackedWindow(workspace.activeWindow)&&!isPanel(workspace.activeWindow))?workspace.activeWindow:null,expConfig={active:false,appId:'',targetId:'',targetClass:'',offsetX:40,offsetY:-290,seq:0},expCompanion=null,expTarget=null,expConnectedTarget=null,expPollAt=0,expPollPending=false,expLastAckedSeq=0;"
        "function configureExperimentalCompanion(c){if(!c)return;c.skipTaskbar=true;c.skipPager=true;c.skipSwitcher=true;c.noBorder=true;c.keepAbove=true;if(workspace.activeWindow===c&&lastNonCompanionActive&&!lastNonCompanionActive.deleted){workspace.activeWindow=lastNonCompanionActive;}}"
        "function findExperimentalCompanion(){var list=workspace.windowList();for(var i=0;i<list.length;i++){var rc=String(list[i].resourceClass);if(expConfig.appId){if(rc===expConfig.appId)return list[i];}else if(isExperimentalCompanion(list[i])){return list[i];}}return null;}"
        "function findExperimentalTarget(){var list=workspace.stackingOrder;if(expConfig.targetId){for(var i=list.length-1;i>=0;i--){if(String(list[i].internalId)===expConfig.targetId)return list[i];}}if(expConfig.targetClass){var needle=expConfig.targetClass.toLowerCase();for(var i=list.length-1;i>=0;i--){var w=list[i];if(isExperimentalCompanion(w)||!trackedWindow(w)||isPanel(w))continue;if(String(w.resourceClass).toLowerCase().indexOf(needle)!==-1)return w;}}if(lastNonCompanionActive&&!lastNonCompanionActive.deleted&&trackedWindow(lastNonCompanionActive)&&!isPanel(lastNonCompanionActive))return lastNonCompanionActive;for(var i=list.length-1;i>=0;i--){var w=list[i];if(trackedWindow(w)&&!isPanel(w)&&!w.minimized&&!w.hidden)return w;}return null;}"
        "function ackExp(){var seq=expConfig.seq||0;if(seq>expLastAckedSeq&&expConfig.appId){expLastAckedSeq=seq;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','ackExperimentalAttachment',String(expConfig.appId),seq);}}"
        "function syncExperimentalPosition(){if(!expConfig.active)return;if(!expCompanion||expCompanion.deleted)expCompanion=findExperimentalCompanion();if(!expTarget||expTarget.deleted)expTarget=findExperimentalTarget();if(!expCompanion||!expTarget)return;configureExperimentalCompanion(expCompanion);if(expTarget.minimized||expTarget.hidden){if(!expCompanion.minimized)expCompanion.minimized=true;ackExp();return;}if(expCompanion.minimized)expCompanion.minimized=false;var tg=expTarget.frameGeometry,cg=expCompanion.frameGeometry;var nx=Math.round(tg.x+expConfig.offsetX),ny=Math.round(tg.y+expConfig.offsetY);if(cg.x!==nx||cg.y!==ny){expCompanion.frameGeometry={x:nx,y:ny,width:cg.width,height:cg.height};}ackExp();}"
        "function bindExperimentalTarget(){if(!expConfig.active){expTarget=null;expCompanion=null;ackExp();return;}expCompanion=findExperimentalCompanion();if(expCompanion)configureExperimentalCompanion(expCompanion);var nextTarget=findExperimentalTarget();if(nextTarget!==expTarget){expTarget=nextTarget;if(expTarget&&expConnectedTarget!==expTarget){expConnectedTarget=expTarget;connect(expTarget.frameGeometryChanged,syncExperimentalPosition);connect(expTarget.interactiveMoveResizeStepped,syncExperimentalPosition);connect(expTarget.minimizedChanged,syncExperimentalPosition);connect(expTarget.hiddenChanged,syncExperimentalPosition);}}syncExperimentalPosition();}"
        "function syncExperimentalState(force){var now=Date.now();if(expPollPending||(!force&&now-expPollAt<50))return;expPollAt=now;expPollPending=true;callDBus('%1','/Cursor','org.desktopcompanion.Cursor','getExperimentalAttachment',function(raw){expPollPending=false;try{expConfig=JSON.parse(raw);}catch(e){return;}bindExperimentalTarget();});}"
        "function connect(signal, fn){if(signal)signal.connect(fn);}"
        "connect(workspace.windowActivated,function(w){if(!w)return;if(isExperimentalCompanion(w)){configureExperimentalCompanion(w);if(lastNonCompanionActive&&!lastNonCompanionActive.deleted){workspace.activeWindow=lastNonCompanionActive;}return;}if(trackedWindow(w)&&!isPanel(w)){lastNonCompanionActive=w;if(expConfig.active&&!expConfig.targetId&&!expConfig.targetClass)bindExperimentalTarget();}});"
        "var tracked=[];"
        "function watchWindows(){"
        "var current=workspace.stackingOrder;"
        "closed.forEach(function(id){if(!current.some(function(w){return String(w.internalId)===id;}))closed.delete(id);});"
        "current.forEach(function(w){if(w.resourceClass==='desktop-companion'&&w.windowType===2&&layerState!==null&&w.keepAbove!==layerState)w.keepAbove=layerState;"
        "if(isExperimentalCompanion(w)){configureExperimentalCompanion(w);syncExperimentalState(true);}"
        "if(!trackedWindow(w)||tracked.indexOf(w)!==-1)return;"
        "tracked.push(w);connect(w.frameGeometryChanged,function(){publishGeometry(w);});"
        "connect(w.minimizedChanged,publishWindows);connect(w.desktopsChanged,publishWindows);"
        "connect(w.activitiesChanged,publishWindows);connect(w.fullScreenChanged,publishWindows);"
        "connect(w.hiddenChanged,publishWindows);connect(w.outputChanged,publishWindows);"
        "if(isPanel(w)){connect(w.windowShown,publishWindows);connect(w.windowHidden,publishWindows);connect(w.readyForPaintingChanged,publishWindows);}"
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
            if (document.isObject() && document.object().contains(QStringLiteral("experimentalAttach")))
                receiver.experimentalAttachmentJson = QString::fromUtf8(
                    QJsonDocument(document.object().value(QStringLiteral("experimentalAttach")).toObject())
                        .toJson(QJsonDocument::Compact));
        }
    });
    QTimer timer;
    QObject::connect(&timer, &QTimer::timeout, [&] {
        if (!receiver.valid) return;
        QJsonObject sample;
        sample.insert("x", receiver.x);
        sample.insert("y", receiver.y);
        const auto json = QJsonDocument(sample).toJson(QJsonDocument::Compact);
        std::fwrite(json.constData(), 1, static_cast<size_t>(json.size()), stdout);
        std::fputc('\n', stdout); std::fflush(stdout);
    });
    timer.start(16);
    return app.exec();
}
#include "cursor.moc"
