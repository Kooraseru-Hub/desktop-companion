#include "InstallerWizard.h"
#include "DesktopComponents.h"

#include <QApplication>
#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontDatabase>
#include <QFormLayout>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QPainter>
#include <QProcess>
#include <QProcessEnvironment>
#include <QSaveFile>
#include <QPushButton>
#include <QStandardPaths>
#include <QStyle>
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

QFormLayout *addSettingsGroup(QVBoxLayout *layout, const QString &title)
{
    auto *group = new QGroupBox(title);
    auto *form = new QFormLayout(group);
    form->setRowWrapPolicy(QFormLayout::WrapLongRows);
    form->setLabelAlignment(Qt::AlignLeft | Qt::AlignTop);
    form->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
    layout->addWidget(group);
    return form;
}

void addSetting(QFormLayout *form, const QString &name, const QString &text, bool isPath = false)
{
    auto *value = new QLabel(text);
    value->setTextFormat(Qt::PlainText);
    value->setWordWrap(true);
    value->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
    if (isPath)
        value->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    form->addRow(name, value);
}

void clearSettings(QFormLayout *form)
{
    while (form->rowCount() > 0)
        form->removeRow(0);
}

void addPathSettings(QFormLayout *form, const QWizard *wizard)
{
    addSetting(form, QStringLiteral("Install location"), wizard->field(QStringLiteral("installPath")).toString(), true);
    addSetting(form, QStringLiteral("Data folder"), wizard->field(QStringLiteral("storagePath")).toString(), true);
    addSetting(form, QStringLiteral("Motion cache"), wizard->field(QStringLiteral("cachePath")).toString(), true);
}

bool copyDirectoryRecursively(const QString &srcPath, const QString &dstPath, QString &errorOut)
{
    QDir srcDir(srcPath);
    if (!srcDir.exists()) {
        errorOut = QStringLiteral("Missing source directory: %1").arg(srcPath);
        return false;
    }
    if (!QDir().mkpath(dstPath)) {
        errorOut = QStringLiteral("Could not create directory: %1").arg(dstPath);
        return false;
    }

    const QFileInfoList entries = srcDir.entryInfoList(
        QDir::Files | QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks);
    for (const QFileInfo &entry : entries) {
        const QString target = dstPath + QLatin1Char('/') + entry.fileName();
        if (entry.isDir()) {
            if (!copyDirectoryRecursively(entry.absoluteFilePath(), target, errorOut))
                return false;
        } else {
            QFile::remove(target);
            if (!QFile::copy(entry.absoluteFilePath(), target)) {
                errorOut = QStringLiteral("Failed to copy %1").arg(entry.fileName());
                return false;
            }
            QFile::setPermissions(target, QFile::permissions(entry.absoluteFilePath()));
        }
    }
    return true;
}

QString defaultUserInstallDir()
{
    return QDir::cleanPath(
        QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
        + QStringLiteral("/desktop-companion/installation"));
}

QJsonObject installedManifest()
{
    const QStringList candidates = {
        QDir(defaultUserInstallDir()).filePath(QStringLiteral("install-manifest.json")),
        QStringLiteral("/opt/desktop-companion/install-manifest.json"),
    };
    for (const QString &path : candidates) {
        QFile file(path);
        if (file.open(QIODevice::ReadOnly)) {
            const QJsonDocument document = QJsonDocument::fromJson(file.readAll());
            if (document.isObject())
                return document.object();
        }
    }
    return {};
}

} // namespace

