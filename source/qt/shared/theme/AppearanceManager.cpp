#include "AppearanceManager.h"
#include "AccessibilityStyle.h"
#include "DesktopIcon.h"
#include "IconThemeCatalog.h"
#include "KdeColorScheme.h"
#include "MaterialStyle.h"
#include "ModernWidgetStyle.h"
#include "OpticalTiles.h"
#include "PresetCatalog.h"
#include "WindowEffects.h"

#include <QApplication>
#include <QColor>
#include <cmath>
#include <QDir>
#ifdef Q_OS_LINUX
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusReply>
#include <QDBusVariant>
#endif
#ifdef DC_HAVE_KWIN_CONFIG
#include <KConfig>
#include <KConfigGroup>
#include <QCryptographicHash>
#include <QLibraryInfo>
#endif
#include <QEvent>
#include <QFile>
#include <QFileInfo>
#include <QIcon>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QProcessEnvironment>
#include <QRegularExpression>
#include <QSettings>
#include <QStandardPaths>
#include <QStyle>
#include <QStyleFactory>
#include <QUrl>
#include <memory>

namespace {

constexpr qint64 kMaxStylesheetBytes = 1024 * 1024; // 1 MB safety limit
const char *kKeyAppTheme = "appearance/appTheme";
const char *kKeyIconTheme = "appearance/iconTheme";

bool copyDirectoryNoSymlinks(const QString &sourceDir, const QString &destDir)
{
    QDir src(sourceDir);
    if (!src.exists())
        return false;
    QDir().mkpath(destDir);
    const auto entries = src.entryInfoList(QDir::AllEntries | QDir::NoDotAndDotDot | QDir::NoSymLinks);
    for (const QFileInfo &info : entries) {
        if (info.isSymLink())
            continue;
        const QString target = destDir + u'/' + info.fileName();
        if (info.isDir()) {
            if (!copyDirectoryNoSymlinks(info.absoluteFilePath(), target))
                return false;
        } else if (info.isFile()) {
            if (QFileInfo::exists(target))
                return false;
            if (!QFile::copy(info.absoluteFilePath(), target))
                return false;
        }
    }
    return true;
}

QString slugify(const QString &raw)
{
    QString s = raw.toLower().trimmed();
    static const QRegularExpression nonAlnum(QStringLiteral("[^a-z0-9_-]+"));
    s.replace(nonAlnum, QStringLiteral("-"));
    s.remove(QRegularExpression(QStringLiteral("^-+|-+$")));
    return s.isEmpty() ? QStringLiteral("theme") : s;
}

} // namespace

namespace {

void reportLiquidGlassFailure(const QString &component, const QString &error, const QStringList &capabilities)
{
    QJsonObject payload;
    payload.insert(QStringLiteral("component"), component);
    payload.insert(QStringLiteral("error"), error);
    payload.insert(QStringLiteral("unavailableCapabilities"), QJsonArray::fromStringList(capabilities));
    qCritical().noquote() << QStringLiteral("DC_LIQUID_GLASS_ERROR:")
                          + QString::fromUtf8(QJsonDocument(payload).toJson(QJsonDocument::Compact));
}

CompositorEffectStatus queryCompositorEffectStatus(const QString &backend, bool reportErrors)
{
    CompositorEffectStatus status;
    if (backend != QStringLiteral("kwin-glass")) {
        status.reason = QStringLiteral("Unsupported compositor backend: %1").arg(backend);
        return status;
    }
#ifdef Q_OS_LINUX
    const QString platform = QGuiApplication::platformName();
    if (platform != QStringLiteral("wayland")) {
        status.reason = QStringLiteral("KWin Glass requires a KDE Wayland session (active platform: %1)").arg(platform);
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("platform"), status.reason,
                                     {QStringLiteral("backgroundRefraction"), QStringLiteral("bodyRefraction"),
                                      QStringLiteral("edgeRefraction"), QStringLiteral("chromaticDispersion"),
                                      QStringLiteral("diffusion"), QStringLiteral("surfaceTransparency")});
        }
        return status;
    }
    const QString workerPath = OpticalTiles::workerExecutablePath();
    const QString pluginPath = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("kwin-glass.so"));
    if (!QFileInfo(workerPath).isExecutable()) {
        status.reason = QStringLiteral("qt-material-worker is missing or not executable: %1").arg(workerPath);
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("qt-material-worker"), status.reason,
                                     {QStringLiteral("specularHighlights"), QStringLiteral("edgeGloss"),
                                      QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
        }
        return status;
    }
    if (!QFileInfo::exists(pluginPath)) {
        status.reason = QStringLiteral("Built KWin Glass plugin is missing beside executable: %1").arg(pluginPath);
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("kwin-glass.so"), status.reason,
                                     {QStringLiteral("backgroundRefraction"), QStringLiteral("bodyRefraction"),
                                      QStringLiteral("edgeRefraction"), QStringLiteral("chromaticDispersion"),
                                      QStringLiteral("diffusion")});
        }
        return status;
    }
    status.available = true;

    const QString stateHome = qEnvironmentVariable("XDG_STATE_HOME",
        QDir::home().filePath(QStringLiteral(".local/state")));
    status.installed = QFileInfo::exists(QDir(stateHome).filePath(QStringLiteral("desktop-companion/kwin-glass/owned")));

    static QString verifiedWorker;
    if (verifiedWorker != workerPath) {
        QProcess worker;
        worker.start(workerPath, {QStringLiteral("--check")});
        if (!worker.waitForFinished(5000) || worker.exitStatus() != QProcess::NormalExit || worker.exitCode() != 0) {
            if (worker.state() != QProcess::NotRunning) {
                worker.kill();
                worker.waitForFinished();
            }
            status.reason = QStringLiteral("The KWin Glass optical worker could not initialize a graphics device.");
            if (reportErrors) {
                reportLiquidGlassFailure(QStringLiteral("qt-material-worker"), status.reason,
                                         {QStringLiteral("controlRefraction"), QStringLiteral("controlLighting")});
            }
            return status;
        }
        verifiedWorker = workerPath;
    }
    QFile expectedVersion(QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("kwin-glass.version")));
    QProcess kwin;
    kwin.start(QStringLiteral("kwin_wayland"), {QStringLiteral("--version")});
    if (!expectedVersion.open(QIODevice::ReadOnly) || !kwin.waitForFinished(2000)
        || kwin.exitCode() != 0
        || !QString::fromUtf8(kwin.readAllStandardOutput()).trimmed().endsWith(
            u' ' + QString::fromUtf8(expectedVersion.readAll()).trimmed())) {
        status.reason = QStringLiteral("This KWin Glass module requires a matching KWin version.");
        return status;
    }
    status.compatible = true;

#ifdef DC_HAVE_KWIN_CONFIG
    {
        KConfig config(QStringLiteral("kwinrc"), KConfig::SimpleConfig);
        status.enabled = config.group(QStringLiteral("Plugins")).readEntry("glassEnabled", false);
    }
#endif

    auto message = QDBusMessage::createMethodCall(QStringLiteral("org.kde.KWin"),
        QStringLiteral("/Effects"), QStringLiteral("org.freedesktop.DBus.Properties"), QStringLiteral("Get"));
    message << QStringLiteral("org.kde.kwin.Effects") << QStringLiteral("loadedEffects");
    const QDBusReply<QDBusVariant> reply = QDBusConnection::sessionBus().call(message, QDBus::Block, 300);
    if (!reply.isValid()) {
        status.reason = QStringLiteral("Failed to query KWin loadedEffects over D-Bus: %1").arg(reply.error().message());
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("kwin-dbus"), status.reason,
                                     {QStringLiteral("backgroundRefraction"), QStringLiteral("bodyRefraction"),
                                      QStringLiteral("edgeRefraction"), QStringLiteral("chromaticDispersion"),
                                      QStringLiteral("diffusion")});
        }
        return status;
    }
    const auto effects = reply.value().variant().toStringList();
    if (effects.contains(QStringLiteral("blur"))) {
        status.reason = QStringLiteral("Conventional KWin blur effect is loaded; fallback to blur is not permitted.");
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("kwin-glass"), status.reason,
                                     {QStringLiteral("backgroundRefraction"), QStringLiteral("bodyRefraction"),
                                      QStringLiteral("edgeRefraction"), QStringLiteral("chromaticDispersion")});
        }
        return status;
    }
    if (!effects.contains(QStringLiteral("glass"))) {
        status.reason = QStringLiteral("KWin Glass effect is not loaded in the active compositor session.");
        if (reportErrors) {
            reportLiquidGlassFailure(QStringLiteral("kwin-glass"), status.reason,
                                     {QStringLiteral("backgroundRefraction"), QStringLiteral("bodyRefraction"),
                                      QStringLiteral("edgeRefraction"), QStringLiteral("chromaticDispersion"),
                                      QStringLiteral("diffusion")});
        }
        return status;
    }
    status.enabled = true;
    status.operational = true;
    return status;
