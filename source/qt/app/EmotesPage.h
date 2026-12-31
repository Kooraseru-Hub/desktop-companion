#pragma once

#include <QSet>
#include <QStringList>
#include <QWidget>
#include <QVariantMap>

class QComboBox;
class QShowEvent;
class RuntimeBridge;

namespace Ui {
class Emotes;
}

/// Qt Designer-backed Emotes page (`ui/EmotesPage.ui`, compiled with AUTOUIC).
/// Acts as a thin frontend over Rust's authoritative emote library, layout math,
/// separated editor preview state, monotonic performance clock, and multi-session runtime API.
class EmotesPage : public QWidget {
    Q_OBJECT

public:
    explicit EmotesPage(RuntimeBridge *bridge, QWidget *parent = nullptr);
    ~EmotesPage() override;

protected:
    void showEvent(QShowEvent *event) override;

private slots:
    void syncFromBridge();
    void onSearchChanged(const QString &text);
    void onEmoteSelected(int row);
    void onDuplicateEmote();
    void onDeleteEmote();
    void onImportManifest();
    void onImportFolder();
    void onImportMotionFile();
    void onExportEmote();
    void onRelinkAssets();
    void onPlayPauseClicked();
    void onStopClicked();
    void onAddSlot();
    void onRemoveSlot();

private:
    void wireSignals();
    void updateModeVisibility();
    void wireCameraSettings();
    void reviewRootMotion();
    void refreshCameraControls();
    void refreshCameraSample();
    double cameraPlayhead() const;
    void storeCameraSettings(const QVariantMap &settings);
    void rebuildEmoteList();
    void loadEmoteIntoEditor(const QVariantMap &emote);
    void saveEditorToEmote();
    void pushPreviewIfActive();
    void syncLivePerformers();
    QStringList selectedPerformers(QVariantMap &slotAssignments) const;
    void rebuildCharactersList();
    void rebuildSlotsTable(const QVariantList &slotDefs);
    void syncPlaybackBar();
    QComboBox *makeCharacterCombo(const QString &selectedCharId);
    QComboBox *makeMotionCombo(const QString &currentPath);
    QStringList knownMotionPaths(const QVariantMap &emote) const;
    QVariantMap findEmote(const QString &id) const;
    QVariantMap currentSession() const;
    QString motionFilter() const;
    QString formatTime(double seconds) const;

    RuntimeBridge *m_bridge = nullptr;
    Ui::Emotes *m_ui = nullptr;
    QString m_selectedEmoteId;
    QString m_searchText;
    QSet<QString> m_checkedCharacterIds;
    QStringList m_knownMotions;
    bool m_initializedSelection = false;
    double m_unmutedVolume = 0.8;
    bool m_updatingUi = false;
    bool m_previewPending = false;
    quint64 m_previewRevision = 0;
    QString m_lastListKey;
    QString m_lastCharsKey;
    QString m_lastSlotsKey;
    QString m_lastSlotsEmoteId;
    QVariantMap m_loadedEmote;
    QVariantMap m_cameraSettings;
    QVariantMap m_cameraSample;
    QString m_cameraSamplePath;
    double m_cameraSampleTime = -1.0;
    bool m_cameraSamplePending = false;
};
