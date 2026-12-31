#include "RuntimeBridge.h"

#include <QCoreApplication>
#include <QGuiApplication>
#include <QPalette>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QProcessEnvironment>
#include <QSet>
#include <QStandardPaths>
#include <QTextStream>
#include <QUuid>
#include <algorithm>
#include <cmath>
#include <memory>
#ifdef Q_OS_LINUX
#include <unistd.h>
#endif

static QString findSiblingAudio(const QString &clipPath)
{
    const QFileInfo fi(clipPath);
    if (!fi.exists())
        return {};
    const QDir dir = fi.dir();
    const QStringList audioFiles = dir.entryList(
        {QStringLiteral("*.wav"), QStringLiteral("*.mp3"), QStringLiteral("*.ogg"), QStringLiteral("*.flac")},
        QDir::Files, QDir::Name);
    if (!audioFiles.isEmpty())
        return dir.filePath(audioFiles.first());
    return {};
}

RuntimeBridge::RuntimeBridge(QObject *parent, const QString &previewSnapshotPath)
    : QObject(parent)
    , m_previewOnly(!previewSnapshotPath.isEmpty())
    , m_previewSnapshotPath(previewSnapshotPath)
{
    const QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    if (m_previewOnly)
        m_previewSourceDataPath = env.value(QStringLiteral("DESKTOP_COMPANION_PREVIEW_SOURCE_DATA"));
    m_runtimePath = env.value(QStringLiteral("DESKTOP_COMPANION_RUNTIME"));
    if (m_runtimePath.isEmpty()) {
        const QString sibling = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("desktop-companion"));
        if (QFileInfo::exists(sibling))
            m_runtimePath = sibling;
    }

    m_dataPath = env.value(QStringLiteral("DESKTOP_COMPANION_DATA"));
    if (m_dataPath.isEmpty()) {
        const QString manifestPath = QDir::cleanPath(
            QCoreApplication::applicationDirPath() + QStringLiteral("/../install-manifest.json"));
        QFile mf(manifestPath);
        if (mf.open(QIODevice::ReadOnly)) {
            const QJsonObject obj = QJsonDocument::fromJson(mf.readAll()).object();
            const QString configuredData = obj.value(QStringLiteral("storagePath")).toString();
            if (!configuredData.isEmpty())
                m_dataPath = configuredData;
        }
    }

    seedPreviewData();
    loadUiState();

    m_playbackTimer.setInterval(250);
    connect(&m_playbackTimer, &QTimer::timeout, this, [this] {
        bool anyPlaying = m_emoteSession.value(QStringLiteral("playing")).toBool();
        if (anyPlaying) {
            double pos = m_emoteSession.value(QStringLiteral("positionSeconds")).toDouble() + 0.25;
            const double dur = m_emoteSession.value(QStringLiteral("durationSeconds")).toDouble();
            if (dur > 0.0 && pos >= dur) {
                pos = 0.0;
                m_emoteSession[QStringLiteral("playing")] = false;
            }
            m_emoteSession[QStringLiteral("positionSeconds")] = pos;
        }
        bool anySessionPlaying = false;
        const qint64 nowMs = QDateTime::currentMSecsSinceEpoch();
        for (int i = 0; i < m_danceSessions.size(); ++i) {
            QVariantMap s = m_danceSessions[i].toMap();
            if (!s.value(QStringLiteral("playing")).toBool())
                continue;
            anySessionPlaying = true;
            const double dur = s.value(QStringLiteral("durationSeconds")).toDouble();
            const double speed = s.value(QStringLiteral("speed"), 1.0).toDouble();
            const bool looping = s.value(QStringLiteral("looping")).toBool();
            const double anchorPos = s.value(QStringLiteral("anchorPositionSeconds"), s.value(QStringLiteral("positionSeconds"))).toDouble();
            const qint64 updatedMs = s.value(QStringLiteral("updatedUnixMs")).toLongLong();
            if (updatedMs > 0) {
                const double elapsed = qMax(0.0, (nowMs - updatedMs) / 1000.0) * speed;
                double livePos = anchorPos + elapsed;
                if (looping && dur > 0.0)
                    livePos = std::fmod(livePos, dur);
                else if (dur > 0.0) {
                    livePos = std::min(dur, livePos);
                }
                s[QStringLiteral("positionSeconds")] = livePos;
            }
            m_danceSessions[i] = s;
        }
        if (!anyPlaying && !anySessionPlaying) {
            m_playbackTimer.stop();
            return;
        }
        emit emoteChanged();
    });

    m_danceStatusTimer.setInterval(250);
    connect(&m_danceStatusTimer, &QTimer::timeout, this, [this] { pollDanceStatus(); });

    if (m_previewOnly) {
        QFile snapshotFile(m_previewSnapshotPath);
        if (snapshotFile.open(QIODevice::ReadOnly)) {
            const QJsonDocument snapshot = QJsonDocument::fromJson(snapshotFile.readAll());
            if (snapshot.isObject())
                applySnapshot(snapshot.object().toVariantMap());
        }
    } else {
        refresh();
    }
}

void RuntimeBridge::shutdownRuntime()
{
    if (m_previewOnly)
        return;
    if (m_runtimeAvailable && !m_runtimePath.isEmpty() && QFileInfo::exists(m_runtimePath)) {
        QProcess proc;
        QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
        if (!m_dataPath.isEmpty())
            env.insert(QStringLiteral("DESKTOP_COMPANION_DATA"), m_dataPath);
        env.insert(QStringLiteral("DESKTOP_COMPANION_MANAGE_RENDERER"), QStringLiteral("1"));
        env.insert(QStringLiteral("DESKTOP_COMPANION_OWNER_PID"), QString::number(QCoreApplication::applicationPid()));
        proc.setProcessEnvironment(env);
        proc.start(m_runtimePath, {QStringLiteral("--management-request")});
        if (proc.waitForStarted(1000)) {
            proc.write("{\"action\":\"shutdown\"}");
            proc.closeWriteChannel();
            proc.waitForFinished(2000);
        }
    }
}

int RuntimeBridge::enabledCount() const
{
    int count = 0;
    for (const auto &entry : m_companions) {
        if (entry.toMap().value(QStringLiteral("enabled")).toBool())
            ++count;
    }
    return count;
}

QString RuntimeBridge::runtimeStatusText() const
{
    if (m_runtimeAvailable)
        return QStringLiteral("Runtime connected");
    return QStringLiteral("Runtime unavailable");
}

// Scale follows a separate inheritance path from shared behavior settings.
static void resolveCharacterScale(QVariantMap &character, const QVariantMap &defaults)
{
    const auto scale = character.value(QStringLiteral("scaleOverride")).toMap();
    auto settings = character.value(QStringLiteral("settings")).toMap();
    settings[QStringLiteral("size")] = scale.value(QStringLiteral("percent"),
        defaults.value(QStringLiteral("size"), 100));
    settings[QStringLiteral("scaleMode")] = scale.value(QStringLiteral("mode"),
        defaults.value(QStringLiteral("scaleMode"), QStringLiteral("fitToHeight")));
    character[QStringLiteral("settings")] = settings;
}

static const QStringList rendererEnvironmentKeys{
    QStringLiteral("alwaysOnTop"), QStringLiteral("cameraProjection"), QStringLiteral("pickingDebug"),
};

