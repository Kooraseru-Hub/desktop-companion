#include "IconThemeCatalog.h"

#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QRegularExpression>
#include <QSet>
#include <QStandardPaths>

namespace {

struct IconIndexMeta {
    bool hasSection = false;
    bool hidden = false;
    QString name;
    QStringList directories;
};

IconIndexMeta parseIndexTheme(const QString &indexPath)
{
    IconIndexMeta meta;
    QFile file(indexPath);
    if (!file.open(QIODevice::ReadOnly | QIODevice::Text))
        return meta;

    bool inSection = false;
    while (!file.atEnd()) {
        const QString line = QString::fromUtf8(file.readLine()).trimmed();
        if (line.isEmpty() || line.startsWith(u'#'))
            continue;
        if (line.startsWith(u'[') && line.endsWith(u']')) {
            inSection = (line == QStringLiteral("[Icon Theme]"));
            if (inSection)
                meta.hasSection = true;
            continue;
        }
        if (!inSection)
            continue;
        const int eq = line.indexOf(u'=');
        if (eq <= 0)
            continue;
        const QString key = line.left(eq).trimmed();
        const QString value = line.mid(eq + 1).trimmed();
        if (key == QStringLiteral("Name") && meta.name.isEmpty()) {
            meta.name = value;
        } else if (key == QStringLiteral("Hidden")) {
            meta.hidden = (value.compare(QStringLiteral("true"), Qt::CaseInsensitive) == 0);
        } else if (key == QStringLiteral("Directories") || key == QStringLiteral("ScaledDirectories")) {
            const QStringList parts = value.split(u',', Qt::SkipEmptyParts);
            for (const QString &p : parts) {
                const QString trimmed = p.trimmed();
                if (!trimmed.isEmpty())
                    meta.directories.append(trimmed);
            }
        }
    }
    return meta;
}

bool containsSupportedImage(const QString &themeRoot, const QStringList &declaredDirs)
{
    const QString canonicalRoot = QFileInfo(themeRoot).canonicalFilePath();
    if (canonicalRoot.isEmpty())
        return false;

    static const QStringList filters{
        QStringLiteral("*.svg"),
        QStringLiteral("*.svgz"),
        QStringLiteral("*.png"),
        QStringLiteral("*.xpm"),
    };

    for (const QString &rel : declaredDirs) {
        if (rel.contains(QStringLiteral("cursors"), Qt::CaseInsensitive))
            continue;
        const QString candidate = QDir(canonicalRoot).filePath(rel);
        const QString canonicalDir = QFileInfo(candidate).canonicalFilePath();
        if (canonicalDir.isEmpty() || !canonicalDir.startsWith(canonicalRoot + u'/'))
            continue;
        QDirIterator it(canonicalDir, filters, QDir::Files | QDir::NoSymLinks);
        if (it.hasNext())
            return true;
    }
    return false;
}

// Explicit family mapping for well-known installed icon packs ONLY.
void applyExplicitFamily(const QString &id, const QString &displayName, QString &familyOut, QString &variantOut)
{
    if (id == QStringLiteral("breeze")) {
        familyOut = QStringLiteral("Breeze");
        variantOut = QStringLiteral("Light");
    } else if (id == QStringLiteral("breeze-dark")) {
        familyOut = QStringLiteral("Breeze");
        variantOut = QStringLiteral("Dark");
    } else if (id == QStringLiteral("Breeze_Light")) {
        familyOut = QStringLiteral("Breeze");
        variantOut = QStringLiteral("Light (Legacy)");
    } else if (id == QStringLiteral("Colloid")) {
        familyOut = QStringLiteral("Colloid");
        variantOut = QStringLiteral("Default");
    } else if (id == QStringLiteral("Colloid-Light")) {
        familyOut = QStringLiteral("Colloid");
        variantOut = QStringLiteral("Light");
    } else if (id == QStringLiteral("Colloid-Dark")) {
        familyOut = QStringLiteral("Colloid");
        variantOut = QStringLiteral("Dark");
    } else if (id == QStringLiteral("McMojave-circle")) {
        familyOut = QStringLiteral("McMojave Circle");
        variantOut = QStringLiteral("Default");
    } else if (id == QStringLiteral("McMojave-circle-light")) {
        familyOut = QStringLiteral("McMojave Circle");
        variantOut = QStringLiteral("Light");
    } else if (id == QStringLiteral("McMojave-circle-dark")) {
        familyOut = QStringLiteral("McMojave Circle");
        variantOut = QStringLiteral("Dark");
    } else if (id == QStringLiteral("We10X")) {
        familyOut = QStringLiteral("We10X");
        variantOut = QStringLiteral("Light");
    } else if (id == QStringLiteral("We10X-dark")) {
        familyOut = QStringLiteral("We10X");
        variantOut = QStringLiteral("Dark");
    } else if (id == QStringLiteral("Win11")) {
        familyOut = QStringLiteral("Win11");
        variantOut = QStringLiteral("Light");
    } else if (id == QStringLiteral("Win11-dark")) {
        familyOut = QStringLiteral("Win11");
        variantOut = QStringLiteral("Dark");
    } else {
        familyOut.clear();
        variantOut = displayName;
    }
}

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
    return s.isEmpty() ? QStringLiteral("icon-theme") : s;
}

} // namespace

