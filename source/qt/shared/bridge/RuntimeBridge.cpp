#include "RuntimeBridge.h"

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
#ifdef Q_OS_LINUX
#include <unistd.h>
#endif

RuntimeBridge::RuntimeBridge(QObject *parent)
    : QObject(parent)
{
    m_runtimePath = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_RUNTIME"));
    seedPreviewData();

    m_playbackTimer.setInterval(250);
    connect(&m_playbackTimer, &QTimer::timeout, this, [this] {
        if (!m_emoteSession.value(QStringLiteral("playing")).toBool())
            return;
        double pos = m_emoteSession.value(QStringLiteral("positionSeconds")).toDouble() + 0.25;
        const double dur = m_emoteSession.value(QStringLiteral("durationSeconds")).toDouble();
        if (dur > 0.0 && pos >= dur) {
            pos = 0.0;
            m_emoteSession[QStringLiteral("playing")] = false;
            m_playbackTimer.stop();
        }
        m_emoteSession[QStringLiteral("positionSeconds")] = pos;
        emit emoteChanged();
    });

    refresh();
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
        return QStringLiteral("Runtime connected (%1)").arg(m_runtimeVersion);
    return QStringLiteral("Preview mode (in-memory)");
}

QVariantMap RuntimeBridge::defaultSettingsMap() const
{
    return QVariantMap{
        {QStringLiteral("size"), 100},
        {QStringLiteral("behaviorProfile"), QStringLiteral("interactive")},
        {QStringLiteral("behavior"), QStringLiteral("roam")},
        {QStringLiteral("roamingSpeed"), 50},
        {QStringLiteral("hoverBehavior"), QStringLiteral("stop")},
        {QStringLiteral("followCursor"), false},
        {QStringLiteral("lookTransition"), 0.2},
        {QStringLiteral("lightingTechnology"), QStringLiteral("auto")},
        {QStringLiteral("wanderMode"), QStringLiteral("fullScreen")},
        {QStringLiteral("footIk"), false},
        {QStringLiteral("dragGravity"), 0.0},
        {QStringLiteral("debugIk"), false},
        {QStringLiteral("debugSkeleton"), false},
        {QStringLiteral("debugGaze"), false},
        {QStringLiteral("idlePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{QStringLiteral("bundled:idle")}}}},
        {QStringLiteral("walkPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{QStringLiteral("bundled:walk")}}}},
        {QStringLiteral("reactionPlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("gesturePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
        {QStringLiteral("dancePlaylist"), QVariantMap{{QStringLiteral("clips"), QStringList{}}}},
    };
}

void RuntimeBridge::seedPreviewData()
{
    m_defaults = defaultSettingsMap();

    m_companions = {
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("mambo")},
            {QStringLiteral("name"), QStringLiteral("Mambo")},
            {QStringLiteral("enabled"), false},
            {QStringLiteral("model"), QStringLiteral("mambo.vrm")},
            {QStringLiteral("provider"), QStringLiteral("vrm")},
            {QStringLiteral("settings"), m_defaults},
        },
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("marche-lorraine")},
            {QStringLiteral("name"), QStringLiteral("Marche Lorraine")},
            {QStringLiteral("enabled"), true},
            {QStringLiteral("model"), QStringLiteral("marche_lorraine.vrm")},
            {QStringLiteral("provider"), QStringLiteral("vrm")},
            {QStringLiteral("settings"), m_defaults},
        },
    };

    m_modelProviders = {
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("vrm")},
            {QStringLiteral("name"), QStringLiteral("VRM")},
            {QStringLiteral("extensions"), QStringList{QStringLiteral("vrm")}},
        },
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("mmd")},
            {QStringLiteral("name"), QStringLiteral("MMD")},
            {QStringLiteral("extensions"), QStringList{QStringLiteral("pmx"), QStringLiteral("pmd")}},
        },
    };

    m_motionProviders = {
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("vrma")},
            {QStringLiteral("name"), QStringLiteral("VRMA / DC Motion")},
            {QStringLiteral("extensions"), QStringList{QStringLiteral("vrma"), QStringLiteral("dcmotion")}},
        },
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("vmd")},
            {QStringLiteral("name"), QStringLiteral("MMD Motion (VMD)")},
            {QStringLiteral("extensions"), QStringList{QStringLiteral("vmd")}},
        },
    };

    m_builtInPlugins = {
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("vrm")},
            {QStringLiteral("name"), QStringLiteral("VRM Model & VRMA Motion")},
            {QStringLiteral("enabled"), true},
            {QStringLiteral("modelExtensions"), QStringList{QStringLiteral("vrm")}},
            {QStringLiteral("motionExtensions"), QStringList{QStringLiteral("vrma"), QStringLiteral("dcmotion")}},
        },
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("vmd")},
            {QStringLiteral("name"), QStringLiteral("MikuMikuDance Motion")},
            {QStringLiteral("enabled"), true},
            {QStringLiteral("modelExtensions"), QStringList{}},
            {QStringLiteral("motionExtensions"), QStringList{QStringLiteral("vmd")}},
        },
    };

    m_availableEmotes = {
        QVariantMap{{QStringLiteral("id"), QStringLiteral("Live1001_Pos0.vmd")}, {QStringLiteral("label"), QStringLiteral("Umapyoi Legend: Pos 0")}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("Live1001_Pos1.vmd")}, {QStringLiteral("label"), QStringLiteral("Umapyoi Legend: Pos 1")}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("Live1001_Pos2.vmd")}, {QStringLiteral("label"), QStringLiteral("Umapyoi Legend: Pos 2")}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("wave.vrma")}, {QStringLiteral("label"), QStringLiteral("Friendly Wave")}},
        QVariantMap{{QStringLiteral("id"), QStringLiteral("cheer.vrma")}, {QStringLiteral("label"), QStringLiteral("Cheer")}},
    };

    m_dances = {
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("umapyoi-legend")},
            {QStringLiteral("name"), QStringLiteral("Umapyoi Legend")},
            {QStringLiteral("durationSeconds"), 184.0},
            {QStringLiteral("audioPath"), QStringLiteral("wav.wav")},
            {QStringLiteral("audioName"), QStringLiteral("wav.wav")},
            {QStringLiteral("assignments"), QVariantMap{
                {QStringLiteral("marche-lorraine"), QStringLiteral("Live1001_Pos0.vmd")},
                {QStringLiteral("mambo"), QStringLiteral("Live1001_Pos1.vmd")},
            }},
        },
        QVariantMap{
            {QStringLiteral("id"), QStringLiteral("friendly-wave")},
            {QStringLiteral("name"), QStringLiteral("Friendly Wave")},
            {QStringLiteral("durationSeconds"), 12.0},
            {QStringLiteral("audioPath"), QString()},
            {QStringLiteral("audioName"), QStringLiteral("No paired audio")},
            {QStringLiteral("assignments"), QVariantMap{
                {QStringLiteral("marche-lorraine"), QStringLiteral("wave.vrma")},
                {QStringLiteral("mambo"), QStringLiteral("wave.vrma")},
            }},
        },
    };
    m_activeDanceId = QStringLiteral("umapyoi-legend");

    m_emoteSession = QVariantMap{
        {QStringLiteral("playing"), false},
        {QStringLiteral("positionSeconds"), 0.0},
        {QStringLiteral("durationSeconds"), 184.0},
        {QStringLiteral("volume"), 0.8},
        {QStringLiteral("audioPath"), QStringLiteral("wav.wav")},
        {QStringLiteral("audioName"), QStringLiteral("wav.wav")},
        {QStringLiteral("assignments"), QVariantMap{
            {QStringLiteral("marche-lorraine"), QStringLiteral("Live1001_Pos0.vmd")},
            {QStringLiteral("mambo"), QStringLiteral("Live1001_Pos1.vmd")},
        }},
    };

    m_environment = QVariantMap{
        {QStringLiteral("wanderMode"), QStringLiteral("inArea")},
        {QStringLiteral("wanderArea"), QVariantMap{{QStringLiteral("x"), 120}, {QStringLiteral("y"), 80}, {QStringLiteral("width"), 1680}, {QStringLiteral("height"), 920}}},
        {QStringLiteral("collisionSurfaces"), true},
        {QStringLiteral("collideWindows"), true},
        {QStringLiteral("collidePanels"), true},
        {QStringLiteral("sharedBoundaries"), true},
        {QStringLiteral("allowPerCharacterOverride"), true},
    };

    m_pauseProcesses = {QStringLiteral("flameshot"), QStringLiteral("spectacle")};
}

