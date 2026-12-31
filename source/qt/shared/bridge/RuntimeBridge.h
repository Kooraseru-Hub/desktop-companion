#pragma once

#include <QObject>
#include <QQueue>
#include <QSet>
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
    Q_PROPERTY(QVariantList danceSessions READ danceSessions NOTIFY emoteChanged)
    Q_PROPERTY(QVariantMap emotePreview READ emotePreview NOTIFY emoteChanged)
    Q_PROPERTY(QVariantList emotes READ emotes NOTIFY emoteChanged)
    Q_PROPERTY(QVariantMap emoteAssetStatuses READ emoteAssetStatuses NOTIFY emoteChanged)
    Q_PROPERTY(double globalEmoteVolume READ globalEmoteVolume NOTIFY emoteChanged)
    Q_PROPERTY(QVariantList dances READ dances NOTIFY emoteChanged)
    Q_PROPERTY(QString activeDanceId READ activeDanceId NOTIFY emoteChanged)
    Q_PROPERTY(QVariantList availableEmotes READ availableEmotes NOTIFY emoteChanged)
    Q_PROPERTY(QVariantMap environment READ environment NOTIFY environmentChanged)

    Q_PROPERTY(QVariantMap defaults READ defaults NOTIFY stateChanged)
    Q_PROPERTY(QVariantList builtInPlugins READ builtInPlugins NOTIFY stateChanged)
    Q_PROPERTY(QVariantList modelProviders READ modelProviders NOTIFY stateChanged)
    Q_PROPERTY(QVariantList motionProviders READ motionProviders NOTIFY stateChanged)
    Q_PROPERTY(QVariantMap rigTree READ rigTree NOTIFY rigChanged)
    Q_PROPERTY(QVariantList springPresets READ springPresets NOTIFY rigChanged)

    Q_PROPERTY(QString language READ language NOTIFY stateChanged)
    Q_PROPERTY(QString dragHitArea READ dragHitArea NOTIFY stateChanged)
    Q_PROPERTY(QString renderMode READ renderMode NOTIFY stateChanged)
    Q_PROPERTY(double renderScale READ renderScale NOTIFY stateChanged)
    Q_PROPERTY(QVariantList graphicsAdapters READ graphicsAdapters NOTIFY stateChanged)
    Q_PROPERTY(QString modelGpu READ modelGpu NOTIFY stateChanged)
    Q_PROPERTY(QVariantMap modelGpuStatus READ modelGpuStatus NOTIFY stateChanged)
    Q_PROPERTY(QStringList pauseProcesses READ pauseProcesses NOTIFY stateChanged)