InstallerWizard::InstallerWizard(bool previewMode, const QString &payloadDir, QWidget *parent)
    : QWizard(parent)
    , m_previewMode(previewMode)
    , m_payloadDir(payloadDir)
{
    setWindowTitle(m_previewMode
                       ? QStringLiteral("Desktop Companion Setup Wizard Preview")
                       : QStringLiteral("Desktop Companion Setup Wizard"));
    setOption(QWizard::NoBackButtonOnStartPage, true);
    setOption(QWizard::NoBackButtonOnLastPage, true);
    setOption(QWizard::HaveHelpButton, false);
    setOption(QWizard::NoCancelButtonOnLastPage, true);

    setWizardStyle(QWizard::ClassicStyle);
    setButtonText(QWizard::NextButton, QStringLiteral("Next"));
    resize(760, 540);

    const auto banner = makeWatermarkPixmap(palette(), QPixmap(QStringLiteral(":/icons/icon.png")));
    auto *welcome = new QWizardPage(this);
    welcome->setTitle(QStringLiteral("Welcome to the Desktop Companion Setup Wizard"));
    welcome->setPixmap(QWizard::WatermarkPixmap, banner);
    auto *welcomeLayout = new QVBoxLayout(welcome);
    auto *intro = new QLabel(QStringLiteral("The Setup Wizard guides you through installing Desktop Companion. "
                                           "Choose Next to continue."), welcome);
    intro->setWordWrap(true);
    welcomeLayout->addWidget(intro);
    if (m_previewMode)
        welcomeLayout->addWidget(new QLabel(QStringLiteral("Preview mode simulates installation."), welcome));
    welcomeLayout->addStretch();

    setPage(Page_Welcome, welcome);
    setPage(Page_Home, new HomePage(this));
    setPage(Page_Components, new ComponentsPage(this));
    setPage(Page_Scope, new ScopePage(this));
    setPage(Page_InstallPath, new InstallPathPage(this));
    setPage(Page_StoragePaths, new StoragePathsPage(this));
    setPage(Page_Integration, new IntegrationPage(this));
    setPage(Page_Summary, new SummaryPage(this));
    setPage(Page_Progress, new ProgressPage(this));
    auto *complete = new CompletePage(this);
    complete->setPixmap(QWizard::WatermarkPixmap, banner);
    setPage(Page_Complete, complete);

    setStartId(Page_Welcome);
}

void InstallerWizard::accept()
{
    if (!m_previewMode && field(QStringLiteral("launchApp")).toBool()) {
        const QString installPath = field(QStringLiteral("installPath")).toString();
        const QString storagePath = field(QStringLiteral("storagePath")).toString();
        const QString executable = QDir(installPath).filePath(QStringLiteral("bin/desktop-companion-management"));
        if (QFileInfo::exists(executable)) {
            QProcess process;
            auto env = QProcessEnvironment::systemEnvironment();
            if (!storagePath.isEmpty())
                env.insert(QStringLiteral("DESKTOP_COMPANION_DATA"), storagePath);
            process.setProcessEnvironment(env);
            process.setProgram(executable);
            process.startDetached();
        }
    }
    QWizard::accept();
}

// ---------------------------------------------------------------------------
// Page 1: Home (Setup Mode)
// ---------------------------------------------------------------------------

HomePage::HomePage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Choose a setup mode"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    const bool existingInstall = QFileInfo::exists(defaultUserInstallDir() + QStringLiteral("/bin/desktop-companion"))
        || QFileInfo::exists(QStringLiteral("/opt/desktop-companion/bin/desktop-companion"));

    auto *introLabel = new QLabel(
        existingInstall
            ? QStringLiteral("An existing Desktop Companion installation was detected. Choose Update to upgrade binaries while preserving your data, or Custom Install to reconfigure.")
            : QStringLiteral("Choose a setup mode for Desktop Companion."),
        this);
    introLabel->setWordWrap(true);
    layout->addWidget(introLabel);

    auto *modeGroup = new QGroupBox(QStringLiteral("Setup Mode"), this);
    auto *modeLayout = new QVBoxLayout(modeGroup);
    m_customRadio = new QRadioButton(QStringLiteral("Custom Install: configure scope, paths, and integration"), modeGroup);
    m_expressRadio = new QRadioButton(QStringLiteral("Express Install: use recommended defaults"), modeGroup);
    m_repairRadio = new QRadioButton(QStringLiteral("Update / Repair: keep paths and update installed files"), modeGroup);
    if (existingInstall)
        m_repairRadio->setChecked(true);
    else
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
    return InstallerWizard::Page_Components;
}

// ---------------------------------------------------------------------------
// Page 2: Components & Runtime Dependencies
// ---------------------------------------------------------------------------