#else
    status.reason = QStringLiteral("kwin-glass compositor backend is only supported on Linux KDE Wayland.");
    if (reportErrors) {
        reportLiquidGlassFailure(QStringLiteral("platform"), status.reason, {QStringLiteral("backgroundRefraction")});
    }
    return status;
#endif
}

bool compositorMaterialAvailable(const QString &backend, QString *errorOut = nullptr)
{
    const CompositorEffectStatus status = queryCompositorEffectStatus(backend, true);
    if (errorOut && !status.operational)
        *errorOut = status.reason;
    return status.operational;
}

QString backendUnavailableMessage(const ThemeEntry &entry)
{
    QString detail;
    compositorMaterialAvailable(entry.background.compositorMaterial, &detail);
    if (!detail.isEmpty())
        return QObject::tr("%1 failed to initialize: %2").arg(entry.displayName, detail);
    return QObject::tr("%1 requires an active %2 compositor backend. Enable the Glass integration and select the theme again.")
        .arg(entry.displayName, entry.background.compositorMaterial);
}

} // namespace

AppearanceManager::AppearanceManager(QApplication &app, QObject *parent)
    : QObject(parent)
    , m_app(app)
    , m_systemStyleName(app.style() ? app.style()->objectName() : QString())
    , m_styleKey(m_systemStyleName)
    , m_systemIconSearchPaths(QIcon::themeSearchPaths())
{
    ensureDirectories();
    m_app.installEventFilter(this);
    connect(this, &AppearanceManager::appearanceChanged, this, &DesktopIcon::refreshThemeIcons);
    m_basePalette = m_app.palette();
    m_baseFont = m_app.font();
    loadAccessibility();
    m_compositorUpdate.setSingleShot(true);
    m_compositorUpdate.setInterval(120);
    connect(&m_compositorUpdate, &QTimer::timeout, this, &AppearanceManager::syncManagedCompositor);
    m_materialBackendMonitor.setInterval(1500);
    connect(&m_materialBackendMonitor, &QTimer::timeout, this, [this] {
        const auto entry = findAppTheme(m_active.appThemeId);
        if (compositorMaterialAvailable(entry.background.compositorMaterial))
            return;
        m_materialBackendMonitor.stop();
        auto safe = m_active;
        safe.appThemeId = QStringLiteral("system");
        applyInternal(safe, nullptr);
        m_saved.appThemeId = safe.appThemeId;
        emit materialBackendUnavailable(backendUnavailableMessage(entry));
    });
}

AppearanceManager::~AppearanceManager()
{
    m_app.removeEventFilter(this);
}

void AppearanceManager::ensureDirectories() const
{
    QDir().mkpath(themesDirectory());
    QDir().mkpath(iconThemesDirectory());
}

QString AppearanceManager::settingsFilePath() const
{
    const QString explicitFile = qEnvironmentVariable("DC_APPEARANCE_SETTINGS_FILE");
    if (!explicitFile.isEmpty())
        return explicitFile;
    const QString dataEnv = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_DATA"));
    if (!dataEnv.isEmpty())
        return QDir::cleanPath(dataEnv + QStringLiteral("/appearance.ini"));
    return QString();
}

QString AppearanceManager::themesDirectory() const
{
    const QString dataEnv = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_DATA"));
    const QString base = dataEnv.isEmpty()
        ? QStandardPaths::writableLocation(QStandardPaths::AppDataLocation)
        : dataEnv;
    return QDir::cleanPath(base + QStringLiteral("/themes"));
}

QString AppearanceManager::iconThemesDirectory() const
{
    const QString dataEnv = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_DATA"));
    const QString base = dataEnv.isEmpty()
        ? QStandardPaths::writableLocation(QStandardPaths::AppDataLocation)
        : dataEnv;
    return QDir::cleanPath(base + QStringLiteral("/icons"));
}

ThemeEntry AppearanceManager::loadQssThemeFromDir(const QString &dirPath, const QString &slug) const
{
    ThemeEntry entry;
    entry.id = QStringLiteral("qss:") + slug;
    entry.category = QStringLiteral("Imported Themes");
    entry.displayName = slug;
    entry.source = QStringLiteral("imported");
    const QString canonicalDir = QFileInfo(dirPath).canonicalFilePath();
    entry.path = canonicalDir + QStringLiteral("/style.qss");

    const QString previewCandidate = canonicalDir + QStringLiteral("/preview.png");
    if (QFileInfo::exists(previewCandidate) && !QFileInfo(previewCandidate).isSymLink())
        entry.previewIcon = QIcon(previewCandidate);

    const QString metaPath = canonicalDir + QStringLiteral("/theme.json");
    QFile metaFile(metaPath);
    if (metaFile.open(QIODevice::ReadOnly)) {
        const auto doc = QJsonDocument::fromJson(metaFile.readAll());
        if (doc.isObject()) {
            const QJsonObject obj = doc.object();
            if (const QString name = obj.value(QStringLiteral("name")).toString().trimmed(); !name.isEmpty())
                entry.displayName = name;
            entry.author = obj.value(QStringLiteral("author")).toString().trimmed();
            entry.version = obj.value(QStringLiteral("version")).toString().trimmed();
            entry.description = obj.value(QStringLiteral("description")).toString().trimmed();
            entry.license = obj.value(QStringLiteral("license")).toString().trimmed();
            entry.baseStyle = obj.value(QStringLiteral("baseStyle")).toString().trimmed();
        }
    }
    return entry;
}

void AppearanceManager::reloadThemes()
{
    m_appThemes.clear();

    // System Theme (default — absence of override).
    ThemeEntry systemApp;
    systemApp.id = QStringLiteral("system");
    systemApp.displayName = QStringLiteral("System Theme (Default)");
    systemApp.source = QStringLiteral("system");
    systemApp.description = QStringLiteral("Follows your current platform appearance.");
    systemApp.isSystemDefault = true;
    m_appThemes.append(systemApp);

    // Installed KDE color schemes (lazy, optional KF6::ColorScheme).
    if (KdeColorScheme::isAvailable())
        m_appThemes.append(KdeColorScheme::listSchemes());

    // Bundled upstream-attributed preset palettes.
    m_appThemes.append(PresetCatalog::listPresets());

    // Imported QSS themes.
    QDir themesDir(themesDirectory());
    const auto themeEntries = themesDir.entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks, QDir::Name);
    for (const QFileInfo &entry : themeEntries) {
        const QString qssCandidate = entry.absoluteFilePath() + QStringLiteral("/style.qss");
        if (!QFileInfo::exists(qssCandidate) || QFileInfo(qssCandidate).isSymLink())
            continue;
        m_appThemes.append(loadQssThemeFromDir(entry.absoluteFilePath(), entry.fileName()));
    }

    // Icon themes.
    m_iconThemes.clear();
    ThemeEntry systemIcon;
    systemIcon.id = QStringLiteral("system");
    systemIcon.displayName = QStringLiteral("System Default");
    systemIcon.source = QStringLiteral("system");
    systemIcon.description = QStringLiteral("Follows your current platform icon theme.");
    systemIcon.isSystemDefault = true;
    m_iconThemes.append(systemIcon);
    m_iconThemes.append(IconThemeCatalog::discover(iconThemesDirectory(), m_systemIconSearchPaths));
}

QVector<ThemeEntry> AppearanceManager::appThemes() const
{
    return m_appThemes;
}

QVector<ThemeEntry> AppearanceManager::iconThemes() const
{
    return m_iconThemes;
}

ThemeEntry AppearanceManager::findAppTheme(const QString &id) const
{
    for (const auto &entry : m_appThemes) {
        if (entry.id == id)
            return entry;
    }
    return {};
}

ThemeEntry AppearanceManager::findIconTheme(const QString &id) const
{
    for (const auto &entry : m_iconThemes) {
        if (entry.id == id)
            return entry;
    }
    return {};
}