QVariantMap RuntimeBridge::defaultSettingsMap() const
{
    return QVariantMap{
        {QStringLiteral("size"), 100},
        {QStringLiteral("scaleMode"), QStringLiteral("fitToHeight")},
        {QStringLiteral("behaviorProfile"), QStringLiteral("interactive")},
        {QStringLiteral("behavior"), QStringLiteral("roam")},
        {QStringLiteral("roamingSpeed"), 50},
        {QStringLiteral("hoverBehavior"), QStringLiteral("stop")},
        {QStringLiteral("followCursor"), false},
        {QStringLiteral("lookTransition"), 0.2},
        {QStringLiteral("lightingTechnology"), QStringLiteral("auto")},
        {QStringLiteral("lightingSettings"), QVariantMap{
            {QStringLiteral("sunIntensity"), 10000.0},
            {QStringLiteral("sunColor"), QVariantList{1.0, 1.0, 1.0}},
            {QStringLiteral("sunYaw"), -0.35},
            {QStringLiteral("sunPitch"), -0.35},
            {QStringLiteral("ambientStrength"), 0.25},
            {QStringLiteral("pointLights"), QVariantList{}},
            {QStringLiteral("backdrop"), QVariantMap{
                {QStringLiteral("enabled"), false},
                {QStringLiteral("source"), QStringLiteral("wallpaper")},
                {QStringLiteral("strength"), 0.45},
                {QStringLiteral("sampleIntervalMs"), 500},
            }},
        }},
        {QStringLiteral("wanderMode"), QStringLiteral("fullScreen")},
        {QStringLiteral("footIk"), false},
        {QStringLiteral("dragGravity"), 0.0},
        {QStringLiteral("danceLockX"), false},
        {QStringLiteral("danceLockY"), false},
        {QStringLiteral("danceLockZ"), false},
        {QStringLiteral("boneAssignmentPolicy"), QStringLiteral("auto")},
        {QStringLiteral("boneAssignmentRules"), QVariantList{}},
        {QStringLiteral("windowOffsetEnabled"), false},
        {QStringLiteral("windowOffsetY"), 0.0},
        {QStringLiteral("windowOffsetZ"), 0.0},
        {QStringLiteral("windowPaneDepth"), 0.0},
        {QStringLiteral("debugIk"), false},
        {QStringLiteral("debugSkeleton"), false},
        {QStringLiteral("debugGaze"), false},
        {QStringLiteral("idlePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{QStringLiteral("bundled:idle")}}}},
        {QStringLiteral("walkPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{QStringLiteral("bundled:walk")}}}},
        {QStringLiteral("sitPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("layPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("taskbarPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("reactionPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("gesturePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("dancePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
    };
}

void RuntimeBridge::seedPreviewData()
{
    m_defaults = defaultSettingsMap();
    m_companions.clear();
    m_builtInPlugins.clear();
    m_availableEmotes.clear();
    m_dances.clear();
    m_activeDanceId.clear();
    m_pauseProcesses.clear();
    m_rigTree.clear();
    m_springPresets = {
        QVariantMap{{QStringLiteral("id"), QStringLiteral("standard.hair")}, {QStringLiteral("name"), QStringLiteral("Hair")}, {QStringLiteral("stiffness"), 0.22}, {QStringLiteral("damping"), 0.42}, {QStringLiteral("gravityPower"), 0.3}, {QStringLiteral("gravityDirection"), QVariantList{0.0, -1.0, 0.0}}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("standard.ears")}, {QStringLiteral("name"), QStringLiteral("Ears")}, {QStringLiteral("stiffness"), 0.3}, {QStringLiteral("damping"), 0.55}, {QStringLiteral("gravityPower"), 0.18}, {QStringLiteral("gravityDirection"), QVariantList{0.0, -1.0, 0.0}}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("standard.cape")}, {QStringLiteral("name"), QStringLiteral("Cape")}, {QStringLiteral("stiffness"), 0.14}, {QStringLiteral("damping"), 0.32}, {QStringLiteral("gravityPower"), 0.72}, {QStringLiteral("gravityDirection"), QVariantList{0.0, -1.0, 0.0}}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("standard.skirt")}, {QStringLiteral("name"), QStringLiteral("Skirt")}, {QStringLiteral("stiffness"), 0.2}, {QStringLiteral("damping"), 0.58}, {QStringLiteral("gravityPower"), 0.52}, {QStringLiteral("gravityDirection"), QVariantList{0.0, -1.0, 0.0}}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("standard.tail")}, {QStringLiteral("name"), QStringLiteral("Tail")}, {QStringLiteral("stiffness"), 0.2}, {QStringLiteral("damping"), 0.4}, {QStringLiteral("gravityPower"), 0.48}, {QStringLiteral("gravityDirection"), QVariantList{0.0, -1.0, 0.0}}},
    };

    m_emoteSession = QVariantMap{
        {QStringLiteral("playing"), false},
        {QStringLiteral("positionSeconds"), 0.0},
        {QStringLiteral("durationSeconds"), 0.0},
        {QStringLiteral("volume"), 0.8},
        {QStringLiteral("audioPath"), QString()},
        {QStringLiteral("audioName"), QStringLiteral("No paired audio")},
        {QStringLiteral("assignments"), QVariantMap{}},
    };

    m_environment = QVariantMap{
        {QStringLiteral("wanderMode"), m_defaults.value(QStringLiteral("wanderMode"), QStringLiteral("fullScreen"))},
        {QStringLiteral("wanderArea"), QVariantMap{{QStringLiteral("x"), 0}, {QStringLiteral("y"), 0}, {QStringLiteral("width"), 0}, {QStringLiteral("height"), 0}}},
        {QStringLiteral("cameraProjection"), QStringLiteral("perspective")},
        {QStringLiteral("pickingDebug"), false},
        {QStringLiteral("alwaysOnTop"), false},
        {QStringLiteral("danceLockX"), m_defaults.value(QStringLiteral("danceLockX"), false)},
        {QStringLiteral("danceLockY"), m_defaults.value(QStringLiteral("danceLockY"), false)},
        {QStringLiteral("danceLockZ"), m_defaults.value(QStringLiteral("danceLockZ"), false)},
    };
}

void RuntimeBridge::refresh()
{
    if (m_previewOnly) {
        if (!m_previewSourceDataPath.isEmpty()) {
            sendRuntimeRequest(QVariantMap{{QStringLiteral("action"), QStringLiteral("snapshot")}},
                               [this](const QVariantMap &snapshot) { applySnapshot(snapshot); });
            return;
        }
        QFile snapshotFile(m_previewSnapshotPath);
        if (snapshotFile.open(QIODevice::ReadOnly)) {
            const QJsonDocument snapshot = QJsonDocument::fromJson(snapshotFile.readAll());
            if (snapshot.isObject())
                applySnapshot(snapshot.object().toVariantMap());
        }
        return;
    }
    if (m_runtimePath.isEmpty() || !QFileInfo::exists(m_runtimePath)) {
        m_runtimeAvailable = false;
        emit stateChanged();
        return;
    }

    sendRuntimeRequest(QVariantMap{{QStringLiteral("action"), QStringLiteral("snapshot")}}, [this](const QVariantMap &snapshot) {
        applySnapshot(snapshot);
    });
}

void RuntimeBridge::loadRigTree(const QString &id)
{
    m_rigTreeCharacterId = id;
    m_rigTree.clear();
    emit rigChanged();
    if (id.isEmpty() || !m_runtimeAvailable)
        return;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("rigTree")},
        {QStringLiteral("id"), id},
    }, [this, id](const QVariantMap &snapshot) {
        if (m_rigTreeCharacterId != id)
            return;
        applySnapshot(snapshot);
    });
}

void RuntimeBridge::sendRuntimeRequest(const QVariantMap &request,
                                       const std::function<void(const QVariantMap &)> &onSuccess,
                                       const std::function<void(const QString &)> &onError)
{
    const QString action = request.value(QStringLiteral("action")).toString();
    if (m_previewOnly
        && ((action != QStringLiteral("rigTree") && action != QStringLiteral("snapshot"))
            || m_previewSourceDataPath.isEmpty()))
        return;
    if (m_runtimePath.isEmpty() || !QFileInfo::exists(m_runtimePath)) {
        if (onError)
            onError(QStringLiteral("Desktop Companion runtime could not be found."));
        return;
    }
    // Rapid selection changes produce complete settings snapshots. Keep the
    // newest adjacent snapshot rather than launching a process for every click.
    if (!m_pendingRequests.isEmpty()
        && request.value(QStringLiteral("action")).toString() == QStringLiteral("update")
        && request.contains(QStringLiteral("settings"))
        && m_pendingRequests.back().request.value(QStringLiteral("action")).toString() == QStringLiteral("update")
        && m_pendingRequests.back().request.contains(QStringLiteral("settings"))
        && m_pendingRequests.back().request.value(QStringLiteral("id")) == request.value(QStringLiteral("id"))) {
        m_pendingRequests.back() = {request, onSuccess, onError};
        return;
    }
    m_pendingRequests.enqueue({request, onSuccess, onError});
    startNextRuntimeRequest();
}

void RuntimeBridge::startNextRuntimeRequest()
{
    if (m_requestActive || m_pendingRequests.isEmpty()) return;
    const PendingRequest pending = m_pendingRequests.dequeue();
    m_requestActive = true;
    if (!m_busy) { m_busy = true; emit busyChanged(); }
    auto *process = new QProcess(this);
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    const QString requestDataPath = m_previewOnly ? m_previewSourceDataPath : m_dataPath;
    if (!requestDataPath.isEmpty()) env.insert(QStringLiteral("DESKTOP_COMPANION_DATA"), requestDataPath);
    if (!m_previewOnly) {
        env.insert(QStringLiteral("DESKTOP_COMPANION_MANAGE_RENDERER"), QStringLiteral("1"));
        env.insert(QStringLiteral("DESKTOP_COMPANION_ACCENT"), QGuiApplication::palette().color(QPalette::Highlight).name());
        env.insert(QStringLiteral("DESKTOP_COMPANION_OWNER_PID"), QString::number(QCoreApplication::applicationPid()));
    }
    process->setProcessEnvironment(env);
    const auto completed = std::make_shared<bool>(false);
    const auto finish = [this, process, pending, completed](int exitCode, QProcess::ExitStatus status) {
        if (*completed) return;
        *completed = true;
        const QByteArray stdoutData = process->readAllStandardOutput();
        const QByteArray stderrData = process->readAllStandardError();
        process->deleteLater();
        const bool stoppedDance = pending.request.value(QStringLiteral("action")) == QStringLiteral("danceControl")
            && pending.request.value(QStringLiteral("command")).toMap().value(QStringLiteral("type")) == QStringLiteral("stop");
        if (stoppedDance)
            m_stoppingDance = false;
        if (status != QProcess::NormalExit || exitCode != 0) {
            if (status != QProcess::NormalExit) m_runtimeAvailable = false;
            else if (stoppedDance || pending.request.value(QStringLiteral("action")).toString() == QStringLiteral("update"))
                m_refreshAfterFailure = true;
            m_error = QString::fromUtf8(stderrData).trimmed();
            if (m_error.isEmpty()) m_error = QStringLiteral("Runtime request failed (exit code %1)").arg(exitCode);
            emit errorChanged();
            emit stateChanged();
            if (pending.onError)
                pending.onError(m_error);
        } else {
            const QJsonDocument doc = QJsonDocument::fromJson(stdoutData);
            if (!doc.isObject()) {
                m_error = QStringLiteral("Invalid JSON response from runtime");
                emit errorChanged();
                if (pending.onError)
                    pending.onError(m_error);
            } else {
                m_error.clear();
                emit errorChanged();
                pending.onSuccess(doc.object().toVariantMap());
            }
        }
        m_requestActive = false;
        if (m_pendingRequests.isEmpty()) {
            m_busy = false;
            emit busyChanged();
            if (m_refreshAfterFailure && m_runtimeAvailable) {
                m_refreshAfterFailure = false;
                refresh();
            }
        } else {
            startNextRuntimeRequest();
        }
    };
    connect(process, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished), this, finish);
    connect(process, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) finish(-1, QProcess::CrashExit);
    });
    process->start(m_runtimePath, {QStringLiteral("--management-request")});
    process->write(QJsonDocument(QJsonObject::fromVariantMap(pending.request)).toJson(QJsonDocument::Compact));
    process->closeWriteChannel();
}

