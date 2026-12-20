#pragma once

#include <QCheckBox>
#include <QComboBox>
#include <QLabel>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QProgressBar>
#include <QRadioButton>
#include <QTimer>
#include <QWizard>
#include <QWizardPage>

class InstallerWizard : public QWizard {
    Q_OBJECT

public:
    enum PageId {
        Page_Home = 0,
        Page_Scope,
        Page_InstallPath,
        Page_StoragePaths,
        Page_Graphics,
        Page_Integration,
        Page_Summary,
        Page_MeowAgreement,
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
    QComboBox *m_languageCombo = nullptr;
    QRadioButton *m_customRadio = nullptr;
    QRadioButton *m_expressRadio = nullptr;
    QRadioButton *m_repairRadio = nullptr;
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

class GraphicsPage : public QWizardPage {
    Q_OBJECT

public:
    explicit GraphicsPage(QWidget *parent = nullptr);
    int nextId() const override;

private:
    QCheckBox *m_hwAccelCheck = nullptr;
    QCheckBox *m_vulkanCheck = nullptr;
    QCheckBox *m_precompileCheck = nullptr;
};

class IntegrationPage : public QWizardPage {
    Q_OBJECT

public:
    explicit IntegrationPage(QWidget *parent = nullptr);
    int nextId() const override;

private:
    QCheckBox *m_optSamples = nullptr;
    QCheckBox *m_optTray = nullptr;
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
    QPlainTextEdit *m_summaryView = nullptr;
};

class MeowAgreementPage : public QWizardPage {
    Q_OBJECT

public:
    explicit MeowAgreementPage(QWidget *parent = nullptr);
    bool isComplete() const override;
    int nextId() const override;

private:
    QRadioButton *m_meowRadio = nullptr;
    QRadioButton *m_hissRadio = nullptr;
    QLabel *m_statusLabel = nullptr;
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
    QProgressBar *m_progressBar = nullptr;
    QPlainTextEdit *m_logView = nullptr;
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
    QCheckBox *m_launchCheck = nullptr;
};
