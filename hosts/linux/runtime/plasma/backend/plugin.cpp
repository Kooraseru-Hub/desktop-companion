#include <cmath>
#include <QQmlExtensionPlugin>
#include <QQmlEngine>
#include <QGuiApplication>
#include <QScreen>
#include <QDir>
#include <QSaveFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonArray>
#include <QUrl>
#include <QFileInfo>
#include <QDateTime>
#include <QProcess>
#include <QTemporaryDir>
#include <QStandardPaths>
#include <QTimer>
#include <KConfig>
#include <KConfigGroup>
#include <memory>

class FrameController : public QObject {
    Q_OBJECT
    Q_PROPERTY(double roamingSpeed READ roamingSpeed NOTIFY roamingSpeedChanged)
    Q_PROPERTY(QString notice READ notice NOTIFY noticeChanged)
    Q_PROPERTY(QString primaryModel READ primaryModel NOTIFY primaryModelChanged)
    Q_PROPERTY(bool selecting READ selecting NOTIFY selectingChanged)
    Q_PROPERTY(bool running READ running NOTIFY runningChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(double avatarScale READ avatarScale NOTIFY avatarScaleChanged)
    Q_PROPERTY(bool debugSkeleton READ debugSkeleton NOTIFY debugSkeletonChanged)
    Q_PROPERTY(bool debugGaze READ debugGaze NOTIFY debugGazeChanged)
    Q_PROPERTY(bool debugIk READ debugIk NOTIFY debugIkChanged)
    Q_PROPERTY(bool footIk READ footIk NOTIFY footIkChanged)
    Q_PROPERTY(bool mouseTracking READ mouseTracking NOTIFY mouseTrackingChanged)
    Q_PROPERTY(double lookTransition READ lookTransition NOTIFY lookTransitionChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    Q_PROPERTY(QRectF area READ area NOTIFY areaChanged)
public:
    explicit FrameController(QObject *parent = nullptr) : QObject(parent) {
        m_timer.setInterval(500);
        connect(&m_timer, &QTimer::timeout, this, [this] {
            const bool current = processRunning();
            if (current != m_running) { m_running = current; Q_EMIT runningChanged(); }
            QFile selection(runtime()+"/selection.json");
            if (current && selection.open(QIODevice::ReadOnly)) {
                const auto failure=QJsonDocument::fromJson(selection.readAll()).object().value("failure").toObject().value("detail").toString();
                if (failure!=m_selectionError) {
                    if (!failure.isEmpty() || m_error==m_selectionError) setError(failure);
                    m_selectionError=failure;
                }
            }
        });
        m_timer.start();
        loadPreferences();
        publish();
    }
    ~FrameController() override {
        if (m_selection) { m_selection->kill(); m_selection->waitForFinished(2000); }
    }
    QString notice() const {return m_notice;}
    QString primaryModel() const {return m_preferences.value("model.primary").toObject().value("path").toString();}
    Q_INVOKABLE void setPrimaryModel(const QUrl &url) {
        if (!url.isLocalFile()) {setError(tr("Choose a local model file."));return;}
        const QString path=url.toLocalFile();
        if (!bridge({"--primary-model",path})) return;
        m_preferences.insert("model.primary",QJsonObject{{"path",path}});
        m_notice=tr("Primary model saved. Stop and start the companion to load it.");
        Q_EMIT noticeChanged();Q_EMIT primaryModelChanged();
    }
    Q_INVOKABLE void restoreFactory() {
        const QString name="factory-"+QDateTime::currentDateTimeUtc().toString("yyyyMMdd-hhmmss-zzz");
        if (!bridge({"--restore-factory",name})) return;
        m_notice=tr("Packaged resources restored to Workshop collection %1. Your primary preference is unchanged.").arg(name);
        Q_EMIT noticeChanged();
    }
    double roamingSpeed() const {return m_preferences.value("locomotion").toObject().value("speed").toDouble(200.0);}
    Q_INVOKABLE void setRoamingSpeed(double speed) {
        if (!std::isfinite(speed) || speed<1.0 || speed>2000.0) return;
        auto settings=m_preferences.value("locomotion").toObject();settings.insert("speed",speed);
        if (!writePreference("locomotion",settings)) return;
        publish();Q_EMIT roamingSpeedChanged();
    }
    bool mouseTracking() const {
        return m_preferences.value("mouse_tracking").toBool(true);
    }
    double lookTransition() const {
        return m_preferences.value("look_transition").toDouble(0.65);
    }
    Q_INVOKABLE void setMouseTracking(bool enabled) {
        if (!writePreference("mouse_tracking", enabled)) return;
        publish(); Q_EMIT mouseTrackingChanged();
    }
    Q_INVOKABLE void setLookTransition(double seconds) {
        if (!std::isfinite(seconds) || seconds<0.2 || seconds>3.0) return;
        if (!writePreference("look_transition", seconds)) return;
        publish(); Q_EMIT lookTransitionChanged();
    }
    double avatarScale() const {
        return m_preferences.value("avatar_scale").toDouble(1.0);
    }
    Q_INVOKABLE void setAvatarScale(double scale) {
        if (!std::isfinite(scale) || scale<0.25 || scale>2.0) return;
        if (!writePreference("avatar_scale", scale)) return;
        publish(); Q_EMIT avatarScaleChanged();
    }
    bool debugSkeleton() const {
        return m_preferences.value("debug.skeleton").toBool(false);
    }
    Q_INVOKABLE void setDebugSkeleton(bool enabled) {
        if (!writePreference("debug.skeleton", enabled)) return;
        publish(); Q_EMIT debugSkeletonChanged();
    }
    bool debugGaze() const {
        return m_preferences.value("debug.gaze").toBool(false);
    }
    Q_INVOKABLE void setDebugGaze(bool enabled) {
        if (!writePreference("debug.gaze", enabled)) return;
        publish(); Q_EMIT debugGazeChanged();
    }
    bool debugIk() const {
        return m_preferences.value("debug.foot_ik").toBool(false);
    }
    Q_INVOKABLE void setDebugIk(bool enabled) {
        if (!writePreference("debug.foot_ik", enabled)) return;
        publish(); Q_EMIT debugIkChanged();
    }
    bool footIk() const {
        return m_preferences.value("foot_ik").toBool(false);
    }
    Q_INVOKABLE void setFootIk(bool enabled) {
        if (!writePreference("foot_ik", enabled)) return;
        publish(); Q_EMIT footIkChanged();
    }
    bool selecting() const { return m_selection != nullptr; }
    bool running() const { return m_running; }
    bool busy() const { return m_control != nullptr; }
    QString error() const { return m_error; }
    QRectF area() const {
        const auto frame=m_preferences.value("platform.linux.frame").toObject();
        QRectF rect(frame.value("x").toDouble(),frame.value("y").toDouble(),frame.value("width").toDouble(),frame.value("height").toDouble());
        for (auto screen : QGuiApplication::screens()) {
            if (screen->name()==frame.value("output").toString()) return rect.translated(screen->geometry().topLeft());
        }
        return {};
    }
    Q_INVOKABLE bool setArea(QRectF selection) {
        const QRect rect = selection.toAlignedRect();
        QScreen *screen = QGuiApplication::screenAt(rect.center());
        if (!screen || !screen->geometry().contains(rect) || rect.width()<160 || rect.height()<180) {
            setError(tr("Choose an area at least 160 × 180 that fits on one screen.")); return false;
        }
        const QRect local=rect.translated(-screen->geometry().topLeft());
        const QJsonObject frame{{"x",local.x()},{"y",local.y()},{"width",local.width()},{"height",local.height()},{"output",screen->name()}};
        if (!writePreference("platform.linux.frame",frame)) return false;
        setError({}); publish(); Q_EMIT areaChanged();
        return true;
    }
    Q_INVOKABLE void setRunning(bool enabled) {
        if (busy()) return;
        const auto helper = installedExecutable("desktop-companion-control");
        if (helper.isEmpty() || !QFile::exists(helper)) { setError(tr("The renderer helper is unavailable. Repair the Desktop Companion installation.")); return; }
        m_control = new QProcess(this);
        connect(m_control, &QProcess::errorOccurred, this, [this](QProcess::ProcessError e) {
            if (e == QProcess::FailedToStart) finishControl(false);
        });
        connect(m_control, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
            finishControl(status == QProcess::NormalExit && code == 0);
        });
        setError({});
        m_control->start(helper, {enabled ? "start" : "stop"});
        Q_EMIT busyChanged();
    }
    Q_INVOKABLE void chooseArea() {
        if (selecting()) return;
        const QString executable = QStandardPaths::findExecutable("spectacle");
        if (executable.isEmpty()) { setError(tr("Install Spectacle to choose an area.")); return; }
        m_temp = std::make_unique<QTemporaryDir>(runtime() + "/selection-XXXXXX");
        if (!m_temp->isValid()) { setError(tr("Could not create a temporary selection directory.")); return; }
        const QString configDir = m_temp->path() + "/config";
        QDir().mkpath(configDir);
        QFile::copy(QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/kdeglobals", configDir + "/kdeglobals");
        {
            KConfig config(configDir + "/spectaclerc", KConfig::SimpleConfig);
            KConfigGroup general(&config, "General");
            general.writeEntry("rememberSelectionRect", "Always");
            general.writeEntry("clipboardGroup", "PostScreenshotDoNothing");
            config.sync();
        }
        setError({});
        m_selection = new QProcess(this);
        auto env = QProcessEnvironment::systemEnvironment();
        env.insert("XDG_CONFIG_HOME", configDir);
        m_selection->setProcessEnvironment(env);
        connect(m_selection, &QProcess::errorOccurred, this, [this](QProcess::ProcessError e) {
            if (e == QProcess::FailedToStart) finishSelection(false);
        });
        connect(m_selection, &QProcess::finished, this, [this](int code, QProcess::ExitStatus status) {
            finishSelection(status == QProcess::NormalExit && code == 0);
        });
        publish(false);
        // Let the compositor present the hidden avatar and closed tray popup
        // before Spectacle freezes its selection background.
        QTimer::singleShot(250, m_selection, [this, executable] {
            m_selection->start(executable, {"--new-instance", "--region", "--background", "--nonotify", "--output", m_temp->path() + "/selection.png"});
        });
        Q_EMIT selectingChanged();
    }
Q_SIGNALS:
    void roamingSpeedChanged();
    void primaryModelChanged();
    void noticeChanged();
    void avatarScaleChanged();
    void debugSkeletonChanged();
    void debugGazeChanged();
    void debugIkChanged();
    void footIkChanged();
    void mouseTrackingChanged();
    void lookTransitionChanged();
    void selectingChanged();
    void runningChanged();
    void busyChanged();
    void errorChanged();
    void areaChanged();
private:
    QJsonObject m_preferences;
    QString m_notice;
    QString m_selectionError;
    QString installedExecutable(const QString &name) const {
        const auto data = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation);
        const auto packaged = data + "/desktop-companion/installation/bin/" + name;
        if (QFileInfo(packaged).isExecutable()) return packaged;
        return QStandardPaths::findExecutable(name);
    }
    QString executable() const {
        const auto installed = installedExecutable("desktop-companion");
        return installed.isEmpty() ? runtime() + "/desktop-companion" : installed;
    }
    bool bridge(const QStringList &arguments, QJsonObject *reply=nullptr) {
        QProcess process; process.start(executable(),arguments);
        if (!process.waitForStarted(1000) || !process.waitForFinished(3000) || process.exitCode()!=0) {
            setError(tr("User state operation failed: %1").arg(QString::fromUtf8(process.readAllStandardError())));return false;
        }
        if (reply) *reply=QJsonDocument::fromJson(process.readAllStandardOutput()).object();
        return true;
    }
    bool writePreference(const QString &key, const QJsonValue &value) {
        // Serialize a scalar through an array because QJsonDocument represents containers.
        QJsonArray array;array.append(value);
        auto json=QJsonDocument(array).toJson(QJsonDocument::Compact);json=json.mid(1,json.size()-2);
        if (!bridge({"--preference-set",key,QString::fromUtf8(json)})) return false;
        m_preferences.insert(key,value);return true;
    }
    void loadPreferences() {
        // Import once without deleting KConfig. Future writes have one owner: Rust/SQLite.
        KConfig config("desktop-companionrc",KConfig::SimpleConfig);
        KConfigGroup animation(&config,"Animation"),debug(&config,"Debug"),frame(&config,"Frame");
        QJsonObject legacy{{"mouse_tracking",animation.readEntry("MouseTracking",true)},
            {"look_transition",animation.readEntry("LookTransition",0.65)},
            {"avatar_scale",animation.readEntry("AvatarScale",1.0)},
            {"foot_ik",animation.readEntry("FootIK",false)},
            {"debug.foot_ik",debug.readEntry("FootIK",animation.readEntry("DebugIK",false))},
            {"debug.skeleton",debug.readEntry("DebugSkeleton",false)},
            {"debug.gaze",debug.readEntry("DebugGaze",false)}};
        const QRectF rect=frame.readEntry("area",QRectF());
        if (rect.isValid()) legacy.insert("platform.linux.frame",QJsonObject{{"x",rect.x()},{"y",rect.y()},{"width",rect.width()},{"height",rect.height()},{"output",frame.readEntry("output",QString())}});
        if (!bridge({"--import-preferences","kde-kconfig",QString::fromUtf8(QJsonDocument(legacy).toJson(QJsonDocument::Compact))})) return;
        bridge({"--preferences"},&m_preferences);
    }
    QString runtime() const {
        const QString path = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + "/desktop-companion";
        QDir().mkpath(path);
        return path;
    }
    void publish(bool enabled = true) {
        auto frame=m_preferences.value("platform.linux.frame").toObject();
        if (frame.value("width").toInt()<160 || frame.value("height").toInt()<180) return;
        frame.insert("enabled",enabled); frame.insert("foot_ik",footIk());
        frame.insert("mouse_tracking",mouseTracking()); frame.insert("look_transition",lookTransition());
        frame.insert("avatar_scale",avatarScale()); frame.insert("debug_ik",debugIk());
        frame.insert("debug_skeleton",debugSkeleton()); frame.insert("debug_gaze",debugGaze());
        if (m_preferences.value("locomotion").isObject()) frame.insert("locomotion",m_preferences.value("locomotion"));
        const auto data=QJsonDocument(frame).toJson(QJsonDocument::Compact);
        QSaveFile file(runtime()+"/frame.json");
        if (!file.open(QIODevice::WriteOnly) || file.write(data)!=data.size() || !file.commit()) setError(tr("Could not update the companion frame."));
    }
    bool processRunning() const {
        QFile pidFile(runtime() + "/process.pid");
        if (!pidFile.open(QIODevice::ReadOnly)) return false;
        bool ok = false;
        const auto pid = pidFile.readAll().trimmed().toLongLong(&ok);
        if (!ok || pid <= 0) return false;
        const auto target = QFile::symLinkTarget(QStringLiteral("/proc/%1/exe").arg(pid));
        return target == runtime() + "/desktop-companion" || target == runtime() + "/desktop-companion (deleted)" || target == QFileInfo(executable()).canonicalFilePath() || target == QFileInfo(executable()).canonicalFilePath()+" (deleted)";
    }
    void setError(const QString &text) { m_error = text; Q_EMIT errorChanged(); }
    void finishControl(bool success) {
        if (!success) setError(QString::fromUtf8(m_control->readAllStandardError()).trimmed());
        m_control->deleteLater(); m_control = nullptr;
        m_running = processRunning();
        Q_EMIT runningChanged(); Q_EMIT busyChanged();
    }
    void finishSelection(bool success) {
        QRectF rect;
        const bool captured = QFile::exists(m_temp->path() + "/selection.png");
        if (success && captured) {
            KConfig config(m_temp->path() + "/config/spectaclerc", KConfig::SimpleConfig);
            rect = KConfigGroup(&config, "GuiConfig").readEntry("selectionRect", QRectF());
            if (!rect.isValid()) {
                qWarning() << "Spectacle did not export a valid selection rectangle";
                setError(tr("Spectacle did not return the selected rectangle."));
            }
        } else if (!success) {
            qWarning() << "Spectacle selection ended:" << m_selection->readAllStandardError();
        }
        m_selection->deleteLater(); m_selection = nullptr;
        m_temp.reset(); // Delete both the capture and isolated settings.
        Q_EMIT selectingChanged();
        if (!rect.isValid() || !setArea(rect)) publish(); // Keep the previous area and restore visibility.
    }
    bool m_running = false;
    QString m_error;
    QProcess *m_selection = nullptr;
    QProcess *m_control = nullptr;
    std::unique_ptr<QTemporaryDir> m_temp;
    QTimer m_timer;
};
class CompanionPlugin : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)
public:
    void registerTypes(const char *uri) override { qmlRegisterType<FrameController>(uri, 1, 0, "FrameController"); }
};
#include "plugin.moc"