public:
    explicit RuntimeBridge(QObject *parent = nullptr, const QString &previewSnapshotPath = {});
    ~RuntimeBridge() override = default;

    Q_INVOKABLE void shutdownRuntime();

    QVariantList companions() const { return m_companions; }
    int enabledCount() const;
    int totalCount() const { return static_cast<int>(m_companions.size()); }
    QString runtimeVersion() const { return m_runtimeVersion; }
    bool runtimeAvailable() const { return m_runtimeAvailable; }
    QString runtimeStatusText() const;
    bool busy() const { return m_busy; }
    QString error() const { return m_error; }

    QVariantMap emoteSession() const { return m_emoteSession; }
    QVariantList danceSessions() const { return m_danceSessions; }
    QVariantMap emotePreview() const { return m_emotePreview; }
    QVariantList emotes() const { return m_emotes; }
    QVariantMap emoteAssetStatuses() const { return m_emoteAssetStatuses; }
    double globalEmoteVolume() const { return m_globalEmoteVolume; }
    QVariantList dances() const { return m_dances; }
    QString activeDanceId() const { return m_activeDanceId; }
    QVariantList availableEmotes() const { return m_availableEmotes; }
    QVariantMap environment() const { return m_environment; }

    QVariantMap defaults() const { return m_defaults; }
    QVariantList builtInPlugins() const { return m_builtInPlugins; }
    QVariantList modelProviders() const { return m_modelProviders; }
    QVariantList motionProviders() const { return m_motionProviders; }
    QString animationDirectory() const { return m_animationDirectory; }
    QVariantMap rigTree() const { return m_rigTree; }
    QVariantList springPresets() const { return m_springPresets; }

    QString language() const { return m_language; }
    QString dragHitArea() const { return m_dragHitArea; }
    QString renderMode() const { return m_renderMode; }
    double renderScale() const { return m_renderScale; }
    QVariantList graphicsAdapters() const { return m_graphicsAdapters; }
    QString modelGpu() const { return m_modelGpu; }
    QVariantMap modelGpuStatus() const { return m_modelGpuStatus; }
    QStringList pauseProcesses() const { return m_pauseProcesses; }

    Q_INVOKABLE void refresh();
    Q_INVOKABLE void setCharacterEnabled(const QString &id, bool enabled);
    Q_INVOKABLE void renameCharacter(const QString &id, const QString &name);
    Q_INVOKABLE void setCharacterModel(const QString &id, const QString &modelPath);
    void setCharacterScale(const QString &id, const QVariantMap &scale);
    Q_INVOKABLE void updateCharacterSettings(const QString &id, const QVariantMap &patch);
    Q_INVOKABLE void updateDefaults(const QVariantMap &patch);
    Q_INVOKABLE void resetDefaultsToFactory();
    Q_INVOKABLE void addCharacter(const QString &name, const QString &modelPath, const QString &providerId = QStringLiteral("vrm"));
    Q_INVOKABLE void addEmoteClip(const QString &clipPath, const QString &label = QString());
    Q_INVOKABLE void removeCharacter(const QString &id);
    Q_INVOKABLE void resetCharacterPosition(const QString &id);
    void setCanvasPosition(const QString &id, const QVariantMap &position);
    Q_INVOKABLE void releaseCharacterWindow(const QString &id);
    Q_INVOKABLE void resetCharacterToDefaults(const QString &id);
    Q_INVOKABLE void loadRigTree(const QString &id);

    // Rust-backed emote library & multi-session performance API
    void createEmote(const QString &name, const QString &motionPath = QString(), const std::function<void(const QString &)> &onCreated = {});
    Q_INVOKABLE void saveEmote(const QVariantMap &emote);
    void reviewRootMotion(const QString &emoteId, const QStringList &characterIds, const QVariantMap &assignments,
                          const std::function<void(const QVariantMap &)> &callback);
    void sampleEmoteCamera(const QString &path, double time,
                           const std::function<void(const QVariantMap &)> &callback);
    Q_INVOKABLE void renameEmote(const QString &id, const QString &name);
    void duplicateEmote(const QString &id, const std::function<void(const QString &)> &onCreated = {});
    Q_INVOKABLE void deleteEmote(const QString &id);
    Q_INVOKABLE void relinkEmoteMotion(const QString &id, const QString &slotId, const QString &path);
    Q_INVOKABLE void relinkEmoteAudio(const QString &id, const QString &path);
    void importEmoteManifest(const QString &json, const std::function<void(const QString &)> &onCreated = {});
    void importEmoteFolder(const QString &directory, const std::function<void(const QString &)> &onCreated = {});
    void setEmotePreview(const QVariantMap &preview);
    void exportEmoteManifest(const QString &id, const std::function<void(const QString &)> &onManifest);
    void computeFormation(const QString &preset, int count, double spacingPercent, double characterScale,
                          const QVariantList &slotDefs, const std::function<void(const QVariantList &)> &onResult);
    Q_INVOKABLE void setGlobalEmoteVolume(double volume);
    Q_INVOKABLE void startPerformance(const QString &emoteId, const QStringList &characterIds,
                                      const QVariantMap &slotAssignments, const QString &placementMode = QStringLiteral("automatic"),
                                      bool previewOnly = false);
    void setSessionPerformers(const QString &sessionId, const QStringList &characterIds,
                              const QVariantMap &slotAssignments);
    bool performerSelectionPending(const QString &sessionId) const;
    Q_INVOKABLE void addPerformerToSession(const QString &sessionId, const QString &characterId, const QString &slotId = QString());
    Q_INVOKABLE void removePerformerFromSession(const QString &sessionId, const QString &characterId);
    Q_INVOKABLE void setPerformanceSpeed(const QString &sessionId, double speed);
    Q_INVOKABLE void setSessionEmoteVolume(const QString &sessionId, double volume);
    double sessionPosition(const QVariantMap &session) const;
    Q_INVOKABLE void seekSession(const QString &sessionId, double seconds);
    Q_INVOKABLE void pauseSession(const QString &sessionId);
    Q_INVOKABLE void resumeSession(const QString &sessionId);
    Q_INVOKABLE void stopSession(const QString &sessionId);

    // Emotes (legacy dance-level helpers preserved for compatibility)
    Q_INVOKABLE void selectDance(const QString &danceId);
    Q_INVOKABLE void createDance(const QString &name, const QString &clipPath = QString());
    Q_INVOKABLE void deleteDance(const QString &danceId);
    Q_INVOKABLE void setDanceAudio(const QString &danceId, const QString &audioPath);
    Q_INVOKABLE void assignDanceMotion(const QString &danceId, const QString &characterId, const QString &clipPath);
    Q_INVOKABLE void assignEmoteClip(const QString &characterId, const QString &clip);
    Q_INVOKABLE void setEmoteAudio(const QString &audioPath);
    Q_INVOKABLE void emoteControl(const QString &action, const QVariant &value = QVariant());
    Q_INVOKABLE void setEmotesPageActive(bool active);
    bool isCompanionSitting(const QString &charId) const;

    // Environment (shared desktop space)
    Q_INVOKABLE void updateEnvironment(const QVariantMap &patch);
    bool pickWanderArea();

    // Settings
    Q_INVOKABLE QVariantList listActiveApps() const;
    Q_INVOKABLE void setLanguage(const QString &language);
    Q_INVOKABLE void setDragHitArea(const QString &mode);
    Q_INVOKABLE void setRenderMode(const QString &mode);
    Q_INVOKABLE void setRenderScale(double scale);
    Q_INVOKABLE void setModelGpu(const QString &adapterId);
    Q_INVOKABLE void addPauseProcess(const QString &processName);
    Q_INVOKABLE void removePauseProcess(const QString &processName);

    // Contextual character actions (used by radial menu & character detail)
    Q_INVOKABLE void triggerCharacterAction(const QString &characterId, const QString &action);