namespace {

const ThemeParameter *findParam(const ThemeEntry &entry, const QString &id)
{
    for (const auto &p : entry.parameters) {
        if (p.id == id)
            return &p;
    }
    return nullptr;
}

QVariant valueForParam(const ThemeEntry &entry, const QVariantMap &overrides, const QString &paramId)
{
    const ThemeParameter *p = findParam(entry, paramId);
    if (!p)
        return {};
    const QVariant raw = overrides.contains(paramId) ? overrides.value(paramId) : p->defaultValue;
    if (p->type == QStringLiteral("bool"))
        return raw.toBool();
    if (p->type == QStringLiteral("int")) {
        bool ok = false;
        const double v = raw.toDouble(&ok);
        if (!ok || !std::isfinite(v))
            return qRound(p->defaultValue.toDouble());
        return qRound(qBound(p->min, v, p->max));
    }
    if (p->type == QStringLiteral("double")) {
        bool ok = false;
        const double v = raw.toDouble(&ok);
        if (!ok || !std::isfinite(v))
            return p->defaultValue.toDouble();
        return qBound(p->min, v, p->max);
    }
    if (p->type == QStringLiteral("color")) {
        QString colorValue = raw.toString();
        if (colorValue == QStringLiteral("$system:accent")) {
            const auto palette = QApplication::palette();
            const auto accent = palette.color(QPalette::Accent).isValid()
                ? palette.color(QPalette::Accent) : palette.color(QPalette::Highlight);
            colorValue = accent.name(QColor::HexRgb);
        }
        const QColor c(colorValue);
        return c.isValid() ? c.name(QColor::HexArgb) : p->defaultValue.toString();
    }
    if (p->type == QStringLiteral("enum")) {
        const QString s = raw.toString();
        for (const auto &opt : p->options) {
            if (opt.value == s)
                return s;
        }
        return p->defaultValue.toString();
    }
    if (p->type == QStringLiteral("image")) {
        const QString path = raw.toString();
        return path.isEmpty() || !BackdropWidget::validateImageFile(path) ? QString() : path;
    }
    return raw;
}

QString resolveStringOrParam(const QString &ref, const ThemeEntry &entry, const QVariantMap &overrides)
{
    if (ref.startsWith(QStringLiteral("$param:")))
        return valueForParam(entry, overrides, ref.mid(7)).toString();
    if (ref.startsWith(QStringLiteral("$system:"))) {
        const auto palette = QApplication::palette();
        const QString role = ref.mid(8);
        if (role == QStringLiteral("window")) return palette.color(QPalette::Window).name(QColor::HexArgb);
        if (role == QStringLiteral("base")) return palette.color(QPalette::Base).name(QColor::HexArgb);
        if (role == QStringLiteral("button")) return palette.color(QPalette::Button).name(QColor::HexArgb);
        if (role == QStringLiteral("text")) return palette.color(QPalette::Text).name(QColor::HexArgb);
        if (role == QStringLiteral("accent")) {
            const auto accent = palette.color(QPalette::Accent).isValid()
                ? palette.color(QPalette::Accent) : palette.color(QPalette::Highlight);
            return accent.name(QColor::HexArgb);
        }
        if (role == QStringLiteral("highlight")) return palette.color(QPalette::Highlight).name(QColor::HexArgb);
    }
    return ref;
}

qreal resolveOpacityOrParam(const QString &ref, const ThemeEntry &entry, const QVariantMap &overrides, qreal fallback = 1.0)
{
    if (ref.isEmpty())
        return fallback;
    if (ref.startsWith(QStringLiteral("$param:"))) {
        const QString pid = ref.mid(7);
        const ThemeParameter *p = findParam(entry, pid);
        if (!p)
            return fallback;
        const double val = valueForParam(entry, overrides, pid).toDouble();
        if (p->unit == QStringLiteral("%"))
            return qBound(0.0, val / 100.0, 1.0);
        return qBound(0.0, val, 1.0);
    }
    bool ok = false;
    const double val = ref.toDouble(&ok);
    return (ok && std::isfinite(val)) ? qBound(0.0, val, 1.0) : fallback;
}

bool resolveBoolOrParam(const QString &ref, const ThemeEntry &entry, const QVariantMap &overrides, bool fallback = false)
{
    if (ref.isEmpty())
        return fallback;
    if (ref.startsWith(QStringLiteral("$param:")))
        return valueForParam(entry, overrides, ref.mid(7)).toBool();
    return ref.compare(QStringLiteral("true"), Qt::CaseInsensitive) == 0 || ref == QStringLiteral("1");
}

} // namespace

QString AppearanceManager::compositorSetupProgram(const ThemeEntry &entry) const
{
    if (entry.background.compositorMaterial != QStringLiteral("kwin-glass")
        || QGuiApplication::platformName() != QStringLiteral("wayland"))
        return {};
    const QDir bin(QCoreApplication::applicationDirPath());
    const QString program = bin.filePath(QStringLiteral("desktop-companion-glass"));
    return QFileInfo(program).isExecutable()
        && QFileInfo::exists(bin.filePath(QStringLiteral("kwin-glass.so")))
        && QFileInfo::exists(bin.filePath(QStringLiteral("kwin-glass.conf"))) ? program : QString();
}

namespace {

QDir compositorStateHome()
{
    return QDir(qEnvironmentVariable("XDG_STATE_HOME",
        QDir::home().filePath(QStringLiteral(".local/state"))));
}

#ifdef DC_HAVE_KWIN_CONFIG
bool ownsPreviewGlassModule()
{
    const QDir state(compositorStateHome().filePath(QStringLiteral("desktop-companion-preview/kwin-glass")));
    if (!QFileInfo(state.filePath(QStringLiteral("owned"))).isFile())
        return false;

    QFile recordedDigest(state.filePath(QStringLiteral("module.sha256")));
    QFile installedModule(QDir(QLibraryInfo::path(QLibraryInfo::PluginsPath))
        .filePath(QStringLiteral("kwin/effects/plugins/glass.so")));
    if (!recordedDigest.open(QIODevice::ReadOnly) || !installedModule.open(QIODevice::ReadOnly))
        return false;
    const auto expected = recordedDigest.read(128).trimmed();
    QCryptographicHash hash(QCryptographicHash::Sha256);
    return expected.size() == 64 && hash.addData(&installedModule) && hash.result().toHex() == expected;
}

bool mayEditGlassProfile(const KConfigGroup &group, bool managedInstall)
{
    const QString appId = QGuiApplication::desktopFileName();
    if (qEnvironmentVariableIsSet("DC_READ_ONLY_COMPOSITOR_PROFILE") || appId.isEmpty()
        || !group.readEntry("BlurMatching", false) || group.readEntry("WindowClasses", QString()) != appId)
        return false;

    // Preview builds can still own the installed effect. Their old restore
    // records differ, so accept them for profile editing only.
    return managedInstall || ownsPreviewGlassModule();
}
#endif

} // namespace

CompositorEffectStatus AppearanceManager::compositorEffectStatus(const QString &backend) const
{
    return queryCompositorEffectStatus(backend, false);
}

bool AppearanceManager::managesCompositorMaterial() const
{
    return QFileInfo::exists(compositorStateHome().filePath(
        QStringLiteral("desktop-companion/kwin-glass/owned")));
}

bool AppearanceManager::canCustomizeManagedCompositor() const
{
#ifdef DC_HAVE_KWIN_CONFIG
    KConfig config(QStringLiteral("kwinrc"), KConfig::SimpleConfig);
    KConfigGroup group(&config, QStringLiteral("Effect-blurplus"));
    return mayEditGlassProfile(group, managesCompositorMaterial());
#else
    return false;
#endif
}

void AppearanceManager::syncManagedCompositor()
{
#ifdef DC_HAVE_KWIN_CONFIG
    const auto entry = findAppTheme(m_active.appThemeId);
    if (entry.background.compositorMaterial != QStringLiteral("kwin-glass"))
        return;

    KConfig config(QStringLiteral("kwinrc"), KConfig::SimpleConfig);
    KConfigGroup group(&config, QStringLiteral("Effect-blurplus"));
    if (!mayEditGlassProfile(group, managesCompositorMaterial()))
        return;

    struct Range { const char *key; double minimum; double maximum; double scale; };
    static constexpr Range ranges[] = {
        {"Saturation", 0, 2, 0.01}, {"Brightness", 0, 2, 0.01}, {"Contrast", 0, 2, 0.01},
        {"BlurStrength", 1, 15, 1}, {"RefractionStrength", 0, 20, 0.2},
        {"RefractionEdgeSize", 0, 20, 0.1}, {"RefractionRGBFringing", 0, 20, 0.2},
        {"TopCornerRadius", 0, 36, 1}, {"BottomCornerRadius", 0, 36, 1},
    };
    bool changed = false;
    for (const auto &range : ranges) {
        const auto id = entry.background.compositorBindings.value(QString::fromLatin1(range.key));
        const auto *parameter = findParam(entry, id);
        if (!parameter)
            continue;
        const double value = parameterDependenciesMet(entry, *parameter)
            ? effectiveParamValue(entry, id).toDouble() * range.scale : 0.0;
        const double bounded = qBound(range.minimum, value, range.maximum);
        if (group.readEntry(range.key, -1.0) != bounded) {
            group.writeEntry(range.key, bounded);
            changed = true;
        }
    }

    const auto overrides = m_active.overridesForTheme(entry.id);
    QColor tint(resolveStringOrParam(entry.background.tintRef, entry, overrides));
    if (tint.isValid()) {
        tint.setAlphaF(resolveOpacityOrParam(entry.background.tintAmountRef, entry, overrides, 0.0));
        const auto argb = tint.name(QColor::HexArgb);
        if (group.readEntry("TintColor", QString()) != argb) {
            group.writeEntry("TintColor", argb);
            changed = true;
        }
    }
    if (!changed || !config.syncNow())
        return;

    auto message = QDBusMessage::createMethodCall(QStringLiteral("org.kde.KWin"),
        QStringLiteral("/Effects"), QStringLiteral("org.kde.kwin.Effects"), QStringLiteral("reconfigureEffect"));
    message << QStringLiteral("glass");
    QDBusConnection::sessionBus().asyncCall(message);
#endif
}