void RuntimeBridge::refresh()
{
    if (m_runtimePath.isEmpty() || !QFileInfo::exists(m_runtimePath)) {
        m_runtimeAvailable = false;
        emit stateChanged();
        return;
    }

    sendRuntimeRequest(QVariantMap{{QStringLiteral("action"), QStringLiteral("snapshot")}}, [this](const QVariantMap &snapshot) {
        applySnapshot(snapshot);
    });
}

void RuntimeBridge::sendRuntimeRequest(const QVariantMap &request, const std::function<void(const QVariantMap &)> &onSuccess)
{
    if (m_runtimePath.isEmpty() || !QFileInfo::exists(m_runtimePath))
        return;

    m_busy = true;
    emit busyChanged();

    auto *process = new QProcess(this);
    connect(process, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished), this,
            [this, process, onSuccess](int exitCode, QProcess::ExitStatus status) {
        m_busy = false;
        emit busyChanged();

        const QByteArray stdoutData = process->readAllStandardOutput();
        const QByteArray stderrData = process->readAllStandardError();
        process->deleteLater();

        if (status != QProcess::NormalExit || exitCode != 0) {
            m_runtimeAvailable = false;
            m_error = QString::fromUtf8(stderrData).trimmed();
            emit errorChanged();
            emit stateChanged();
            return;
        }

        const QJsonDocument doc = QJsonDocument::fromJson(stdoutData);
        if (!doc.isObject()) {
            m_error = QStringLiteral("Invalid JSON response from runtime");
            emit errorChanged();
            return;
        }

        m_error.clear();
        emit errorChanged();
        onSuccess(doc.object().toVariantMap());
    });

    process->start(m_runtimePath, {QStringLiteral("--management-request")});
    process->write(QJsonDocument(QJsonObject::fromVariantMap(request)).toJson(QJsonDocument::Compact));
    process->closeWriteChannel();
}