bool IconThemeCatalog::validateIconThemeDir(const QString &dirPath, QString *displayNameOut, QString *errorOut)
{
    const QFileInfo info(dirPath);
    if (!info.exists() || !info.isDir() || info.isSymLink()) {
        if (errorOut)
            *errorOut = QStringLiteral("Select a valid icon theme directory.");
        return false;
    }
    const QString indexPath = info.canonicalFilePath() + QStringLiteral("/index.theme");
    if (!QFileInfo::exists(indexPath)) {
        if (errorOut)
            *errorOut = QStringLiteral("Icon theme folder must contain an index.theme file.");
        return false;
    }
    const IconIndexMeta meta = parseIndexTheme(indexPath);
    if (!meta.hasSection) {
        if (errorOut)
            *errorOut = QStringLiteral("index.theme is missing an [Icon Theme] section.");
        return false;
    }
    if (meta.directories.isEmpty() || !containsSupportedImage(info.canonicalFilePath(), meta.directories)) {
        if (errorOut)
            *errorOut = QStringLiteral("Folder does not contain valid icon directories or supported images.");
        return false;
    }
    if (displayNameOut)
        *displayNameOut = meta.name.isEmpty() ? info.fileName() : meta.name;
    return true;
}

QVector<ThemeEntry> IconThemeCatalog::discover(const QString &importedRoot, const QStringList &systemSearchPaths)
{
    QVector<ThemeEntry> entries;

    // Bundled Lucide (clean label without redundant suffix).
    ThemeEntry lucide;
    lucide.id = QStringLiteral("lucide");
    lucide.category = QStringLiteral("Bundled Themes");
    lucide.displayName = QStringLiteral("Lucide");
    lucide.source = QStringLiteral("bundled");
    lucide.description = QStringLiteral("Bundled palette-aware symbolic icons.");
    entries.append(std::move(lucide));

    QSet<QString> seenCatalogIds;
    seenCatalogIds.insert(QStringLiteral("system"));
    seenCatalogIds.insert(QStringLiteral("lucide"));

    auto scanRoot = [&](const QString &rootPath, const QString &category, const QString &source, bool isImported) {
        QDir root(rootPath);
        if (!root.exists())
            return;
        const auto dirs = root.entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::NoSymLinks, QDir::Name);
        for (const QFileInfo &entryInfo : dirs) {
            const QString id = entryInfo.fileName();
            // Visibility filter only — never remove underlying directories from Qt's search paths.
            if (seenCatalogIds.contains(id) || id == QStringLiteral("hicolor") || id == QStringLiteral("default"))
                continue;
            const QString indexPath = entryInfo.absoluteFilePath() + QStringLiteral("/index.theme");
            if (!QFileInfo::exists(indexPath))
                continue;
            const IconIndexMeta meta = parseIndexTheme(indexPath);
            if (!meta.hasSection || meta.hidden)
                continue;
            if (meta.directories.isEmpty() || !containsSupportedImage(entryInfo.absoluteFilePath(), meta.directories))
                continue;

            seenCatalogIds.insert(id);
            const QString display = meta.name.isEmpty() ? id : meta.name;

            ThemeEntry entry;
            entry.id = QStringLiteral("icon:") + id;
            entry.category = category;
            entry.source = source;
            entry.path = entryInfo.absoluteFilePath();
            if (isImported) {
                entry.searchPath = QDir::cleanPath(rootPath);
                entry.displayName = display;
            } else {
                applyExplicitFamily(id, display, entry.family, entry.variant);
                entry.displayName = entry.family.isEmpty() ? display : entry.variant;
            }
            entry.description = isImported
                ? QStringLiteral("Imported Freedesktop icon theme.")
                : QStringLiteral("Installed Freedesktop icon theme.");
            entries.append(std::move(entry));
        }
    };

    // Imported icon themes first so they take catalog precedence when IDs match.
    scanRoot(importedRoot, QStringLiteral("Imported Themes"), QStringLiteral("imported"), true);

    QStringList allSystemPaths = systemSearchPaths;
    const QString localIcons = QDir::cleanPath(
        QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + QStringLiteral("/icons"));
    if (!allSystemPaths.contains(localIcons))
        allSystemPaths.append(localIcons);

    const QString cleanImported = QDir::cleanPath(importedRoot);
    for (const QString &path : allSystemPaths) {
        if (QDir::cleanPath(path) == cleanImported)
            continue;
        scanRoot(path, QStringLiteral("System Themes"), QStringLiteral("system"), false);
    }

    return entries;
}

bool IconThemeCatalog::importIconThemeFolder(const QString &sourceDir, const QString &importedRoot,
                                             QString *importedIdOut, QString *errorOut)
{
    QString displayName;
    if (!validateIconThemeDir(sourceDir, &displayName, errorOut))
        return false;

    const QFileInfo srcInfo(sourceDir);
    const QString baseSlug = slugify(srcInfo.fileName());
    QString slug = baseSlug;
    for (int i = 2; QDir(importedRoot + u'/' + slug).exists(); ++i)
        slug = baseSlug + u'-' + QString::number(i);

    const QString destDir = QDir::cleanPath(importedRoot + u'/' + slug);
    if (!copyDirectoryNoSymlinks(srcInfo.canonicalFilePath(), destDir)) {
        if (errorOut)
            *errorOut = QStringLiteral("Failed to copy icon theme files without overwriting existing data.");
        return false;
    }

    if (importedIdOut)
        *importedIdOut = QStringLiteral("icon:") + slug;
    return true;
}