bool AppearanceManager::parameterDependenciesMet(const ThemeEntry &entry, const ThemeParameter &parameter) const
{
    if (parameter.requiresThemeForeground && accessibleTextEnabled())
        return false;
    if (!parameter.controlColorRole.isEmpty() && parameter.controlColorSlot == ControlColorSlot::Focus
        && m_accessibility.value("alwaysFocus").toBool())
        return false;
    if (!parameter.enabledBy.isEmpty()) {
        const auto value = effectiveParamValue(entry, parameter.enabledBy);
        if (parameter.enabledByValue.isEmpty() ? !value.toBool() : value.toString() != parameter.enabledByValue)
            return false;
    }
    if (parameter.activeWhenAny.isEmpty())
        return true;
    for (const auto &dependency : parameter.activeWhenAny)
        if (effectiveParamValue(entry, dependency).toDouble() > 0.0)
            return true;
    return false;
}

QVariant AppearanceManager::effectiveParamValue(const ThemeEntry &entry, const QString &paramId) const
{
    return valueForParam(entry, m_active.overridesForTheme(entry.id), paramId);
}

QString AppearanceManager::resolveQssParameters(const QString &qss, const ThemeEntry &entry, const QVariantMap &overrides, QString *errorOut)
{
    static const QRegularExpression tokenRe(QStringLiteral(R"(/\*@param:([A-Za-z_][A-Za-z0-9_]*)\*/)"));
    static const QRegularExpression safeEnumRe(QStringLiteral("^[A-Za-z0-9_-]+$"));
    QString out;
    out.reserve(qss.size());
    int last = 0;
    auto it = tokenRe.globalMatch(qss);
    while (it.hasNext()) {
        const auto m = it.next();
        out += qss.mid(last, m.capturedStart() - last);
        last = m.capturedEnd();
        const QString pid = m.captured(1);
        const ThemeParameter *p = findParam(entry, pid);
        if (!p) {
            if (errorOut)
                *errorOut = QStringLiteral("Unknown stylesheet parameter '%1'.").arg(pid);
            return {};
        }
        const QVariant v = valueForParam(entry, overrides, pid);
        if (p->type == QStringLiteral("bool")) {
            out += v.toBool() ? QStringLiteral("1") : QStringLiteral("0");
        } else if (p->type == QStringLiteral("int")) {
            out += QString::number(v.toInt());
        } else if (p->type == QStringLiteral("double")) {
            out += QString::number(v.toDouble(), 'f', 3);
        } else if (p->type == QStringLiteral("color")) {
            const QColor c(v.toString());
            if (!c.isValid()) {
                if (errorOut)
                    *errorOut = QStringLiteral("Invalid color parameter '%1'.").arg(pid);
                return {};
            }
            out += c.name(QColor::HexRgb);
        } else if (p->type == QStringLiteral("enum")) {
            const QString s = v.toString();
            if (!safeEnumRe.match(s).hasMatch()) {
                if (errorOut)
                    *errorOut = QStringLiteral("Unsafe enum value for parameter '%1'.").arg(pid);
                return {};
            }
            out += s;
        } else if (p->type == QStringLiteral("image")) {
            const QString path = v.toString();
            out += path.isEmpty() ? QStringLiteral("none") : QStringLiteral("url(\"%1\")").arg(path);
        }
    }
    out += qss.mid(last);
    return out;
}

ResolvedBackground AppearanceManager::resolvedBackground() const
{
    ResolvedBackground bg;
    if (m_active.appThemeId.isEmpty() || m_active.appThemeId == QStringLiteral("system"))
        return bg;
    const ThemeEntry entry = findAppTheme(m_active.appThemeId);
    if (!entry.background.enabled)
        return bg;

    const QVariantMap overrides = m_active.overridesForTheme(entry.id);
    const QString imgPath = resolveStringOrParam(entry.background.imageRef, entry, overrides);
    bg.enabled = true;
    bg.opacity = resolveOpacityOrParam(entry.background.opacityRef, entry, overrides, 1.0);
    bg.controlOpacity = resolveOpacityOrParam(entry.background.controlOpacityRef, entry, overrides,
                                               entry.background.controlOpacity);
    bg.blurRadius = qRound(resolveStringOrParam(entry.background.blurRef, entry, overrides).toDouble());
    const QString cornerRadius = resolveStringOrParam(entry.background.cornerRadiusRef, entry, overrides);
    bg.cornerRadius = qBound(0.0, cornerRadius.isEmpty() ? entry.background.cornerRadius : cornerRadius.toDouble(), 36.0);
    bg.compositorOwnsMaterial = !entry.background.compositorMaterial.isEmpty();
    if (bg.compositorOwnsMaterial) {
        const auto foreground = materialForeground();
        bg.readabilityColor = qGray(foreground.rgb()) > 127 ? QColor(Qt::black) : QColor(Qt::white);
        // The client cannot inspect the compositor's backdrop luminance. Keep
        // enough neutral coverage for the chosen foreground over bright content.
        const auto minimumOpacity = accessibleTextEnabled()
            ? (m_accessibility.value("contrastLevel").toInt() == 2 ? 0.91 : 0.83) : 0.0;
        bg.readabilityOpacity = qMax(bg.opacity, minimumOpacity);
    }
    if (m_accessibility.value("reduceTransparency").toBool()) {
        const auto reduction = qBound(0, m_accessibility.value("transparency", 100).toInt(), 100) / 100.0;
        if (bg.compositorOwnsMaterial)
            bg.readabilityOpacity += qMax(0.0, 0.96 - bg.readabilityOpacity) * reduction;
        else
            bg.opacity += (1.0 - bg.opacity) * reduction;
    }
    bg.paintDecorativeEdge = !bg.compositorOwnsMaterial
        && entry.background.edgeMode != QStringLiteral("transmitted");
    bg.scale = resolveStringOrParam(entry.background.scaleRef, entry, overrides);
    if (bg.scale.isEmpty())
        bg.scale = QStringLiteral("cover");
    bg.alignment = entry.background.alignment.isEmpty() ? QStringLiteral("center") : entry.background.alignment;

    if (!imgPath.isEmpty() && BackdropWidget::validateImageFile(imgPath)) {
        bg.type = QStringLiteral("image");
        bg.imagePath = imgPath;
        return bg;
    }

    bg.type = entry.background.type;
    bg.angle = entry.background.angle;
    if (bg.type == QStringLiteral("solid")) {
        bg.solidColor = QColor(resolveStringOrParam(entry.background.colorRef, entry, overrides));
        if (!bg.solidColor.isValid())
            bg.solidColor = m_app.palette().color(QPalette::Window);
        const QColor tint(resolveStringOrParam(entry.background.tintRef, entry, overrides));
        if (tint.isValid()) {
            const qreal mix = resolveOpacityOrParam(entry.background.tintAmountRef, entry, overrides, 0.0);
            const QColor base = bg.solidColor;
            bg.solidColor = QColor::fromRgbF(
                base.redF() * (1.0 - mix) + tint.redF() * mix,
                base.greenF() * (1.0 - mix) + tint.greenF() * mix,
                base.blueF() * (1.0 - mix) + tint.blueF() * mix);
        }
        bg.glossIntensity = resolveOpacityOrParam(entry.background.sheenRef, entry, overrides, 0.0);
        bg.specularColor = entry.background.specularColor;
    }
    for (const auto &s : entry.background.stops) {
        const QColor c(resolveStringOrParam(s.colorRef, entry, overrides));
        if (c.isValid())
            bg.stops.append({s.pos, c});
    }
    return bg;
}

