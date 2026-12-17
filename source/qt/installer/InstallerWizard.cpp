#include "InstallerWizard.h"

#include <QApplication>
#include <QCoreApplication>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QFormLayout>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QLinearGradient>
#include <QLocale>
#include <QPainter>
#include <QPixmap>
#include <QProcess>
#include <QPushButton>
#include <QStandardPaths>
#include <QVBoxLayout>

namespace {

QPixmap makeWatermarkPixmap(const QPalette &pal, const QPixmap &icon)
{
    QPixmap pm(164, 380);
    pm.fill(Qt::transparent);

    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);

    const QColor base = pal.window().color();
    const QColor accent = pal.highlight().color();
    QLinearGradient grad(0, 0, pm.width(), pm.height());
    grad.setColorAt(0.0, accent.darker(135));
    grad.setColorAt(0.6, base.darker(120));
    grad.setColorAt(1.0, base.darker(145));
    p.fillRect(pm.rect(), grad);

    if (!icon.isNull()) {
        const QPixmap scaled = icon.scaled(72, 72, Qt::KeepAspectRatio, Qt::SmoothTransformation);
        p.drawPixmap((pm.width() - scaled.width()) / 2, 36, scaled);
    }

    p.setPen(QColor(255, 255, 255, 190));
    QFont titleFont = p.font();
    titleFont.setPointSize(10);
    titleFont.setBold(true);
    p.setFont(titleFont);
    p.drawText(QRect(12, 122, pm.width() - 24, 40), Qt::AlignHCenter | Qt::TextWordWrap,
               QStringLiteral("Desktop Companion"));

    p.setPen(QColor(255, 255, 255, 110));
    QFont subFont = p.font();
    subFont.setPointSize(8);
    subFont.setBold(false);
    p.setFont(subFont);
    p.drawText(QRect(12, pm.height() - 36, pm.width() - 24, 24), Qt::AlignHCenter,
               QStringLiteral("Banner Art Placeholder"));

    return pm;
}

QPixmap makeBannerPixmap(const QPalette &pal)
{
    QPixmap pm(700, 64);
    const QColor base = pal.window().color();
    const QColor accent = pal.highlight().color();

    QPainter p(&pm);
    QLinearGradient grad(0, 0, pm.width(), 0);
    grad.setColorAt(0.0, base);
    grad.setColorAt(1.0, QColor::fromRgbF(
        base.redF() * 0.85 + accent.redF() * 0.15,
        base.greenF() * 0.85 + accent.greenF() * 0.15,
        base.blueF() * 0.85 + accent.blueF() * 0.15));
    p.fillRect(pm.rect(), grad);
    return pm;
}

} // namespace

InstallerWizard::InstallerWizard(QWidget *parent)
    : QWizard(parent)
{
    setWindowTitle(QStringLiteral("Desktop Companion Setup (Preview)"));
    setWizardStyle(QWizard::ModernStyle);
    setOption(QWizard::NoBackButtonOnStartPage, true);
    setOption(QWizard::NoBackButtonOnLastPage, true);
    setOption(QWizard::HaveHelpButton, false);

    const QPixmap logo(QStringLiteral(":/icons/icon.png"));
    if (!logo.isNull())
        setPixmap(QWizard::LogoPixmap, logo.scaled(48, 48, Qt::KeepAspectRatio, Qt::SmoothTransformation));

    const QPalette pal = QApplication::palette();
    setPixmap(QWizard::WatermarkPixmap, makeWatermarkPixmap(pal, logo));
    setPixmap(QWizard::BannerPixmap, makeBannerPixmap(pal));

    resize(660, 480);

    setPage(Page_Home, new HomePage(this));
    setPage(Page_Scope, new ScopePage(this));
    setPage(Page_InstallPath, new InstallPathPage(this));
    setPage(Page_StoragePaths, new StoragePathsPage(this));
    setPage(Page_Graphics, new GraphicsPage(this));
    setPage(Page_Integration, new IntegrationPage(this));
    setPage(Page_Summary, new SummaryPage(this));
    setPage(Page_MeowAgreement, new MeowAgreementPage(this));
    setPage(Page_Progress, new ProgressPage(this));
    setPage(Page_Complete, new CompletePage(this));

    setStartId(Page_Home);
}