void RuntimeBridge::applySnapshot(const QVariantMap &snapshot)
{
    if (snapshot.contains(QStringLiteral("runtimeVersion")))
        m_runtimeVersion = snapshot.value(QStringLiteral("runtimeVersion")).toString();
    m_runtimeAvailable = true;

    if (snapshot.contains(QStringLiteral("defaults"))) {
        m_defaults = snapshot.value(QStringLiteral("defaults")).toMap();
        for (const PendingRequest &pending : std::as_const(m_pendingRequests)) {
            if (pending.request.value(QStringLiteral("action")) == QStringLiteral("setDefaults"))
                m_defaults = pending.request.value(QStringLiteral("defaults")).toMap();
        }
        m_environment[QStringLiteral("wanderMode")] = m_defaults.value(QStringLiteral("wanderMode"), QStringLiteral("fullScreen"));
        m_environment[QStringLiteral("wanderArea")] = snapshot.value(QStringLiteral("wanderArea"));
        m_environment[QStringLiteral("danceLockX")] = m_defaults.value(QStringLiteral("danceLockX"), false);
        m_environment[QStringLiteral("danceLockY")] = m_defaults.value(QStringLiteral("danceLockY"), false);
        m_environment[QStringLiteral("danceLockZ")] = m_defaults.value(QStringLiteral("danceLockZ"), false);
    }
    if (snapshot.contains(QStringLiteral("environment"))) {
        const QVariantMap environment = snapshot.value(QStringLiteral("environment")).toMap();
        for (const QString &key : rendererEnvironmentKeys)
            if (environment.contains(key))
                m_environment[key] = environment.value(key);

        // Keep a newer environment edit visible while earlier requests finish.
        for (const PendingRequest &pending : std::as_const(m_pendingRequests)) {
            if (pending.request.value(QStringLiteral("action")).toString() != QStringLiteral("setEnvironment"))
                continue;
            const QVariantMap pendingEnvironment = pending.request.value(QStringLiteral("environment")).toMap();
            for (const QString &key : rendererEnvironmentKeys)
                if (pendingEnvironment.contains(key))
                    m_environment[key] = pendingEnvironment.value(key);
        }
    }
    if (snapshot.contains(QStringLiteral("environment")) || snapshot.contains(QStringLiteral("defaults")))
        emit environmentChanged();
    if (snapshot.contains(QStringLiteral("providers"))) {
        const QVariantList prov = snapshot.value(QStringLiteral("providers")).toList();
        if (!prov.isEmpty())
            m_modelProviders = prov;
    }
    if (snapshot.contains(QStringLiteral("motionProviders"))) {
        const QVariantList mprov = snapshot.value(QStringLiteral("motionProviders")).toList();
        if (!mprov.isEmpty())
            m_motionProviders = mprov;
    }
    if (snapshot.contains(QStringLiteral("animationDirectory")))
        m_animationDirectory = snapshot.value(QStringLiteral("animationDirectory")).toString();
    if (snapshot.contains(QStringLiteral("builtInPlugins")))
        m_builtInPlugins = snapshot.value(QStringLiteral("builtInPlugins")).toList();
    if (snapshot.contains(QStringLiteral("rig")) && !snapshot.value(QStringLiteral("rig")).isNull()) {
        m_rigTree = snapshot.value(QStringLiteral("rig")).toMap();
        emit rigChanged();
    }
    if (snapshot.contains(QStringLiteral("springPresets"))) {
        m_springPresets = snapshot.value(QStringLiteral("springPresets")).toList();
        emit rigChanged();
    }

    const QVariantList rawCompanions = snapshot.value(QStringLiteral("companions")).toList();
    QVariantList mapped;
    for (const auto &entry : rawCompanions) {
        const QVariantMap c = entry.toMap();
        auto overrides = c.value(QStringLiteral("overrides")).toMap();
        const auto legacySize = overrides.take(QStringLiteral("size"));
        auto scale = c.value(QStringLiteral("scaleOverride"));
        if (!scale.isValid() && legacySize.isValid()) {
            scale = QVariantMap{{QStringLiteral("mode"), QStringLiteral("fitToHeight")},
                                {QStringLiteral("percent"), legacySize}};
        }
        mapped.append(QVariantMap{
            {QStringLiteral("id"), c.value(QStringLiteral("id"))},
            {QStringLiteral("name"), c.value(QStringLiteral("name"))},
            {QStringLiteral("enabled"), c.value(QStringLiteral("enabled"))},
            {QStringLiteral("model"), c.value(QStringLiteral("model"))},
            {QStringLiteral("provider"), c.value(QStringLiteral("provider"))},
            {QStringLiteral("settings"), c.value(QStringLiteral("settings")).toMap()},
            {QStringLiteral("scaleOverride"), scale},
            {QStringLiteral("overrides"), overrides},
            {QStringLiteral("taskbarPlacement"), c.value(QStringLiteral("taskbarPlacement"))},
            {QStringLiteral("canvasPosition"), c.value(QStringLiteral("canvasPosition"))},
        });
    }
    // Keep later optimistic edits visible while earlier requests finish. Requests
    // execute in order, so the last queued character update is authoritative.
    for (const PendingRequest &pending : std::as_const(m_pendingRequests)) {
        const QString action = pending.request.value(QStringLiteral("action")).toString();
        if (action != QStringLiteral("update") && action != QStringLiteral("setCharacterScale")) continue;
        const QString id = pending.request.value(QStringLiteral("id")).toString();
        for (QVariant &value : mapped) {
            QVariantMap character = value.toMap();
            if (character.value(QStringLiteral("id")).toString() != id) continue;
            if (action == QStringLiteral("setCharacterScale"))
                character[QStringLiteral("scaleOverride")] = pending.request.value(QStringLiteral("scale"));
            if (pending.request.contains(QStringLiteral("settings"))) character[QStringLiteral("settings")] = pending.request.value(QStringLiteral("settings"));
            if (pending.request.contains(QStringLiteral("overrides"))) character[QStringLiteral("overrides")] = pending.request.value(QStringLiteral("overrides"));
            if (pending.request.contains(QStringLiteral("enabled"))) character[QStringLiteral("enabled")] = pending.request.value(QStringLiteral("enabled"));
            value = character;
            break;
        }
    }
    for (QVariant &value : mapped) {
        auto character = value.toMap();
        resolveCharacterScale(character, m_defaults);
        value = character;
    }
    m_companions = mapped;
    m_sittingIds.clear();
    for (const auto &entry : std::as_const(m_companions)) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("taskbarPlacement")).toMap().isEmpty())
            m_sittingIds.insert(c.value(QStringLiteral("id")).toString());
    }

    if (snapshot.contains(QStringLiteral("language")) && !snapshot.value(QStringLiteral("language")).isNull())
        m_language = snapshot.value(QStringLiteral("language")).toString();
    if (snapshot.contains(QStringLiteral("dragHitArea")))
        m_dragHitArea = snapshot.value(QStringLiteral("dragHitArea")).toString();
    if (snapshot.contains(QStringLiteral("renderMode")))
        m_renderMode = snapshot.value(QStringLiteral("renderMode")).toString();
    if (snapshot.contains(QStringLiteral("renderScale")))
        m_renderScale = snapshot.value(QStringLiteral("renderScale"), 1.0).toDouble();
    if (snapshot.contains(QStringLiteral("graphicsAdapters")))
        m_graphicsAdapters = snapshot.value(QStringLiteral("graphicsAdapters")).toList();
    if (snapshot.contains(QStringLiteral("modelGpu")))
        m_modelGpu = snapshot.value(QStringLiteral("modelGpu")).toString();
    else
        m_modelGpu.clear();
    if (snapshot.contains(QStringLiteral("modelGpuStatus")))
        m_modelGpuStatus = snapshot.value(QStringLiteral("modelGpuStatus")).toMap();
    if (snapshot.contains(QStringLiteral("pauseProcesses")))
        m_pauseProcesses = snapshot.value(QStringLiteral("pauseProcesses")).toStringList();

    // Requests are serialized. A response received ahead of a queued Play
    // or Stop must not overwrite the newer local transport state.
    const bool playQueued = std::any_of(m_pendingRequests.cbegin(), m_pendingRequests.cend(), [](const PendingRequest &pending) {
        return pending.request.value(QStringLiteral("action")) == QStringLiteral("danceControl")
            && pending.request.value(QStringLiteral("command")).toMap().value(QStringLiteral("type")) == QStringLiteral("playAll");
    });
    if (m_stoppingDance || playQueued) {
        emit stateChanged();
        return;
    }
    if (snapshot.contains(QStringLiteral("danceSessions"))) {
        const qint64 nowMs = QDateTime::currentMSecsSinceEpoch();
        QVariantList sessions = snapshot.value(QStringLiteral("danceSessions")).toList();
        for (int i = 0; i < sessions.size(); ++i) {
            QVariantMap s = sessions[i].toMap();
            const double anchorPos = s.value(QStringLiteral("positionSeconds")).toDouble();
            s[QStringLiteral("anchorPositionSeconds")] = anchorPos;
            const bool sessPlaying = s.value(QStringLiteral("playing")).toBool();
            const qint64 updatedMs = s.value(QStringLiteral("updatedUnixMs")).toLongLong();
            if (sessPlaying && updatedMs > 0) {
                const double dur = s.value(QStringLiteral("durationSeconds")).toDouble();
                const double speed = s.value(QStringLiteral("speed"), 1.0).toDouble();
                const bool looping = s.value(QStringLiteral("looping")).toBool();
                const double elapsed = qMax(0.0, (nowMs - updatedMs) / 1000.0) * speed;
                double livePos = anchorPos + elapsed;
                if (looping && dur > 0.0)
                    livePos = std::fmod(livePos, dur);
                else if (dur > 0.0)
                    livePos = std::min(dur, livePos);
                s[QStringLiteral("positionSeconds")] = livePos;
            }
            sessions[i] = s;
        }
        m_danceSessions = sessions;
    }

    const QVariantMap dance = snapshot.value(QStringLiteral("dance")).toMap();
    if (!dance.isEmpty()) {
        const QString clip = dance.value(QStringLiteral("clip")).toString();
        const QString charId = dance.value(QStringLiteral("characterId")).toString();
        const double dur = dance.value(QStringLiteral("durationSeconds")).toDouble();
        const bool playing = dance.value(QStringLiteral("playing")).toBool();
        double pos = dance.value(QStringLiteral("positionSeconds")).toDouble();
        const qint64 updatedMs = dance.value(QStringLiteral("updatedUnixMs")).toLongLong();
        if (playing && updatedMs > 0) {
            const double elapsed = qMax(0.0, (QDateTime::currentMSecsSinceEpoch() - updatedMs) / 1000.0);
            pos = dur > 0.0 ? std::min(dur, pos + elapsed) : pos + elapsed;
        }

        if (!clip.isEmpty()) {
            addEmoteClip(clip);
            if (m_dances.isEmpty()) {
                const QString audioPath = findSiblingAudio(clip);
                const QString audioName = audioPath.isEmpty()
                    ? (dance.value(QStringLiteral("hasAudio")).toBool()
                           ? QStringLiteral("Paired audio (detected)")
                           : QStringLiteral("No paired audio"))
                    : QFileInfo(audioPath).fileName();
                QVariantMap assignments = dance.value(QStringLiteral("assignments")).toMap();
                if (assignments.isEmpty() && !charId.isEmpty())
                    assignments[charId] = clip;
                m_dances.append(QVariantMap{
                    {QStringLiteral("id"), QStringLiteral("active")},
                    {QStringLiteral("name"), QFileInfo(clip).completeBaseName()},
                    {QStringLiteral("durationSeconds"), dur},
                    {QStringLiteral("audioPath"), audioPath},
                    {QStringLiteral("audioName"), audioName},
                    {QStringLiteral("assignments"), assignments},
                });
                m_activeDanceId = QStringLiteral("active");
                m_playbackDanceId = m_activeDanceId;
                m_emoteSession[QStringLiteral("audioPath")] = audioPath;
                m_emoteSession[QStringLiteral("audioName")] = audioName;
                m_emoteSession[QStringLiteral("assignments")] = assignments;
            }
        }

        if (dur > 0.0) {
            m_emoteSession[QStringLiteral("durationSeconds")] = dur;
            for (int i = 0; i < m_dances.size(); ++i) {
                QVariantMap d = m_dances[i].toMap();
                if (d.value(QStringLiteral("id")).toString() == m_activeDanceId) {
                    if (d.value(QStringLiteral("durationSeconds")).toDouble() != dur) {
                        d[QStringLiteral("durationSeconds")] = dur;
                        m_dances[i] = d;
                        saveUiState();
                    }
                    break;
                }
            }
        }
        m_emoteSession[QStringLiteral("hasActiveDance")] = true;
        if (m_playbackDanceId.isEmpty())
            m_playbackDanceId = m_activeDanceId;
        m_emoteSession[QStringLiteral("playing")] = playing;
        m_emoteSession[QStringLiteral("positionSeconds")] = pos;
        m_emoteSession[QStringLiteral("volume")] = dance.value(QStringLiteral("volume"), 0.8).toDouble();
        if (playing)
            m_playbackTimer.start();
        else
            m_playbackTimer.stop();
        m_danceStatusTimer.start();
    } else {
        m_playbackDanceId.clear();
        m_emoteSession[QStringLiteral("hasActiveDance")] = false;
        m_emoteSession[QStringLiteral("playing")] = false;
        m_emoteSession[QStringLiteral("positionSeconds")] = 0.0;
        m_playbackTimer.stop();
        if (!m_emotesPageActive)
            m_danceStatusTimer.stop();
    }

    if (snapshot.contains(QStringLiteral("danceSessions"))) {
        const qint64 nowMs = QDateTime::currentMSecsSinceEpoch();
        QVariantList sessions = snapshot.value(QStringLiteral("danceSessions")).toList();
        for (int i = 0; i < sessions.size(); ++i) {
            QVariantMap s = sessions[i].toMap();
            const double anchorPos = s.value(QStringLiteral("positionSeconds")).toDouble();
            s[QStringLiteral("anchorPositionSeconds")] = anchorPos;
            const bool sessPlaying = s.value(QStringLiteral("playing")).toBool();
            const qint64 updatedMs = s.value(QStringLiteral("updatedUnixMs")).toLongLong();
            if (sessPlaying && updatedMs > 0) {
                const double dur = s.value(QStringLiteral("durationSeconds")).toDouble();
                const double speed = s.value(QStringLiteral("speed"), 1.0).toDouble();
                const bool looping = s.value(QStringLiteral("looping")).toBool();
                const double elapsed = qMax(0.0, (nowMs - updatedMs) / 1000.0) * speed;
                double livePos = anchorPos + elapsed;
                if (looping && dur > 0.0)
                    livePos = std::fmod(livePos, dur);
                else if (dur > 0.0)
                    livePos = std::min(dur, livePos);
                s[QStringLiteral("positionSeconds")] = livePos;
            }
            sessions[i] = s;
        }
        m_danceSessions = sessions;
    }
    if (snapshot.contains(QStringLiteral("emoteLibrary")))
        applyEmoteLibrary(snapshot.value(QStringLiteral("emoteLibrary")).toMap());
    if (snapshot.contains(QStringLiteral("emotePreview"))) {
        m_emotePreview = snapshot.value(QStringLiteral("emotePreview")).toMap();
    }
    if (snapshot.contains(QStringLiteral("emoteAssetStatuses"))) {
        QVariantMap map;
        for (const auto &entry : snapshot.value(QStringLiteral("emoteAssetStatuses")).toList()) {
            const QVariantMap st = entry.toMap();
            map[st.value(QStringLiteral("emoteId")).toString()] = st;
        }
        m_emoteAssetStatuses = map;
    }
    migrateLegacyDancesIfNeeded();

    emit emoteChanged();
    emit stateChanged();
}