bool AppearanceManager::resolvedTranslucentWindow() const
{
    if (m_active.appThemeId.isEmpty() || m_active.appThemeId == QStringLiteral("system"))
        return false;
    const ThemeEntry entry = findAppTheme(m_active.appThemeId);
    if (!entry.windowEffects.enabled)
        return false;
    return resolveBoolOrParam(entry.windowEffects.translucentRef, entry, m_active.overridesForTheme(entry.id), false);
}

bool AppearanceManager::resolvedBlurBehind() const
{
    if (m_active.appThemeId.isEmpty() || m_active.appThemeId == QStringLiteral("system"))
        return false;
    const ThemeEntry entry = findAppTheme(m_active.appThemeId);
    if (!entry.windowEffects.enabled)
        return false;
    return resolveBoolOrParam(entry.windowEffects.blurBehindRef, entry, m_active.overridesForTheme(entry.id), false);
}

bool AppearanceManager::resolvedClientSideDecoration() const
{
    if (m_active.appThemeId.isEmpty() || m_active.appThemeId == QStringLiteral("system"))
        return false;
    const ThemeEntry entry = findAppTheme(m_active.appThemeId);
    return entry.windowEffects.enabled && entry.windowEffects.clientSideDecoration;
}

bool AppearanceManager::persistThemeOptions(const QString &themeId, const QVariantMap &overrides, QString *errorOut)
{
    if (findAppTheme(themeId).id.isEmpty()) {
        if (errorOut)
            *errorOut = QStringLiteral("Theme '%1' is no longer available.").arg(themeId);
        return false;
    }
    const QString iniPath = settingsFilePath();
    std::unique_ptr<QSettings> settings = iniPath.isEmpty()
        ? std::make_unique<QSettings>()
        : std::make_unique<QSettings>(iniPath, QSettings::IniFormat);
    settings->beginGroup(QStringLiteral("paramOverrides"));
    const auto key = QString::fromUtf8(QUrl::toPercentEncoding(themeId));
    settings->remove(key);
    if (!overrides.isEmpty()) {
        settings->beginGroup(key);
        for (auto it = overrides.cbegin(); it != overrides.cend(); ++it)
            settings->setValue(it.key(), it.value());
        settings->endGroup();
    }
    settings->endGroup();
    settings->sync();
    if (settings->status() != QSettings::NoError) {
        if (errorOut)
            *errorOut = QStringLiteral("Theme options could not be saved.");
        return false;
    }
    if (overrides.isEmpty())
        m_saved.paramOverrides.remove(themeId);
    else
        m_saved.paramOverrides.insert(themeId, overrides);
    return true;
}