void InstallerWizard::accept()
{
    if (field(QStringLiteral("launchApp")).toBool()) {
        const QString siblingApp = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("dc-app-preview"));
        const QString buildApp = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("../app/dc-app-preview"));
        const QString target = QFileInfo::exists(siblingApp) ? siblingApp : buildApp;
        if (QFileInfo::exists(target))
            QProcess::startDetached(target, {});
    }
    QWizard::accept();
}

// ---------------------------------------------------------------------------
// Page 1: Home (Language + Setup Mode, no subTitle so WatermarkPixmap shows)
// ---------------------------------------------------------------------------

HomePage::HomePage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Desktop Companion Setup"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    auto *introLabel = new QLabel(
        QStringLiteral("Select your language and setup mode. This preview is sandboxed and will not modify any files."),
        this);
    introLabel->setWordWrap(true);
    layout->addWidget(introLabel);

    const QLocale sysLocale = QLocale::system();
    const QString langName = QLocale::languageToString(sysLocale.language());
    const QString detectedLabel = QStringLiteral("System default (%1, %2)").arg(langName, sysLocale.name());

    auto *langGroup = new QGroupBox(QStringLiteral("Interface Language"), this);
    auto *langLayout = new QFormLayout(langGroup);
    m_languageCombo = new QComboBox(langGroup);
    m_languageCombo->addItem(detectedLabel);
    if (sysLocale.language() != QLocale::English)
        m_languageCombo->addItem(QStringLiteral("English"));

    auto *detectedNote = new QLabel(
        QStringLiteral("Detected OS locale: %1 (%2)").arg(sysLocale.nativeLanguageName(), sysLocale.name()),
        langGroup);

    langLayout->addRow(QStringLiteral("Language:"), m_languageCombo);
    langLayout->addRow(QString(), detectedNote);
    registerField(QStringLiteral("language"), m_languageCombo, "currentText");
    layout->addWidget(langGroup);

    auto *modeGroup = new QGroupBox(QStringLiteral("Setup Mode"), this);
    auto *modeLayout = new QVBoxLayout(modeGroup);
    m_customRadio = new QRadioButton(QStringLiteral("Custom Install: configure scope, paths, GPU, and integration"), modeGroup);
    m_expressRadio = new QRadioButton(QStringLiteral("Express Install: use recommended defaults"), modeGroup);
    m_repairRadio = new QRadioButton(QStringLiteral("Update or Repair: keep paths and update desktop integration"), modeGroup);
    m_customRadio->setChecked(true);

    modeLayout->addWidget(m_customRadio);
    modeLayout->addWidget(m_expressRadio);
    modeLayout->addWidget(m_repairRadio);

    registerField(QStringLiteral("modeCustom"), m_customRadio);
    registerField(QStringLiteral("modeExpress"), m_expressRadio);
    registerField(QStringLiteral("modeRepair"), m_repairRadio);
    layout->addWidget(modeGroup);

    layout->addStretch(1);
}

int HomePage::nextId() const
{
    if (m_expressRadio->isChecked())
        return InstallerWizard::Page_Summary;
    if (m_repairRadio->isChecked())
        return InstallerWizard::Page_Integration;
    return InstallerWizard::Page_Scope;
}

// ---------------------------------------------------------------------------
// Page 2: Install Scope
// ---------------------------------------------------------------------------

