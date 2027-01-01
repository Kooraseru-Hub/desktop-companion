#pragma once

#include <QCheckBox>
#include <QFormLayout>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QProgressBar>
#include <QRadioButton>
#include <QTimer>
#include <QWizard>
#include <QWizardPage>

class InstallerWizard : public QWizard {
    Q_OBJECT

public:
    enum PageId {
        Page_Welcome = 0,
        Page_Home,
        Page_Components,
        Page_Scope,
        Page_InstallPath,
        Page_StoragePaths,
        Page_Integration,
        Page_Summary,
        Page_Progress,
        Page_Complete
    };

    explicit InstallerWizard(bool previewMode, const QString &payloadDir, QWidget *parent = nullptr);
    bool isPreviewMode() const { return m_previewMode; }
    QString payloadDir() const { return m_payloadDir; }
    void accept() override;

private:
    bool m_previewMode = false;
    QString m_payloadDir;
};

class HomePage : public QWizardPage {
    Q_OBJECT

public:
    explicit HomePage(QWidget *parent = nullptr);
    int nextId() const override;

private:
    QRadioButton *m_customRadio = nullptr;
    QRadioButton *m_expressRadio = nullptr;
    QRadioButton *m_repairRadio = nullptr;
};

class ComponentsPage : public QWizardPage {
    Q_OBJECT

public:
    explicit ComponentsPage(QWidget *parent = nullptr);
    void initializePage() override;
    int nextId() const override;

private slots:
    void refreshDependencies();

private:
    QCheckBox *m_coreCheck = nullptr;
    QCheckBox *m_managementCheck = nullptr;
    QCheckBox *m_plasmaCheck = nullptr;
    QCheckBox *m_glassCheck = nullptr;
    QCheckBox *m_spectacleCheck = nullptr;
    QFormLayout *m_depsLayout = nullptr;
    QCheckBox *m_installMissingDepsCheck = nullptr;
};

class ScopePage : public QWizardPage {
    Q_OBJECT

public:
    explicit ScopePage(QWidget *parent = nullptr);
    int nextId() const override;

private:
    QRadioButton *m_userScopeRadio = nullptr;
    QRadioButton *m_systemScopeRadio = nullptr;
    QLabel *m_sudoNote = nullptr;
};

class InstallPathPage : public QWizardPage {
    Q_OBJECT

public:
    explicit InstallPathPage(QWidget *parent = nullptr);
    void initializePage() override;
    bool isComplete() const override;
    int nextId() const override;

private slots:
    void browseInstallPath();

private:
    QString defaultUserInstallPath() const;
    QString defaultSystemInstallPath() const;

    QLineEdit *m_installPathEdit = nullptr;
    bool m_userEdited = false;
};

class StoragePathsPage : public QWizardPage {
    Q_OBJECT

public:
    explicit StoragePathsPage(QWidget *parent = nullptr);
    void initializePage() override;
    bool isComplete() const override;
    int nextId() const override;

private slots:
    void onCacheInsideStorageToggled(bool checked);
    void browseStoragePath();
    void browseCachePath();

private:
    QString defaultStoragePath() const;
    QString defaultCachePath() const;

    QLineEdit *m_storagePathEdit = nullptr;
    QLineEdit *m_cachePathEdit = nullptr;
    QCheckBox *m_cacheInsideStorage = nullptr;
};

class IntegrationPage : public QWizardPage {
    Q_OBJECT

public:
    explicit IntegrationPage(QWidget *parent = nullptr);
    int nextId() const override;

private:
    QCheckBox *m_optDesktopEntry = nullptr;
    QCheckBox *m_optAutostart = nullptr;
};

class SummaryPage : public QWizardPage {
    Q_OBJECT

public:
    explicit SummaryPage(QWidget *parent = nullptr);
    void initializePage() override;
    int nextId() const override;

private:
    QFormLayout *m_settings = nullptr;
};

class ProgressPage : public QWizardPage {
    Q_OBJECT

public:
    explicit ProgressPage(QWidget *parent = nullptr);
    void initializePage() override;
    bool isComplete() const override;
    int nextId() const override;

private slots:
    void advanceStep();

private:
    QLabel *m_statusLabel = nullptr;
    void addActivity(const QString &text, bool failed = false);

    QProgressBar *m_progressBar = nullptr;
    QListWidget *m_logView = nullptr;
    QTimer m_timer;
    int m_step = 0;
    bool m_finished = false;
};

class CompletePage : public QWizardPage {
    Q_OBJECT

public:
    explicit CompletePage(QWidget *parent = nullptr);
    void initializePage() override;

private:
    QLabel *m_summaryLabel = nullptr;
    QFormLayout *m_paths = nullptr;
    QCheckBox *m_launchCheck = nullptr;
};