QString AppearanceManager::sanitizeStylesheet(const QString &qss, const QString &themeRoot, QString *errorOut)
{
    if (qss.toUtf8().size() > kMaxStylesheetBytes) {
        if (errorOut)
            *errorOut = QStringLiteral("Stylesheet exceeds the 1 MB safety limit.");
        return {};
    }

    const QString canonicalRoot = QFileInfo(themeRoot).canonicalFilePath();
    if (canonicalRoot.isEmpty()) {
        if (errorOut)
            *errorOut = QStringLiteral("Theme directory could not be resolved.");
        return {};
    }

    static const QRegularExpression urlRe(QStringLiteral(R"(url\(\s*(['"]?)([^'")]+)\1\s*\))"),
                                          QRegularExpression::CaseInsensitiveOption);
    QString result;
    result.reserve(qss.size());
    int lastPos = 0;

    auto it = urlRe.globalMatch(qss);
    while (it.hasNext()) {
        const auto match = it.next();
        result += qss.mid(lastPos, match.capturedStart() - lastPos);
        lastPos = match.capturedEnd();

        const QString rawTarget = match.captured(2).trimmed();
        if (rawTarget.startsWith(QStringLiteral("http:"), Qt::CaseInsensitive)
            || rawTarget.startsWith(QStringLiteral("https:"), Qt::CaseInsensitive)
            || rawTarget.startsWith(QStringLiteral("ftp:"), Qt::CaseInsensitive)
            || rawTarget.startsWith(QStringLiteral("//"))) {
            result += QStringLiteral("none");
            continue;
        }
        if (rawTarget.startsWith(QStringLiteral(":/"))) {
            result += match.captured(0);
            continue;
        }

        const QString candidate = QDir::isAbsolutePath(rawTarget)
            ? rawTarget
            : QDir(canonicalRoot).filePath(rawTarget);
        const QFileInfo fi(candidate);
        const QString resolved = fi.canonicalFilePath();
        if (!fi.isSymLink() && !resolved.isEmpty() && resolved.startsWith(canonicalRoot + u'/')) {
            result += QStringLiteral("url(\"%1\")").arg(resolved);
        } else {
            result += QStringLiteral("none");
        }
    }
    result += qss.mid(lastPos);
    return result;
}

void AppearanceManager::setBaseStyle(const QString &key, const QString &widgetStyle, const ThemeWidgetMaterial &material)
{
    const QString effectiveWidgetStyle = material.enabled
        ? QStringLiteral("material")
        : (widgetStyle.compare(QStringLiteral("modern"), Qt::CaseInsensitive) == 0
               ? QStringLiteral("modern")
               : QStringLiteral("native"));
    const auto scale = m_app.property("dcUiScale");
    const bool metricsOverride = (scale.isValid() && scale.toReal() != 1.0)
        || m_app.property("dcIconScale").toReal() > 1.0 || m_app.property("dcDifferentiate").toBool();
    if (key.compare(m_styleKey, Qt::CaseInsensitive) == 0
        && effectiveWidgetStyle == m_widgetStyleKey
        && bool(m_materialStyle) == material.enabled
        && m_accessibleStyle == metricsOverride)
        return;

    QStyle *base = QStyleFactory::create(key);
    if (!base && (material.enabled || effectiveWidgetStyle == QStringLiteral("modern")))
        base = QStyleFactory::create(QStringLiteral("Fusion"));
    if (!base)
        return;

    MaterialStyle *materialProxy = nullptr;
    QStyle *style = base;
    if (material.enabled) {
        materialProxy = new MaterialStyle(base);
        materialProxy->setPreferredGuiGpu(m_guiGpuId);
        connect(materialProxy->opticalTiles(), &OpticalTiles::statusChanged, this, [this, materialProxy] {
            if (m_materialStyle == materialProxy) {
                m_lastGuiGpuStatus = materialProxy->guiGpuStatus();
                emit guiGpuChanged();
            }
        });
        style = materialProxy;
    } else if (effectiveWidgetStyle == QStringLiteral("modern")) {
        auto *modern = new ModernWidgetStyle(base);
        modern->setObjectName(QStringLiteral("modern"));
        style = modern;
    }
    if (metricsOverride) {
        auto *accessible = new AccessibilityStyle(style);
        accessible->setObjectName(style->objectName().isEmpty() ? key : style->objectName());
        style = accessible;
    }
    m_app.setStyleSheet({});
    m_app.setStyle(style);
    m_accessibleStyle = metricsOverride;
    m_materialStyle = materialProxy;
    m_styleKey = key;
    m_widgetStyleKey = effectiveWidgetStyle;
    m_styleOverridden = material.enabled
        || effectiveWidgetStyle != QStringLiteral("native")
        || key.compare(m_systemStyleName, Qt::CaseInsensitive) != 0;
}

void AppearanceManager::clearAppThemeOverride()
{
    if (!m_appThemeOverridden)
        return;
    m_suppressPlatformEvent = true;
    m_app.setStyleSheet(QString());
    if (m_kdeSchemeActive) {
        KdeColorScheme::clearOverride();
        m_kdeSchemeActive = false;
    }
    if (m_styleOverridden)
        setBaseStyle(m_systemStyleName);
    // Empty QPalette clears any explicit override so Qt re-queries the live platform palette.
    m_app.setPalette(QPalette());
    m_suppressPlatformEvent = false;
    m_appThemeOverridden = false;
}

void AppearanceManager::clearIconThemeOverride()
{
    DesktopIcon::setUseBundledLucide(false);
    if (!m_iconThemeOverridden)
        return;
    m_suppressPlatformEvent = true;
    // Clearing theme name with empty QString restores platform-managed icon resolution.
    QIcon::setThemeSearchPaths(m_systemIconSearchPaths);
    QIcon::setThemeName(QString());
    m_suppressPlatformEvent = false;
    m_iconThemeOverridden = false;
}

bool AppearanceManager::applyInternal(const AppearanceSelection &selection, QString *errorOut)
{
    if (!selection.appThemeId.isEmpty() && selection.appThemeId != QStringLiteral("system")
        && findAppTheme(selection.appThemeId).id.isEmpty()) {
        if (errorOut)
            *errorOut = QStringLiteral("Application theme '%1' was not found.").arg(selection.appThemeId);
        return false;
    }
    if (selection.iconThemeId != QStringLiteral("system") && !selection.iconThemeId.isEmpty()
        && findIconTheme(selection.iconThemeId).id.isEmpty()) {
        if (errorOut)
            *errorOut = QStringLiteral("Selected icon theme '%1' was not found.").arg(selection.iconThemeId);
        return false;
    }
    const auto selectedTheme = findAppTheme(selection.appThemeId);
    const auto backend = selectedTheme.background.compositorMaterial;
    if (!backend.isEmpty() && selection.appThemeId != m_active.appThemeId
        && !compositorMaterialAvailable(backend)) {
        if (errorOut)
            *errorOut = backendUnavailableMessage(selectedTheme);
        return false;
    }

    m_suppressPlatformEvent = true;

    // 1. Application Theme
    if (selection.appThemeId.isEmpty() || selection.appThemeId == QStringLiteral("system")) {
        clearAppThemeOverride();
    } else if (selection.appThemeId.startsWith(QStringLiteral("kde:"))) {
        const QString schemeId = selection.appThemeId.mid(4);
        // Clean prior stylesheet / style override before activating KDE scheme.
        m_app.setStyleSheet(QString());
        if (m_styleOverridden)
            setBaseStyle(m_systemStyleName);
        if (!KdeColorScheme::activateScheme(schemeId)) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = QStringLiteral("KDE color scheme '%1' could not be activated.").arg(schemeId);
            return false;
        }
        m_kdeSchemeActive = true;
        m_appThemeOverridden = true;
    } else if (selection.appThemeId.startsWith(QStringLiteral("preset:"))) {
        const ThemeEntry found = findAppTheme(selection.appThemeId);
        QPalette presetPalette;
        if (!found.followsSystemPalette && !PresetCatalog::buildPalette(selection.appThemeId, &presetPalette)) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = QStringLiteral("Preset theme '%1' was not found.").arg(selection.appThemeId);
            return false;
        }
        QString stylesheet;
        if (!found.qssResource.isEmpty()) {
            QFile qssFile(found.qssResource);
            if (!found.qssResource.startsWith(QStringLiteral(":/theme-presets/"))
                || !qssFile.open(QIODevice::ReadOnly) || qssFile.size() > kMaxStylesheetBytes) {
                m_suppressPlatformEvent = false;
                if (errorOut)
                    *errorOut = QStringLiteral("Stylesheet for '%1' is missing or invalid.").arg(found.displayName);
                return false;
            }
            QString paramError;
            stylesheet = resolveQssParameters(
                QString::fromUtf8(qssFile.readAll()), found, selection.overridesForTheme(found.id), &paramError);
            if (!paramError.isEmpty()) {
                m_suppressPlatformEvent = false;
                if (errorOut)
                    *errorOut = paramError;
                return false;
            }
        }
        if (m_kdeSchemeActive) {
            KdeColorScheme::clearOverride();
            m_kdeSchemeActive = false;
        }
        const bool systemStyle = found.baseStyle.compare(QStringLiteral("system"), Qt::CaseInsensitive) == 0;
        QString target = found.baseStyle.isEmpty() ? QStringLiteral("Fusion") : found.baseStyle;
        if (systemStyle)
            target = m_systemStyleName;
        else if (!QStyleFactory::keys().contains(target, Qt::CaseInsensitive))
            target = QStringLiteral("Fusion");
        setBaseStyle(target, found.widgetStyle, found.widgetMaterial);
        if (selection.appThemeId != m_active.appThemeId || !m_appThemeOverridden) {
            if (found.followsSystemPalette)
                m_app.setPalette(QPalette());
            else
                m_app.setPalette(presetPalette);
        }
        if (m_app.styleSheet() != stylesheet)
            m_app.setStyleSheet(stylesheet);
        m_appThemeOverridden = true;
    } else if (selection.appThemeId.startsWith(QStringLiteral("qss:"))) {
        const ThemeEntry found = findAppTheme(selection.appThemeId);
        if (found.id.isEmpty()) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = QStringLiteral("Imported theme '%1' was not found.").arg(selection.appThemeId);
            return false;
        }
        QFile qssFile(found.path);
        if (!qssFile.open(QIODevice::ReadOnly) || qssFile.size() > kMaxStylesheetBytes) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = QStringLiteral("Stylesheet for '%1' could not be read or exceeds 1 MB.").arg(found.displayName);
            return false;
        }
        QString paramError;
        const QString resolvedQss = resolveQssParameters(
            QString::fromUtf8(qssFile.readAll()), found, selection.overridesForTheme(found.id), &paramError);
        if (!paramError.isEmpty()) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = paramError;
            return false;
        }
        QString sanitizeError;
        const QString themeRoot = QFileInfo(found.path).absolutePath();
        const QString safeQss = sanitizeStylesheet(resolvedQss, themeRoot, &sanitizeError);
        if (!sanitizeError.isEmpty()) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = sanitizeError;
            return false;
        }
        if (m_kdeSchemeActive) {
            KdeColorScheme::clearOverride();
            m_kdeSchemeActive = false;
        }
        QString targetStyle = QStringLiteral("Fusion");
        if (!found.baseStyle.isEmpty()) {
            if (found.baseStyle.compare(QStringLiteral("system"), Qt::CaseInsensitive) == 0) {
                targetStyle = m_systemStyleName;
            } else {
                for (const QString &key : QStyleFactory::keys()) {
                    if (key.compare(found.baseStyle, Qt::CaseInsensitive) == 0) {
                        targetStyle = key;
                        break;
                    }
                }
            }
        }
        setBaseStyle(targetStyle);
        m_app.setPalette(QPalette());
        m_app.setStyleSheet(safeQss);
        m_appThemeOverridden = true;
    }

    // 2. Icon Theme (independent from Application Theme)
    if (selection.iconThemeId.isEmpty() || selection.iconThemeId == QStringLiteral("system")) {
        clearIconThemeOverride();
    } else if (selection.iconThemeId == QStringLiteral("lucide")) {
        DesktopIcon::setUseBundledLucide(true);
        m_iconThemeOverridden = true;
    } else if (selection.iconThemeId.startsWith(QStringLiteral("icon:"))) {
        const ThemeEntry foundIcon = findIconTheme(selection.iconThemeId);
        if (foundIcon.id.isEmpty()) {
            m_suppressPlatformEvent = false;
            if (errorOut)
                *errorOut = QStringLiteral("Selected icon theme '%1' was not found.").arg(selection.iconThemeId);
            return false;
        }
        DesktopIcon::setUseBundledLucide(false);
        QStringList searchPaths = m_systemIconSearchPaths;
        if (!foundIcon.searchPath.isEmpty() && !searchPaths.contains(foundIcon.searchPath))
            searchPaths.prepend(foundIcon.searchPath);
        QIcon::setThemeSearchPaths(searchPaths);
        QIcon::setThemeName(selection.iconThemeId.mid(5));
        m_iconThemeOverridden = true;
    }

    m_suppressPlatformEvent = false;
    const bool appearanceChangedForWidgets = selection.appThemeId != m_active.appThemeId
        || selection.iconThemeId != m_active.iconThemeId;
    if (selection.appThemeId != m_active.appThemeId) {
        m_basePalette = m_app.palette();
        m_paletteModified = false;
    }
    m_active = selection;
    applyAccessibility();
    if (backend.isEmpty()) {
        m_materialBackendMonitor.stop();
        m_compositorUpdate.stop();
    } else {
        if (!m_materialBackendMonitor.isActive())
            m_materialBackendMonitor.start();
        m_compositorUpdate.start();
    }
    if (appearanceChangedForWidgets)
        emit appearanceChanged();
    emit effectsChanged();
    return true;
}