void RuntimeBridge::applySnapshot(const QVariantMap &snapshot)
{
    m_runtimeAvailable = true;
    m_runtimeVersion = snapshot.value(QStringLiteral("runtimeVersion"), QStringLiteral("0.1.0")).toString();

    if (snapshot.contains(QStringLiteral("defaults")))
        m_defaults = snapshot.value(QStringLiteral("defaults")).toMap();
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
    if (snapshot.contains(QStringLiteral("builtInPlugins")))
        m_builtInPlugins = snapshot.value(QStringLiteral("builtInPlugins")).toList();

    const QVariantList rawCompanions = snapshot.value(QStringLiteral("companions")).toList();
    if (!rawCompanions.isEmpty()) {
        QVariantList mapped;
        for (const auto &entry : rawCompanions) {
            const QVariantMap c = entry.toMap();
            mapped.append(QVariantMap{
                {QStringLiteral("id"), c.value(QStringLiteral("id"))},
                {QStringLiteral("name"), c.value(QStringLiteral("name"))},
                {QStringLiteral("enabled"), c.value(QStringLiteral("enabled"))},
                {QStringLiteral("model"), c.value(QStringLiteral("model"))},
                {QStringLiteral("provider"), c.value(QStringLiteral("provider"))},
                {QStringLiteral("settings"), c.value(QStringLiteral("settings")).toMap()},
            });
        }
        m_companions = mapped;
    }

    if (snapshot.contains(QStringLiteral("language")) && !snapshot.value(QStringLiteral("language")).isNull())
        m_language = snapshot.value(QStringLiteral("language")).toString();
    if (snapshot.contains(QStringLiteral("dragHitArea")))
        m_dragHitArea = snapshot.value(QStringLiteral("dragHitArea")).toString();
    if (snapshot.contains(QStringLiteral("pauseProcesses")))
        m_pauseProcesses = snapshot.value(QStringLiteral("pauseProcesses")).toStringList();

    syncAssignmentsWithCompanions();
    emit stateChanged();
}