ScopePage::ScopePage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Installation Scope"));
    setSubTitle(QStringLiteral("Choose whether to install for your user account or system-wide."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    m_userScopeRadio = new QRadioButton(QStringLiteral("Current user only (Recommended, no root or sudo required)"), this);
    m_systemScopeRadio = new QRadioButton(QStringLiteral("System-wide (/opt/desktop-companion, requires sudo)"), this);
    m_userScopeRadio->setChecked(true);

    m_sudoNote = new QLabel(
        QStringLiteral("System-wide installation will request elevated privileges (pkexec or sudo) during a real install."),
        this);
    m_sudoNote->setWordWrap(true);
    m_sudoNote->setVisible(false);

    connect(m_systemScopeRadio, &QRadioButton::toggled, m_sudoNote, &QLabel::setVisible);

    layout->addWidget(m_userScopeRadio);
    layout->addWidget(m_systemScopeRadio);
    layout->addWidget(m_sudoNote);
    layout->addStretch(1);

    registerField(QStringLiteral("scopeSystem"), m_systemScopeRadio);
}

int ScopePage::nextId() const
{
    return InstallerWizard::Page_InstallPath;
}

// ---------------------------------------------------------------------------
// Page 3: Install Location
// ---------------------------------------------------------------------------

InstallPathPage::InstallPathPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Install Location"));
    setSubTitle(QStringLiteral("Choose where the Desktop Companion binaries and factory resources will be installed."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    auto *row = new QHBoxLayout();
    m_installPathEdit = new QLineEdit(defaultUserInstallPath(), this);
    auto *browseBtn = new QPushButton(QStringLiteral("Browse…"), this);
    connect(browseBtn, &QPushButton::clicked, this, &InstallPathPage::browseInstallPath);
    connect(m_installPathEdit, &QLineEdit::textEdited, this, [this] { m_userEdited = true; });
    connect(m_installPathEdit, &QLineEdit::textChanged, this, &QWizardPage::completeChanged);

    row->addWidget(m_installPathEdit, 1);
    row->addWidget(browseBtn);
    layout->addLayout(row);

    auto *spaceLabel = new QLabel(QStringLiteral("Estimated binary and resource size: ~84 MB"), this);
    layout->addWidget(spaceLabel);
    layout->addStretch(1);

    registerField(QStringLiteral("installPath"), m_installPathEdit);
}

void InstallPathPage::initializePage()
{
    if (!m_userEdited) {
        const bool systemScope = field(QStringLiteral("scopeSystem")).toBool();
        m_installPathEdit->setText(systemScope ? defaultSystemInstallPath() : defaultUserInstallPath());
    }
}

bool InstallPathPage::isComplete() const
{
    return !m_installPathEdit->text().trimmed().isEmpty();
}

int InstallPathPage::nextId() const
{
    return InstallerWizard::Page_StoragePaths;
}

QString InstallPathPage::defaultUserInstallPath() const
{
    return QDir::cleanPath(
        QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
        + QStringLiteral("/desktop-companion/installation"));
}

QString InstallPathPage::defaultSystemInstallPath() const
{
    return QStringLiteral("/opt/desktop-companion");
}

void InstallPathPage::browseInstallPath()
{
    const QString picked = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Install Path"), m_installPathEdit->text());
    if (!picked.isEmpty()) {
        m_userEdited = true;
        m_installPathEdit->setText(picked);
    }
}

// ---------------------------------------------------------------------------
// Page 4: Storage & Motion Cache Paths
// ---------------------------------------------------------------------------

StoragePathsPage::StoragePathsPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Storage & Motion Cache"));
    setSubTitle(QStringLiteral("Configure where Desktop Companion stores user preferences, VRM models, and compiled motion cache."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    auto *form = new QFormLayout();

    auto makeRow = [this](QLineEdit *&edit, const QString &initial, auto slot) {
        auto *w = new QWidget(this);
        auto *h = new QHBoxLayout(w);
        h->setContentsMargins(0, 0, 0, 0);
        edit = new QLineEdit(initial, w);
        auto *btn = new QPushButton(QStringLiteral("Browse…"), w);
        connect(btn, &QPushButton::clicked, this, slot);
        connect(edit, &QLineEdit::textChanged, this, &QWizardPage::completeChanged);
        h->addWidget(edit, 1);
        h->addWidget(btn);
        return w;
    };

    form->addRow(QStringLiteral("Storage path:"),
                 makeRow(m_storagePathEdit, defaultStoragePath(), &StoragePathsPage::browseStoragePath));
    form->addRow(QStringLiteral("Motion cache path:"),
                 makeRow(m_cachePathEdit, defaultCachePath(), &StoragePathsPage::browseCachePath));

    m_cacheInsideStorage = new QCheckBox(QStringLiteral("Store motion cache inside Storage path"), this);
    m_cacheInsideStorage->setChecked(true);
    form->addRow(QString(), m_cacheInsideStorage);

    layout->addLayout(form);
    layout->addStretch(1);

    connect(m_cacheInsideStorage, &QCheckBox::toggled, this, &StoragePathsPage::onCacheInsideStorageToggled);
    connect(m_storagePathEdit, &QLineEdit::textChanged, this, [this](const QString &text) {
        if (m_cacheInsideStorage->isChecked())
            m_cachePathEdit->setText(QDir::cleanPath(text + QStringLiteral("/motion-cache")));
    });

    onCacheInsideStorageToggled(true);

    registerField(QStringLiteral("storagePath"), m_storagePathEdit);
    registerField(QStringLiteral("cachePath"), m_cachePathEdit);
}

bool StoragePathsPage::isComplete() const
{
    return !m_storagePathEdit->text().trimmed().isEmpty()
        && !m_cachePathEdit->text().trimmed().isEmpty();
}

int StoragePathsPage::nextId() const
{
    return InstallerWizard::Page_Graphics;
}

QString StoragePathsPage::defaultStoragePath() const
{
    return QDir::cleanPath(
        QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
        + QStringLiteral("/desktop-companion"));
}

QString StoragePathsPage::defaultCachePath() const
{
    return QDir::cleanPath(defaultStoragePath() + QStringLiteral("/motion-cache"));
}

void StoragePathsPage::onCacheInsideStorageToggled(bool checked)
{
    m_cachePathEdit->setReadOnly(checked);
    if (checked)
        m_cachePathEdit->setText(QDir::cleanPath(m_storagePathEdit->text() + QStringLiteral("/motion-cache")));
    else
        m_cachePathEdit->setText(QDir::cleanPath(
            QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation)
            + QStringLiteral("/desktop-companion")));
}

void StoragePathsPage::browseStoragePath()
{
    const QString picked = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Storage Path"), m_storagePathEdit->text());
    if (!picked.isEmpty())
        m_storagePathEdit->setText(picked);
}

void StoragePathsPage::browseCachePath()
{
    const QString picked = QFileDialog::getExistingDirectory(this, QStringLiteral("Select Motion Cache Path"), m_cachePathEdit->text());
    if (!picked.isEmpty()) {
        m_cacheInsideStorage->setChecked(false);
        m_cachePathEdit->setText(picked);
    }
}

// ---------------------------------------------------------------------------
// Page 5: Graphics & Performance
// ---------------------------------------------------------------------------

GraphicsPage::GraphicsPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Graphics & Performance"));
    setSubTitle(QStringLiteral("Configure GPU rendering and animation caching defaults."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(10);

    m_hwAccelCheck = new QCheckBox(QStringLiteral("Enable hardware acceleration (GPU)"), this);
    m_hwAccelCheck->setChecked(true);

    m_vulkanCheck = new QCheckBox(QStringLiteral("Prefer Vulkan renderer (recommended on Wayland / KDE Plasma)"), this);
    m_vulkanCheck->setChecked(true);

    m_precompileCheck = new QCheckBox(QStringLiteral("Pre-compile bundled animations into motion cache"), this);
    m_precompileCheck->setChecked(true);

    connect(m_hwAccelCheck, &QCheckBox::toggled, m_vulkanCheck, &QCheckBox::setEnabled);

    layout->addWidget(m_hwAccelCheck);
    layout->addWidget(m_vulkanCheck);
    layout->addWidget(m_precompileCheck);
    layout->addStretch(1);

    registerField(QStringLiteral("hwAccel"), m_hwAccelCheck);
    registerField(QStringLiteral("preferVulkan"), m_vulkanCheck);
    registerField(QStringLiteral("precompileCache"), m_precompileCheck);
}

int GraphicsPage::nextId() const
{
    return InstallerWizard::Page_Integration;
}

// ---------------------------------------------------------------------------
// Page 6: Desktop Integration
// ---------------------------------------------------------------------------

IntegrationPage::IntegrationPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Components & Desktop Integration"));
    setSubTitle(QStringLiteral("Select optional assets and desktop environment integration."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(10);

    auto *coreCheck = new QCheckBox(QStringLiteral("Core VRM Runtime & Management App (Required)"), this);
    coreCheck->setChecked(true);
    coreCheck->setEnabled(false);

    m_optSamples = new QCheckBox(QStringLiteral("Bundled Starter Character & Sample Emotes"), this);
    m_optSamples->setChecked(true);

    m_optTray = new QCheckBox(QStringLiteral("System Tray / KDE Plasma Applet Integration"), this);
    m_optTray->setChecked(true);

    m_optDesktopEntry = new QCheckBox(QStringLiteral("Create Application Launcher Entry"), this);
    m_optDesktopEntry->setChecked(true);

    m_optAutostart = new QCheckBox(QStringLiteral("Start Desktop Companion automatically on login"), this);
    m_optAutostart->setChecked(false);

    layout->addWidget(coreCheck);
    layout->addWidget(m_optSamples);
    layout->addWidget(m_optTray);
    layout->addWidget(m_optDesktopEntry);
    layout->addWidget(m_optAutostart);
    layout->addStretch(1);

    registerField(QStringLiteral("optSamples"), m_optSamples);
    registerField(QStringLiteral("optTray"), m_optTray);
    registerField(QStringLiteral("optDesktopEntry"), m_optDesktopEntry);
    registerField(QStringLiteral("optAutostart"), m_optAutostart);
}

int IntegrationPage::nextId() const
{
    return InstallerWizard::Page_Summary;
}

// ---------------------------------------------------------------------------
// Page 7: Summary
// ---------------------------------------------------------------------------

SummaryPage::SummaryPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Installation Summary"));
    setSubTitle(QStringLiteral("Review your configuration before continuing."));

    auto *layout = new QVBoxLayout(this);
    m_summaryView = new QPlainTextEdit(this);
    m_summaryView->setReadOnly(true);
    layout->addWidget(m_summaryView);
}

void SummaryPage::initializePage()
{
    const bool express = field(QStringLiteral("modeExpress")).toBool();
    const bool repair = field(QStringLiteral("modeRepair")).toBool();
    const QString modeText = express ? QStringLiteral("Express Install")
        : (repair ? QStringLiteral("Update / Repair") : QStringLiteral("Custom Install"));

    const bool systemScope = field(QStringLiteral("scopeSystem")).toBool();

    QStringList lines;
    lines << QStringLiteral("Mode: %1 (Sandboxed Preview)").arg(modeText);
    lines << QStringLiteral("Language: %1").arg(field(QStringLiteral("language")).toString());
    lines << QStringLiteral("Scope: %1").arg(systemScope ? QStringLiteral("System-wide (requires sudo)") : QStringLiteral("Current user"));
    lines << QString();
    lines << QStringLiteral("Install Path: %1").arg(field(QStringLiteral("installPath")).toString());
    lines << QStringLiteral("Storage Path: %1").arg(field(QStringLiteral("storagePath")).toString());
    lines << QStringLiteral("Cache Path:   %1").arg(field(QStringLiteral("cachePath")).toString());
    lines << QString();
    lines << QStringLiteral("Graphics: GPU=%1, Vulkan=%2, Pre-compile=%3")
                 .arg(field(QStringLiteral("hwAccel")).toBool() ? QStringLiteral("On") : QStringLiteral("Off"),
                      field(QStringLiteral("preferVulkan")).toBool() ? QStringLiteral("On") : QStringLiteral("Off"),
                      field(QStringLiteral("precompileCache")).toBool() ? QStringLiteral("Yes") : QStringLiteral("No"));
    lines << QStringLiteral("Integration: Samples=%1, Tray=%2, Launcher=%3, Autostart=%4")
                 .arg(field(QStringLiteral("optSamples")).toBool() ? QStringLiteral("Yes") : QStringLiteral("No"),
                      field(QStringLiteral("optTray")).toBool() ? QStringLiteral("Yes") : QStringLiteral("No"),
                      field(QStringLiteral("optDesktopEntry")).toBool() ? QStringLiteral("Yes") : QStringLiteral("No"),
                      field(QStringLiteral("optAutostart")).toBool() ? QStringLiteral("Yes") : QStringLiteral("No"));

    m_summaryView->setPlainText(lines.join(QLatin1Char('\n')));
}

int SummaryPage::nextId() const
{
    return InstallerWizard::Page_MeowAgreement;
}

// ---------------------------------------------------------------------------
// Page 8: End User Meow Agreement
// ---------------------------------------------------------------------------

MeowAgreementPage::MeowAgreementPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("End User Meow Agreement"));
    setSubTitle(QStringLiteral("Please accept the End User Meow Agreement to begin installation."));
    setCommitPage(true);
    setButtonText(QWizard::CommitButton, QStringLiteral("Install"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    auto *prompt = new QLabel(QStringLiteral("meow meow meow meow meow?"), this);
    QFont f = prompt->font();
    f.setPointSize(f.pointSize() + 2);
    f.setBold(true);
    prompt->setFont(f);

    m_meowRadio = new QRadioButton(QStringLiteral("meow"), this);
    m_hissRadio = new QRadioButton(QStringLiteral("hiss"), this);

    m_statusLabel = new QLabel(QStringLiteral("Select \"meow\" to accept and continue."), this);

    connect(m_meowRadio, &QRadioButton::toggled, this, [this](bool checked) {
        m_statusLabel->setText(checked
            ? QStringLiteral("Agreement accepted. Click Install to continue.")
            : QStringLiteral("You must meow to continue."));
        emit completeChanged();
    });
    connect(m_hissRadio, &QRadioButton::toggled, this, [this](bool checked) {
        if (checked)
            m_statusLabel->setText(QStringLiteral("Hiss rejected! Select \"meow\" to continue."));
        emit completeChanged();
    });

    layout->addWidget(prompt);
    layout->addWidget(m_meowRadio);
    layout->addWidget(m_hissRadio);
    layout->addWidget(m_statusLabel);
    layout->addStretch(1);
}

bool MeowAgreementPage::isComplete() const
{
    return m_meowRadio->isChecked();
}

int MeowAgreementPage::nextId() const
{
    return InstallerWizard::Page_Progress;
}

// ---------------------------------------------------------------------------
// Page 9: Progress & Details
// ---------------------------------------------------------------------------

ProgressPage::ProgressPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Installing Desktop Companion"));
    setSubTitle(QStringLiteral("Running simulated installation steps…"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(10);

    m_statusLabel = new QLabel(QStringLiteral("Preparing…"), this);
    m_progressBar = new QProgressBar(this);
    m_progressBar->setRange(0, 100);
    m_logView = new QPlainTextEdit(this);
    m_logView->setReadOnly(true);

    layout->addWidget(m_statusLabel);
    layout->addWidget(m_progressBar);
    layout->addWidget(m_logView, 1);

    connect(&m_timer, &QTimer::timeout, this, &ProgressPage::advanceStep);
}

void ProgressPage::initializePage()
{
    m_step = 0;
    m_finished = false;
    m_progressBar->setValue(0);
    m_logView->clear();
    m_logView->appendPlainText(QStringLiteral("[preview] Install path: %1").arg(field(QStringLiteral("installPath")).toString()));
    m_logView->appendPlainText(QStringLiteral("[preview] Storage path: %1").arg(field(QStringLiteral("storagePath")).toString()));
    m_logView->appendPlainText(QStringLiteral("[preview] Cache path:   %1").arg(field(QStringLiteral("cachePath")).toString()));
    if (field(QStringLiteral("scopeSystem")).toBool())
        m_logView->appendPlainText(QStringLiteral("[preview] Scope: System-wide (would request sudo elevation)"));

    emit completeChanged();
    m_timer.start(300);
}

bool ProgressPage::isComplete() const
{
    return m_finished;
}

int ProgressPage::nextId() const
{
    return InstallerWizard::Page_Complete;
}

void ProgressPage::advanceStep()
{
    static const char *steps[] = {
        "Validating target directories (sandboxed)…",
        "Staging desktop-companion runtime binary…",
        "Staging management interface & resources…",
        "Applying graphics & Vulkan configuration…",
        "Configuring desktop integration & tray entry…",
        "Finalizing simulated installation…",
    };
    constexpr int total = sizeof(steps) / sizeof(steps[0]);

    if (m_step < total) {
        const QString msg = QString::fromUtf8(steps[m_step]);
        m_statusLabel->setText(msg);
        m_logView->appendPlainText(QStringLiteral("[preview] %1").arg(msg));
        ++m_step;
        m_progressBar->setValue((m_step * 100) / total);
        return;
    }

    m_timer.stop();
    m_finished = true;
    m_statusLabel->setText(QStringLiteral("Simulated installation complete."));
    m_logView->appendPlainText(QStringLiteral("[preview] Done."));
    emit completeChanged();
}

// ---------------------------------------------------------------------------
// Page 10: Complete (no subTitle so WatermarkPixmap shows)
// ---------------------------------------------------------------------------

CompletePage::CompletePage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Setup Complete"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    m_summaryLabel = new QLabel(this);
    m_summaryLabel->setWordWrap(true);

    m_launchCheck = new QCheckBox(QStringLiteral("Launch Desktop Companion (app-preview) on Finish"), this);
    m_launchCheck->setChecked(true);
    registerField(QStringLiteral("launchApp"), m_launchCheck);

    layout->addWidget(m_summaryLabel);
    layout->addWidget(m_launchCheck);
    layout->addStretch(1);
}

void CompletePage::initializePage()
{
    m_summaryLabel->setText(
        QStringLiteral("Simulated setup finished without modifying any files.\n\n"
                       "Configured Install Path: %1\n"
                       "Configured Storage Path: %2")
            .arg(field(QStringLiteral("installPath")).toString(),
                 field(QStringLiteral("storagePath")).toString()));
}