void AppearanceManager::applyWidgetMaterial()
{
    if (m_materialStyle) {
        const auto entry = findAppTheme(m_active.appThemeId);
        auto material = entry.widgetMaterial;
        const QString materialRadius = resolveStringOrParam(
            material.cornerRadiusRef, entry, m_active.overridesForTheme(entry.id));
        if (!materialRadius.isEmpty())
            material.cornerRadius = qBound(0.0, materialRadius.toDouble(), 36.0);
        material.inputOpacity = resolveOpacityOrParam(material.inputOpacityRef, entry,
            m_active.overridesForTheme(entry.id), material.inputOpacity);
        const auto lightAngleParameter = material.lightAngleRef.startsWith(QStringLiteral("$param:"))
            ? findParam(entry, material.lightAngleRef.mid(7)) : nullptr;
        if (!lightAngleParameter || parameterDependenciesMet(entry, *lightAngleParameter))
            material.lightAngle = qBound(0.0, resolveStringOrParam(material.lightAngleRef, entry,
                m_active.overridesForTheme(entry.id)).toDouble(), 360.0);

        material.specular = resolveOpacityOrParam(material.specularRef, entry,
            m_active.overridesForTheme(entry.id), resolvedBackground().glossIntensity);
        const auto overrides = m_active.overridesForTheme(entry.id);
        material.highlightSpread = resolveOpacityOrParam(material.highlightSpreadRef, entry, overrides, material.highlightSpread);
        material.edgeShade = resolveOpacityOrParam(material.edgeShadeRef, entry, overrides, material.edgeShade);
        for (auto &role : material.roles) {
            role.enabled = resolveBoolOrParam(role.enabledRef, entry, overrides);
            role.opacity = resolveOpacityOrParam(role.opacityRef, entry, overrides, resolvedBackground().controlOpacity);
            if (!role.radiusRef.isEmpty())
                role.radius = qBound(0.0, resolveStringOrParam(role.radiusRef, entry, overrides).toDouble(), 36.0);
            role.finish = resolveStringOrParam(role.finishRef, entry, overrides);
        }
        QSet<QString> elementRoles;
        const int deficiency = m_accessibility.value("colorVision").toInt();
        const qreal correction = m_accessibility.value("correction", 100).toInt() / 100.0;
        for (const auto &parameter : entry.parameters) {
            if (!parameter.elementResponseRole.isEmpty()) {
                const auto value = valueForParam(entry, overrides, parameter.id).toInt();
                if (value >= 0)
                    material.responses[parameter.elementResponseRole].insert(parameter.elementResponse, value / 100.0);
            }
            if (parameter.controlColorRole.isEmpty())
                continue;
            elementRoles.insert(parameter.controlColorRole);
            if (!parameterDependenciesMet(entry, parameter))
                continue;
            const auto color = QColor(valueForParam(entry, overrides, parameter.id).toString());
            if (color.isValid()) {
                const auto corrected = DesktopIcon::correctedColor(color, deficiency, correction);
                material.colors[parameter.controlColorRole].insert(parameter.controlColorSlot,
                    {corrected, parameter.id});
            }
        }
        for (const auto &role : elementRoles) {
            for (const auto state : elementStates) {
                for (const auto channel : elementChannels) {
                    const auto key = elementStateKey(role, state, channel);
                    const QColor value(overrides.value(key).toString());
                    if (value.isValid())
                        material.stateColors.insert(key, {DesktopIcon::correctedColor(value, deficiency, correction), key});
                }
            }
        }
        const auto contrastLevel = m_accessibility.value("contrastLevel").toInt();
        m_materialStyle->setAccessibleContrast(accessibleTextEnabled() ? (contrastLevel == 2 ? 7.0 : 4.5) : 0.0);
        material.pressResponse = resolveOpacityOrParam(material.pressResponseRef, entry, overrides, material.hoverResponse);
        const QString hoverResponse = resolveStringOrParam(material.hoverResponseRef, entry,
            m_active.overridesForTheme(entry.id));
        m_materialStyle->setMaterial(material, resolvedBackground(),
            resolveStringOrParam(entry.widgetMaterial.rendererRef, entry, m_active.overridesForTheme(entry.id)),
            resolveOpacityOrParam(entry.widgetMaterial.edgeGlossRef, entry,
                                  m_active.overridesForTheme(entry.id), 1.0),
            qBound(0.0, hoverResponse.isEmpty() ? material.hoverResponse : hoverResponse.toDouble() / 100.0, 1.0));
        for (auto *window : QApplication::topLevelWidgets()) {
            if (window->isVisible())
                window->update();
        }
    }
}

bool AppearanceManager::importPreferences(const QString &path, QString *error)
{
    const auto fail = [error](const QString &message) {
        if (error)
            *error = message;
        return false;
    };
    if (!QFileInfo(path).isFile() || QFileInfo(path).size() > 1024 * 1024)
        return fail(tr("Choose an appearance INI file smaller than 1 MB."));

    reloadThemes();
    QSettings source(path, QSettings::IniFormat);
    const auto targetPath = settingsFilePath();
    if (targetPath.isEmpty() || QFileInfo(path).canonicalFilePath() == QFileInfo(targetPath).canonicalFilePath())
        return fail(tr("Choose an appearance file outside the active profile."));

    QVariantMap imported;
    const QHash<QString, QPair<int, int>> accessibility{
        {"uiScale", {75, 200}}, {"textScale", {75, 200}}, {"accessibleText", {0, 1}},
        {"contrastLevel", {0, 2}}, {"differentiate", {0, 1}}, {"alwaysFocus", {0, 1}},
        {"colorVision", {0, 4}}, {"correction", {0, 100}}, {"reduceMotion", {0, 1}},
        {"reduceTransparency", {0, 1}}, {"transparency", {0, 100}},
    };
    for (const auto &key : source.allKeys()) {
        const auto value = source.value(key);
        bool valid = false;
        if (key == QLatin1String(kKeyAppTheme))
            valid = !findAppTheme(value.toString()).id.isEmpty();
        else if (key == QLatin1String(kKeyIconTheme))
            valid = !findIconTheme(value.toString()).id.isEmpty();
        else if (key.startsWith(QStringLiteral("accessibility/"))) {
            const auto range = accessibility.constFind(key.mid(14));
            bool number = false;
            int numeric = value.toInt(&number);
            if (value.toString() == QStringLiteral("true") || value.toString() == QStringLiteral("false")) {
                numeric = value.toBool() ? 1 : 0;
                number = true;
            }
            valid = number && range != accessibility.cend() && numeric >= range->first && numeric <= range->second;
        } else if (key.startsWith(QStringLiteral("paramOverrides/"))) {
            const auto parts = key.split(u'/');
            if (parts.size() == 3) {
                const auto theme = findAppTheme(QUrl::fromPercentEncoding(parts.at(1).toUtf8()));
                const auto id = parts.at(2);
                if (const auto *parameter = findParam(theme, id)) {
                    if (parameter->type == QStringLiteral("color"))
                        valid = QColor(value.toString()).isValid()
                            || (!parameter->controlColorRole.isEmpty() && value.toString() == QStringLiteral("inherit"));
                    else if (parameter->type == QStringLiteral("bool"))
                        valid = QStringList{"false", "true", "0", "1"}.contains(value.toString());
                    else if (parameter->type == QStringLiteral("enum"))
                        valid = std::ranges::any_of(parameter->options,
                            [&](const auto &option) { return option.value == value.toString(); });
                    else if (parameter->type == QStringLiteral("int") || parameter->type == QStringLiteral("double")) {
                        bool number = false;
                        const double numeric = value.toDouble(&number);
                        valid = number && std::isfinite(numeric) && numeric >= parameter->min && numeric <= parameter->max
                            && (parameter->type != QStringLiteral("int") || std::floor(numeric) == numeric);
                    }
                } else if (id.startsWith(QStringLiteral("element_")) && QColor(value.toString()).isValid()) {
                    for (const auto &parameter : theme.parameters) {
                        if (parameter.controlColorRole.isEmpty())
                            continue;
                        for (const auto state : elementStates)
                            for (const auto channel : elementChannels)
                                valid |= id == elementStateKey(parameter.controlColorRole, state, channel);
                    }
                }
            }
        } else {
            continue;
        }
        if (!valid)
            return fail(tr("Invalid or unavailable appearance setting %1.").arg(key));
        imported.insert(key, value);
    }
    if (source.status() != QSettings::NoError || imported.isEmpty())
        return fail(tr("The file contains no readable appearance settings."));
    QSettings destination(targetPath, QSettings::IniFormat);
    destination.setAtomicSyncRequired(true);
    for (auto it = imported.cbegin(); it != imported.cend(); ++it)
        destination.setValue(it.key(), it.value());
    destination.sync();
    return destination.status() == QSettings::NoError || fail(tr("Could not save the appearance settings."));
}