void RuntimeBridge::applyEmoteLibrary(const QVariantMap &library)
{
    m_emotes = library.value(QStringLiteral("emotes")).toList();
    m_globalEmoteVolume = library.value(QStringLiteral("globalVolume"), m_globalEmoteVolume).toDouble();
    for (const auto &pending : std::as_const(m_pendingRequests)) {
        if (pending.request.value(QStringLiteral("action")) != QStringLiteral("emoteLibrary"))
            continue;
        const auto command = pending.request.value(QStringLiteral("command")).toMap();
        if (command.value(QStringLiteral("type")) != QStringLiteral("save"))
            continue;
        const auto saved = command.value(QStringLiteral("emote")).toMap();
        const auto id = saved.value(QStringLiteral("id"));
        for (auto &entry : m_emotes) {
            if (entry.toMap().value(QStringLiteral("id")) == id) {
                entry = saved;
                break;
            }
        }
    }
}

void RuntimeBridge::applyEmoteLibraryResponse(const QVariantMap &response)
{
    if (response.contains(QStringLiteral("emoteLibrary")))
        applyEmoteLibrary(response.value(QStringLiteral("emoteLibrary")).toMap());
    if (response.contains(QStringLiteral("emoteAssetStatuses"))) {
        QVariantMap map;
        for (const auto &entry : response.value(QStringLiteral("emoteAssetStatuses")).toList()) {
            const QVariantMap st = entry.toMap();
            map[st.value(QStringLiteral("emoteId")).toString()] = st;
        }
        m_emoteAssetStatuses = map;
    }
    emit emoteChanged();
}

void RuntimeBridge::sendEmoteLibraryCommand(const QVariantMap &command, const std::function<void(const QVariantMap &)> &onSuccess)
{
    if (!m_runtimeAvailable)
        return;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("emoteLibrary")},
        {QStringLiteral("command"), command},
    }, [this, onSuccess](const QVariantMap &response) {
        applyEmoteLibraryResponse(response);
        if (onSuccess)
            onSuccess(response);
    });
}

void RuntimeBridge::migrateLegacyDancesIfNeeded()
{
    if (m_legacyMigrationSent || !m_runtimeAvailable || m_dances.isEmpty())
        return;
    m_legacyMigrationSent = true;
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("migrateLegacy")},
        {QStringLiteral("dances"), m_dances},
    });
}

void RuntimeBridge::createEmote(const QString &name, const QString &motionPath, const std::function<void(const QString &)> &onCreated)
{
    if (!m_runtimeAvailable) {
        const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces);
        m_emotes.append(QVariantMap{
            {QStringLiteral("id"), id},
            {QStringLiteral("name"), name.trimmed()},
            {QStringLiteral("motionMode"), QStringLiteral("shared")},
            {QStringLiteral("sharedMotionPath"), motionPath},
            {QStringLiteral("speed"), 1.0},
            {QStringLiteral("looping"), false},
            {QStringLiteral("motionLoop"), false},
            {QStringLiteral("endBehavior"), QStringLiteral("returnToIdle")},
            {QStringLiteral("rootMotion"), QVariantMap{{QStringLiteral("preserveMovement"), true}, {QStringLiteral("lockX"), false}, {QStringLiteral("lockY"), false}, {QStringLiteral("lockZ"), false}}},
            {QStringLiteral("audioOffsetMs"), 0},
            {QStringLiteral("audioVolume"), 1.0},
            {QStringLiteral("audioLoop"), false},
            {QStringLiteral("durationSource"), QStringLiteral("longest")},
            {QStringLiteral("performerMode"), QStringLiteral("automatic")},
            {QStringLiteral("formation"), QStringLiteral("none")},
            {QStringLiteral("spacingPercent"), 100.0},
            {QStringLiteral("placementMode"), QStringLiteral("automatic")},
            {QStringLiteral("slots"), QVariantList{}},
        });
        emit emoteChanged();
        if (onCreated) onCreated(id);
        return;
    }
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("create")},
        {QStringLiteral("name"), name.trimmed()},
    };
    if (!motionPath.isEmpty())
        cmd[QStringLiteral("motionPath")] = motionPath;
    sendEmoteLibraryCommand(cmd, [onCreated](const QVariantMap &resp) {
        if (onCreated) onCreated(resp.value(QStringLiteral("createdId")).toString());
    });
}

void RuntimeBridge::reviewRootMotion(const QString &emoteId, const QStringList &characterIds,
                                     const QVariantMap &assignments,
                                     const std::function<void(const QVariantMap &)> &callback)
{
    if (m_previewOnly) {
        callback({{QStringLiteral("error"), tr("Motion analysis is unavailable in this preview.")}});
        return;
    }
    sendRuntimeRequest({
        {QStringLiteral("action"), QStringLiteral("rootMotionReview")},
        {QStringLiteral("emoteId"), emoteId},
        {QStringLiteral("characterIds"), characterIds},
        {QStringLiteral("slotAssignments"), assignments},
    }, callback, [callback](const QString &error) { callback({{QStringLiteral("error"), error}}); });
}

void RuntimeBridge::sampleEmoteCamera(
    const QString &path, double time, const std::function<void(const QVariantMap &)> &callback)
{
    if (!m_runtimeAvailable || m_previewOnly) {
        callback({});
        return;
    }
    // Like dance status polling, this read has no effect on the edit queue,
    // its busy indicator, or the last error from a saved change.
    auto *process = new QProcess(this);
    connect(process, &QProcess::finished, this,
            [process, callback](int code, QProcess::ExitStatus status) {
        const auto result = QJsonDocument::fromJson(process->readAllStandardOutput());
        process->deleteLater();
        callback(code == 0 && status == QProcess::NormalExit
            ? result.object().value(QStringLiteral("cameraSample")).toObject().toVariantMap()
            : QVariantMap{});
    });
    connect(process, &QProcess::errorOccurred, this, [process, callback](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart) {
            process->deleteLater();
            callback({});
        }
    });
    QTimer::singleShot(2000, process, [process] {
        if (process->state() != QProcess::NotRunning)
            process->kill();
    });
    process->start(m_runtimePath, {QStringLiteral("--management-request")});
    process->write(QJsonDocument(QJsonObject{
        {QStringLiteral("action"), QStringLiteral("cameraSample")},
        {QStringLiteral("path"), path},
        {QStringLiteral("timeSeconds"), time},
    }).toJson(QJsonDocument::Compact));
    process->closeWriteChannel();
}

void RuntimeBridge::saveEmote(const QVariantMap &emote)
{
    const QString id = emote.value(QStringLiteral("id")).toString();
    for (int i = 0; i < m_emotes.size(); ++i) {
        if (m_emotes[i].toMap().value(QStringLiteral("id")).toString() == id) {
            m_emotes[i] = emote;
            break;
        }
    }
    emit emoteChanged();
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("save")},
        {QStringLiteral("emote"), emote},
    });
}

void RuntimeBridge::renameEmote(const QString &id, const QString &name)
{
    for (int i = 0; i < m_emotes.size(); ++i) {
        QVariantMap e = m_emotes[i].toMap();
        if (e.value(QStringLiteral("id")).toString() == id) {
            e[QStringLiteral("name")] = name.trimmed();
            m_emotes[i] = e;
            break;
        }
    }
    emit emoteChanged();
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("rename")},
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), name.trimmed()},
    });
}

void RuntimeBridge::duplicateEmote(const QString &id, const std::function<void(const QString &)> &onCreated)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("duplicate")},
        {QStringLiteral("id"), id},
    }, [onCreated](const QVariantMap &resp) {
        if (onCreated) onCreated(resp.value(QStringLiteral("createdId")).toString());
    });
}

void RuntimeBridge::deleteEmote(const QString &id)
{
    for (int i = m_emotes.size() - 1; i >= 0; --i) {
        if (m_emotes[i].toMap().value(QStringLiteral("id")).toString() == id)
            m_emotes.removeAt(i);
    }
    emit emoteChanged();
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("delete")},
        {QStringLiteral("id"), id},
    });
}

void RuntimeBridge::relinkEmoteMotion(const QString &id, const QString &slotId, const QString &path)
{
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("relinkMotion")},
        {QStringLiteral("id"), id},
        {QStringLiteral("path"), path},
    };
    if (!slotId.isEmpty())
        cmd[QStringLiteral("slotId")] = slotId;
    sendEmoteLibraryCommand(cmd);
}

void RuntimeBridge::relinkEmoteAudio(const QString &id, const QString &path)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("relinkAudio")},
        {QStringLiteral("id"), id},
        {QStringLiteral("path"), path.isEmpty() ? QVariant() : QVariant(path)},
    });
}

void RuntimeBridge::importEmoteManifest(const QString &json, const std::function<void(const QString &)> &onCreated)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("importManifest")},
        {QStringLiteral("json"), json},
    }, [onCreated](const QVariantMap &resp) {
        if (onCreated) onCreated(resp.value(QStringLiteral("createdId")).toString());
    });
}

void RuntimeBridge::importEmoteFolder(const QString &directory, const std::function<void(const QString &)> &onCreated)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("importFolder")},
        {QStringLiteral("directory"), directory},
    }, [onCreated](const QVariantMap &resp) {
        if (onCreated) onCreated(resp.value(QStringLiteral("createdId")).toString());
    });
}

void RuntimeBridge::setEmotePreview(const QVariantMap &preview)
{
    m_emotePreview = preview;
    emit emoteChanged();
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("setPreview")},
        {QStringLiteral("preview"), preview.isEmpty() ? QVariant() : QVariant(preview)},
    });
}

void RuntimeBridge::exportEmoteManifest(const QString &id, const std::function<void(const QString &)> &onManifest)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("exportManifest")},
        {QStringLiteral("id"), id},
    }, [onManifest](const QVariantMap &resp) {
        if (onManifest) onManifest(resp.value(QStringLiteral("manifest")).toString());
    });
}

void RuntimeBridge::computeFormation(const QString &preset, int count, double spacingPercent, double characterScale,
                                     const QVariantList &slotDefs, const std::function<void(const QVariantList &)> &onResult)
{
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("computeFormation")},
        {QStringLiteral("preset"), preset},
        {QStringLiteral("count"), count},
        {QStringLiteral("spacingPercent"), spacingPercent},
        {QStringLiteral("characterScale"), characterScale},
        {QStringLiteral("slots"), slotDefs},
    }, [onResult](const QVariantMap &resp) {
        if (onResult) onResult(resp.value(QStringLiteral("formation")).toList());
    });
}

void RuntimeBridge::setGlobalEmoteVolume(double volume)
{
    m_globalEmoteVolume = std::clamp(volume, 0.0, 1.0);
    m_emoteSession[QStringLiteral("volume")] = m_globalEmoteVolume;
    emit emoteChanged();
    sendEmoteLibraryCommand(QVariantMap{
        {QStringLiteral("type"), QStringLiteral("setGlobalVolume")},
        {QStringLiteral("volume"), m_globalEmoteVolume},
    });
}

void RuntimeBridge::startPerformance(const QString &emoteId, const QStringList &characterIds,
                                     const QVariantMap &slotAssignments, const QString &placementMode,
                                     bool previewOnly)
{
    if (emoteId.isEmpty() || characterIds.isEmpty())
        return;
    ++m_danceStatusRevision;
    m_emoteSession[QStringLiteral("hasActiveDance")] = true;
    m_emoteSession[QStringLiteral("playing")] = !previewOnly;
    if (!previewOnly)
        m_playbackTimer.start();
    if (m_runtimeAvailable)
        m_danceStatusTimer.start();
    emit emoteChanged();

    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), characterIds.first()},
        {QStringLiteral("command"), QVariantMap{
            {QStringLiteral("type"), QStringLiteral("startPerformance")},
            {QStringLiteral("emoteId"), emoteId},
            {QStringLiteral("characterIds"), characterIds},
            {QStringLiteral("slotAssignments"), slotAssignments},
            {QStringLiteral("placementMode"), placementMode},
            {QStringLiteral("previewOnly"), previewOnly},
        }},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

bool RuntimeBridge::performerSelectionPending(const QString &sessionId) const
{
    return m_pendingPerformerSelections.contains(sessionId);
}

