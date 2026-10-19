#include <QQmlExtensionPlugin>
#include <QQmlEngine>
#include <QGuiApplication>
#include <QScreen>
#include <QDir>
#include <QSaveFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QTemporaryDir>
#include <QStandardPaths>
#include <QTimer>
#include <KConfig>
#include <KConfigGroup>
#include <memory>

class FrameController : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool selecting READ selecting NOTIFY selectingChanged)
    Q_PROPERTY(bool running READ running NOTIFY runningChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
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
        });
        m_timer.start();
        publish();
    }
    ~FrameController() override {
        if (m_selection) { m_selection->kill(); m_selection->waitForFinished(2000); }
    }
    bool mouseTracking() const {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        return KConfigGroup(&config,"Animation").readEntry("MouseTracking",true);
    }
    double lookTransition() const {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        return KConfigGroup(&config,"Animation").readEntry("LookTransition",0.65);
    }
    Q_INVOKABLE void setMouseTracking(bool enabled) {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup(&config,"Animation").writeEntry("MouseTracking",enabled);config.sync();publish();
        Q_EMIT mouseTrackingChanged();
    }
    Q_INVOKABLE void setLookTransition(double seconds) {
        if(seconds<0.2 || seconds>3.0) return;
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup(&config,"Animation").writeEntry("LookTransition",seconds);config.sync();publish();
        Q_EMIT lookTransitionChanged();
    }
    bool footIk() const {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        return KConfigGroup(&config, "Animation").readEntry("FootIK", false);
    }
    Q_INVOKABLE void setFootIk(bool enabled) {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup(&config, "Animation").writeEntry("FootIK", enabled);
        config.sync();
        publish();
        Q_EMIT footIkChanged();
    }
    bool selecting() const { return m_selection != nullptr; }
    bool running() const { return m_running; }
    bool busy() const { return m_control != nullptr; }
    QString error() const { return m_error; }
    QRectF area() const {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup group(&config, "Frame");
        QRectF rect = group.readEntry("area", QRectF());
        for (auto screen : QGuiApplication::screens()) {
            if (screen->name() == group.readEntry("output", QString())) return rect.translated(screen->geometry().topLeft());
        }
        return {};
    }
    Q_INVOKABLE void setArea(QRectF rect) {
        QScreen *screen = QGuiApplication::screenAt(rect.center().toPoint());
        if (!screen || !QRectF(screen->geometry()).contains(rect) || rect.width() < 160 || rect.height() < 180) {
            setError(tr("Choose an area at least 160 × 180 that fits on one screen.")); return;
        }
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup group(&config, "Frame");
        group.writeEntry("area", rect.translated(-screen->geometry().topLeft()));
        group.writeEntry("output", screen->name());
        config.sync();
        setError({});
        publish();
        Q_EMIT areaChanged();
    }
    Q_INVOKABLE void setRunning(bool enabled) {
        if (busy()) return;
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        const auto helper = KConfigGroup(&config, "Development").readEntry("Helper", QString());
        if (helper.isEmpty() || !QFile::exists(helper)) { setError(tr("The renderer helper is unavailable. Run the Plasma installer again.")); return; }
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
    void footIkChanged();
    void mouseTrackingChanged();
    void lookTransitionChanged();
    void selectingChanged();
    void runningChanged();
    void busyChanged();
    void errorChanged();
    void areaChanged();
private:
    QString runtime() const {
        const QString path = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + "/desktop-companion";
        QDir().mkpath(path);
        return path;
    }
    void publish(bool enabled = true) {
        KConfig config("desktop-companionrc", KConfig::SimpleConfig);
        KConfigGroup group(&config, "Frame");
        const auto rect = group.readEntry("area", QRectF());
        if (!rect.isValid()) return;
        const QJsonObject frame{{"output", group.readEntry("output", QString())}, {"x", qRound(rect.x())}, {"y", qRound(rect.y())},
            {"width", qRound(rect.width())}, {"height", qRound(rect.height())}, {"enabled", enabled}, {"foot_ik", footIk()}, {"mouse_tracking", mouseTracking()}, {"look_transition", lookTransition()}};
        const auto data = QJsonDocument(frame).toJson(QJsonDocument::Compact);
        QSaveFile file(runtime() + "/frame.json");
        if (!file.open(QIODevice::WriteOnly) || file.write(data) != data.size() || !file.commit()) setError(tr("Could not update the companion frame."));
    }
    bool processRunning() const {
        QFile pidFile(runtime() + "/process.pid");
        if (!pidFile.open(QIODevice::ReadOnly)) return false;
        bool ok = false;
        const auto pid = pidFile.readAll().trimmed().toLongLong(&ok);
        if (!ok || pid <= 0) return false;
        const auto target = QFile::symLinkTarget(QStringLiteral("/proc/%1/exe").arg(pid));
        return target == runtime() + "/desktop-companion" || target == runtime() + "/desktop-companion (deleted)";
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
        if (rect.isValid()) setArea(rect); else publish(); // Escape keeps the previous area.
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