void AppearanceManager::applySaved(bool safeMode)
{
    if (safeMode)
        return;

    const QString iniPath = settingsFilePath();
    std::unique_ptr<QSettings> settings = iniPath.isEmpty()
        ? std::make_unique<QSettings>()
        : std::make_unique<QSettings>(iniPath, QSettings::IniFormat);

    m_guiGpuId = settings->value(QStringLiteral("rendering/guiGpu"), QString()).toString().trimmed();

    AppearanceSelection saved;
    saved.appThemeId = settings->value(QLatin1String(kKeyAppTheme), QStringLiteral("system")).toString();
    saved.iconThemeId = settings->value(QLatin1String(kKeyIconTheme), QStringLiteral("system")).toString();
    settings->beginGroup(QStringLiteral("paramOverrides"));
    for (const QString &themeKey : settings->childGroups()) {
        settings->beginGroup(themeKey);
        QVariantMap map;
        for (const QString &paramKey : settings->childKeys())
            map.insert(paramKey, settings->value(paramKey));
        settings->endGroup();
        if (!map.isEmpty())
            saved.paramOverrides.insert(QUrl::fromPercentEncoding(themeKey.toUtf8()), map);
    }
    settings->endGroup();
    m_saved = saved;

    // Strict startup no-op guarantee when both selections follow System Default.
    if (saved.appThemeId == QStringLiteral("system") && saved.iconThemeId == QStringLiteral("system")) {
        m_active = saved;
        return;
    }

    reloadThemes();
    QString err;
    if (!applyInternal(saved, &err)) {
        qWarning().noquote() << "Saved appearance could not be applied:" << err;
        const auto entry = findAppTheme(saved.appThemeId);
        if (!entry.background.compositorMaterial.isEmpty()) {
            QTimer::singleShot(0, this, [this, err] {
                emit materialBackendUnavailable(err);
            });
        }
        clearAppThemeOverride();
        clearIconThemeOverride();
        m_active = AppearanceSelection{};
        m_active.paramOverrides = saved.paramOverrides;
        m_saved = m_active;
        emit appearanceChanged();
    }
}

bool AppearanceManager::preview(const AppearanceSelection &selection, QString *errorOut)
{
    return applyInternal(selection, errorOut);
}

bool AppearanceManager::commit(const AppearanceSelection &selection, QString *errorOut)
{
    if (!applyInternal(selection, errorOut))
        return false;
    if (findAppTheme(selection.appThemeId).background.compositorMaterial.isEmpty()
        && !releaseManagedCompositor(errorOut)) {
        revertPreview();
        return false;
    }
    m_saved = selection;
    const QString iniPath = settingsFilePath();
    std::unique_ptr<QSettings> settings = iniPath.isEmpty()
        ? std::make_unique<QSettings>()
        : std::make_unique<QSettings>(iniPath, QSettings::IniFormat);
    settings->setValue(QLatin1String(kKeyAppTheme), m_saved.appThemeId);
    settings->setValue(QLatin1String(kKeyIconTheme), m_saved.iconThemeId);
    settings->remove(QStringLiteral("paramOverrides"));
    settings->beginGroup(QStringLiteral("paramOverrides"));
    for (auto it = m_saved.paramOverrides.cbegin(); it != m_saved.paramOverrides.cend(); ++it) {
        if (it.value().isEmpty())
            continue;
        settings->beginGroup(QString::fromUtf8(QUrl::toPercentEncoding(it.key())));
        for (auto pit = it.value().cbegin(); pit != it.value().cend(); ++pit)
            settings->setValue(pit.key(), pit.value());
        settings->endGroup();
    }
    settings->endGroup();
    return true;
}

void AppearanceManager::revertPreview()
{
    QString err;
    if (!applyInternal(m_saved, &err)) {
        clearAppThemeOverride();
        clearIconThemeOverride();
        m_active = AppearanceSelection{};
        emit appearanceChanged();
        emit effectsChanged();
    }
}

bool AppearanceManager::releaseManagedCompositor(QString *errorOut)
{
    if (!managesCompositorMaterial() || qEnvironmentVariableIsSet("DC_READ_ONLY_COMPOSITOR_PROFILE"))
        return true;

    QProcess helper;
    const auto program = QDir(QCoreApplication::applicationDirPath()).filePath(QStringLiteral("desktop-companion-glass"));
    helper.start(program, {QStringLiteral("--graphical"), QStringLiteral("disable")});
    if (helper.waitForFinished() && helper.exitStatus() == QProcess::NormalExit && helper.exitCode() == 0)
        return true;
    if (helper.state() != QProcess::NotRunning) {
        helper.kill();
        helper.waitForFinished();
    }
    if (errorOut) {
        const auto detail = QString::fromUtf8(helper.readAllStandardError()).trimmed();
        *errorOut = detail.isEmpty() ? tr("Could not restore the previous KWin effects.") : detail;
    }
    return false;
}

bool AppearanceManager::resetToSystem(QString *errorOut)
{
    return commit(AppearanceSelection{}, errorOut);
}

bool AppearanceManager::importQssThemeFolder(const QString &sourceDir, QString *importedIdOut, QString *errorOut)
{
    const QFileInfo srcInfo(sourceDir);
    if (!srcInfo.exists() || !srcInfo.isDir() || srcInfo.isSymLink()) {
        if (errorOut)
            *errorOut = QStringLiteral("Select a valid theme directory.");
        return false;
    }

    const QString qssCandidate = srcInfo.canonicalFilePath() + QStringLiteral("/style.qss");
    if (!QFileInfo::exists(qssCandidate) || QFileInfo(qssCandidate).isSymLink()) {
        if (errorOut)
            *errorOut = QStringLiteral("Theme folder must contain a regular style.qss file.");
        return false;
    }

    QFile qssFile(qssCandidate);
    if (!qssFile.open(QIODevice::ReadOnly) || qssFile.size() > kMaxStylesheetBytes) {
        if (errorOut)
            *errorOut = QStringLiteral("style.qss could not be read or exceeds the 1 MB limit.");
        return false;
    }

    const ThemeEntry previewInfo = loadQssThemeFromDir(srcInfo.canonicalFilePath(), srcInfo.fileName());
    const QString baseSlug = slugify(previewInfo.displayName.isEmpty() ? srcInfo.fileName() : previewInfo.displayName);
    QString slug = baseSlug;
    for (int i = 2; QDir(themesDirectory() + u'/' + slug).exists(); ++i)
        slug = baseSlug + u'-' + QString::number(i);

    const QString destDir = themesDirectory() + u'/' + slug;
    if (!copyDirectoryNoSymlinks(srcInfo.canonicalFilePath(), destDir)) {
        if (errorOut)
            *errorOut = QStringLiteral("Failed to copy theme files into themes directory.");
        return false;
    }

    reloadThemes();
    if (importedIdOut)
        *importedIdOut = QStringLiteral("qss:") + slug;
    return true;
}

bool AppearanceManager::importIconThemeFolder(const QString &sourceDir, QString *importedIdOut, QString *errorOut)
{
    const bool ok = IconThemeCatalog::importIconThemeFolder(sourceDir, iconThemesDirectory(), importedIdOut, errorOut);
    if (ok)
        reloadThemes();
    return ok;
}

bool AppearanceManager::eventFilter(QObject *watched, QEvent *event)
{
    if (event->type() == QEvent::Resize && m_focusOutline && m_focusOutline->parent() == watched)
        m_focusOutline->setGeometry(m_focusOutline->parentWidget()->rect());
    if (!m_suppressPlatformEvent && watched == &m_app) {
        if (event->type() == QEvent::ApplicationPaletteChange || event->type() == QEvent::ThemeChange) {
            if (!m_appThemeOverridden || !m_iconThemeOverridden)
                emit appearanceChanged();
        }
    }
    return QObject::eventFilter(watched, event);
}

QVariantList AppearanceManager::guiGpuAdapters() const
{
    if (!m_guiGpuAdaptersLoaded) {
        m_guiGpuAdaptersCache = OpticalTiles::listAdapters();
        m_guiGpuAdaptersLoaded = true;
    }
    return m_guiGpuAdaptersCache;
}

void AppearanceManager::setGuiGpu(const QString &adapterId)
{
    const QString normalized = adapterId.trimmed();
    m_guiGpuId = normalized;
    const QString iniPath = settingsFilePath();
    std::unique_ptr<QSettings> settings = iniPath.isEmpty()
        ? std::make_unique<QSettings>()
        : std::make_unique<QSettings>(iniPath, QSettings::IniFormat);
    if (normalized.isEmpty())
        settings->remove(QStringLiteral("rendering/guiGpu"));
    else
        settings->setValue(QStringLiteral("rendering/guiGpu"), normalized);
    settings->sync();
    m_lastGuiGpuStatus.clear();
    if (m_materialStyle)
        m_materialStyle->setPreferredGuiGpu(normalized);
    emit guiGpuChanged();
}

QVariantMap AppearanceManager::guiGpuStatus() const
{
    if (m_materialStyle) {
        const QVariantMap live = m_materialStyle->guiGpuStatus();
        if (!live.isEmpty())
            return live;
    }
    if (!m_lastGuiGpuStatus.isEmpty())
        return m_lastGuiGpuStatus;
    return QVariantMap{
        {QStringLiteral("requestedId"), m_guiGpuId},
        {QStringLiteral("verified"), false},
    };
}