void RuntimeBridge::setSessionPerformers(const QString &sessionId, const QStringList &characterIds,
                                         const QVariantMap &slotAssignments)
{
    if (m_previewOnly)
        return;
    const quint64 revision = ++m_danceStatusRevision;
    m_pendingPerformerSelections.insert(sessionId, revision);
    const auto acknowledge = [this, sessionId, revision] {
        if (m_pendingPerformerSelections.value(sessionId) == revision)
            m_pendingPerformerSelections.remove(sessionId);
    };
    sendRuntimeRequest({
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), QVariantMap{
            {QStringLiteral("type"), QStringLiteral("setPerformers")},
            {QStringLiteral("sessionId"), sessionId},
            {QStringLiteral("characterIds"), characterIds},
            {QStringLiteral("slotAssignments"), slotAssignments},
        }},
    }, [this, acknowledge](const QVariantMap &snapshot) {
        acknowledge();
        applySnapshot(snapshot);
    }, [this, acknowledge](const QString &) {
        acknowledge();
        emit emoteChanged();
    });
}

void RuntimeBridge::addPerformerToSession(const QString &sessionId, const QString &characterId, const QString &slotId)
{
    if (characterId.isEmpty()) return;
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("addPerformer")},
        {QStringLiteral("characterId"), characterId},
    };
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    if (!slotId.isEmpty()) cmd[QStringLiteral("slotId")] = slotId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), characterId},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::removePerformerFromSession(const QString &sessionId, const QString &characterId)
{
    if (characterId.isEmpty()) return;
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("removePerformer")},
        {QStringLiteral("characterId"), characterId},
    };
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), characterId},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::setPerformanceSpeed(const QString &sessionId, double speed)
{
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("setSpeed")},
        {QStringLiteral("speed"), std::clamp(speed, 0.1, 4.0)},
    };
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::setSessionEmoteVolume(const QString &sessionId, double volume)
{
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("setEmoteVolume")},
        {QStringLiteral("volume"), std::clamp(volume, 0.0, 1.0)},
    };
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

double RuntimeBridge::sessionPosition(const QVariantMap &session) const
{
    const auto pending = m_pendingSeeks.constFind(session.value(QStringLiteral("sessionId")).toString());
    return pending == m_pendingSeeks.cend()
        ? session.value(QStringLiteral("positionSeconds")).toDouble() : pending->second;
}

void RuntimeBridge::seekSession(const QString &sessionId, double seconds)
{
    if (m_previewOnly)
        return;
    const quint64 revision = ++m_danceStatusRevision;
    m_pendingSeeks.insert(sessionId, {revision, seconds});
    emit emoteChanged();

    const auto acknowledge = [this, sessionId, revision] {
        const auto pending = m_pendingSeeks.find(sessionId);
        if (pending == m_pendingSeeks.end() || pending->first != revision)
            return false;
        m_pendingSeeks.erase(pending);
        return true;
    };
    QVariantMap cmd{
        {QStringLiteral("type"), QStringLiteral("seek")},
        {QStringLiteral("seconds"), seconds},
    };
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this, acknowledge](const QVariantMap &snap) {
        acknowledge();
        applySnapshot(snap);
    }, [this, acknowledge](const QString &) {
        if (acknowledge())
            emit emoteChanged();
    });
}

void RuntimeBridge::pauseSession(const QString &sessionId)
{
    QVariantMap cmd{{QStringLiteral("type"), QStringLiteral("pause")}};
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::resumeSession(const QString &sessionId)
{
    QVariantMap cmd{{QStringLiteral("type"), QStringLiteral("resume")}};
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::stopSession(const QString &sessionId)
{
    QVariantMap cmd{{QStringLiteral("type"), QStringLiteral("stop")}};
    if (!sessionId.isEmpty()) cmd[QStringLiteral("sessionId")] = sessionId;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("danceControl")},
        {QStringLiteral("characterId"), QString()},
        {QStringLiteral("command"), cmd},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::applyDanceStatus(const QVariantMap &snapshot)
{
    if (m_stoppingDance)
        return;

    bool sittingChanged = false;
    if (snapshot.contains(QStringLiteral("sittingIds"))) {
        QSet<QString> nextSitting;
        for (const auto &id : snapshot.value(QStringLiteral("sittingIds")).toList())
            nextSitting.insert(id.toString());
        if (nextSitting != m_sittingIds) {
            m_sittingIds = nextSitting;
            sittingChanged = true;
            for (QVariant &entry : m_companions) {
                QVariantMap c = entry.toMap();
                const QString id = c.value(QStringLiteral("id")).toString();
                if (!m_sittingIds.contains(id) && !c.value(QStringLiteral("taskbarPlacement")).toMap().isEmpty()) {
                    c[QStringLiteral("taskbarPlacement")] = QVariant();
                    entry = c;
                }
            }
        }
    }

    if (snapshot.contains(QStringLiteral("danceSessions"))) {
        const qint64 nowMs = QDateTime::currentMSecsSinceEpoch();
        QVariantList sessions = snapshot.value(QStringLiteral("danceSessions")).toList();
        for (int i = 0; i < sessions.size(); ++i) {
            QVariantMap s = sessions[i].toMap();
            const double anchorPos = s.value(QStringLiteral("positionSeconds")).toDouble();
            s[QStringLiteral("anchorPositionSeconds")] = anchorPos;
            const bool sessPlaying = s.value(QStringLiteral("playing")).toBool();
            const qint64 updatedMs = s.value(QStringLiteral("updatedUnixMs")).toLongLong();
            if (sessPlaying && updatedMs > 0) {
                const double dur = s.value(QStringLiteral("durationSeconds")).toDouble();
                const double speed = s.value(QStringLiteral("speed"), 1.0).toDouble();
                const bool looping = s.value(QStringLiteral("looping")).toBool();
                const double elapsed = qMax(0.0, (nowMs - updatedMs) / 1000.0) * speed;
                double livePos = anchorPos + elapsed;
                if (looping && dur > 0.0)
                    livePos = std::fmod(livePos, dur);
                else if (dur > 0.0)
                    livePos = std::min(dur, livePos);
                s[QStringLiteral("positionSeconds")] = livePos;
            }
            sessions[i] = s;
        }
        m_danceSessions = sessions;
    }

    const QVariantMap dance = snapshot.value(QStringLiteral("dance")).toMap();
    if (dance.isEmpty()) {
        const bool hadActiveDance = m_emoteSession.value(QStringLiteral("hasActiveDance")).toBool()
            || m_emoteSession.value(QStringLiteral("playing")).toBool();
        m_playbackDanceId.clear();
        m_emoteSession[QStringLiteral("hasActiveDance")] = false;
        m_emoteSession[QStringLiteral("playing")] = false;
        m_emoteSession[QStringLiteral("positionSeconds")] = 0.0;
        m_playbackTimer.stop();
        if (!m_emotesPageActive)
            m_danceStatusTimer.stop();
        if (hadActiveDance || sittingChanged)
            emit emoteChanged();
        return;
    }

    const double duration = dance.value(QStringLiteral("durationSeconds")).toDouble();
    double position = dance.value(QStringLiteral("positionSeconds")).toDouble();
    const bool playing = dance.value(QStringLiteral("playing")).toBool();
    const qint64 updatedMs = dance.value(QStringLiteral("updatedUnixMs")).toLongLong();
    if (playing && updatedMs > 0) {
        const double elapsed = qMax(0.0, (QDateTime::currentMSecsSinceEpoch() - updatedMs) / 1000.0);
        position = duration > 0.0 ? std::min(duration, position + elapsed) : position + elapsed;
    }

    m_emoteSession[QStringLiteral("hasActiveDance")] = true;
    m_emoteSession[QStringLiteral("playing")] = playing;
    m_emoteSession[QStringLiteral("positionSeconds")] = position;
    m_emoteSession[QStringLiteral("durationSeconds")] = duration;
    m_emoteSession[QStringLiteral("volume")] = dance.value(QStringLiteral("volume"), 0.8).toDouble();
    if (playing)
        m_playbackTimer.start();
    else
        m_playbackTimer.stop();
    emit emoteChanged();
}

void RuntimeBridge::setEmotesPageActive(bool active)
{
    m_emotesPageActive = active;
    if (active && m_runtimeAvailable) {
        m_danceStatusTimer.start();
    } else if (!active) {
        if (!m_emotePreview.isEmpty())
            setEmotePreview({});
        if (!m_emoteSession.value(QStringLiteral("hasActiveDance")).toBool())
            m_danceStatusTimer.stop();
    }
}

bool RuntimeBridge::isCompanionSitting(const QString &charId) const
{
    if (m_sittingIds.contains(charId))
        return true;
    for (const auto &entry : m_companions) {
        const QVariantMap c = entry.toMap();
        if (c.value(QStringLiteral("id")).toString() == charId)
            return !c.value(QStringLiteral("taskbarPlacement")).toMap().isEmpty();
    }
    return false;
}

void RuntimeBridge::pollDanceStatus()
{
    if (m_previewOnly || !m_runtimeAvailable
        || (!m_emoteSession.value(QStringLiteral("hasActiveDance")).toBool() && !m_emotesPageActive)
        || m_danceStatusRequestActive || m_requestActive || !m_pendingRequests.isEmpty())
        return;

    m_danceStatusRequestActive = true;
    const quint64 revision = m_danceStatusRevision;
    auto *process = new QProcess(this);
    connect(process, &QProcess::finished, this,
            [this, process, revision](int exitCode, QProcess::ExitStatus status) {
        const QByteArray output = process->readAllStandardOutput();
        if (revision == m_danceStatusRevision && status == QProcess::NormalExit && exitCode == 0) {
            const QJsonDocument doc = QJsonDocument::fromJson(output);
            if (doc.isObject())
                applyDanceStatus(doc.object().toVariantMap());
        }
        m_danceStatusRequestActive = false;
        process->deleteLater();
    });
    connect(process, &QProcess::errorOccurred, this,
            [this, process](QProcess::ProcessError) {
        m_danceStatusRequestActive = false;
        process->deleteLater();
    });
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    if (!m_dataPath.isEmpty())
        env.insert(QStringLiteral("DESKTOP_COMPANION_DATA"), m_dataPath);
    process->setProcessEnvironment(env);
    process->start(m_runtimePath, {QStringLiteral("--management-request")});
    process->write(QJsonDocument(QJsonObject{{QStringLiteral("action"), QStringLiteral("danceStatus")}})
                       .toJson(QJsonDocument::Compact));
    process->closeWriteChannel();
}

bool RuntimeBridge::isDanceInPlayback(const QString &danceId) const
{
    return !danceId.isEmpty() && m_playbackDanceId == danceId
        && m_emoteSession.value(QStringLiteral("hasActiveDance")).toBool();
}

void RuntimeBridge::setCharacterEnabled(const QString &id, bool enabled)
{
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            c[QStringLiteral("enabled")] = enabled;
            m_companions[i] = c;
            break;
        }
    }
    emit stateChanged();
    emit emoteChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("update")},
            {QStringLiteral("id"), id},
            {QStringLiteral("enabled"), enabled},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::renameCharacter(const QString &id, const QString &name)
{
    const QString trimmed = name.trimmed();
    if (trimmed.isEmpty())
        return;

    QString model;
    QString provider;
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            c[QStringLiteral("name")] = trimmed;
            model = c.value(QStringLiteral("model")).toString();
            provider = c.value(QStringLiteral("provider")).toString();
            m_companions[i] = c;
            break;
        }
    }
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("save")},
            {QStringLiteral("id"), id},
            {QStringLiteral("identity"), QVariantMap{
                {QStringLiteral("name"), trimmed},
                {QStringLiteral("model"), model},
                {QStringLiteral("provider"), provider},
            }},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::setCharacterModel(const QString &id, const QString &modelPath)
{
    if (modelPath.trimmed().isEmpty())
        return;

    const QString ext = QFileInfo(modelPath).suffix().toLower();
    QString detectedProvider;
    for (const auto &entry : m_modelProviders) {
        const QVariantMap p = entry.toMap();
        if (p.value(QStringLiteral("extensions")).toStringList().contains(ext)) {
            detectedProvider = p.value(QStringLiteral("id")).toString();
            break;
        }
    }

    QString name;
    QString provider;
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            c[QStringLiteral("model")] = modelPath;
            name = c.value(QStringLiteral("name")).toString();
            provider = detectedProvider.isEmpty() ? c.value(QStringLiteral("provider")).toString() : detectedProvider;
            c[QStringLiteral("provider")] = provider;
            m_companions[i] = c;
            break;
        }
    }
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("save")},
            {QStringLiteral("id"), id},
            {QStringLiteral("identity"), QVariantMap{
                {QStringLiteral("name"), name},
                {QStringLiteral("model"), modelPath},
                {QStringLiteral("provider"), provider},
            }},
        }, [this, id](const QVariantMap &snap) {
            applySnapshot(snap);
            if (m_rigTreeCharacterId == id)
                loadRigTree(id);
        });
    }
}

