#include "KdeColorScheme.h"

#ifdef DC_HAVE_KF6_COLORSCHEME

#include <KColorSchemeManager>
#include <KColorSchemeModel>
#include <kcolorscheme_version.h>
#include <QAbstractItemModel>
#include <QCoreApplication>
#include <QIcon>
#include <QModelIndex>

namespace {

KColorSchemeManager *lazyManager()
{
    static KColorSchemeManager *s_manager = nullptr;
    if (!s_manager && QCoreApplication::instance()) {
        s_manager = KColorSchemeManager::instance();
        if (s_manager)
            s_manager->setAutosaveChanges(false);
    }
    return s_manager;
}

} // namespace

bool KdeColorScheme::isAvailable()
{
    return true;
}

QVector<ThemeEntry> KdeColorScheme::listSchemes()
{
    QVector<ThemeEntry> entries;
    KColorSchemeManager *manager = lazyManager();
    if (!manager || !manager->model())
        return entries;

    QAbstractItemModel *model = manager->model();
    const int rows = model->rowCount();
    for (int row = 0; row < rows; ++row) {
        const QModelIndex idx = model->index(row, 0);
        const QString id = idx.data(KColorSchemeModel::IdRole).toString();
        const QString name = idx.data(KColorSchemeModel::NameRole).toString().trimmed();
        // Skip empty-id "Default" row — System Theme already represents the absence of an override.
        if (id.isEmpty() || name.isEmpty())
            continue;
        ThemeEntry entry;
        entry.id = QStringLiteral("kde:") + id;
        entry.category = QStringLiteral("System Themes");
        entry.displayName = name;
        entry.source = QStringLiteral("kde");
        entry.description = QStringLiteral("Installed KDE color scheme.");
        entry.path = idx.data(KColorSchemeModel::PathRole).toString();
        entry.previewIcon = idx.data(KColorSchemeModel::IconRole).value<QIcon>();
        entries.append(std::move(entry));
    }
    return entries;
}

bool KdeColorScheme::activateScheme(const QString &schemeId)
{
    KColorSchemeManager *manager = lazyManager();
    if (!manager)
        return false;
#if KCOLORSCHEME_VERSION >= QT_VERSION_CHECK(6, 19, 0)
    const QModelIndex idx = manager->indexForSchemeId(schemeId);
    if (!idx.isValid())
        return false;
    manager->activateSchemeId(schemeId);
    return true;
#else
    const QModelIndex idx = manager->indexForSchemeId(schemeId);
    if (!idx.isValid())
        return false;
    manager->activateScheme(idx);
    return true;
#endif
}

void KdeColorScheme::clearOverride()
{
    KColorSchemeManager *manager = lazyManager();
    if (!manager)
        return;
#if KCOLORSCHEME_VERSION >= QT_VERSION_CHECK(6, 19, 0)
    manager->activateSchemeId(QString());
#else
    manager->activateScheme(QModelIndex());
#endif
}

#else

bool KdeColorScheme::isAvailable() { return false; }
QVector<ThemeEntry> KdeColorScheme::listSchemes() { return {}; }
bool KdeColorScheme::activateScheme(const QString &) { return false; }
void KdeColorScheme::clearOverride() {}

#endif
