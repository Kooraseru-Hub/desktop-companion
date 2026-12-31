#pragma once

#include "RuntimeBridge.h"
#include "EmotesPage.h"
#include "RigRulesPage.h"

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
#include <QTabWidget>
#include <QTableWidget>
#include <QToolButton>
#include <QTreeWidget>
#include <QVBoxLayout>

class AppearanceManager;
class AppearancePage;
class WindowChrome;
class BackdropWidget;
class HelpPage;

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    explicit MainWindow(RuntimeBridge *bridge, AppearanceManager *appearance = nullptr, QWidget *parent = nullptr);

protected:
    void closeEvent(QCloseEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void showEvent(QShowEvent *event) override;
    void changeEvent(QEvent *event) override;

private slots:
    void navigateTo(int pageIndex);
    void applyPageMinimumSize(int pageIndex);
    QSize preferredPageSize(int pageIndex) const;
    void openCharacterDetail(const QString &characterId);
    void openDefaultCharacter();
    void syncFromBridge();
    void syncEmotesFromBridge();
    void syncEnvironmentFromBridge();
    void syncCharacterDetailFromBridge();
    void syncLightingSettingsFromBridge();

private:
    friend class PlasmaManagement;
    enum Page {
        Page_Home = 0,
        Page_Emotes,
        Page_Environment,
        Page_Characters,
        Page_CharacterDetail,
        Page_LightingSettings,
        Page_Settings,
        Page_Appearance,
        Page_About,
        Page_Contributors,
        Page_Acknowledgments,
        Page_SystemInformation,
        Page_Help
    };

    void setupUi();
    void showFeedback(const QString &message);
    void syncRoster();
    void syncRosterDetails();
    QVariantMap selectedRosterCharacter() const;
    void confirmDeleteCharacter(const QString &id, const QString &name);
    QWidget *buildHomePage();
    QWidget *buildEmotesPage();
    QWidget *buildEnvironmentPage();
    QWidget *buildCharactersPage();
    QWidget *buildCharacterDetailPage();
    QWidget *buildLightingSettingsPage();
    QWidget *buildSettingsPage();
    QWidget *buildAboutPage();
    QWidget *buildContributorsPage();
    QWidget *buildAcknowledgmentsPage();
    QWidget *buildSystemInformationPage();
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
    AppearanceManager *m_appearance = nullptr;
    AppearancePage *m_appearancePage = nullptr;
    BackdropWidget *m_backdrop = nullptr;
    WindowChrome *m_chrome = nullptr;
    HelpPage *m_helpPage = nullptr;
    bool m_translucentActive = false;
    bool m_csdActive = false;
    bool m_quitting = false;

    QWidget *m_footer = nullptr;
    QPushButton *m_backButton = nullptr;
    QStackedWidget *m_stack = nullptr;
    QVector<QPair<QLabel *, QPair<QString, int>>> m_homeIconLabels;
    QPushButton *m_homeAboutButton = nullptr;
    QPushButton *m_homeHelpButton = nullptr;

    QLabel *m_feedback = nullptr;
    QTimer m_feedbackTimer;

    // Emotes (Qt Designer `ui/EmotesPage.ui` via AUTOUIC)
    EmotesPage *m_emotesPage = nullptr;
    bool m_updatingUi = false;

    // Environment
    QComboBox *m_wanderModeCombo = nullptr;
    QWidget *m_wanderRegionRow = nullptr;
    QWidget *m_wanderRegionCaption = nullptr;
    QPushButton *m_selectAreaButton = nullptr;
    QLabel *m_wanderRegionLabel = nullptr;
    QCheckBox *m_alwaysOnTopCheck = nullptr;
    QComboBox *m_cameraProjectionCombo = nullptr;
    QCheckBox *m_pickingDebugCheck = nullptr;
    bool m_pickingWanderArea = false;

    // Characters
    QLineEdit *m_characterSearch = nullptr;
    QComboBox *m_rosterFilter = nullptr;
    QListWidget *m_rosterList = nullptr;
    QPushButton *m_rosterAdd = nullptr;
    QPushButton *m_rosterDefaults = nullptr;
    QPushButton *m_rosterConfigure = nullptr;
    QPushButton *m_rosterReset = nullptr;
    QPushButton *m_rosterDelete = nullptr;
    QVariantList m_rosterSnapshot;
    bool m_rosterRuntimeAvailable = false;
    void addCharacter();

    // Character Detail (also used for Default Character when m_editingDefaults is true)
    bool m_editingDefaults = false;
    QString m_selectedCharacterId;
    QTreeWidget *m_charNavigation = nullptr;
    QStackedWidget *m_charContentStack = nullptr;
    QTreeWidgetItem *m_rigNavigationItem = nullptr;
    QTreeWidgetItem *m_rigBonesNavigationItem = nullptr;
    QTreeWidgetItem *m_rigRulesNavigationItem = nullptr;
    QTreeWidgetItem *m_debugNavigationItem = nullptr;
    QTreeWidgetItem *m_detailsNavigationItem = nullptr;
    QTreeWidgetItem *m_physicsCollisionNavigationItem = nullptr;
    QTreeWidgetItem *m_behaviorNavigationItem = nullptr;
    QTreeWidgetItem *m_generalNavigationItem = nullptr;
    QVBoxLayout *m_behaviorIkLayout = nullptr;
    QWidget *m_debugTab = nullptr;
    QWidget *m_rigPage = nullptr;
    RigRulesPage *m_rigRulesPage = nullptr;
    QWidget *m_modelPhysicsControls = nullptr;
    QPushButton *m_characterSyncButton = nullptr;
    QWidget *m_detailsTab = nullptr;
    QPushButton *m_resetDefaultsFactoryBtn = nullptr;
    QCheckBox *m_inheritScaleCheck = nullptr;
    QComboBox *m_scaleModeCombo = nullptr;
    QLabel *m_scaleModeDescription = nullptr;
    QSlider *m_scaleSlider = nullptr;
    QSpinBox *m_charSizeSpin = nullptr;
    QComboBox *m_charPresetCombo = nullptr;
    QComboBox *m_charHoverCombo = nullptr;
    QCheckBox *m_charFollowCursorCheck = nullptr;
    QDoubleSpinBox *m_charLookTransitionSpin = nullptr;
    QGroupBox *m_canvasPositionGroup = nullptr;
    QDoubleSpinBox *m_canvasX = nullptr;
    QDoubleSpinBox *m_canvasY = nullptr;
    QDoubleSpinBox *m_canvasZ = nullptr;
    QVariantMap m_canvasSnapshot;
    QString m_canvasCharacter;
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
    QSpinBox *m_animationWeight = nullptr;
    QString animationPlaylistKey() const;
    void syncAnimationWeight();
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
    QPushButton *m_detailResetButton = nullptr;

    // Settings
    void refreshActiveApps();
    void refreshAppearanceIcons();
    void syncGraphicsSelectors();
    void applyWindowEffects();
    void updateWindowEffectsGeometry();
    QTreeWidget *m_settingsNavigation = nullptr;
    QStackedWidget *m_settingsContent = nullptr;
    QTreeWidgetItem *m_applicationThemeItem = nullptr;
    QWidget *m_accessibilityPage = nullptr;
    QPushButton *m_resetAccessibility = nullptr;
    QComboBox *m_languageCombo = nullptr;
    QComboBox *m_dragHitCombo = nullptr;
    QComboBox *m_renderModeCombo = nullptr;
    QComboBox *m_renderScaleCombo = nullptr;
    QComboBox *m_guiGpuCombo = nullptr;
    QLabel *m_guiGpuDeviceLabel = nullptr;
    QLabel *m_guiGpuBackendLabel = nullptr;
    QLabel *m_guiGpuDriverLabel = nullptr;
    QLabel *m_guiGpuStatusLabel = nullptr;
    QComboBox *m_modelGpuCombo = nullptr;
    QLabel *m_modelGpuDeviceLabel = nullptr;
    QLabel *m_modelGpuBackendLabel = nullptr;
    QLabel *m_modelGpuDriverLabel = nullptr;
    QLabel *m_modelGpuStatusLabel = nullptr;
    QComboBox *m_windowSizingCombo = nullptr;
    bool m_autoResizeWindow = true;
    QComboBox *m_activeAppsCombo = nullptr;
    QLineEdit *m_pauseProcEdit = nullptr;
    QListWidget *m_pauseRuleList = nullptr;
    QTreeWidget *m_pluginsList = nullptr;
    QLabel *m_runtimeStatusLabel = nullptr;
};