void RuntimeBridge::resetDefaultsToFactory()
{
    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("resetDefaults")},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
        return;
    }
    m_defaults[QStringLiteral("size")] = 100;
    m_defaults[QStringLiteral("scaleMode")] = QStringLiteral("fitToHeight");
    m_defaults[QStringLiteral("behavior")] = QStringLiteral("roam");
    m_defaults[QStringLiteral("behaviorProfile")] = QStringLiteral("interactive");
    m_defaults[QStringLiteral("hoverBehavior")] = QStringLiteral("stop");
    m_defaults[QStringLiteral("followCursor")] = true;
    m_defaults[QStringLiteral("lookTransition")] = 0.2;
    m_defaults[QStringLiteral("lightingTechnology")] = QStringLiteral("auto");
    m_defaults[QStringLiteral("footIk")] = true;
    m_defaults[QStringLiteral("dragGravity")] = 1.0;
    m_defaults[QStringLiteral("roamingSpeed")] = 140;
    emit stateChanged();
}

void RuntimeBridge::setCharacterScale(const QString &id, const QVariantMap &scale)
{
    const QVariant overrideValue = scale.isEmpty() ? QVariant() : QVariant(scale);
    for (QVariant &value : m_companions) {
        auto character = value.toMap();
        if (character.value(QStringLiteral("id")).toString() != id)
            continue;
        character[QStringLiteral("scaleOverride")] = overrideValue;
        resolveCharacterScale(character, m_defaults);
        value = character;
        emit stateChanged();
        break;
    }
    if (m_runtimeAvailable) {
        sendRuntimeRequest({
            {QStringLiteral("action"), QStringLiteral("setCharacterScale")},
            {QStringLiteral("id"), id},
            {QStringLiteral("scale"), overrideValue},
        }, [this](const QVariantMap &snapshot) { applySnapshot(snapshot); },
           [this](const QString &) { refresh(); });
    }
}

void RuntimeBridge::updateCharacterSettings(const QString &id, const QVariantMap &patch)
{
    static const QSet<QString> nonOverrideKeys = {
        QStringLiteral("roamingWidth"),
        QStringLiteral("roamingHeight"),
        QStringLiteral("wanderArea"),
        QStringLiteral("debugIk"),
        QStringLiteral("debugSkeleton"),
        QStringLiteral("debugGaze"),
        QStringLiteral("rig"),
    };
    static const QSet<QString> sharedKeys = {
        QStringLiteral("behaviorProfile"), QStringLiteral("behavior"),
        QStringLiteral("roamingSpeed"), QStringLiteral("footIk"), QStringLiteral("dragGravity"),
        QStringLiteral("hoverBehavior"), QStringLiteral("followCursor"), QStringLiteral("lookTransition"),
        QStringLiteral("windowOffsetEnabled"), QStringLiteral("windowOffsetY"), QStringLiteral("windowOffsetZ"), QStringLiteral("windowPaneDepth"),
        QStringLiteral("lightingTechnology"), QStringLiteral("lightingSettings"),
        QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"), QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist"),
        QStringLiteral("reactionPlaylist"),
        QStringLiteral("gesturePlaylist"), QStringLiteral("dancePlaylist"),
    };

    QVariantMap merged;
    QVariantMap mergedOverrides;
    bool sharedEdited = false;
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            merged = c.value(QStringLiteral("settings")).toMap();
            mergedOverrides = c.value(QStringLiteral("overrides")).toMap();
            mergedOverrides.remove(QStringLiteral("size"));
            for (auto it = patch.constBegin(); it != patch.constEnd(); ++it) {
                if (it.key() == QStringLiteral("boneAssignmentPolicy") || it.key() == QStringLiteral("boneAssignmentRules")) {
                    if (it.value().isValid()) {
                        mergedOverrides[it.key()] = it.value();
                        merged[it.key()] = it.value();
                    } else {
                        mergedOverrides.remove(it.key());
                        merged[it.key()] = m_defaults.value(it.key());
                    }
                    continue;
                }
                merged[it.key()] = it.value();
                sharedEdited = sharedEdited || sharedKeys.contains(it.key());
                if (!nonOverrideKeys.contains(it.key()) && sharedKeys.contains(it.key()))
                    mergedOverrides[it.key()] = it.value();
            }
            // A shared edit switches the whole transferable configuration to
            // independent mode. Snapshot the effective values once, so future
            // changes to defaults cannot leak through untouched fields.
            if (sharedEdited || !mergedOverrides.isEmpty()) {
                for (const QString &key : sharedKeys) {
                    if (merged.contains(key))
                        mergedOverrides[key] = merged.value(key);
                }
            }
            c[QStringLiteral("settings")] = merged;
            c[QStringLiteral("overrides")] = mergedOverrides;
            m_companions[i] = c;
            break;
        }
    }
    emit stateChanged();

    if (m_runtimeAvailable && !merged.isEmpty()) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("update")},
            {QStringLiteral("id"), id},
            {QStringLiteral("settings"), merged},
            {QStringLiteral("overrides"), mergedOverrides},
        }, [this, id, rigEdited = patch.contains(QStringLiteral("rig"))](const QVariantMap &snap) {
            applySnapshot(snap);
            if (rigEdited && m_rigTreeCharacterId == id)
                loadRigTree(id);
        });
    }
}

void RuntimeBridge::updateDefaults(const QVariantMap &patch)
{
    bool envTouched = false;
    for (auto it = patch.constBegin(); it != patch.constEnd(); ++it) {
        m_defaults[it.key()] = it.value();
        if (it.key() == QStringLiteral("wanderMode")
            || it.key() == QStringLiteral("danceLockX")
            || it.key() == QStringLiteral("danceLockY")
            || it.key() == QStringLiteral("danceLockZ")) {
            m_environment[it.key()] = it.value();
            envTouched = true;
        }
    }
    if (patch.contains(QStringLiteral("size")) || patch.contains(QStringLiteral("scaleMode"))) {
        for (QVariant &value : m_companions) {
            auto character = value.toMap();
            resolveCharacterScale(character, m_defaults);
            value = character;
        }
    }
    emit stateChanged();
    if (envTouched)
        emit environmentChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setDefaults")},
            {QStringLiteral("defaults"), m_defaults},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::addCharacter(const QString &name, const QString &modelPath, const QString &providerId)
{
    const QString trimmed = name.trimmed();
    if (trimmed.isEmpty())
        return;

    QString resolvedProvider = providerId;
    if (resolvedProvider.isEmpty() && !modelPath.isEmpty()) {
        const QString ext = QFileInfo(modelPath).suffix().toLower();
        for (const auto &entry : m_modelProviders) {
            const QVariantMap p = entry.toMap();
            if (p.value(QStringLiteral("extensions")).toStringList().contains(ext)) {
                resolvedProvider = p.value(QStringLiteral("id")).toString();
                break;
            }
        }
    }
    if (resolvedProvider.isEmpty())
        resolvedProvider = QStringLiteral("vrm");
    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("save")},
            {QStringLiteral("id"), QVariant()},
            {QStringLiteral("identity"), QVariantMap{
                {QStringLiteral("name"), trimmed},
                {QStringLiteral("model"), modelPath},
                {QStringLiteral("provider"), resolvedProvider},
            }},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
        return;
    }

    const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces).left(8);
    m_companions.append(QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), trimmed},
        {QStringLiteral("enabled"), true},
        {QStringLiteral("model"), modelPath.isEmpty() ? QStringLiteral("companion.vrm") : modelPath},
        {QStringLiteral("provider"), resolvedProvider},
        {QStringLiteral("settings"), m_defaults},
    });
    emit emoteChanged();
    emit stateChanged();
}

void RuntimeBridge::addEmoteClip(const QString &clipPath, const QString &label)
{
    const QString trimmed = clipPath.trimmed();
    if (trimmed.isEmpty())
        return;
    for (const auto &entry : m_availableEmotes) {
        if (entry.toMap().value(QStringLiteral("id")).toString() == trimmed)
            return;
    }
    const QString display = label.trimmed().isEmpty() ? QFileInfo(trimmed).completeBaseName() : label.trimmed();
    m_availableEmotes.append(QVariantMap{
        {QStringLiteral("id"), trimmed},
        {QStringLiteral("label"), display},
    });
    saveUiState();
    emit emoteChanged();
}

QString RuntimeBridge::uiStateFilePath() const
{
    QString base = m_dataPath;
    if (base.isEmpty())
        base = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
    if (base.isEmpty())
        return {};
    return QDir(base).filePath(QStringLiteral("management-ui.json"));
}

void RuntimeBridge::loadUiState()
{
    const QString path = uiStateFilePath();
    if (path.isEmpty())
        return;
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return;
    const QJsonDocument doc = QJsonDocument::fromJson(f.readAll());
    if (!doc.isObject())
        return;
    const QVariantMap root = doc.object().toVariantMap();
    if (root.contains(QStringLiteral("availableEmotes")))
        m_availableEmotes = root.value(QStringLiteral("availableEmotes")).toList();
    if (root.contains(QStringLiteral("dances")))
        m_dances = root.value(QStringLiteral("dances")).toList();
    if (root.contains(QStringLiteral("activeDanceId")))
        m_activeDanceId = root.value(QStringLiteral("activeDanceId")).toString();

    // Prune orphan emote clips that are no longer referenced by any saved dance.
    if (m_dances.isEmpty()) {
        m_availableEmotes.clear();
        m_activeDanceId.clear();
    } else {
        QSet<QString> usedClips;
        for (const auto &entry : m_dances) {
            const QVariantMap assigns = entry.toMap().value(QStringLiteral("assignments")).toMap();
            for (auto it = assigns.constBegin(); it != assigns.constEnd(); ++it)
                usedClips.insert(it.value().toString());
        }
        for (int i = m_availableEmotes.size() - 1; i >= 0; --i) {
            if (!usedClips.contains(m_availableEmotes[i].toMap().value(QStringLiteral("id")).toString()))
                m_availableEmotes.removeAt(i);
        }
    }

    if (!m_activeDanceId.isEmpty()) {
        for (const auto &entry : m_dances) {
            const QVariantMap d = entry.toMap();
            if (d.value(QStringLiteral("id")).toString() == m_activeDanceId) {
                m_emoteSession[QStringLiteral("durationSeconds")] = d.value(QStringLiteral("durationSeconds"), 0.0);
                m_emoteSession[QStringLiteral("audioPath")] = d.value(QStringLiteral("audioPath"));
                m_emoteSession[QStringLiteral("audioName")] = d.value(QStringLiteral("audioName"), QStringLiteral("No paired audio"));
                m_emoteSession[QStringLiteral("assignments")] = d.value(QStringLiteral("assignments"));
                break;
            }
        }
    }
}