signals:
    void stateChanged();
    void emoteChanged();
    void environmentChanged();
    void rigChanged();
    void busyChanged();
    void errorChanged();
    void characterPositionReset(const QString &id);
    void actionTriggered(const QString &characterId, const QString &action);

private:
    friend class PlasmaManagement;
    void seedPreviewData();
    QString uiStateFilePath() const;
    void loadUiState();
    void saveUiState() const;
    QVariantMap defaultSettingsMap() const;
    void sendRuntimeRequest(const QVariantMap &request,
                            const std::function<void(const QVariantMap &)> &onSuccess,
                            const std::function<void(const QString &)> &onError = {});
    void startNextRuntimeRequest();
    void applyEmoteLibrary(const QVariantMap &library);
    void applySnapshot(const QVariantMap &snapshot);
    void applyDanceStatus(const QVariantMap &snapshot);
    void pollDanceStatus();
    bool isDanceInPlayback(const QString &danceId) const;

    QString m_runtimePath;
    QString m_dataPath;
    QString m_runtimeVersion;
    bool m_runtimeAvailable = false;
    bool m_previewOnly = false;
    QString m_previewSnapshotPath;
    QString m_previewSourceDataPath;
    bool m_busy = false;
    QString m_error;
    struct PendingRequest {
        QVariantMap request;
        std::function<void(const QVariantMap &)> onSuccess;
        std::function<void(const QString &)> onError;
    };
    QQueue<PendingRequest> m_pendingRequests;
    bool m_requestActive = false;
    bool m_refreshAfterFailure = false;
    bool m_danceStatusRequestActive = false;
    bool m_emotesPageActive = false;
    quint64 m_danceStatusRevision = 0;
    QHash<QString, std::pair<quint64, double>> m_pendingSeeks;
    QHash<QString, quint64> m_pendingPerformerSelections;

    void sendEmoteLibraryCommand(const QVariantMap &command, const std::function<void(const QVariantMap &)> &onSuccess = {});
    void applyEmoteLibraryResponse(const QVariantMap &response);
    void migrateLegacyDancesIfNeeded();

    QVariantList m_companions;
    QSet<QString> m_sittingIds;
    QVariantMap m_emoteSession;
    QVariantList m_danceSessions;
    QVariantMap m_emotePreview;
    QVariantList m_emotes;
    QVariantMap m_emoteAssetStatuses;
    double m_globalEmoteVolume = 0.8;
    bool m_legacyMigrationSent = false;
    QVariantList m_dances;
    QString m_activeDanceId;
    QString m_playbackDanceId;
    bool m_stoppingDance = false;
    QVariantList m_availableEmotes;
    QVariantMap m_environment;
    QVariantMap m_defaults;
    QVariantList m_builtInPlugins;
    QVariantList m_modelProviders;
    QVariantList m_motionProviders;
    QString m_animationDirectory;
    QVariantMap m_rigTree;
    QVariantList m_springPresets;
    QString m_rigTreeCharacterId;

    QString m_language = QStringLiteral("system");
    QString m_dragHitArea = QStringLiteral("silhouette");
    QString m_renderMode = QStringLiteral("perCharacter");
    double m_renderScale = 1.0;
    QVariantList m_graphicsAdapters;
    QString m_modelGpu;
    QVariantMap m_modelGpuStatus;
    QStringList m_pauseProcesses;

    QTimer m_playbackTimer;
    QTimer m_danceStatusTimer;
};