void RuntimeBridge::syncAssignmentsWithCompanions()
{
    QVariantMap assignments = m_emoteSession.value(QStringLiteral("assignments")).toMap();
    for (const auto &entry : m_companions) {
        const QString id = entry.toMap().value(QStringLiteral("id")).toString();
        if (!assignments.contains(id) && !m_availableEmotes.isEmpty())
            assignments[id] = m_availableEmotes.first().toMap().value(QStringLiteral("id"));
    }
    m_emoteSession[QStringLiteral("assignments")] = assignments;
    emit emoteChanged();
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

    QString name;
    QString provider;
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            c[QStringLiteral("model")] = modelPath;
            name = c.value(QStringLiteral("name")).toString();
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
                {QStringLiteral("name"), name},
                {QStringLiteral("model"), modelPath},
                {QStringLiteral("provider"), provider},
            }},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::updateCharacterSettings(const QString &id, const QVariantMap &patch)
{
    QVariantMap merged;
    for (int i = 0; i < m_companions.size(); ++i) {
        QVariantMap c = m_companions[i].toMap();
        if (c.value(QStringLiteral("id")).toString() == id) {
            merged = c.value(QStringLiteral("settings")).toMap();
            for (auto it = patch.constBegin(); it != patch.constEnd(); ++it)
                merged[it.key()] = it.value();
            c[QStringLiteral("settings")] = merged;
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
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::updateDefaults(const QVariantMap &patch)
{
    for (auto it = patch.constBegin(); it != patch.constEnd(); ++it)
        m_defaults[it.key()] = it.value();
    emit stateChanged();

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

    const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces).left(8);
    m_companions.append(QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), trimmed},
        {QStringLiteral("enabled"), true},
        {QStringLiteral("model"), modelPath.isEmpty() ? QStringLiteral("companion.vrm") : modelPath},
        {QStringLiteral("provider"), providerId.isEmpty() ? QStringLiteral("vrm") : providerId},
        {QStringLiteral("settings"), m_defaults},
    });
    syncAssignmentsWithCompanions();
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
    emit emoteChanged();
}

void RuntimeBridge::removeCharacter(const QString &id)
{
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

    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("remove")},
            {QStringLiteral("id"), id},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
}

void RuntimeBridge::resetCharacterPosition(const QString &id)
{
    if (m_runtimeAvailable) {
        sendRuntimeRequest(QVariantMap{
            {QStringLiteral("action"), QStringLiteral("resetPosition")},
            {QStringLiteral("id"), id},
        }, [this](const QVariantMap &snap) { applySnapshot(snap); });
    }
    emit actionTriggered(id, QStringLiteral("resetPosition"));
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
            emit emoteChanged();
            return;
        }
    }
}

void RuntimeBridge::createDance(const QString &name)
{
    const QString trimmed = name.trimmed();
    if (trimmed.isEmpty())
        return;

    const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces).left(8);
    m_dances.append(QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), trimmed},
        {QStringLiteral("durationSeconds"), 120.0},
        {QStringLiteral("audioPath"), QString()},
        {QStringLiteral("audioName"), QStringLiteral("No paired audio")},
        {QStringLiteral("assignments"), QVariantMap{}},
    });
    selectDance(id);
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
    emit emoteChanged();
}

void RuntimeBridge::assignDanceMotion(const QString &danceId, const QString &characterId, const QString &clipPath)
{
    if (!clipPath.isEmpty())
        addEmoteClip(clipPath);

    for (int i = 0; i < m_dances.size(); ++i) {
        QVariantMap d = m_dances[i].toMap();
        if (d.value(QStringLiteral("id")).toString() == danceId) {
            QVariantMap assignments = d.value(QStringLiteral("assignments")).toMap();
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
    if (action == QStringLiteral("play") || action == QStringLiteral("resume")) {
        m_emoteSession[QStringLiteral("playing")] = true;
        m_playbackTimer.start();
    } else if (action == QStringLiteral("pause")) {
        m_emoteSession[QStringLiteral("playing")] = false;
        m_playbackTimer.stop();
    } else if (action == QStringLiteral("stop")) {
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
}

void RuntimeBridge::updateEnvironment(const QVariantMap &patch)
{
    for (auto it = patch.constBegin(); it != patch.constEnd(); ++it)
        m_environment[it.key()] = it.value();
    emit environmentChanged();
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
}

void RuntimeBridge::setDragHitArea(const QString &mode)
{
    m_dragHitArea = mode;
    emit stateChanged();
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
