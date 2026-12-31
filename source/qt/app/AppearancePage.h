#pragma once

#include <QWidget>
#include <QTimer>

class AppearanceManager;
class QLabel;
class QLineEdit;
class QPushButton;
class QProcess;
struct AppearanceSelection;
class QSortFilterProxyModel;
class QStandardItemModel;
class QStackedWidget;
class QScrollArea;
class QTreeView;
class QTabBar;

class AppearancePage : public QWidget
{
    Q_OBJECT

public:
    explicit AppearancePage(AppearanceManager *appearance, QWidget *parent = nullptr);

    void reload();
    bool confirmLeaveIfDirty();
    QStringList customizationGroups() const;
    bool showSection(const QString &section, const QString &group = {});
    bool persistPendingOptions();
    bool setColorOption(const QString &id, const QVariant &value);
    QPushButton *themeResetButton() const { return m_themeReset; }
    bool isCustomizing() const;

signals:
    void customizationChanged();

private:
    void populateAppTree();
    void populateIconTree();
    void selectEntryById(QTreeView *view, QSortFilterProxyModel *proxy, const QString &id);
    QStringList captureExpandedLabels(QTreeView *view, QSortFilterProxyModel *proxy) const;
    void restoreExpandedLabels(QTreeView *view, QSortFilterProxyModel *proxy, const QStringList &labels);
    void previewCurrentSelection();
    void setupCompositorMaterial(const QString &program, const AppearanceSelection &selection);
    QProcess *m_compositorSetup = nullptr;
    void updateButtonsAndMeta();
    void rebuildThemeOptions();
    bool setPendingParam(const QString &themeId, const QString &paramId, const QVariant &value);
    bool setPendingParams(const QString &themeId, const QVariantMap &changes);


    AppearanceManager *m_appearance = nullptr;
    bool m_populating = false;
    QString m_lastOptionsThemeId;
    QString m_pendingOptionThemeId;
    QVariantMap m_pendingOptionValues;
    QPushButton *m_themeReset = nullptr;
    void resetOptions(const QString &scope = {});
    void updateOptionAvailability();
    QTimer m_optionSaveTimer;

    QWidget *m_appPage = nullptr;
    QWidget *m_iconPage = nullptr;
    QWidget *m_labPage = nullptr;
    QScrollArea *m_optionsScroll = nullptr;
    QStringList m_availableGroups;
    QTabBar *m_themeTabs = nullptr;
    QStackedWidget *m_sections = nullptr;
    QWidget *m_optionsPage = nullptr;
    QStackedWidget *m_optionPages = nullptr;
    QLineEdit *m_appSearch = nullptr;
    QTreeView *m_appTree = nullptr;
    QStandardItemModel *m_appModel = nullptr;
    QSortFilterProxyModel *m_appProxy = nullptr;
    QWidget *m_optionsGroup = nullptr;

    QLineEdit *m_iconSearch = nullptr;
    QTreeView *m_iconTree = nullptr;
    QStandardItemModel *m_iconModel = nullptr;
    QSortFilterProxyModel *m_iconProxy = nullptr;

    QLabel *m_statusLabel = nullptr;
    QPushButton *m_applyBtn = nullptr;
    QPushButton *m_revertBtn = nullptr;
    QPushButton *m_resetBtn = nullptr;
};
