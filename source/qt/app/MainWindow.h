#pragma once

#include "RuntimeBridge.h"

#include <QCheckBox>
#include <QComboBox>
#include <QDoubleSpinBox>
#include <QGroupBox>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMainWindow>
#include <QPushButton>
#include <QSlider>
#include <QSpinBox>
#include <QStackedWidget>
#include <QSystemTrayIcon>
#include <QTabWidget>
#include <QTableWidget>
#include <QToolButton>
#include <QTreeWidget>
#include <QVBoxLayout>

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    explicit MainWindow(RuntimeBridge *bridge, QWidget *parent = nullptr);

protected:
    void closeEvent(QCloseEvent *event) override;

private slots:
    void navigateTo(int pageIndex);
    void openCharacterDetail(const QString &characterId);
    void openDefaultCharacter();
    void syncFromBridge();
    void syncEmotesFromBridge();
    void syncEnvironmentFromBridge();
    void syncCharacterDetailFromBridge();
    void syncLightingSettingsFromBridge();

private:
    enum Page {
        Page_Home = 0,
        Page_Emotes,
        Page_Environment,
        Page_Characters,
        Page_CharacterDetail,
        Page_LightingSettings,
        Page_Settings
    };

    void setupUi();
    void setupTray();
    QWidget *buildHomePage();
    QWidget *buildEmotesPage();
    QWidget *buildEnvironmentPage();
    QWidget *buildCharactersPage();
    QWidget *buildCharacterDetailPage();
    QWidget *buildLightingSettingsPage();
    QWidget *buildSettingsPage();
    QString formatTime(double seconds) const;
    QVariantMap currentCharacter() const;
    QVariantMap currentLightingSettings() const;
    void applyCharacterOrDefaultPatch(const QVariantMap &patch);
    void applyLightingSettings(const QVariantMap &lightingSettings);
    void rebuildPointLightsUi(const QVariantList &lights);
    void syncRigUi(const QVariantMap &character, const QVariantMap &settings);
    void rebuildRigTree(const QVariantMap &tree, const QString &selectedNode);
    void saveRigSettings(const QVariantMap &rigSettings);
    void clearRigSelection();
    void updateDependentControlStates();

    RuntimeBridge *m_bridge = nullptr;
    QSystemTrayIcon *m_trayIcon = nullptr;
    bool m_quitting = false;

    QPushButton *m_backButton = nullptr;
    QLabel *m_pageTitle = nullptr;
    QStackedWidget *m_stack = nullptr;

    // Home
    QToolButton *m_emotesTile = nullptr;
    QToolButton *m_environmentTile = nullptr;
    QPushButton *m_charactersButton = nullptr;
    QPushButton *m_settingsButton = nullptr;

    // Emotes
    QWidget *m_playbackGroup = nullptr;
    QSlider *m_timelineSlider = nullptr;
    QLabel *m_timeDisplayLabel = nullptr;
    QPushButton *m_playButton = nullptr;
    QPushButton *m_stopButton = nullptr;
    QPushButton *m_muteButton = nullptr;
    QSlider *m_volumeSlider = nullptr;
    double m_unmutedVolume = 0.8;
    QComboBox *m_danceCombo = nullptr;
    QLabel *m_danceAudioLabel = nullptr;
    QCheckBox *m_emoteLockXCheck = nullptr;
    QCheckBox *m_emoteLockYCheck = nullptr;
    QCheckBox *m_emoteLockZCheck = nullptr;
    QVBoxLayout *m_assignmentsLayout = nullptr;
    QString m_lastAssignmentsKey;
    bool m_updatingUi = false;

    // Environment
    QComboBox *m_wanderModeCombo = nullptr;
    QWidget *m_wanderRegionRow = nullptr;
    QLabel *m_wanderRegionLabel = nullptr;
    QCheckBox *m_collisionCheck = nullptr;
    QCheckBox *m_collideWindowsCheck = nullptr;
    QCheckBox *m_collidePanelsCheck = nullptr;
    QCheckBox *m_alwaysOnTopCheck = nullptr;
    bool m_pickingWanderArea = false;

    // Characters
    QWidget *m_addCharacterBox = nullptr;
    QLineEdit *m_newCharNameEdit = nullptr;
    QLabel *m_newCharModelLabel = nullptr;
    QString m_newCharModelPath;
    QVBoxLayout *m_rosterLayout = nullptr;

    // Character Detail (also used for Default Character when m_editingDefaults is true)
    bool m_editingDefaults = false;
    QString m_selectedCharacterId;
    QTreeWidget *m_charNavigation = nullptr;
    QStackedWidget *m_charContentStack = nullptr;
    QTreeWidgetItem *m_rigNavigationItem = nullptr;
    QTreeWidgetItem *m_debugNavigationItem = nullptr;
    QTreeWidgetItem *m_detailsNavigationItem = nullptr;
    QTreeWidgetItem *m_physicsCollisionNavigationItem = nullptr;
    QTreeWidgetItem *m_behaviorNavigationItem = nullptr;
    QTreeWidgetItem *m_generalNavigationItem = nullptr;
    QVBoxLayout *m_behaviorIkLayout = nullptr;
    QWidget *m_debugTab = nullptr;
    QWidget *m_rigPage = nullptr;
    QWidget *m_modelPhysicsControls = nullptr;
    QPushButton *m_characterSyncButton = nullptr;
    QWidget *m_detailsTab = nullptr;
    QPushButton *m_resetDefaultsFactoryBtn = nullptr;
    QSpinBox *m_charSizeSpin = nullptr;
    QComboBox *m_charPresetCombo = nullptr;
    QComboBox *m_charHoverCombo = nullptr;
    QCheckBox *m_charFollowCursorCheck = nullptr;
    QDoubleSpinBox *m_charLookTransitionSpin = nullptr;
    QLabel *m_charWindowFollowStatus = nullptr;
    QPushButton *m_charWindowReleaseBtn = nullptr;
    QCheckBox *m_charWindowOffsetCheck = nullptr;
    QDoubleSpinBox *m_charWindowOffsetYSpin = nullptr;
    QDoubleSpinBox *m_charWindowOffsetZSpin = nullptr;
    QComboBox *m_charLightingCombo = nullptr;
    QPushButton *m_lightingSettingsBtn = nullptr;
    QSpinBox *m_sunIntensitySpin = nullptr;
    QPushButton *m_sunColorBtn = nullptr;
    QDoubleSpinBox *m_sunYawSpin = nullptr;
    QDoubleSpinBox *m_sunPitchSpin = nullptr;
    QDoubleSpinBox *m_ambientStrengthSpin = nullptr;
    QCheckBox *m_backdropEnabledCheck = nullptr;
    QComboBox *m_backdropSourceCombo = nullptr;
    QSlider *m_backdropStrengthSlider = nullptr;
    QLabel *m_backdropStrengthLabel = nullptr;
    QVBoxLayout *m_pointLightsLayout = nullptr;
    QString m_lastPointLightsKey;
    QTabWidget *m_charAnimCategoryCombo = nullptr;
    QListWidget *m_charAnimList = nullptr;
    QLineEdit *m_animationSearch = nullptr;
    QDoubleSpinBox *m_charGravitySpin = nullptr;
    QCheckBox *m_charFootIkCheck = nullptr;
    QCheckBox *m_charWalkAroundCheck = nullptr;
    QSpinBox *m_charTravelSpeedSpin = nullptr;
    QCheckBox *m_charDebugIkCheck = nullptr;
    QCheckBox *m_charDebugGazeCheck = nullptr;
    QLineEdit *m_rigSearchEdit = nullptr;
    QComboBox *m_rigViewCombo = nullptr;
    QTreeWidget *m_rigTree = nullptr;
    QCheckBox *m_rigSkeletonCheck = nullptr;
    QCheckBox *m_rigNamesCheck = nullptr;
    QLabel *m_rigStatusLabel = nullptr;
    QComboBox *m_boneGroupCombo = nullptr;
    QLabel *m_boneGroupInfo = nullptr;
    QTableWidget *m_collisionMatrix = nullptr;
    QListWidget *m_springGroupsList = nullptr;
    QComboBox *m_springPresetCombo = nullptr;
    QCheckBox *m_springEnabledCheck = nullptr;
    QDoubleSpinBox *m_springCollisionScale = nullptr;
    QDoubleSpinBox *m_springInfluenceSpin = nullptr;
    QDoubleSpinBox *m_springDampingSpin = nullptr;
    QDoubleSpinBox *m_springGravitySpin = nullptr;
    QVariantMap m_renderedRigTree;
    QVariantMap m_renderedCollisionGrouping;
    QString m_renderedRigView;
    QStringList m_rigSelectionIds;
    QString m_selectedSpringGroupId;
    QLineEdit *m_charRenameEdit = nullptr;
    QLabel *m_charModelPathLabel = nullptr;
    QLabel *m_characterSyncStatus = nullptr;
    QPushButton *m_charChangeModelBtn = nullptr;

    // Settings
    void refreshActiveApps();
    QComboBox *m_languageCombo = nullptr;
    QComboBox *m_dragHitCombo = nullptr;
    QComboBox *m_renderModeCombo = nullptr;
    QComboBox *m_renderScaleCombo = nullptr;
    QComboBox *m_activeAppsCombo = nullptr;
    QLineEdit *m_pauseProcEdit = nullptr;
    QVBoxLayout *m_pauseListLayout = nullptr;
    QVBoxLayout *m_pluginsListLayout = nullptr;
    QLabel *m_runtimeStatusLabel = nullptr;
};
