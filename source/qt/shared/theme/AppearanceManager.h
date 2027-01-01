#pragma once

#include "BackdropWidget.h"
#include "ThemeTypes.h"

#include <QObject>
#include <QPalette>
#include <QFont>
#include <QPointer>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVector>

class QApplication;
class MaterialStyle;
class QEvent;
class QVBoxLayout;

// Distinct lifecycle states for a host-provided compositor effect backend
// (such as KWin Glass on KDE Wayland). States are never conflated.
struct CompositorEffectStatus
{
    bool available = false;
    bool compatible = false;
    bool installed = false;
    bool enabled = false;
    bool operational = false;
    QString reason;
};

class AppearanceManager : public QObject
{
    Q_OBJECT

public:
    explicit AppearanceManager(QApplication &app, QObject *parent = nullptr);
    ~AppearanceManager() override;

    void buildAccessibilityControls(QVBoxLayout *layout);
    void resetAccessibility();
    bool accessibleTextEnabled() const;
    QColor materialForeground() const;

    QVariantList guiGpuAdapters() const;
    QString guiGpuId() const { return m_guiGpuId; }
    void setGuiGpu(const QString &adapterId);
    QVariantMap guiGpuStatus() const;

    void applySaved(bool safeMode = false);
    bool importPreferences(const QString &file, QString *error);

    QVector<ThemeEntry> appThemes() const;
    QVector<ThemeEntry> iconThemes() const;
    void reloadThemes();

    ThemeEntry findAppTheme(const QString &id) const;
    ThemeEntry findIconTheme(const QString &id) const;

    AppearanceSelection savedSelection() const { return m_saved; }
    AppearanceSelection activeSelection() const { return m_active; }
    bool hasPendingChanges() const { return m_active != m_saved; }

    // Immediate preview (does not persist until commit()).
    bool preview(const AppearanceSelection &selection, QString *errorOut = nullptr);
    bool commit(const AppearanceSelection &selection, QString *errorOut = nullptr);
    void revertPreview();

    QString compositorSetupProgram(const ThemeEntry &entry) const;
    CompositorEffectStatus compositorEffectStatus(const QString &backend) const;
    bool managesCompositorMaterial() const;
    bool canCustomizeManagedCompositor() const;
    bool parameterDependenciesMet(const ThemeEntry &entry, const ThemeParameter &parameter) const;
    QVariant effectiveParamValue(const ThemeEntry &entry, const QString &paramId) const;
    ResolvedBackground resolvedBackground() const;
    bool resolvedTranslucentWindow() const;
    bool resolvedBlurBehind() const;
    bool resolvedClientSideDecoration() const;
    bool persistThemeOptions(const QString &themeId, const QVariantMap &overrides, QString *errorOut = nullptr);

    // Unconditionally clears saved preferences and restores live platform appearance.
    bool resetToSystem(QString *errorOut = nullptr);
    bool releaseManagedCompositor(QString *errorOut = nullptr);

    bool importQssThemeFolder(const QString &sourceDir, QString *importedIdOut = nullptr, QString *errorOut = nullptr);
    bool importIconThemeFolder(const QString &sourceDir, QString *importedIdOut = nullptr, QString *errorOut = nullptr);

    QString themesDirectory() const;
    QString iconThemesDirectory() const;

    // Sanitize an imported QSS file, resolving local url(...) paths inside themeRoot.
    static QString sanitizeStylesheet(const QString &qss, const QString &themeRoot, QString *errorOut = nullptr);
    static QString resolveQssParameters(const QString &qss, const ThemeEntry &entry, const QVariantMap &overrides, QString *errorOut = nullptr);

signals:
    void appearanceChanged();
    void effectsChanged();
    void accessibilityChanged();
    void guiGpuChanged();
    void materialBackendUnavailable(const QString &message);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void loadAccessibility();
    void applyAccessibility();
    void applyWidgetMaterial();
    void setAccessibilityValue(const QString &key, const QVariant &value);
    QVariantMap m_accessibility;
    QPalette m_basePalette;
    QFont m_baseFont;
    bool m_paletteModified = false;
    bool m_accessibleStyle = false;
    QPointer<QWidget> m_focusOutline;
    bool applyInternal(const AppearanceSelection &selection, QString *errorOut);
    void setBaseStyle(const QString &key, const QString &widgetStyle = {}, const ThemeWidgetMaterial &material = {});
    void clearAppThemeOverride();
    void clearIconThemeOverride();
    ThemeEntry loadQssThemeFromDir(const QString &dirPath, const QString &slug) const;
    QString settingsFilePath() const;
    void ensureDirectories() const;

    QApplication &m_app;
    QString m_systemStyleName;
    QString m_styleKey;
    QString m_widgetStyleKey;
    QString m_guiGpuId;
    QVariantMap m_lastGuiGpuStatus;
    mutable QVariantList m_guiGpuAdaptersCache;
    mutable bool m_guiGpuAdaptersLoaded = false;
    QPointer<MaterialStyle> m_materialStyle;
    QStringList m_systemIconSearchPaths;

    QVector<ThemeEntry> m_appThemes;
    QVector<ThemeEntry> m_iconThemes;
    AppearanceSelection m_saved;
    AppearanceSelection m_active;

    void syncManagedCompositor();
    QTimer m_compositorUpdate;
    QTimer m_materialBackendMonitor;
    bool m_appThemeOverridden = false;
    bool m_iconThemeOverridden = false;
    bool m_styleOverridden = false;
    bool m_kdeSchemeActive = false;
    bool m_suppressPlatformEvent = false;
};