void RuntimeBridge::saveUiState() const
{
    const QString path = uiStateFilePath();
    if (path.isEmpty())
        return;
    QDir().mkpath(QFileInfo(path).absolutePath());
    QVariantMap root;
    root[QStringLiteral("availableEmotes")] = m_availableEmotes;
    root[QStringLiteral("dances")] = m_dances;
    root[QStringLiteral("activeDanceId")] = m_activeDanceId;
    QFile f(path);
    if (f.open(QIODevice::WriteOnly | QIODevice::Truncate))
        f.write(QJsonDocument(QJsonObject::fromVariantMap(root)).toJson(QJsonDocument::Indented));
}

void RuntimeBridge::removeCharacter(const QString &id)
{
    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("remove")},
            {QStringLiteral("id"), id},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
        return;
    }
    for (int i = 0; i < m_companions.size(); ++i) {
        if (m_companions[i].toMap().value(QStringLiteral("id")).toString() == id) {
            m_companions.removeAt(i);
            break;
        }
    }
    QVariantMap assignments = m_emoteSession.value(QStringLiteral("assignments")).toMap();
    assignments.remove(id);
    m_emoteSession[QStringLiteral("assignments")] = assignments;
    emit emoteChanged();
    emit stateChanged();
}

void RuntimeBridge::resetCharacterPosition(const QString &id)
{
    if (m_previewOnly)
        return;
    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("resetPosition")},
            {QStringLiteral("id"), id},
        }, [this, id](const QVariantMap &snap) {
            applySnapshot(snap);
            emit characterPositionReset(id);
        });
    }
    emit actionTriggered(id, QStringLiteral("resetPosition"));
}

void RuntimeBridge::setCanvasPosition(const QString &id, const QVariantMap &position)
{
    if (id.isEmpty() || !m_runtimeAvailable)
        return;
    if (m_previewOnly) {
        for (QVariant &value : m_companions) {
            auto character = value.toMap();
            if (character.value(QStringLiteral("id")).toString() != id)
                continue;
            character[QStringLiteral("canvasPosition")] = position;
            character.remove(QStringLiteral("taskbarPlacement"));
            value = character;
            emit stateChanged();
            return;
        }
    }
    sendRuntimeRequest({
        {QStringLiteral("action"), QStringLiteral("setCanvasPosition")},
        {QStringLiteral("id"), id},
        {QStringLiteral("position"), position},
    }, [this](const QVariantMap &snapshot) { applySnapshot(snapshot); });
}

void RuntimeBridge::releaseCharacterWindow(const QString &id)
{
    if (!m_runtimeAvailable || id.isEmpty())
        return;
    sendRuntimeRequest(QVariantMap{
        {QStringLiteral("action"), QStringLiteral("releaseWindow")},
        {QStringLiteral("id"), id},
    }, [this](const QVariantMap &snap) { applySnapshot(snap); });
}

void RuntimeBridge::resetCharacterToDefaults(const QString &id)
{
    if (m_runtimeAvailable) {
        sendRuntimeRequest({
            {QStringLiteral("action"), QStringLiteral("syncCharacter")},
            {QStringLiteral("id"), id},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

bool RuntimeBridge::pickWanderArea()
{
    if (m_previewOnly || !m_runtimeAvailable || m_busy || !QFileInfo::exists(m_runtimePath))
        return false;
    sendRuntimeRequest({{QStringLiteral("action"), QStringLiteral("pickWanderArea")}},
                       [this](const QVariantMap &snap) { applySnapshot(snap); });
    return true;
}

void RuntimeBridge::selectDance(const QString &danceId)
{
    for (const auto &entry : m_dances) {
        const QVariantMap d = entry.toMap();
        if (d.value(QStringLiteral("id")).toString() == danceId) {
            m_activeDanceId = danceId;
            m_playbackTimer.stop();
            m_emoteSession[QStringLiteral("playing")] = false;
            m_emoteSession[QStringLiteral("positionSeconds")] = 0.0;
            m_emoteSession[QStringLiteral("durationSeconds")] = d.value(QStringLiteral("durationSeconds"), 120.0);
            m_emoteSession[QStringLiteral("audioPath")] = d.value(QStringLiteral("audioPath"));
            m_emoteSession[QStringLiteral("audioName")] = d.value(QStringLiteral("audioName"));
            m_emoteSession[QStringLiteral("assignments")] = d.value(QStringLiteral("assignments"));
            saveUiState();
            emit emoteChanged();
            return;
        }
    }
}

void RuntimeBridge::createDance(const QString &name, const QString &clipPath)
{
    const QString trimmed = name.trimmed();
    if (trimmed.isEmpty())
        return;

    if (!clipPath.isEmpty())
        addEmoteClip(clipPath);

    QVariantMap assignments;
    if (!clipPath.isEmpty() && !m_companions.isEmpty())
        assignments[m_companions.first().toMap().value(QStringLiteral("id")).toString()] = clipPath;

    const QString detectedAudio = clipPath.isEmpty() ? QString() : findSiblingAudio(clipPath);
    const QString audioName = detectedAudio.isEmpty()
        ? QStringLiteral("No paired audio")
        : QFileInfo(detectedAudio).fileName();

    const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces).left(8);
    m_dances.append(QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), trimmed},
        {QStringLiteral("durationSeconds"), 0.0},
        {QStringLiteral("audioPath"), detectedAudio},
        {QStringLiteral("audioName"), audioName},
        {QStringLiteral("assignments"), assignments},
    });
    selectDance(id);
}

void RuntimeBridge::deleteDance(const QString &danceId)
{
    for (int i = 0; i < m_dances.size(); ++i) {
        const QVariantMap d = m_dances[i].toMap();
        if (d.value(QStringLiteral("id")).toString() == danceId) {
            if (isDanceInPlayback(danceId))
                emoteControl(QStringLiteral("stop"));
            m_dances.removeAt(i);
            break;
        }
    }

    if (m_dances.isEmpty()) {
        m_availableEmotes.clear();
    } else {
        QSet<QString> stillUsed;
        for (const auto &entry : m_dances) {
            const QVariantMap assigns = entry.toMap().value(QStringLiteral("assignments")).toMap();
            for (auto it = assigns.constBegin(); it != assigns.constEnd(); ++it)
                stillUsed.insert(it.value().toString());
        }
        for (int i = m_availableEmotes.size() - 1; i >= 0; --i) {
            const QString clipId = m_availableEmotes[i].toMap().value(QStringLiteral("id")).toString();
            if (!stillUsed.contains(clipId))
                m_availableEmotes.removeAt(i);
        }
    }

    if (m_activeDanceId == danceId) {
        m_activeDanceId.clear();
        m_playbackTimer.stop();
        m_emoteSession[QStringLiteral("playing")] = false;
        m_emoteSession[QStringLiteral("positionSeconds")] = 0.0;
        m_emoteSession[QStringLiteral("durationSeconds")] = 0.0;
        m_emoteSession[QStringLiteral("audioPath")] = QString();
        m_emoteSession[QStringLiteral("audioName")] = QStringLiteral("No paired audio");
        m_emoteSession[QStringLiteral("assignments")] = QVariantMap{};
        if (!m_dances.isEmpty()) {
            selectDance(m_dances.first().toMap().value(QStringLiteral("id")).toString());
            return;
        }
    }
    saveUiState();
    emit emoteChanged();
}

void RuntimeBridge::setDanceAudio(const QString &danceId, const QString &audioPath)
{
    const QString audioName = audioPath.isEmpty()
        ? QStringLiteral("No paired audio")
        : QFileInfo(audioPath).fileName();

    for (int i = 0; i < m_dances.size(); ++i) {
        QVariantMap d = m_dances[i].toMap();
        if (d.value(QStringLiteral("id")).toString() == danceId) {
            d[QStringLiteral("audioPath")] = audioPath;
            d[QStringLiteral("audioName")] = audioName;
            m_dances[i] = d;
            break;
        }
    }

    if (danceId == m_activeDanceId) {
        m_emoteSession[QStringLiteral("audioPath")] = audioPath;
        m_emoteSession[QStringLiteral("audioName")] = audioName;
    }
    saveUiState();
    emit emoteChanged();

    if (m_runtimeAvailable) {
        const QVariantMap assignments = m_emoteSession.value(QStringLiteral("assignments")).toMap();
        for (auto it = assignments.constBegin(); it != assignments.constEnd(); ++it) {
            const QString clip = it.value().toString();
            if (clip.isEmpty())
                continue;
            sendRuntimeRequest(QVariantMap{
                {QStringLiteral("action"), QStringLiteral("danceControl")},
                {QStringLiteral("characterId"), it.key()},
                {QStringLiteral("command"), QVariantMap{
                    {QStringLiteral("type"), QStringLiteral("pairAudio")},
                    {QStringLiteral("clip"), clip},
                    {QStringLiteral("audioPath"), audioPath.isEmpty() ? QVariant() : QVariant(audioPath)},
                }},
            }, [](const QVariantMap &) {});
        }
    }
}

void RuntimeBridge::assignDanceMotion(const QString &danceId, const QString &characterId, const QString &clipPath)
{
    if (!clipPath.isEmpty())
        addEmoteClip(clipPath);

    for (int i = 0; i < m_dances.size(); ++i) {
        QVariantMap d = m_dances[i].toMap();
        if (d.value(QStringLiteral("id")).toString() == danceId) {
            QVariantMap assignments = d.value(QStringLiteral("assignments")).toMap();
            if (isDanceInPlayback(danceId) && assignments.contains(characterId)
                && assignments.value(characterId).toString() != clipPath)
                emoteControl(QStringLiteral("stop"));
            if (clipPath.isEmpty())
                assignments.remove(characterId);
            else
                assignments[characterId] = clipPath;
            d[QStringLiteral("assignments")] = assignments;
            m_dances[i] = d;
            break;
        }
    }

    if (danceId == m_activeDanceId) {
        QVariantMap assignments = m_emoteSession.value(QStringLiteral("assignments")).toMap();
        if (clipPath.isEmpty())
            assignments.remove(characterId);
        else
            assignments[characterId] = clipPath;
        m_emoteSession[QStringLiteral("assignments")] = assignments;
    }

    if (!clipPath.isEmpty() && m_emoteSession.value(QStringLiteral("audioPath")).toString().isEmpty()) {
        const QString siblingAudio = findSiblingAudio(clipPath);
        if (!siblingAudio.isEmpty()) {
            setDanceAudio(danceId, siblingAudio);
            return;
        }
    }
    saveUiState();
    emit emoteChanged();
}

void RuntimeBridge::assignEmoteClip(const QString &characterId, const QString &clip)
{
    assignDanceMotion(m_activeDanceId, characterId, clip);
}

void RuntimeBridge::setEmoteAudio(const QString &audioPath)
{
    setDanceAudio(m_activeDanceId, audioPath);
}

