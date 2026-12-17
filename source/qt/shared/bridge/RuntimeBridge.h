#pragma once

#include <QObject>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>
#include <functional>

/// Frontend-agnostic Qt bridge to the Rust `--management-request` JSON contract.
/// Uses `DESKTOP_COMPANION_RUNTIME` when available and falls back to an
/// in-memory preview state for rapid UI iteration.
class RuntimeBridge : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList companions READ companions NOTIFY stateChanged)
    Q_PROPERTY(int enabledCount READ enabledCount NOTIFY stateChanged)
    Q_PROPERTY(int totalCount READ totalCount NOTIFY stateChanged)
    Q_PROPERTY(bool runtimeAvailable READ runtimeAvailable NOTIFY stateChanged)
    Q_PROPERTY(QString runtimeStatusText READ runtimeStatusText NOTIFY stateChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)

    Q_PROPERTY(QVariantMap emoteSession READ emoteSession NOTIFY emoteChanged)
    Q_PROPERTY(QVariantList dances READ dances NOTIFY emoteChanged)
    Q_PROPERTY(QString activeDanceId READ activeDanceId NOTIFY emoteChanged)
    Q_PROPERTY(QVariantList availableEmotes READ availableEmotes NOTIFY emoteChanged)
    Q_PROPERTY(QVariantMap environment READ environment NOTIFY environmentChanged)

    Q_PROPERTY(QVariantMap defaults READ defaults NOTIFY stateChanged)
    Q_PROPERTY(QVariantList builtInPlugins READ builtInPlugins NOTIFY stateChanged)
    Q_PROPERTY(QVariantList modelProviders READ modelProviders NOTIFY stateChanged)
    Q_PROPERTY(QVariantList motionProviders READ motionProviders NOTIFY stateChanged)

    Q_PROPERTY(QString language READ language NOTIFY stateChanged)
    Q_PROPERTY(QString dragHitArea READ dragHitArea NOTIFY stateChanged)
    Q_PROPERTY(QStringList pauseProcesses READ pauseProcesses NOTIFY stateChanged)

public:
    explicit RuntimeBridge(QObject *parent = nullptr);

    QVariantList companions() const { return m_companions; }
    int enabledCount() const;
    int totalCount() const { return static_cast<int>(m_companions.size()); }
    bool runtimeAvailable() const { return m_runtimeAvailable; }
    QString runtimeStatusText() const;
    bool busy() const { return m_busy; }
    QString error() const { return m_error; }

    QVariantMap emoteSession() const { return m_emoteSession; }
    QVariantList dances() const { return m_dances; }
    QString activeDanceId() const { return m_activeDanceId; }
    QVariantList availableEmotes() const { return m_availableEmotes; }
    QVariantMap environment() const { return m_environment; }

    QVariantMap defaults() const { return m_defaults; }
    QVariantList builtInPlugins() const { return m_builtInPlugins; }
    QVariantList modelProviders() const { return m_modelProviders; }
    QVariantList motionProviders() const { return m_motionProviders; }

    QString language() const { return m_language; }
    QString dragHitArea() const { return m_dragHitArea; }
    QStringList pauseProcesses() const { return m_pauseProcesses; }

    Q_INVOKABLE void refresh();
    Q_INVOKABLE void setCharacterEnabled(const QString &id, bool enabled);
    Q_INVOKABLE void renameCharacter(const QString &id, const QString &name);
    Q_INVOKABLE void setCharacterModel(const QString &id, const QString &modelPath);
    Q_INVOKABLE void updateCharacterSettings(const QString &id, const QVariantMap &patch);
    Q_INVOKABLE void updateDefaults(const QVariantMap &patch);
    Q_INVOKABLE void addCharacter(const QString &name, const QString &modelPath, const QString &providerId = QStringLiteral("vrm"));
    Q_INVOKABLE void addEmoteClip(const QString &clipPath, const QString &label = QString());
    Q_INVOKABLE void removeCharacter(const QString &id);
    Q_INVOKABLE void resetCharacterPosition(const QString &id);

    // Emotes (dance-level multi-character synced playback + per-dance audio)
    Q_INVOKABLE void selectDance(const QString &danceId);
    Q_INVOKABLE void createDance(const QString &name);
    Q_INVOKABLE void setDanceAudio(const QString &danceId, const QString &audioPath);
    Q_INVOKABLE void assignDanceMotion(const QString &danceId, const QString &characterId, const QString &clipPath);
    Q_INVOKABLE void assignEmoteClip(const QString &characterId, const QString &clip);
    Q_INVOKABLE void setEmoteAudio(const QString &audioPath);
    Q_INVOKABLE void emoteControl(const QString &action, const QVariant &value = QVariant());

    // Environment (shared desktop space)
    Q_INVOKABLE void updateEnvironment(const QVariantMap &patch);

    // Settings
    Q_INVOKABLE QVariantList listActiveApps() const;
    Q_INVOKABLE void setLanguage(const QString &language);
    Q_INVOKABLE void setDragHitArea(const QString &mode);
    Q_INVOKABLE void addPauseProcess(const QString &processName);
    Q_INVOKABLE void removePauseProcess(const QString &processName);

    // Contextual character actions (used by radial menu & character detail)
    Q_INVOKABLE void triggerCharacterAction(const QString &characterId, const QString &action);

signals:
    void stateChanged();
    void emoteChanged();
    void environmentChanged();
    void busyChanged();
    void errorChanged();
    void actionTriggered(const QString &characterId, const QString &action);

private:
    void seedPreviewData();
    QVariantMap defaultSettingsMap() const;
    void sendRuntimeRequest(const QVariantMap &request, const std::function<void(const QVariantMap &)> &onSuccess);
    void applySnapshot(const QVariantMap &snapshot);
    void syncAssignmentsWithCompanions();

    QString m_runtimePath;
    bool m_runtimeAvailable = false;
    QString m_runtimeVersion = QStringLiteral("preview");
    bool m_busy = false;
    QString m_error;

    QVariantList m_companions;
    QVariantMap m_emoteSession;
    QVariantList m_dances;
    QString m_activeDanceId;
    QVariantList m_availableEmotes;
    QVariantMap m_environment;
    QVariantMap m_defaults;
    QVariantList m_builtInPlugins;
    QVariantList m_modelProviders;
    QVariantList m_motionProviders;

    QString m_language = QStringLiteral("system");
    QString m_dragHitArea = QStringLiteral("silhouette");
    QStringList m_pauseProcesses;

    QTimer m_playbackTimer;
};