ComponentsPage::ComponentsPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Components"));
    setSubTitle(QStringLiteral("Choose Desktop Companion components and verify runtime dependencies."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    auto *componentsGroup = new QGroupBox(QStringLiteral("Select components"), this);
    auto *compLayout = new QVBoxLayout(componentsGroup);

    m_coreCheck = new QCheckBox(QStringLiteral("Desktop Companion Core"), componentsGroup);
    m_coreCheck->setChecked(true);
    m_coreCheck->setEnabled(false);
    auto *coreNote = new QLabel(QStringLiteral("Required application and background service."), componentsGroup);
    coreNote->setStyleSheet(QStringLiteral("color: palette(placeholder-text); margin-left: 22px;"));

    m_managementCheck = new QCheckBox(QStringLiteral("Management application"), componentsGroup);
    m_plasmaCheck = new QCheckBox(QStringLiteral("Plasma system tray integration"), componentsGroup);
    m_glassCheck = new QCheckBox(QStringLiteral("KWin Glass effect"), componentsGroup);
    m_spectacleCheck = new QCheckBox(QStringLiteral("Spectacle integration"), componentsGroup);

    compLayout->addWidget(m_coreCheck);
    compLayout->addWidget(coreNote);
    compLayout->addWidget(m_managementCheck);
    compLayout->addWidget(m_plasmaCheck);
    compLayout->addWidget(m_glassCheck);
    compLayout->addWidget(m_spectacleCheck);
    layout->addWidget(componentsGroup);

    auto *depsGroup = new QGroupBox(QStringLiteral("Runtime dependencies"), this);
    auto *depsOuter = new QVBoxLayout(depsGroup);
    m_depsLayout = new QFormLayout();
    m_depsLayout->setLabelAlignment(Qt::AlignLeft);
    m_depsLayout->setFormAlignment(Qt::AlignLeft | Qt::AlignTop);
    depsOuter->addLayout(m_depsLayout);

    m_installMissingDepsCheck = new QCheckBox(
        QStringLiteral("Install missing dependencies for selected components"), depsGroup);
    m_installMissingDepsCheck->setChecked(false);
    depsOuter->addWidget(m_installMissingDepsCheck);
    layout->addWidget(depsGroup);
    layout->addStretch(1);

    for (auto *box : {m_managementCheck, m_plasmaCheck, m_glassCheck, m_spectacleCheck})
        connect(box, &QCheckBox::toggled, this, &ComponentsPage::refreshDependencies);

    registerField(QStringLiteral("compManagement"), m_managementCheck);
    registerField(QStringLiteral("compPlasma"), m_plasmaCheck);
    registerField(QStringLiteral("compGlass"), m_glassCheck);
    registerField(QStringLiteral("compSpectacle"), m_spectacleCheck);
    registerField(QStringLiteral("optInstallMissingDeps"), m_installMissingDepsCheck);
}

void ComponentsPage::initializePage()
{
    const auto *installer = qobject_cast<const InstallerWizard *>(wizard());
    const QString payloadDir = installer ? installer->payloadDir() : QString();
    const bool hasMgmt = DesktopComponents::payloadHasManagement(payloadDir);
    const bool hasPlasma = DesktopComponents::payloadHasPlasma(payloadDir);
    const bool hasGlass = DesktopComponents::payloadHasGlass(payloadDir);

    m_managementCheck->setEnabled(hasMgmt || (installer && installer->isPreviewMode()));
    m_managementCheck->setChecked(hasMgmt || (installer && installer->isPreviewMode()));
    m_plasmaCheck->setEnabled(hasPlasma || (installer && installer->isPreviewMode()));
    m_plasmaCheck->setChecked(hasPlasma);
    m_glassCheck->setEnabled(hasGlass || (installer && installer->isPreviewMode()));
    m_glassCheck->setChecked(hasGlass && qEnvironmentVariable("XDG_SESSION_TYPE") == QStringLiteral("wayland"));
    m_spectacleCheck->setChecked(!QStandardPaths::findExecutable(QStringLiteral("spectacle")).isEmpty());

    refreshDependencies();
}

void ComponentsPage::refreshDependencies()
{
    clearSettings(m_depsLayout);
    ComponentSelection selection;
    selection.management = m_managementCheck->isChecked();
    selection.plasma = m_plasmaCheck->isChecked();
    selection.glass = m_glassCheck->isChecked();
    selection.spectacle = m_spectacleCheck->isChecked();

    bool hasMissing = false;
    for (const auto &dep : DesktopComponents::runtimeDependencies(selection)) {
        auto *status = new QLabel(dep.installed ? QStringLiteral("Installed") : QStringLiteral("Missing"), this);
        status->setStyleSheet(dep.installed
            ? QStringLiteral("color: #2ecc71; font-weight: 600;")
            : QStringLiteral("color: #e67e22; font-weight: 600;"));
        if (!dep.installed)
            hasMissing = true;
        m_depsLayout->addRow(dep.label, status);
    }
    const bool canInstall = hasMissing && !DesktopComponents::detectPackageManager().isEmpty();
    m_installMissingDepsCheck->setEnabled(canInstall);
    if (!canInstall)
        m_installMissingDepsCheck->setChecked(false);
}

int ComponentsPage::nextId() const
{
    if (field(QStringLiteral("modeExpress")).toBool())
        return InstallerWizard::Page_Summary;
    if (field(QStringLiteral("modeRepair")).toBool())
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
        const QString installedPath = installedManifest().value(QStringLiteral("installPath")).toString();
        if (!installedPath.isEmpty() && QFileInfo::exists(installedPath)) {
            m_installPathEdit->setText(installedPath);
            return;
        }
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

void StoragePathsPage::initializePage()
{
    const QJsonObject manifest = installedManifest();
    const QString storage = manifest.value(QStringLiteral("storagePath")).toString();
    const QString cache = manifest.value(QStringLiteral("cachePath")).toString();
    if (!storage.isEmpty())
        m_storagePathEdit->setText(storage);
    if (!cache.isEmpty()) {
        const QString relative = QDir(m_storagePathEdit->text()).relativeFilePath(cache);
        const bool inside = !relative.startsWith(QStringLiteral("..")) && !QDir::isAbsolutePath(relative);
        m_cacheInsideStorage->setChecked(inside);
        if (!inside)
            m_cachePathEdit->setText(cache);
    }
}

bool StoragePathsPage::isComplete() const
{
    return !m_storagePathEdit->text().trimmed().isEmpty()
        && !m_cachePathEdit->text().trimmed().isEmpty();
}

int StoragePathsPage::nextId() const
{
    return InstallerWizard::Page_Integration;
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
// Page 6: Desktop Integration
// ---------------------------------------------------------------------------

IntegrationPage::IntegrationPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Desktop Integration"));
    setSubTitle(QStringLiteral("Choose how Desktop Companion appears in your desktop environment."));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(10);

    m_optDesktopEntry = new QCheckBox(QStringLiteral("Create Application Launcher Entry"), this);
    m_optDesktopEntry->setChecked(true);

    m_optAutostart = new QCheckBox(QStringLiteral("Start Desktop Companion automatically on login"), this);
    m_optAutostart->setChecked(false);

    layout->addWidget(m_optDesktopEntry);
    layout->addWidget(m_optAutostart);
    layout->addStretch(1);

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
    setTitle(QStringLiteral("Review installation"));
    setCommitPage(true);
    auto *layout = new QVBoxLayout(this);
    m_settings = addSettingsGroup(layout, QStringLiteral("Installation settings"));
    layout->addStretch();
}

void SummaryPage::initializePage()
{
    const auto *installer = qobject_cast<const InstallerWizard *>(wizard());
    setButtonText(QWizard::CommitButton, installer->isPreviewMode()
        ? QStringLiteral("Simulate Install") : QStringLiteral("Install"));

    QString mode = QStringLiteral("Custom install");
    if (field(QStringLiteral("modeExpress")).toBool())
        mode = QStringLiteral("Express install");
    else if (field(QStringLiteral("modeRepair")).toBool())
        mode = QStringLiteral("Update or repair");

    const auto yesNo = [this](const QString &key) {
        return field(key).toBool() ? QStringLiteral("Yes") : QStringLiteral("No");
    };
    clearSettings(m_settings);
    addSetting(m_settings, QStringLiteral("Setup mode"), mode);
    addSetting(m_settings, QStringLiteral("Install for"), field(QStringLiteral("scopeSystem")).toBool()
        ? QStringLiteral("All users") : QStringLiteral("Current user"));
    addPathSettings(m_settings, wizard());
    QStringList selectedComponents{QStringLiteral("Core")};
    if (field(QStringLiteral("compManagement")).toBool())
        selectedComponents.append(QStringLiteral("Management"));
    if (field(QStringLiteral("compPlasma")).toBool())
        selectedComponents.append(QStringLiteral("Plasma tray"));
    if (field(QStringLiteral("compGlass")).toBool())
        selectedComponents.append(QStringLiteral("KWin Glass"));
    if (field(QStringLiteral("compSpectacle")).toBool())
        selectedComponents.append(QStringLiteral("Spectacle"));
    addSetting(m_settings, QStringLiteral("Components"), selectedComponents.join(QStringLiteral(", ")));
    addSetting(m_settings, QStringLiteral("Install missing dependencies"), yesNo(QStringLiteral("optInstallMissingDeps")));
    addSetting(m_settings, QStringLiteral("Create an app launcher"), yesNo(QStringLiteral("optDesktopEntry")));
    addSetting(m_settings, QStringLiteral("Start at login"), yesNo(QStringLiteral("optAutostart")));
}

int SummaryPage::nextId() const
{
    return InstallerWizard::Page_Progress;
}

// ---------------------------------------------------------------------------
// Progress & Details
// ---------------------------------------------------------------------------

ProgressPage::ProgressPage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Installing Desktop Companion"));
    setSubTitle(QStringLiteral("Applying installation steps…"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(10);

    m_statusLabel = new QLabel(QStringLiteral("Preparing…"), this);
    m_progressBar = new QProgressBar(this);
    m_progressBar->setRange(0, 100);
    m_logView = new QListWidget(this);
    m_logView->setAccessibleName(QStringLiteral("Installation activity"));
    m_logView->setWordWrap(true);
    m_logView->setAlternatingRowColors(true);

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

    const auto *wiz = qobject_cast<const InstallerWizard *>(wizard());
    const bool preview = wiz->isPreviewMode();
    setTitle(preview ? QStringLiteral("Simulating Installation") : QStringLiteral("Installing Desktop Companion"));
    setSubTitle(QString());
    m_statusLabel->setText(QStringLiteral("Preparing…"));
    emit completeChanged();
    m_timer.start(preview ? 300 : 80);
}

bool ProgressPage::isComplete() const
{
    return m_finished;
}

int ProgressPage::nextId() const
{
    return InstallerWizard::Page_Complete;
}

void ProgressPage::addActivity(const QString &text, bool failed)
{
    auto *item = new QListWidgetItem(text, m_logView);
    item->setIcon(style()->standardIcon(failed ? QStyle::SP_MessageBoxCritical : QStyle::SP_DialogApplyButton));
    m_logView->scrollToItem(item);
}

void ProgressPage::advanceStep()
{
    const auto *wiz = qobject_cast<const InstallerWizard *>(wizard());
    if (wiz->isPreviewMode()) {
        static const QStringList steps{
            QStringLiteral("Review directories"),
            QStringLiteral("Simulate copying application files"),
            QStringLiteral("Simulate saving settings"),
            QStringLiteral("Simulate desktop integration"),
        };
        const QString &step = steps.at(m_step++);
        m_statusLabel->setText(step);
        addActivity(step);
        m_progressBar->setValue(m_step * 100 / steps.size());
        if (m_step == steps.size()) {
            m_timer.stop();
            m_finished = true;
            m_statusLabel->setText(QStringLiteral("Simulation complete."));
            emit completeChanged();
        }
        return;
    }

    const QString installPath = QDir::cleanPath(field(QStringLiteral("installPath")).toString());
    const QString storagePath = QDir::cleanPath(field(QStringLiteral("storagePath")).toString());
    const QString cachePath = QDir::cleanPath(field(QStringLiteral("cachePath")).toString());
    const QString payloadDir = wiz->payloadDir();
    const QString previousDir = installPath + QStringLiteral(".previous");
    auto failInstall = [this, &installPath, &previousDir](const QString &reason) {
        if (m_step == 3 || m_step == 4) {
            QDir(installPath).removeRecursively();
            if (QDir(previousDir).exists() && !QDir().rename(previousDir, installPath))
                addActivity(QStringLiteral("The previous installation is available at %1.").arg(previousDir), true);
        }
        m_timer.stop();
        m_statusLabel->setText(QStringLiteral("Installation failed."));
        addActivity(reason, true);
    };
    const QString storageRelative = QDir(installPath).relativeFilePath(storagePath);
    const QString cacheRelative = QDir(installPath).relativeFilePath(cachePath);
    if ((!storageRelative.startsWith(QStringLiteral("..")) && !QDir::isAbsolutePath(storageRelative))
        || (!cacheRelative.startsWith(QStringLiteral("..")) && !QDir::isAbsolutePath(cacheRelative))) {
        failInstall(QStringLiteral("Storage and motion cache paths cannot be inside the replaceable install directory. Choose separate paths so updates preserve your data."));
        return;
    }
    constexpr int totalSteps = 6;

    switch (m_step) {
    case 0: {
        m_statusLabel->setText(QStringLiteral("Stopping any running Desktop Companion instances…"));
        const auto control = QDir(installPath).filePath(QStringLiteral("bin/desktop-companion-control"));
        if (QFileInfo(control).isExecutable()) {
            QProcess stop;
            auto environment = QProcessEnvironment::systemEnvironment();
            environment.insert(QStringLiteral("DESKTOP_COMPANION_DATA"), storagePath);
            stop.setProcessEnvironment(environment);
            stop.start(control, {QStringLiteral("stop")});
            if (!stop.waitForFinished() || stop.exitCode() != 0) {
                failInstall(QStringLiteral("Could not stop Desktop Companion for this installation."));
                return;
            }
        }
        addActivity(QStringLiteral("Checked for running Desktop Companion processes."));
        break;
    }
    case 1: {
        m_statusLabel->setText(QStringLiteral("Preparing installation and storage directories…"));
        if (!QDir().mkpath(storagePath) || !QDir().mkpath(cachePath)) {
            failInstall(QStringLiteral("Could not create storage/cache directories."));
            return;
        }
        if (field(QStringLiteral("scopeSystem")).toBool()) {
            const auto user = qEnvironmentVariable("USER");
            if (user.isEmpty() || QProcess::execute(QStringLiteral("pkexec"),
                    {QStringLiteral("install"), QStringLiteral("-d"), QStringLiteral("-o"),
                     user, QStringLiteral("--"), installPath}) != 0) {
                failInstall(QStringLiteral("Elevated permissions required for system-wide install path."));
                return;
            }
        } else if (!QDir().mkpath(installPath)) {
            failInstall(QStringLiteral("Could not create install directory: %1").arg(installPath));
            return;
        }
        if (field(QStringLiteral("optInstallMissingDeps")).toBool()) {
            ComponentSelection selection;
            selection.management = field(QStringLiteral("compManagement")).toBool();
            selection.plasma = field(QStringLiteral("compPlasma")).toBool();
            selection.glass = field(QStringLiteral("compGlass")).toBool();
            selection.spectacle = field(QStringLiteral("compSpectacle")).toBool();
            const QStringList cmd = DesktopComponents::packageInstallCommand(selection);
            if (!cmd.isEmpty()) {
                m_statusLabel->setText(QStringLiteral("Installing missing runtime dependencies…"));
                const int rc = QProcess::execute(cmd.first(), cmd.mid(1));
                if (rc != 0) {
                    addActivity(QStringLiteral("Runtime dependency installation skipped or failed; continuing with core install."), true);
                } else {
                    addActivity(QStringLiteral("Installed missing runtime dependencies."));
                }
            }
        }
        addActivity(QStringLiteral("Directories ready."));
        break;
    }
    case 2: {
        m_statusLabel->setText(QStringLiteral("Installing binaries and factory resources…"));
        QString err;
        const QString pendingDir = installPath + QStringLiteral(".pending");
        QDir(pendingDir).removeRecursively();
        if (!copyDirectoryRecursively(payloadDir + QStringLiteral("/bin"), pendingDir + QStringLiteral("/bin"), err)
            || (QDir(payloadDir + QStringLiteral("/share")).exists()
                && !copyDirectoryRecursively(payloadDir + QStringLiteral("/share"), pendingDir + QStringLiteral("/share"), err))) {
            QDir(pendingDir).removeRecursively();
            failInstall(err);
            return;
        }
        QFile::copy(QStringLiteral(":/icons/icon.png"), pendingDir + QStringLiteral("/icon.png"));

        if (QDir(previousDir).exists()) {
            QDir(pendingDir).removeRecursively();
            failInstall(QStringLiteral("A previous installation backup already exists at %1.").arg(previousDir));
            return;
        }
        if (QDir(installPath).exists() && !QDir().rename(installPath, previousDir)) {
            QDir(pendingDir).removeRecursively();
            failInstall(QStringLiteral("Could not stage existing installation backup."));
            return;
        }
        if (!QDir().rename(pendingDir, installPath)) {
            QDir().rename(previousDir, installPath);
            failInstall(QStringLiteral("Could not finalize installation directory."));
            return;
        }
        addActivity(QStringLiteral("Binaries and resources installed."));
        break;
    }
    case 3: {
        m_statusLabel->setText(QStringLiteral("Writing installation configuration…"));
        ComponentSelection selection;
        selection.management = field(QStringLiteral("compManagement")).toBool();
        selection.plasma = field(QStringLiteral("compPlasma")).toBool();
        selection.glass = field(QStringLiteral("compGlass")).toBool();
        selection.spectacle = field(QStringLiteral("compSpectacle")).toBool();
        QJsonObject manifest;
        manifest.insert(QStringLiteral("installedAt"), QDateTime::currentDateTimeUtc().toString(Qt::ISODate));
        manifest.insert(QStringLiteral("installPath"), installPath);
        manifest.insert(QStringLiteral("storagePath"), storagePath);
        manifest.insert(QStringLiteral("cachePath"), cachePath);
        manifest.insert(QStringLiteral("components"), QJsonArray::fromStringList(selection.ownedIds()));

        QSaveFile mf(installPath + QStringLiteral("/install-manifest.json"));
        const auto document = QJsonDocument(manifest).toJson(QJsonDocument::Indented);
        if (!mf.open(QIODevice::WriteOnly) || mf.write(document) != document.size() || !mf.commit()) {
            failInstall(QStringLiteral("Could not write the installation manifest."));
            return;
        }
        addActivity(QStringLiteral("Wrote install-manifest.json."));
        break;
    }
    case 4: {
        m_statusLabel->setText(QStringLiteral("Configuring desktop integration…"));
        const auto plasmaPackage = QDir(payloadDir).filePath(QStringLiteral("plasma/package"));
        const QStringList kind{QStringLiteral("--type"), QStringLiteral("Plasma/Applet")};
        const QString appletId = QStringLiteral("org.kooraseru.desktopcompanion");
        QProcess probe;
        probe.start(QStringLiteral("kpackagetool6"), kind + QStringList{QStringLiteral("--show"), appletId});
        const bool plasmaInstalled = probe.waitForFinished() && probe.exitCode() == 0;
        if (field(QStringLiteral("compPlasma")).toBool()
            && QFileInfo::exists(QDir(plasmaPackage).filePath(QStringLiteral("metadata.json")))) {
            if (QProcess::execute(QStringLiteral("kpackagetool6"), kind + QStringList{
                    plasmaInstalled ? QStringLiteral("--upgrade") : QStringLiteral("--install"), plasmaPackage}) != 0) {
                addActivity(QStringLiteral("Could not register the Plasma tray applet; continuing with core install."), true);
            } else {
                addActivity(QStringLiteral("Registered the Plasma tray applet."));
            }
        } else if (!field(QStringLiteral("compPlasma")).toBool() && plasmaInstalled) {
            if (QProcess::execute(QStringLiteral("kpackagetool6"), kind + QStringList{QStringLiteral("--remove"), appletId}) == 0)
                addActivity(QStringLiteral("Removed the owned Plasma tray applet."));
        }

        const QString glassHelper = QDir(installPath).filePath(QStringLiteral("bin/desktop-companion-glass"));
        const QString stateHome = qEnvironmentVariable("XDG_STATE_HOME",
            QDir::home().filePath(QStringLiteral(".local/state")));
        const bool glassOwned = QFileInfo::exists(QDir(stateHome).filePath(QStringLiteral("desktop-companion/kwin-glass/owned")));
        if (QFileInfo(glassHelper).isExecutable()) {
            if (field(QStringLiteral("compGlass")).toBool()) {
                const QString action = glassOwned ? QStringLiteral("activate") : QStringLiteral("enable");
                if (QProcess::execute(glassHelper, {QStringLiteral("--graphical"), action}) == 0)
                    addActivity(QStringLiteral("Configured KWin Glass integration."));
                else
                    addActivity(QStringLiteral("KWin Glass was not enabled; appearance fallback remains active."), true);
            } else if (glassOwned) {
                if (QProcess::execute(glassHelper, {QStringLiteral("--graphical"), QStringLiteral("disable")}) == 0)
                    addActivity(QStringLiteral("Removed the owned KWin Glass integration."));
            }
        }

        const QString desktopEntry = QStringLiteral(
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=Desktop Companion\n"
            "Comment=Animated desktop companion\n"
            "Exec=env DESKTOP_COMPANION_DATA=\"%1\" \"%2/bin/desktop-companion-management\"\n"
            "Icon=%2/icon.png\n"
            "Terminal=false\n"
            "Categories=Utility;\n")
            .arg(storagePath, installPath);

        if (field(QStringLiteral("optDesktopEntry")).toBool()) {
            const QString appsDir = QStandardPaths::writableLocation(QStandardPaths::ApplicationsLocation);
            QDir().mkpath(appsDir);
            QFile f(appsDir + QStringLiteral("/io.kooraseru.desktop-companion.desktop"));
            if (f.open(QIODevice::WriteOnly | QIODevice::Truncate))
                f.write(desktopEntry.toUtf8());
            addActivity(QStringLiteral("Created application launcher entry."));
        }

        if (field(QStringLiteral("optAutostart")).toBool()) {
            const QString autostartDir = QStandardPaths::writableLocation(QStandardPaths::ConfigLocation)
                + QStringLiteral("/autostart");
            QDir().mkpath(autostartDir);
            QFile f(autostartDir + QStringLiteral("/io.kooraseru.desktop-companion.desktop"));
            if (f.open(QIODevice::WriteOnly | QIODevice::Truncate))
                f.write(desktopEntry.toUtf8());
            addActivity(QStringLiteral("Enabled login autostart."));
        }

        break;
    }
    case 5:
        QDir(previousDir).removeRecursively();
        m_timer.stop();
        m_finished = true;
        m_progressBar->setValue(100);
        m_statusLabel->setText(QStringLiteral("Installation complete."));
        addActivity(QStringLiteral("Done."));
        emit completeChanged();
        return;
    }

    ++m_step;
    m_progressBar->setValue((m_step * 100) / totalSteps);
}

// ---------------------------------------------------------------------------
// Page 10: Complete
// ---------------------------------------------------------------------------

CompletePage::CompletePage(QWidget *parent)
    : QWizardPage(parent)
{
    setTitle(QStringLiteral("Setup Complete"));

    auto *layout = new QVBoxLayout(this);
    layout->setSpacing(12);

    m_summaryLabel = new QLabel(this);
    m_summaryLabel->setWordWrap(true);

    m_launchCheck = new QCheckBox(QStringLiteral("Launch Desktop Companion on Finish"), this);
    m_launchCheck->setChecked(true);
    registerField(QStringLiteral("launchApp"), m_launchCheck);

    layout->addWidget(m_summaryLabel);
    m_paths = addSettingsGroup(layout, QStringLiteral("Selected folders"));
    layout->addWidget(m_launchCheck);
    layout->addStretch();
}

void CompletePage::initializePage()
{
    const auto *installer = qobject_cast<const InstallerWizard *>(wizard());
    const bool preview = installer->isPreviewMode();
    setTitle(preview ? QStringLiteral("Preview Complete") : QStringLiteral("Setup Complete"));
    m_summaryLabel->setText(preview ? QStringLiteral("The installation simulation finished.")
                                    : QStringLiteral("Desktop Companion has been installed."));
    clearSettings(m_paths);
    addPathSettings(m_paths, wizard());

}