void RuntimeBridge::emoteControl(const QString &action, const QVariant &value)
{
    ++m_danceStatusRevision;
    auto isCompanionEnabled = [this](const QString &charId) -> bool {
        for (const auto &entry : m_companions) {
            const QVariantMap c = entry.toMap();
            if (c.value(QStringLiteral("id")).toString() == charId)
                return c.value(QStringLiteral("enabled")).toBool();
        }
        return false;
    };
    const QVariantMap rawAssignments = m_emoteSession.value(QStringLiteral("assignments")).toMap();
    if (action == QStringLiteral("play")) {
        QVariantMap targets;
        for (auto it = rawAssignments.constBegin(); it != rawAssignments.constEnd(); ++it) {
            const QString charId = it.key();
            const QString clip = it.value().toString();
            if (!clip.isEmpty() && isCompanionEnabled(charId) && !isCompanionSitting(charId))
                targets[charId] = clip;
        }
        if (targets.isEmpty() || m_activeDanceId.isEmpty())
            return;

        m_emoteSession[QStringLiteral("hasActiveDance")] = true;
        m_playbackDanceId = m_activeDanceId;
        m_emoteSession[QStringLiteral("playing")] = true;
        m_playbackTimer.start();
        if (m_runtimeAvailable)
            m_danceStatusTimer.start();
        emit emoteChanged();

        if (!m_runtimeAvailable)
            return;

        const QString leadId = targets.constBegin().key();
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("danceControl")},
            {QStringLiteral("characterId"), leadId},
            {QStringLiteral("command"), QVariantMap{
                {QStringLiteral("type"), QStringLiteral("playAll")},
                {QStringLiteral("assignments"), targets},
            }},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
        return;
    }

    if (action == QStringLiteral("resume")) {
        m_emoteSession[QStringLiteral("hasActiveDance")] = true;
        m_emoteSession[QStringLiteral("playing")] = true;
        m_playbackTimer.start();
        if (m_runtimeAvailable)
            m_danceStatusTimer.start();
    } else if (action == QStringLiteral("pause")) {
        m_emoteSession[QStringLiteral("hasActiveDance")] = true;
        m_emoteSession[QStringLiteral("playing")] = false;
        m_playbackTimer.stop();
    } else if (action == QStringLiteral("stop")) {
        if (m_stoppingDance)
            return;
        m_stoppingDance = m_runtimeAvailable && QFileInfo::exists(m_runtimePath);
        m_playbackDanceId.clear();
        m_emoteSession[QStringLiteral("hasActiveDance")] = false;
        m_emoteSession[QStringLiteral("playing")] = false;
        m_emoteSession[QStringLiteral("positionSeconds")] = 0.0;
        m_playbackTimer.stop();
    } else if (action == QStringLiteral("seek")) {
        const double dur = m_emoteSession.value(QStringLiteral("durationSeconds")).toDouble();
        m_emoteSession[QStringLiteral("positionSeconds")] = std::clamp(value.toDouble(), 0.0, dur);
    } else if (action == QStringLiteral("setVolume")) {
        m_emoteSession[QStringLiteral("volume")] = std::clamp(value.toDouble(), 0.0, 1.0);
    }
    emit emoteChanged();

    if (!m_runtimeAvailable)
        return;

    QVariantMap targets;
    {
        QString targetId;
        for (auto it = rawAssignments.constBegin(); it != rawAssignments.constEnd(); ++it) {
            if (isCompanionEnabled(it.key())) {
                targetId = it.key();
                break;
            }
        }
        if (targetId.isEmpty() && !rawAssignments.isEmpty())
            targetId = rawAssignments.constBegin().key();
        else if (targetId.isEmpty() && !m_companions.isEmpty())
            targetId = m_companions.first().toMap().value(QStringLiteral("id")).toString();
        targets[targetId] = QString();
    }

    for (auto it = targets.constBegin(); it != targets.constEnd(); ++it) {
        const QString charId = it.key();
        const QString clip = it.value().toString();

        QVariantMap cmd{{QStringLiteral("type"), action}};
        if (action == QStringLiteral("play"))
            cmd[QStringLiteral("clip")] = clip;
        else if (action == QStringLiteral("seek"))
            cmd[QStringLiteral("seconds")] = m_emoteSession.value(QStringLiteral("positionSeconds"));
        else if (action == QStringLiteral("setVolume"))
            cmd[QStringLiteral("volume")] = m_emoteSession.value(QStringLiteral("volume"));

        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("danceControl")},
            {QStringLiteral("characterId"), charId},
            {QStringLiteral("command"), cmd},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::updateEnvironment(const QVariantMap &patch)
{
    QVariantMap defaultsPatch;
    for (auto it = patch.constBegin(); it != patch.constEnd(); ++it) {
        m_environment[it.key()] = it.value();
        if (it.key() == QStringLiteral("wanderMode")
            || it.key() == QStringLiteral("danceLockX")
            || it.key() == QStringLiteral("danceLockY")
            || it.key() == QStringLiteral("danceLockZ")) {
            defaultsPatch[it.key()] = it.value();
        }
    }
    emit environmentChanged();

    QVariantMap rendererEnvironment;
    bool rendererChanged = false;
    for (const QString &key : rendererEnvironmentKeys) {
        rendererEnvironment.insert(key, m_environment.value(key));
        rendererChanged = rendererChanged || patch.contains(key);
    }
    if (rendererChanged && m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setEnvironment")},
            {QStringLiteral("environment"), rendererEnvironment},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }

    if (!defaultsPatch.isEmpty())
        updateDefaults(defaultsPatch);
}

QVariantList RuntimeBridge::listActiveApps() const
{
    QVariantList result;

#ifdef Q_OS_LINUX
    struct DesktopEntry {
        QString name;
        QString appId;
    };
    QHash<QString, DesktopEntry> desktopByExec;

    const QStringList appDirs = {
        QStandardPaths::writableLocation(QStandardPaths::ApplicationsLocation),
        QStringLiteral("/usr/share/applications"),
        QStringLiteral("/usr/local/share/applications"),
    };

    for (const QString &dirPath : appDirs) {
        QDir dir(dirPath);
        if (!dir.exists())
            continue;
        const QFileInfoList files = dir.entryInfoList({QStringLiteral("*.desktop")}, QDir::Files);
        for (const QFileInfo &fi : files) {
            QFile f(fi.absoluteFilePath());
            if (!f.open(QIODevice::ReadOnly | QIODevice::Text))
                continue;
            QTextStream in(&f);
            QString name;
            QString execLine;
            QString wmClass;
            bool inDesktopEntry = false;
            while (!in.atEnd()) {
                const QString line = in.readLine().trimmed();
                if (line.startsWith(QLatin1Char('['))) {
                    inDesktopEntry = (line == QStringLiteral("[Desktop Entry]"));
                    continue;
                }
                if (!inDesktopEntry)
                    continue;
                if (line.startsWith(QStringLiteral("Name=")) && name.isEmpty())
                    name = line.mid(5).trimmed();
                else if (line.startsWith(QStringLiteral("Exec=")) && execLine.isEmpty())
                    execLine = line.mid(5).trimmed();
                else if (line.startsWith(QStringLiteral("StartupWMClass=")) && wmClass.isEmpty())
                    wmClass = line.mid(15).trimmed();
            }
            if (name.isEmpty() || execLine.isEmpty())
                continue;

            const QStringList parts = QProcess::splitCommand(execLine);
            if (parts.isEmpty())
                continue;
            QString bin = QFileInfo(parts.first()).fileName();
            if (bin == QStringLiteral("env") && parts.size() > 1)
                bin = QFileInfo(parts.at(1)).fileName();
            if (bin.isEmpty())
                continue;

            const QString appId = fi.completeBaseName();
            if (!desktopByExec.contains(bin.toLower()))
                desktopByExec.insert(bin.toLower(), DesktopEntry{name, appId});
            if (!wmClass.isEmpty() && !desktopByExec.contains(wmClass.toLower()))
                desktopByExec.insert(wmClass.toLower(), DesktopEntry{name, appId});
        }
    }

    const uid_t myUid = getuid();
    QDir procDir(QStringLiteral("/proc"));
    const QFileInfoList entries = procDir.entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot);
    QSet<QString> seen;

    for (const QFileInfo &entry : entries) {
        bool ok = false;
        entry.fileName().toInt(&ok);
        if (!ok || entry.ownerId() != myUid)
            continue;

        QString procName;
        const QString exeLink = QFileInfo(entry.absoluteFilePath() + QStringLiteral("/exe")).symLinkTarget();
        if (!exeLink.isEmpty())
            procName = QFileInfo(exeLink).fileName();

        if (procName.isEmpty()) {
            QFile commFile(entry.absoluteFilePath() + QStringLiteral("/comm"));
            if (commFile.open(QIODevice::ReadOnly))
                procName = QString::fromUtf8(commFile.readAll()).trimmed();
        }

        if (procName.isEmpty() || seen.contains(procName))
            continue;
        seen.insert(procName);

        const auto match = desktopByExec.constFind(procName.toLower());
        const bool isDesktopApp = (match != desktopByExec.constEnd());
        const QString displayName = isDesktopApp ? match->name : procName;
        const QString appId = isDesktopApp ? match->appId : procName;
        const QString label = isDesktopApp
            ? QStringLiteral("%1 (%2)").arg(displayName, procName)
            : procName;

        result.append(QVariantMap{
            {QStringLiteral("name"), displayName},
            {QStringLiteral("processName"), procName},
            {QStringLiteral("appId"), appId},
            {QStringLiteral("isDesktopApp"), isDesktopApp},
            {QStringLiteral("displayLabel"), label},
        });
    }

    std::sort(result.begin(), result.end(), [](const QVariant &a, const QVariant &b) {
        const QVariantMap ma = a.toMap();
        const QVariantMap mb = b.toMap();
        const bool da = ma.value(QStringLiteral("isDesktopApp")).toBool();
        const bool db = mb.value(QStringLiteral("isDesktopApp")).toBool();
        if (da != db)
            return da;
        return QString::compare(ma.value(QStringLiteral("displayLabel")).toString(),
                                mb.value(QStringLiteral("displayLabel")).toString(),
                                Qt::CaseInsensitive) < 0;
    });
#else
    result = {
        QVariantMap{{QStringLiteral("name"), QStringLiteral("OBS Studio")}, {QStringLiteral("processName"), QStringLiteral("obs")}, {QStringLiteral("appId"), QStringLiteral("com.obsproject.Studio")}, {QStringLiteral("isDesktopApp"), true}, {QStringLiteral("displayLabel"), QStringLiteral("OBS Studio (obs)")}},
        QVariantMap{{QStringLiteral("name"), QStringLiteral("Flameshot")}, {QStringLiteral("processName"), QStringLiteral("flameshot")}, {QStringLiteral("appId"), QStringLiteral("org.flameshot.Flameshot")}, {QStringLiteral("isDesktopApp"), true}, {QStringLiteral("displayLabel"), QStringLiteral("Flameshot (flameshot)")}},
    };
#endif

    return result;
}

void RuntimeBridge::setLanguage(const QString &language)
{
    m_language = language;
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setLanguage")},
            {QStringLiteral("language"), language},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::setDragHitArea(const QString &mode)
{
    m_dragHitArea = mode;
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setDragHitArea")},
            {QStringLiteral("mode"), mode},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::setRenderMode(const QString &mode)
{
    m_renderMode = mode;
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setRenderMode")},
            {QStringLiteral("mode"), mode},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::setRenderScale(double scale)
{
    m_renderScale = std::clamp(scale, 0.5, 1.5);
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setRenderScale")},
            {QStringLiteral("scale"), m_renderScale},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::setModelGpu(const QString &adapterId)
{
    m_modelGpu = adapterId.trimmed();
    emit stateChanged();

    if (m_runtimeAvailable) {
        const QVariant payload = m_modelGpu.isEmpty() ? QVariant(QJsonValue::Null) : QVariant(m_modelGpu);
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setModelGpu")},
            {QStringLiteral("adapter"), payload},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::addPauseProcess(const QString &processName)
{
    const QString trimmed = processName.trimmed();
    if (trimmed.isEmpty() || m_pauseProcesses.contains(trimmed))
        return;
    m_pauseProcesses.append(trimmed);
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setPauseProcesses")},
            {QStringLiteral("processes"), m_pauseProcesses},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::removePauseProcess(const QString &processName)
{
    m_pauseProcesses.removeAll(processName);
    emit stateChanged();

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("setPauseProcesses")},
            {QStringLiteral("processes"), m_pauseProcesses},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::triggerCharacterAction(const QString &characterId, const QString &action)
{
    if (action == QStringLiteral("resetPosition")) {
        resetCharacterPosition(characterId);
        return;
    }
    if (action == QStringLiteral("toggleEnabled")) {
        for (const auto &entry : m_companions) {
            const QVariantMap c = entry.toMap();
            if (c.value(QStringLiteral("id")).toString() == characterId) {
                setCharacterEnabled(characterId, !c.value(QStringLiteral("enabled")).toBool());
                return;
            }
        }
    }
    emit actionTriggered(characterId, action);
}
