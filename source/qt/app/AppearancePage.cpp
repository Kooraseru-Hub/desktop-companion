#include "AppearancePage.h"
#include "AppearanceManager.h"
#include "BackdropWidget.h"
#include "ColorContrast.h"
#include "DesktopIcon.h"
#include "ElementPreview.h"
#include "ElementStateEditor.h"
#include "MaterialStyle.h"
#include "PropertyWarning.h"
#include "SidebarNavigation.h"
#include "WindowEffects.h"

#include <QApplication>
#include <QCheckBox>
#include <QColor>
#include <QColorDialog>
#include <QComboBox>
#include <QDesktopServices>
#include <QDir>
#include <QDoubleSpinBox>
#include <QFileDialog>
#include <QFormLayout>
#include <QGroupBox>
#include <QHash>
#include <QHBoxLayout>
#include <QItemSelectionModel>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPainter>
#include <QPushButton>
#include <QProcess>
#include <QSet>
#include <QSignalBlocker>
#include <QSlider>
#include <QScrollArea>
#include <QScrollBar>
#include <QSortFilterProxyModel>
#include <QSpinBox>
#include <QStackedWidget>
#include <QStandardItem>
#include <QStandardItemModel>
#include <QStyledItemDelegate>
#include <QStyleOptionViewItem>
#include <QStyle>
#include <QToolButton>
#include <QTabBar>
#include <QTreeView>
#include <QUrl>
#include <QVBoxLayout>
#include <algorithm>

namespace {

constexpr int kThemeIdRole = Qt::UserRole + 1;
constexpr int kSwatchesRole = Qt::UserRole + 2;
constexpr int kGroupKeyRole = Qt::UserRole + 3;

QStringList scopeOverrideKeys(const ThemeEntry &theme, const QString &scope)
{
    QStringList keys;
    QSet<QString> roles;
    for (const auto &parameter : theme.parameters) {
        if (parameter.scope != scope)
            continue;
        keys.append(parameter.id);
        if (!parameter.controlColorRole.isEmpty())
            roles.insert(parameter.controlColorRole);
    }
    for (const auto &role : roles)
        for (const auto state : elementStates)
            for (const auto channel : elementChannels)
                keys.append(elementStateKey(role, state, channel));
    return keys;
}

class ActivePageStack final : public QStackedWidget
{
public:
    explicit ActivePageStack(QWidget *parent) : QStackedWidget(parent)
    {
        connect(this, &QStackedWidget::currentChanged, this, [this] { updateGeometry(); });
    }

    QSize sizeHint() const override
    {
        return currentWidget() ? currentWidget()->sizeHint() : QSize();
    }

    QSize minimumSizeHint() const override
    {
        return currentWidget() ? currentWidget()->minimumSizeHint() : QSize();
    }
};

class ThemeTree final : public DisclosureTree<QTreeView>
{
public:
    explicit ThemeTree(QWidget *parent) : DisclosureTree<QTreeView>(parent)
    {
        setProperty("dcMaterialScrollPane", true);
        setExpandsOnDoubleClick(false);
        setMouseTracking(true);
    }
};

// Native delegate drawing compact palette swatches alongside app theme labels.
class SwatchItemDelegate : public QStyledItemDelegate
{
public:
    using QStyledItemDelegate::QStyledItemDelegate;

    void paint(QPainter *painter, const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        QStyleOptionViewItem item(option);
        initStyleOption(&item, index);
        const QStyle *style = item.widget ? item.widget->style() : QApplication::style();
        const bool showSwatches = option.rect.width() > 215;
        if (const auto colors = index.data(kSwatchesRole).value<QVector<QColor>>(); showSwatches && !colors.isEmpty()) {
            const int width = qMax(0, option.rect.width() - colors.size() * 15 - 12);
            item.text = item.fontMetrics.elidedText(item.text, Qt::ElideRight, width);
        }
        style->drawControl(QStyle::CE_ItemViewItem, &item, painter, item.widget);
        const QVariant raw = index.data(kSwatchesRole);
        if (!showSwatches || !raw.isValid())
            return;
        const auto colors = raw.value<QVector<QColor>>();
        if (colors.isEmpty())
            return;

        painter->save();
        painter->setRenderHint(QPainter::Antialiasing, true);
        const int swatchSize = 12;
        const int gap = 3;
        const int totalWidth = colors.size() * swatchSize + (colors.size() - 1) * gap;
        int x = option.rect.right() - totalWidth - 8;
        const int y = option.rect.center().y() - swatchSize / 2;
        for (const QColor &c : colors) {
            if (!c.isValid())
                continue;
            QRect r(x, y, swatchSize, swatchSize);
            painter->setPen(option.palette.color(QPalette::Mid));
            painter->setBrush(c);
            painter->drawRoundedRect(r, 2, 2);
            x += swatchSize + gap;
        }
        painter->restore();
    }
};

QStandardItem *makeGroupItem(const QString &label, const QString &groupKey)
{
    auto *item = new QStandardItem(label);
    item->setFlags(Qt::ItemIsEnabled); // Non-selectable category/family header
    item->setData(groupKey, kGroupKeyRole);
    QFont f = item->font();
    f.setWeight(QFont::DemiBold);
    item->setFont(f);
    return item;
}

QStandardItem *makeLeafItem(const ThemeEntry &entry)
{
    auto *item = new QStandardItem(entry.displayName);
    item->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
    item->setData(entry.id, kThemeIdRole);
    if (!entry.previewIcon.isNull())
        item->setIcon(entry.previewIcon);
    if (!entry.swatches.isEmpty())
        item->setData(QVariant::fromValue(entry.swatches), kSwatchesRole);
    return item;
}

void appendFamilyAndLeafNodes(QStandardItem *parentItem, const QString &keyPrefix, const QVector<ThemeEntry> &list)
{
    QHash<QString, QVector<ThemeEntry>> byFamily;
    QVector<ThemeEntry> standalone;
    for (const ThemeEntry &e : list) {
        if (!e.family.isEmpty())
            byFamily[e.family].append(e);
        else
            standalone.append(e);
    }

    struct Node {
        QString sortKey;
        QStandardItem *item;
    };
    QVector<Node> nodes;

    QStringList families = byFamily.keys();
    std::sort(families.begin(), families.end(), [](const QString &a, const QString &b) {
        return QString::localeAwareCompare(a, b) < 0;
    });
    for (const QString &fam : families) {
        auto *famItem = makeGroupItem(fam, QStringLiteral("fam:") + keyPrefix + u'/' + fam);
        const QVector<ThemeEntry> children = byFamily.value(fam);
        for (const ThemeEntry &child : children)
            famItem->appendRow(makeLeafItem(child));
        nodes.append({fam, famItem});
    }

    for (const ThemeEntry &entry : standalone)
        nodes.append({entry.displayName, makeLeafItem(entry)});

    std::sort(nodes.begin(), nodes.end(), [](const Node &a, const Node &b) {
        return QString::localeAwareCompare(a.sortKey, b.sortKey) < 0;
    });
    for (const Node &n : nodes)
        parentItem->appendRow(n.item);
}

void buildHierarchy(QStandardItemModel *model, const QVector<ThemeEntry> &entries, const QStringList &categoryOrder)
{
    model->clear();
    QHash<QString, QVector<ThemeEntry>> byCategory;
    for (const ThemeEntry &entry : entries) {
        if (entry.isSystemDefault) {
            model->appendRow(makeLeafItem(entry));
            continue;
        }
        byCategory[entry.category].append(entry);
    }

    const QStringList subcatOrder{
        QStringLiteral("Color Schemes"),
        QStringLiteral("Classic Desktop"),
        QStringLiteral("Experimental"),
    };

    for (const QString &cat : categoryOrder) {
        if (!byCategory.contains(cat))
            continue;
        auto *catItem = makeGroupItem(cat, QStringLiteral("cat:") + cat);
        const QVector<ThemeEntry> list = byCategory.value(cat);

        QHash<QString, QVector<ThemeEntry>> bySubcat;
        QVector<ThemeEntry> noSubcat;
        for (const ThemeEntry &e : list) {
            if (!e.subcategory.isEmpty())
                bySubcat[e.subcategory].append(e);
            else
                noSubcat.append(e);
        }

        if (!bySubcat.isEmpty()) {
            for (const QString &sub : subcatOrder) {
                if (!bySubcat.contains(sub))
                    continue;
                auto *subItem = makeGroupItem(sub, QStringLiteral("sub:") + cat + u'/' + sub);
                appendFamilyAndLeafNodes(subItem, cat + u'/' + sub, bySubcat.value(sub));
                catItem->appendRow(subItem);
            }
            for (auto it = bySubcat.cbegin(); it != bySubcat.cend(); ++it) {
                if (subcatOrder.contains(it.key()))
                    continue;
                auto *subItem = makeGroupItem(it.key(), QStringLiteral("sub:") + cat + u'/' + it.key());
                appendFamilyAndLeafNodes(subItem, cat + u'/' + it.key(), it.value());
                catItem->appendRow(subItem);
            }
        }
        if (!noSubcat.isEmpty())
            appendFamilyAndLeafNodes(catItem, cat, noSubcat);

        model->appendRow(catItem);
    }
}

QModelIndex findIdRecursive(const QAbstractItemModel *model, const QModelIndex &parent, const QString &id)
{
    const int rows = model->rowCount(parent);
    for (int r = 0; r < rows; ++r) {
        const QModelIndex idx = model->index(r, 0, parent);
        if (idx.data(kThemeIdRole).toString() == id)
            return idx;
        if (model->hasChildren(idx)) {
            const QModelIndex found = findIdRecursive(model, idx, id);
            if (found.isValid())
                return found;
        }
    }
    return {};
}

} // namespace

AppearancePage::AppearancePage(AppearanceManager *appearance, QWidget *parent)
    : QWidget(parent)
    , m_appearance(appearance)
    , m_sections(new QStackedWidget(this))
    , m_optionsPage(new QWidget(m_sections))
    , m_appSearch(new QLineEdit(this))
    , m_appTree(new ThemeTree(this))
    , m_appModel(new QStandardItemModel(this))
    , m_appProxy(new QSortFilterProxyModel(this))
    , m_iconSearch(new QLineEdit(this))
    , m_iconTree(new ThemeTree(this))
    , m_iconModel(new QStandardItemModel(this))
    , m_iconProxy(new QSortFilterProxyModel(this))
    , m_statusLabel(new QLabel(this))
    , m_applyBtn(new QPushButton(QStringLiteral("Apply"), this))
    , m_revertBtn(new QPushButton(QStringLiteral("Revert"), this))
    , m_resetBtn(new QPushButton(QStringLiteral("Reset to System"), this))
{
    connect(m_appearance, &AppearanceManager::accessibilityChanged, this, &AppearancePage::updateOptionAvailability);
    m_optionSaveTimer.setSingleShot(true);
    m_optionSaveTimer.setInterval(450);
    connect(&m_optionSaveTimer, &QTimer::timeout, this, &AppearancePage::persistPendingOptions);
    setObjectName(QStringLiteral("appearancePage"));
    auto *root = new QVBoxLayout(this);
    root->setContentsMargins(12, 7, 12, 7);
    root->setSpacing(6);

    // Tab 1: Application Theme
    auto *appTab = m_appPage = new QWidget(m_sections);
    auto *appLayout = new QVBoxLayout(appTab);
    appLayout->setContentsMargins(5, 5, 5, 5);
    appLayout->setSpacing(5);
    m_appSearch->setPlaceholderText(QStringLiteral("Filter application themes..."));
    m_appSearch->setClearButtonEnabled(true);
    m_appProxy->setSourceModel(m_appModel);
    m_appProxy->setFilterCaseSensitivity(Qt::CaseInsensitive);
    m_appProxy->setRecursiveFilteringEnabled(true);
    m_appTree->setModel(m_appProxy);
    m_appTree->setHeaderHidden(true);
    m_appTree->setEditTriggers(QAbstractItemView::NoEditTriggers);
    m_appTree->setItemDelegate(new SwatchItemDelegate(m_appTree));
    m_appTree->setUniformRowHeights(true);
    m_appTree->setAccessibleName(QStringLiteral("Application themes"));
    m_appTree->setObjectName(QStringLiteral("applicationThemes"));
    m_appSearch->setAccessibleName(QStringLiteral("Filter application themes"));


    m_optionsGroup = new QWidget(m_optionsPage);
    auto *optionGroupLayout = new QVBoxLayout(m_optionsGroup);
    optionGroupLayout->setContentsMargins(0, 0, 0, 0);
    optionGroupLayout->setSpacing(8);
    m_optionPages = new ActivePageStack(m_optionsGroup);
    optionGroupLayout->addWidget(m_optionPages);

    auto *optionsLayout = new QVBoxLayout(m_optionsPage);
    optionsLayout->setContentsMargins(5, 5, 5, 5);
    auto *optionsScroll = m_optionsScroll = new QScrollArea(m_optionsPage);
    optionsScroll->setObjectName(QStringLiteral("themeOptionsScroll"));
    optionsScroll->setProperty("dcMaterialScrollPane", true);
    optionsScroll->setWidgetResizable(true);
    optionsScroll->setFrameShape(QFrame::NoFrame);
    auto *optionsHost = new QWidget(optionsScroll);
    auto *optionsHostLayout = new QVBoxLayout(optionsHost);
    optionsHostLayout->setContentsMargins(0, 0, 0, 0);
    optionsHostLayout->setSpacing(6);
    optionsHostLayout->addWidget(m_optionsGroup);
    optionsHostLayout->addStretch(1);
    optionsScroll->setWidget(optionsHost);
    optionsLayout->addWidget(optionsScroll, 1);

    m_appTree->setMinimumHeight(105);

    auto *appActions = new QHBoxLayout();
    auto *addThemeBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                        tr("Add Theme…"), appTab);
    auto *openThemesBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("document-open")),
                                          tr("Open Themes Folder"), appTab);
    appActions->addWidget(addThemeBtn);
    appActions->addWidget(openThemesBtn);
    appActions->addStretch();
    appLayout->addWidget(m_appSearch);
    appLayout->addWidget(m_appTree, 1);
    appLayout->addLayout(appActions);

    // Tab 2: Icon Theme
    auto *iconTab = m_iconPage = new QWidget(m_sections);
    auto *iconLayout = new QVBoxLayout(iconTab);
    m_iconSearch->setPlaceholderText(QStringLiteral("Filter icon themes..."));
    m_iconSearch->setClearButtonEnabled(true);
    m_iconProxy->setSourceModel(m_iconModel);
    m_iconProxy->setFilterCaseSensitivity(Qt::CaseInsensitive);
    m_iconProxy->setRecursiveFilteringEnabled(true);
    m_iconTree->setModel(m_iconProxy);
    m_iconTree->setHeaderHidden(true);
    m_iconTree->setEditTriggers(QAbstractItemView::NoEditTriggers);
    m_iconTree->setItemDelegate(new SwatchItemDelegate(m_iconTree));
    m_iconTree->setUniformRowHeights(true);
    m_iconTree->setAccessibleName(QStringLiteral("Icon themes"));
    m_iconTree->setObjectName(QStringLiteral("iconThemes"));

    auto *iconActions = new QHBoxLayout();
    auto *importIconBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                          QStringLiteral("Import Icon Theme..."), iconTab);
    auto *openIconsBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("document-open")),
                                         QStringLiteral("Open Icon Themes Folder"), iconTab);
    iconActions->addWidget(importIconBtn);
    iconActions->addStretch();
    iconActions->addWidget(openIconsBtn);

    iconLayout->addWidget(m_iconSearch);
    iconLayout->addWidget(m_iconTree, 1);
    iconLayout->addLayout(iconActions);

    m_sections->addWidget(appTab);
    m_sections->addWidget(iconTab);
    m_sections->addWidget(m_optionsPage);
    m_themeTabs = new QTabBar(this);
    m_themeTabs->setObjectName(QStringLiteral("applicationThemeTabs"));
    m_themeTabs->setAccessibleName(tr("Application Theme"));
    m_themeTabs->setExpanding(true);
    m_themeTabs->setUsesScrollButtons(false);
    m_themeTabs->setElideMode(Qt::ElideRight);
    m_themeTabs->hide();
    root->addWidget(m_themeTabs);
    root->addWidget(m_sections, 1);
    connect(m_themeTabs, &QTabBar::currentChanged, this, [this](int index) {
        if (index < 0)
            return;
        const QString group = m_themeTabs->tabData(index).toString();
        if (!showSection(group.isEmpty() ? QStringLiteral("application") : QStringLiteral("customize"), group))
            updateButtonsAndMeta();
    });

    m_statusLabel->setWordWrap(true);
    m_statusLabel->hide();
    root->addWidget(m_statusLabel);

    auto *bottomRow = new QHBoxLayout();
    m_applyBtn->setProperty("dcButtonRole", QStringLiteral("primary"));
    bottomRow->addWidget(m_applyBtn);
    bottomRow->addWidget(m_revertBtn);
    bottomRow->addStretch();
    bottomRow->addWidget(m_resetBtn);
    root->addLayout(bottomRow);

    m_themeReset = new QPushButton(tr("Reset Theme Options"), this);
    m_themeReset->setObjectName(QStringLiteral("resetThemeOptions"));
    m_themeReset->hide();
    connect(m_themeReset, &QPushButton::clicked, this, [this] { resetOptions(); });
    connect(m_sections, &QStackedWidget::currentChanged, this, &AppearancePage::customizationChanged);

    // Filtering leaves the current theme preview alone.
    connect(m_appSearch, &QLineEdit::textChanged, this, [this](const QString &text) {
        const bool wasPop = m_populating;
        m_populating = true;
        m_appProxy->setFilterFixedString(text.trimmed());
        if (!text.trimmed().isEmpty())
            m_appTree->expandAll();
        m_populating = wasPop;
    });
    connect(m_iconSearch, &QLineEdit::textChanged, this, [this](const QString &text) {
        const bool wasPop = m_populating;
        m_populating = true;
        m_iconProxy->setFilterFixedString(text.trimmed());
        if (!text.trimmed().isEmpty())
            m_iconTree->expandAll();
        m_populating = wasPop;
    });

    // Preview selectable theme entries on selection changes.
    connect(m_appTree->selectionModel(), &QItemSelectionModel::currentChanged,
            this, [this](const QModelIndex &current, const QModelIndex &) {
        if (m_populating || !current.isValid())
            return;
        if (current.data(kThemeIdRole).toString().isEmpty())
            return;
        previewCurrentSelection();
    });
    connect(m_iconTree->selectionModel(), &QItemSelectionModel::currentChanged,
            this, [this](const QModelIndex &current, const QModelIndex &) {
        if (m_populating || !current.isValid())
            return;
        if (current.data(kThemeIdRole).toString().isEmpty())
            return;
        previewCurrentSelection();
    });

    connect(m_applyBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        QString err;
        if (!m_appearance->commit(m_appearance->activeSelection(), &err)) {
            m_statusLabel->setText(err);
            m_statusLabel->show();
        } else {
            m_statusLabel->clear();
            m_statusLabel->hide();
        }
        updateButtonsAndMeta();
    });

    connect(m_revertBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        m_appearance->revertPreview();
        m_statusLabel->clear();
        m_statusLabel->hide();
        reload();
    });

    connect(m_resetBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        QString error;
        if (!m_appearance->resetToSystem(&error)) {
            m_statusLabel->setText(error);
            m_statusLabel->show();
            return;
        }
        m_statusLabel->clear();
        m_statusLabel->hide();
        reload();
    });

    connect(addThemeBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        const QString folder = QFileDialog::getExistingDirectory(
            this, QStringLiteral("Import QSS Theme Folder"));
        if (folder.isEmpty())
            return;
        QString importedId;
        QString err;
        if (!m_appearance->importQssThemeFolder(folder, &importedId, &err)) {
            QMessageBox::warning(this, QStringLiteral("Import Theme"), err);
            return;
        }
        reload();
        selectEntryById(m_appTree, m_appProxy, importedId);
        previewCurrentSelection();
    });

    connect(openThemesBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        QDir().mkpath(m_appearance->themesDirectory());
        QDesktopServices::openUrl(QUrl::fromLocalFile(m_appearance->themesDirectory()));
    });

    connect(importIconBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        const QString folder = QFileDialog::getExistingDirectory(
            this, QStringLiteral("Import Freedesktop Icon Theme Folder"));
        if (folder.isEmpty())
            return;
        QString importedId;
        QString err;
        if (!m_appearance->importIconThemeFolder(folder, &importedId, &err)) {
            QMessageBox::warning(this, QStringLiteral("Import Icon Theme"), err);
            return;
        }
        reload();
        selectEntryById(m_iconTree, m_iconProxy, importedId);
        previewCurrentSelection();
    });

    connect(openIconsBtn, &QPushButton::clicked, this, [this] {
        if (!m_appearance)
            return;
        QDir().mkpath(m_appearance->iconThemesDirectory());
        QDesktopServices::openUrl(QUrl::fromLocalFile(m_appearance->iconThemesDirectory()));
    });

    reload();
}

QStringList AppearancePage::captureExpandedLabels(QTreeView *view, QSortFilterProxyModel *proxy) const
{
    QStringList expanded;
    std::function<void(const QModelIndex &)> walk = [&](const QModelIndex &parent) {
        const int rows = proxy->rowCount(parent);
        for (int r = 0; r < rows; ++r) {
            const QModelIndex idx = proxy->index(r, 0, parent);
            if (view->isExpanded(idx)) {
                const QString key = idx.data(kGroupKeyRole).toString();
                if (!key.isEmpty())
                    expanded << key;
                walk(idx);
            }
        }
    };
    walk(QModelIndex());
    return expanded;
}

void AppearancePage::restoreExpandedLabels(QTreeView *view, QSortFilterProxyModel *proxy, const QStringList &labels)
{
    const QSet<QString> set(labels.cbegin(), labels.cend());
    std::function<void(const QModelIndex &)> walk = [&](const QModelIndex &parent) {
        const int rows = proxy->rowCount(parent);
        for (int r = 0; r < rows; ++r) {
            const QModelIndex idx = proxy->index(r, 0, parent);
            if (set.contains(idx.data(kGroupKeyRole).toString()))
                view->setExpanded(idx, true);
            if (proxy->hasChildren(idx))
                walk(idx);
        }
    };
    walk(QModelIndex());
}

void AppearancePage::selectEntryById(QTreeView *view, QSortFilterProxyModel *proxy, const QString &id)
{
    const QModelIndex idx = findIdRecursive(proxy, QModelIndex(), id);
    if (!idx.isValid())
        return;
    // Expand ancestors so selection is visible.
    QModelIndex parent = idx.parent();
    while (parent.isValid()) {
        view->setExpanded(parent, true);
        parent = parent.parent();
    }
    view->setCurrentIndex(idx);
    view->scrollTo(idx);
}

void AppearancePage::populateAppTree()
{
    const QStringList expanded = captureExpandedLabels(m_appTree, m_appProxy);
    const QStringList order{
        QStringLiteral("System Themes"),
        QStringLiteral("Preset Themes"),
        QStringLiteral("Imported Themes"),
    };
    buildHierarchy(m_appModel, m_appearance->appThemes(), order);
    if (!expanded.isEmpty()) {
        restoreExpandedLabels(m_appTree, m_appProxy, expanded);
    } else {
        // Expand the preset categories for the initial view.
        for (int r = 0; r < m_appProxy->rowCount(); ++r) {
            const QModelIndex idx = m_appProxy->index(r, 0);
            if (idx.data(kGroupKeyRole).toString() == QStringLiteral("cat:Preset Themes"))
                m_appTree->setExpanded(idx, true);
        }
    }
    selectEntryById(m_appTree, m_appProxy, m_appearance->activeSelection().appThemeId);
}

void AppearancePage::populateIconTree()
{
    const QStringList expanded = captureExpandedLabels(m_iconTree, m_iconProxy);
    const QStringList order{
        QStringLiteral("Bundled Themes"),
        QStringLiteral("System Themes"),
        QStringLiteral("Imported Themes"),
    };
    buildHierarchy(m_iconModel, m_appearance->iconThemes(), order);
    if (!expanded.isEmpty()) {
        restoreExpandedLabels(m_iconTree, m_iconProxy, expanded);
    } else {
        for (int r = 0; r < m_iconProxy->rowCount(); ++r) {
            const QModelIndex idx = m_iconProxy->index(r, 0);
            const QString key = idx.data(kGroupKeyRole).toString();
            if (key == QStringLiteral("cat:Bundled Themes") || key == QStringLiteral("cat:System Themes"))
                m_iconTree->setExpanded(idx, true);
        }
    }
    selectEntryById(m_iconTree, m_iconProxy, m_appearance->activeSelection().iconThemeId);
}

void AppearancePage::reload()
{
    if (!m_appearance)
        return;
    const bool prev = m_populating;
    m_populating = true;
    m_appearance->reloadThemes();
    populateAppTree();
    populateIconTree();
    m_populating = prev;
    m_lastOptionsThemeId.clear();
    updateButtonsAndMeta();
}

QStringList AppearancePage::customizationGroups() const
{
    QStringList groups;
    const auto theme = m_appearance->findAppTheme(m_appearance->activeSelection().appThemeId);
    for (const auto &parameter : theme.parameters) {
        const auto group = parameter.group.isEmpty() ? QStringLiteral("Options") : parameter.group;
        if (parameter.visible && !groups.contains(group))
            groups.append(group);
    }
    return groups;
}

bool AppearancePage::showSection(const QString &section, const QString &group)
{
    if (m_compositorSetup || !persistPendingOptions())
        return false;
    if (section == QStringLiteral("customize")) {
        if (!customizationGroups().contains(group))
            return false;
        if (m_lastOptionsThemeId != m_appearance->activeSelection().appThemeId)
            rebuildThemeOptions();
        for (int index = 0; index < m_optionPages->count(); ++index) {
            auto *page = m_optionPages->widget(index);
            if (page->property("dcOptionGroup").toString() != group)
                continue;
            m_optionPages->setCurrentWidget(page);
            setProperty("activeOptionGroup", group);
            m_sections->setCurrentWidget(m_optionsPage);
            m_optionsScroll->verticalScrollBar()->setValue(0);
            updateButtonsAndMeta();
            return true;
        }
        return false;
    }
    if (section == QStringLiteral("lab") && !m_labPage) {
        m_labPage = ElementPreview::createLab(m_appearance, m_sections);
        m_sections->addWidget(m_labPage);
    }
    setProperty("activeOptionGroup", {});
    m_sections->setCurrentWidget(section == QStringLiteral("icons") ? m_iconPage
        : section == QStringLiteral("lab") ? m_labPage : m_appPage);
    updateButtonsAndMeta();
    return true;
}

void AppearancePage::previewCurrentSelection()
{
    if (!m_appearance || !persistPendingOptions())
        return;
    AppearanceSelection sel = m_appearance->activeSelection();
    const QModelIndex appIdx = m_appTree->currentIndex();
    if (const QString id = appIdx.data(kThemeIdRole).toString(); !id.isEmpty())
        sel.appThemeId = id;
    const QModelIndex iconIdx = m_iconTree->currentIndex();
    if (const QString id = iconIdx.data(kThemeIdRole).toString(); !id.isEmpty())
        sel.iconThemeId = id;

    if (sel == m_appearance->activeSelection()) {
        updateButtonsAndMeta();
        return;
    }

    QString err;
    const auto theme = m_appearance->findAppTheme(sel.appThemeId);
    const bool newlySelectedCompositorTheme = !theme.background.compositorMaterial.isEmpty()
        && sel.appThemeId != m_appearance->activeSelection().appThemeId;
    const bool applied = newlySelectedCompositorTheme ? m_appearance->commit(sel, &err)
                                                      : m_appearance->preview(sel, &err);
    if (!applied) {
        if (newlySelectedCompositorTheme && !m_compositorSetup) {
            const QString setupProgram = m_appearance->compositorSetupProgram(theme);
            if (!setupProgram.isEmpty()) {
                setupCompositorMaterial(setupProgram, sel);
                return;
            }
        }
        m_statusLabel->setText(err);
        m_statusLabel->show();
    } else {
        m_statusLabel->clear();
        m_statusLabel->hide();
    }
    updateButtonsAndMeta();
}

void AppearancePage::setupCompositorMaterial(const QString &program, const AppearanceSelection &selection)
{
    const bool configured = m_appearance->managesCompositorMaterial();
    if (!configured) {
        const auto response = QMessageBox::question(this, tr("Set Up Liquid Glass"),
            tr("Liquid Glass needs the KWin Glass effect to refract the desktop. Setup installs the compatible "
               "effect and replaces stock Blur. Other windows may lose their blur while the integration is enabled. "
               "The system will ask for administrator authorization. Continue with setup?"),
            QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel);
        if (response != QMessageBox::Yes) {
            m_statusLabel->setText(tr("Liquid Glass is unavailable until its compositor backend is configured."));
            m_statusLabel->show();
            const QSignalBlocker blocked(m_appTree->selectionModel());
            selectEntryById(m_appTree, m_appProxy, m_appearance->activeSelection().appThemeId);
            updateButtonsAndMeta();
            return;
        }
    }

    auto *process = new QProcess(this);
    m_compositorSetup = process;
    m_appTree->setEnabled(false);
    m_iconTree->setEnabled(false);
    m_statusLabel->setText(tr("Setting up the Liquid Glass compositor backend…"));
    m_statusLabel->show();
    updateButtonsAndMeta();

    const auto completed = [this, process, selection, configured](bool ok, QString error) {
        if (m_compositorSetup != process)
            return;
        m_compositorSetup = nullptr;
        m_appTree->setEnabled(true);
        m_iconTree->setEnabled(true);
        process->deleteLater();
        if (ok && !m_appearance->commit(selection, &error)) {
            ok = false;
            if (!configured) {
                QString rollbackError;
                if (!m_appearance->releaseManagedCompositor(&rollbackError))
                    error += u'\n' + rollbackError;
            }
        }
        if (ok) {
            m_statusLabel->clear();
            m_statusLabel->hide();
        } else {
            const QSignalBlocker blocked(m_appTree->selectionModel());
            selectEntryById(m_appTree, m_appProxy, m_appearance->activeSelection().appThemeId);
            m_statusLabel->setText(error.isEmpty() ? tr("The required KWin Glass backend could not be activated.") : error);
            m_statusLabel->show();
        }
        updateButtonsAndMeta();
    };
    connect(process, &QProcess::errorOccurred, this, [process, completed](QProcess::ProcessError error) {
        if (error == QProcess::FailedToStart)
            completed(false, process->errorString());
    });
    connect(process, &QProcess::finished, this, [process, completed](int status, QProcess::ExitStatus exit) {
        completed(exit == QProcess::NormalExit && status == 0,
                  QString::fromUtf8(process->readAllStandardError()).trimmed());
    });
    process->start(program, {QStringLiteral("--graphical"),
        configured ? QStringLiteral("activate") : QStringLiteral("enable")});
}

bool AppearancePage::setColorOption(const QString &id, const QVariant &value)
{
    const auto theme = m_appearance->findAppTheme(m_appearance->activeSelection().appThemeId);
    const auto *input = m_optionPages->findChild<QPushButton *>(QStringLiteral("themeOption_") + id);
    if (!input || !input->isVisible() || !input->isEnabled() || !input->property("dcThemeColor").toBool())
        return false;
    if (!value.isValid())
        return input->property("dcInheritableColor").toBool() && setPendingParam(theme.id, id, {});
    const QColor color(value.toString());
    return color.isValid() && setPendingParam(theme.id, id, color.name(QColor::HexArgb));
}

bool AppearancePage::setPendingParam(const QString &themeId, const QString &paramId, const QVariant &value)
{
    return setPendingParams(themeId, {{paramId, value}});
}

bool AppearancePage::setPendingParams(const QString &themeId, const QVariantMap &changes)
{
    if (!m_appearance || themeId != m_appearance->activeSelection().appThemeId)
        return false;
    AppearanceSelection sel = m_appearance->activeSelection();
    auto &overrides = sel.paramOverrides[themeId];
    for (auto it = changes.cbegin(); it != changes.cend(); ++it) {
        if (it.value().isValid())
            overrides.insert(it.key(), it.value());
        else
            overrides.remove(it.key());
    }
    if (overrides.isEmpty())
        sel.paramOverrides.remove(themeId);
    QString err;
    const bool applied = m_appearance->preview(sel, &err);
    if (!applied) {
        m_statusLabel->setText(err);
        m_statusLabel->show();
    } else {
        m_pendingOptionThemeId = themeId;
        m_pendingOptionValues = sel.overridesForTheme(themeId);
        m_optionSaveTimer.start();
        m_statusLabel->clear();
        m_statusLabel->hide();
    }
    updateButtonsAndMeta();
    return applied;
}

bool AppearancePage::persistPendingOptions()
{
    if (!m_appearance || m_pendingOptionThemeId.isEmpty())
        return true;
    QString error;
    m_optionSaveTimer.stop();
    if (!m_appearance->persistThemeOptions(m_pendingOptionThemeId, m_pendingOptionValues, &error)) {
        m_statusLabel->setText(error);
        m_statusLabel->show();
        return false;
    }
    m_pendingOptionThemeId.clear();
    m_pendingOptionValues.clear();
    return true;
}

void AppearancePage::rebuildThemeOptions()
{
    if (!m_appearance || !m_optionsGroup)
        return;
    const ThemeEntry active = m_appearance->findAppTheme(m_appearance->activeSelection().appThemeId);
    const auto selectedGroup = property("activeOptionGroup").toString();
    const auto *oldScope = m_optionPages->findChild<QComboBox *>(QStringLiteral("themeMaterialScope"));
    const auto selectedScope = oldScope ? oldScope->currentText() : QString();
    while (m_optionPages->count() > 0) {
        auto *page = m_optionPages->widget(0);
        m_optionPages->removeWidget(page);
        delete page;
    }
    if (active.parameters.isEmpty()) {
        m_optionsGroup->hide();
        m_lastOptionsThemeId.clear();
        return;
    }

    m_lastOptionsThemeId = active.id;
    const QString themeId = active.id;
    const bool blurSupported = WindowEffects::isBlurBehindSupported();

    const bool compositorOwnsMaterial = m_appearance->resolvedBackground().compositorOwnsMaterial;
    const auto numericLabelWidth = fontMetrics().horizontalAdvance(QStringLiteral("0000000000000000000"));
    QHash<QString, QString> elementRoles;
    QHash<QString, QHash<ElementChannel, QString>> normalColors;
    for (const auto &parameter : active.parameters) {
        if (parameter.controlColorRole.isEmpty())
            continue;
        elementRoles.insert(parameter.scope, parameter.controlColorRole);
        if (parameter.controlColorSlot == ControlColorSlot::Fill)
            normalColors[parameter.scope].insert(ElementChannel::Background, parameter.id);
        else if (parameter.controlColorSlot == ControlColorSlot::Text)
            normalColors[parameter.scope].insert(ElementChannel::Foreground, parameter.id);
    }
    QHash<QString, QFormLayout *> forms;
    QHash<QString, QComboBox *> scopeSelectors;
    QHash<QString, QStackedWidget *> scopeStacks;
    for (const ThemeParameter &p : active.parameters) {
        if (!p.visible)
            continue;
        const QString group = p.group.isEmpty() ? QStringLiteral("Options") : p.group;
        auto *form = forms.value(group, nullptr);
        if (!form) {
            auto *page = new QWidget(m_optionPages);
            form = new QFormLayout(page);
            form->setContentsMargins(8, 8, 8, 8);
            form->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
            form->setLabelAlignment(Qt::AlignRight);
            form->setRowWrapPolicy(QFormLayout::WrapLongRows);
            page->setProperty("dcOptionGroup", group);
            m_optionPages->addWidget(page);
            forms.insert(group, form);
        }
        if (!p.scope.isEmpty()) {
            auto *selector = scopeSelectors.value(group);
            auto *stack = scopeStacks.value(group);
            if (!selector) {
                selector = new QComboBox(form->parentWidget());
                selector->setObjectName(QStringLiteral("themeMaterialScope"));
                selector->setAccessibleName(tr("Element"));
                stack = new ActivePageStack(form->parentWidget());
                form->addRow(tr("Element:"), selector);
                form->addRow(stack);
                connect(selector, &QComboBox::currentIndexChanged, stack, &QStackedWidget::setCurrentIndex);
                scopeSelectors.insert(group, selector);
                scopeStacks.insert(group, stack);
            }
            const auto key = group + u'\n' + p.scope;
            auto *scopedForm = forms.value(key);
            if (!scopedForm) {
                auto *page = new QWidget(stack);
                scopedForm = new QFormLayout(page);
                scopedForm->setContentsMargins(0, 4, 0, 0);
                scopedForm->setLabelAlignment(Qt::AlignRight);
                scopedForm->setRowWrapPolicy(QFormLayout::WrapLongRows);
                scopedForm->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
                forms.insert(key, scopedForm);
                stack->addWidget(page);
                selector->addItem(p.scope);
                if (p.scope == selectedScope)
                    selector->setCurrentIndex(selector->count() - 1);
            }
            form = scopedForm;
        }
        if (!p.controlColorRole.isEmpty() && (p.controlColorSlot == ControlColorSlot::Fill
            || p.controlColorSlot == ControlColorSlot::Text))
            continue;
        auto *editorParent = form->parentWidget();
        const QVariant current = m_appearance->effectiveParamValue(active, p.id);
        const QString pid = p.id;
        const QString objectName = QStringLiteral("themeOption_") + pid;
        const bool platformDisabled = p.type == QStringLiteral("bool") && !blurSupported
            && active.windowEffects.blurBehindRef == QStringLiteral("$param:") + p.id;
        if (p.type == QStringLiteral("bool")) {
            auto *check = new QCheckBox(p.label, editorParent);
            check->setObjectName(objectName);
            check->setChecked(current.toBool() != p.invertToggle);
            if (active.windowEffects.blurBehindRef == QStringLiteral("$param:") + p.id) {
                if (compositorOwnsMaterial) {
                    check->setText(tr("Desktop Glass"));
                }
                if (platformDisabled) {
                    check->setEnabled(false);
                    check->setToolTip(WindowEffects::blurUnavailableReason());
                }
            }
            connect(check, &QCheckBox::toggled, this, [this, themeId, pid, inverted = p.invertToggle](bool on) {
                setPendingParam(themeId, pid, on != inverted);
            });
            form->addRow(check);
        } else if (!p.elementResponseRole.isEmpty()) {
            auto *spin = new QSpinBox(editorParent);
            spin->setObjectName(objectName);
            spin->setAccessibleName(p.label);
            spin->setRange(-1, 100);
            spin->setSuffix(QStringLiteral("%"));
            spin->setKeyboardTracking(false);
            spin->setProperty("dcElementResponse", true);
            spin->setValue(current.toInt());
            connect(spin, &QSpinBox::valueChanged, this, [this, themeId, pid](int value) {
                setPendingParam(themeId, pid, value < 0 ? QVariant() : QVariant(value));
            });
            form->addRow(p.label + u':', spin);
        } else if (p.type == QStringLiteral("int")) {
            auto *row = new QWidget(editorParent);
            auto *hl = new QHBoxLayout(row);
            hl->setContentsMargins(0, 0, 0, 0);
            auto *slider = new QSlider(Qt::Horizontal, row);
            slider->setObjectName(QStringLiteral("themeSlider_") + pid);
            slider->setAccessibleName(p.label);
            slider->setRange(qRound(p.min), qRound(p.max));
            slider->setSingleStep(qMax(1, qRound(p.step)));
            slider->setValue(current.toInt());
            slider->setTickPosition(QSlider::TicksBelow);
            slider->setTickInterval(qMax(1, (slider->maximum() - slider->minimum()) / 4));
            slider->setMaximumWidth(300);
            auto *spin = new QSpinBox(row);
            spin->setObjectName(objectName);
            spin->setAccessibleName(p.label);
            spin->setKeyboardTracking(false);
            spin->setRange(qRound(p.min), qRound(p.max));
            spin->setSingleStep(qMax(1, qRound(p.step)));
            if (!p.unit.isEmpty())
                spin->setSuffix(p.unit == QStringLiteral("px") ? QStringLiteral(" px") : p.unit);
            spin->setValue(current.toInt());
            connect(slider, &QSlider::valueChanged, spin, &QSpinBox::setValue);
            connect(spin, &QSpinBox::valueChanged, slider, &QSlider::setValue);
            connect(spin, &QSpinBox::valueChanged, this, [this, themeId, pid](int val) {
                setPendingParam(themeId, pid, val);
            });
            hl->addWidget(slider, 1);
            hl->addWidget(spin);
            hl->addStretch();
            form->addRow(p.label + u':', row);
        } else if (p.type == QStringLiteral("double")) {
            auto *spin = new QDoubleSpinBox(editorParent);
            spin->setObjectName(objectName);
            spin->setAccessibleName(p.label);
            spin->setKeyboardTracking(false);
            spin->setRange(p.min, p.max);
            spin->setSingleStep(p.step);
            if (!p.unit.isEmpty())
                spin->setSuffix(p.unit == QStringLiteral("px") ? QStringLiteral(" px") : p.unit);
            spin->setValue(current.toDouble());
            connect(spin, &QDoubleSpinBox::valueChanged, this, [this, themeId, pid](double val) {
                setPendingParam(themeId, pid, val);
            });
            const double steps = (p.max - p.min) / p.step;
            if (p.step > 0 && steps >= 1 && steps <= 10000
                && qAbs(steps - qRound(steps)) < 0.000001) {
                auto *row = new QWidget(editorParent);
                auto *layout = new QHBoxLayout(row);
                layout->setContentsMargins(0, 0, 0, 0);
                auto *slider = new QSlider(Qt::Horizontal, row);
                slider->setObjectName(QStringLiteral("themeSlider_") + pid);
                slider->setAccessibleName(p.label);
                slider->setRange(0, qRound(steps));
                slider->setTickPosition(QSlider::TicksBelow);
                slider->setTickInterval(qMax(1, slider->maximum() / 4));
                slider->setMaximumWidth(300);
                slider->setValue(qRound((spin->value() - p.min) / p.step));
                connect(slider, &QSlider::valueChanged, spin, [spin, min = p.min, step = p.step](int index) {
                    spin->setValue(min + index * step);
                });
                connect(spin, &QDoubleSpinBox::valueChanged, slider, [slider, min = p.min, step = p.step](double value) {
                    const QSignalBlocker blocked(slider);
                    slider->setValue(qRound((value - min) / step));
                });
                layout->addWidget(slider, 1);
                layout->addWidget(spin);
                layout->addStretch();
                form->addRow(p.label + u':', row);
            } else {
                form->addRow(p.label + u':', spin);
            }
        } else if (p.type == QStringLiteral("enum")) {
            auto *combo = new QComboBox(editorParent);
            combo->setObjectName(objectName);
            combo->setAccessibleName(p.label);
            int selIdx = 0;
            for (int i = 0; i < p.options.size(); ++i) {
                combo->addItem(p.options.at(i).label, p.options.at(i).value);
                if (p.options.at(i).value == current.toString())
                    selIdx = i;
            }
            combo->setCurrentIndex(selIdx);
            connect(combo, &QComboBox::activated, this, [this, themeId, pid, combo](int idx) {
                setPendingParam(themeId, pid, combo->itemData(idx).toString());
            });
            form->addRow(p.label + u':', combo);
        } else if (p.type == QStringLiteral("color")) {
            auto *row = new QWidget(editorParent);
            auto *layout = new QHBoxLayout(row);
            layout->setContentsMargins(0, 0, 0, 0);
            auto *button = new QPushButton(row);
            button->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
            button->setObjectName(objectName);
            button->setAccessibleName(p.label);
            button->setProperty("dcThemeColor", true);
            button->setProperty("dcInheritableColor", !p.controlColorRole.isEmpty());
            layout->addWidget(button);
            connect(button, &QPushButton::clicked, this, [this, pid, button] {
                const QColor stored(button->property("dcThemeStoredColor").toString());
                const QColor resolved(button->property("dcThemeColorValue").toString());
                const QColor initial = stored.isValid() ? stored : resolved;
                const QColor chosen = QColorDialog::getColor(initial.isValid() ? initial : palette().color(QPalette::Accent),
                    this, tr("Choose Color"));
                if (chosen.isValid())
                    setColorOption(pid, chosen.name(QColor::HexArgb));
            });
            if (!p.controlColorRole.isEmpty()) {
                auto *inherit = new QToolButton(row);
                inherit->setObjectName(QStringLiteral("themeInherit_") + pid);
                inherit->setAutoRaise(true);
                inherit->setIcon(DesktopIcon::icon(QStringLiteral("edit-undo")));
                inherit->setToolTip(tr("Use inherited color"));
                inherit->setAccessibleName(tr("Use inherited color for %1").arg(p.label));
                DesktopIcon::setButtonSize(inherit, QSize(16, 16));
                connect(inherit, &QToolButton::clicked, this, [this, pid] { setColorOption(pid, {}); });
                layout->addWidget(inherit);
            }
            layout->addStretch();
            form->addRow(p.label + u':', row);
        } else if (p.type == QStringLiteral("image")) {
            auto *row = new QWidget(editorParent);
            auto *hl = new QHBoxLayout(row);
            hl->setContentsMargins(0, 0, 0, 0);
            auto *edit = new QLineEdit(current.toString(), row);
            edit->setReadOnly(true);
            auto *browse = new QPushButton(QStringLiteral("Browse..."), row);
            auto *clearBtn = new QPushButton(QStringLiteral("Clear"), row);
            connect(browse, &QPushButton::clicked, this, [this, themeId, pid, edit] {
                const QString file = QFileDialog::getOpenFileName(
                    this, QStringLiteral("Select Background Image"), {},
                    QStringLiteral("Images (*.png *.jpg *.jpeg *.webp *.bmp)"));
                if (file.isEmpty())
                    return;
                QString err;
                if (!BackdropWidget::validateImageFile(file, &err)) {
                    QMessageBox::warning(this, QStringLiteral("Invalid Image"), err);
                    return;
                }
                edit->setText(file);
                setPendingParam(themeId, pid, file);
            });
            connect(clearBtn, &QPushButton::clicked, this, [this, themeId, pid, edit] {
                edit->clear();
                setPendingParam(themeId, pid, QString());
            });
            hl->addWidget(edit, 1);
            hl->addWidget(browse);
            hl->addWidget(clearBtn);
            form->addRow(p.label + u':', row);
        }
        const int lastRow = form->rowCount() - 1;
        for (const auto role : {QFormLayout::LabelRole, QFormLayout::FieldRole, QFormLayout::SpanningRole}) {
            if (auto *item = lastRow >= 0 ? form->itemAt(lastRow, role) : nullptr; item && item->widget()) {
                auto *field = item->widget();
                const auto description = field->toolTip();
                auto *envelope = new QWidget(editorParent);
                envelope->setProperty("dcThemeTooltip", true);
                auto *layout = new QHBoxLayout(envelope);
                layout->setContentsMargins(0, 0, 0, 0);
                if (role == QFormLayout::LabelRole) {
                    if (auto *label = qobject_cast<QLabel *>(field)) {
                        label->setWordWrap(true);
                        label->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
                        envelope->setFixedWidth(numericLabelWidth);
                    }
                }
                delete form->takeAt(form->indexOf(field));
                layout->addWidget(field, 1);
                if (role != QFormLayout::LabelRole && p.type == QStringLiteral("color")) {
                    auto *warning = new PropertyWarning(field);
                    warning->setObjectName(QStringLiteral("themeWarning_") + p.id);
                    auto *colorLayout = static_cast<QHBoxLayout *>(field->layout());
                    colorLayout->insertWidget(colorLayout->count() - 1, warning, 0, Qt::AlignVCenter);
                }
                form->setWidget(lastRow, role, envelope);
                envelope->setToolTip(description);
                field->setProperty("dcThemeParam", p.id);
                field->setProperty("dcThemeDescription", description);
                field->setProperty("dcThemePlatformDisabled", platformDisabled && role != QFormLayout::LabelRole);
                field->setAccessibleDescription(field->toolTip());
                if (auto *input = field->findChild<QWidget *>(objectName); input) {
                    input->setToolTip(field->toolTip());
                    input->setAccessibleDescription(field->toolTip());
                }
            }
        }
    }

    for (auto role = elementRoles.cbegin(); role != elementRoles.cend(); ++role) {
        auto *form = forms.value(QStringLiteral("Elements\n") + role.key());
        if (!form)
            continue;
        const QString label = role.value() == QStringLiteral("inputs") ? tr("Text input")
            : role.value() == QStringLiteral("tabs") ? tr("Tab")
            : role.value() == QStringLiteral("primary") ? tr("Apply")
            : role.value() == QStringLiteral("destructive") ? tr("Delete")
            : role.value() == QStringLiteral("selection") || role.value() == QStringLiteral("menuSelection") ? tr("Item")
            : tr("Button");
        form->insertRow(0, new ElementStateEditor(m_appearance, role.value(), label, normalColors.value(role.key()),
            [this, themeId](const QVariantMap &changes) { return setPendingParams(themeId, changes); },
            form->parentWidget()));
    }

    for (auto it = scopeSelectors.cbegin(); it != scopeSelectors.cend(); ++it) {
        auto *selector = it.value();
        auto *reset = new QPushButton(tr("Reset Element Options"), selector->parentWidget());
        reset->setProperty("dcThemeScopeReset", true);
        connect(reset, &QPushButton::clicked, this, [this, selector] { resetOptions(selector->currentText()); });
        connect(selector, &QComboBox::currentIndexChanged, this, &AppearancePage::updateOptionAvailability);
        forms.value(it.key())->addRow(reset);
    }
    updateOptionAvailability();
    for (int i = 0; i < m_optionPages->count(); ++i) {
        if (m_optionPages->widget(i)->property("dcOptionGroup").toString() == selectedGroup)
            m_optionPages->setCurrentIndex(i);
    }
    m_optionsGroup->show();
}

bool AppearancePage::isCustomizing() const
{
    return m_sections->currentWidget() == m_optionsPage;
}

void AppearancePage::resetOptions(const QString &scope)
{
    auto selection = m_appearance->activeSelection();
    const auto theme = m_appearance->findAppTheme(selection.appThemeId);
    auto overrides = selection.overridesForTheme(theme.id);
    if (scope.isEmpty()) {
        if (QMessageBox::question(this, tr("Reset Theme Options"),
                tr("Restore the default theme settings?"),
                QMessageBox::Yes | QMessageBox::Cancel, QMessageBox::Cancel) != QMessageBox::Yes)
            return;
        overrides.clear();
    } else {
        for (const auto &key : scopeOverrideKeys(theme, scope))
            overrides.remove(key);
    }
    if (overrides.isEmpty())
        selection.paramOverrides.remove(theme.id);
    else
        selection.paramOverrides.insert(theme.id, overrides);

    QString error;
    if (!m_appearance->preview(selection, &error)) {
        m_statusLabel->setText(error);
        m_statusLabel->show();
        return;
    }
    m_pendingOptionThemeId = theme.id;
    m_pendingOptionValues = overrides;
    m_optionSaveTimer.start();
    rebuildThemeOptions();
    updateButtonsAndMeta();
}

void AppearancePage::updateOptionAvailability()
{
    const auto selection = m_appearance->activeSelection();
    const auto theme = m_appearance->findAppTheme(selection.appThemeId);
    const auto *style = MaterialStyle::fromStyle(QApplication::style());
    const bool gpu = style && style->opticalWorkerAvailable();
    const bool managedSettings = m_appearance->canCustomizeManagedCompositor();
    const bool compositorOwnsMaterial = m_appearance->resolvedBackground().compositorOwnsMaterial;
    const auto fields = m_optionsGroup->findChildren<QWidget *>();
    const auto overrides = selection.overridesForTheme(theme.id);
    if (m_themeReset)
        m_themeReset->setEnabled(!overrides.isEmpty());

    QHash<QString, QVector<ThemeContrastIssue>> warnings;
    const auto foregroundId = theme.foregroundColorParam;
    const bool usesCustomForeground = !foregroundId.isEmpty() && !m_appearance->accessibleTextEnabled()
        && m_appearance->effectiveParamValue(theme, theme.foregroundModeParam) == QStringLiteral("custom");
    if (style && m_lastOptionsThemeId == theme.id) {
        const auto colors = QApplication::palette();
        for (const auto &issue : style->contrastIssues(colors)) {
            for (const auto &parameterId : issue.parameterIds)
                warnings[parameterId].append(issue);
            if (usesCustomForeground && issue.minimum == 4.5
                && std::none_of(theme.parameters.cbegin(), theme.parameters.cend(), [&](const auto &parameter) {
                    return parameter.controlColorSlot == ControlColorSlot::Text && issue.parameterIds.contains(parameter.id);
                }))
                warnings[foregroundId].append(issue);
        }
        if (usesCustomForeground) {
            const auto background = m_appearance->resolvedBackground();
            if (background.readabilityColor.isValid()) {
                const auto ratio = ColorContrast::ratio(m_appearance->materialForeground(), background.readabilityColor);
                if (ratio < 4.5)
                    warnings[foregroundId].append({tr("Window"), tr("text and glass backing"), {}, ratio, 4.5, true,
                                                      m_appearance->materialForeground(), background.readabilityColor});
            }
        }
    }

    const auto showWarning = [this](PropertyWarning *warning, const QString &label,
                                    const QVector<ThemeContrastIssue> &issues) {
        QStringList measurements;
        QHash<QString, QStringList> scopes;
        bool estimated = false;
        for (const auto &issue : issues) {
            const auto measurement = tr("%1: %2:1 (target %3:1)")
                .arg(issue.pair, ColorContrast::displayRatio(issue.ratio), QString::number(issue.minimum));
            if (!scopes.contains(measurement))
                measurements.append(measurement);
            auto &affected = scopes[measurement];
            if (!affected.contains(issue.scope))
                affected.append(issue.scope);
            estimated |= issue.estimated;
        }
        QStringList lines;
        for (const auto &measurement : measurements)
            lines.append(tr("%1 (%2)").arg(scopes.value(measurement).join(tr(", ")), measurement));
        const auto summary = lines.size() > 1 || (!measurements.isEmpty() && scopes.value(measurements.first()).size() > 1)
            ? tr("Low contrast in multiple controls. Open for details.")
            : (lines.isEmpty() ? QString() : lines.first());
        if (estimated)
            lines.append(tr("Glass contrast is estimated against the app backing."));
        warning->setWarning(label, summary, lines.join(u'\n'));
    };

    for (auto *field : fields) {
        const auto id = field->property("dcThemeParam").toString();
        if (field->property("dcThemeScopeReset").toBool()) {
            const auto *selector = field->parentWidget()->findChild<QComboBox *>(QStringLiteral("themeMaterialScope"));
            const QString scope = selector ? selector->currentText() : QString();
            const auto keys = scopeOverrideKeys(theme, scope);
            field->setEnabled(!scope.isEmpty() && std::any_of(keys.cbegin(), keys.cend(),
                [&](const auto &key) { return overrides.contains(key); }));
        }
        if (id.isEmpty())
            continue;
        const auto it = std::find_if(theme.parameters.cbegin(), theme.parameters.cend(),
            [&](const auto &parameter) { return parameter.id == id; });
        if (it == theme.parameters.cend())
            continue;

        QString description = field->property("dcThemeDescription").toString();
        QString reason;
        if (it->compositorOwned && compositorOwnsMaterial)
            reason = tr("The compositor effect controls this property.");
        else if (it->requiresThemeForeground && m_appearance->accessibleTextEnabled())
            reason = tr("Global accessibility is managing the foreground.");
        else if (it->requiresManagedCompositor && !managedSettings)
            reason = tr("This setting needs the application-managed KWin Glass profile.");
        else if (it->requiresOpticalWorker && !gpu)
            reason = tr("Requires the optional GPU material worker.");
        else if (!m_appearance->parameterDependenciesMet(theme, *it))
            reason = it->disabledReason.isEmpty() ? tr("An enabling property is inactive.") : it->disabledReason;
        if (!reason.isEmpty())
            description += QStringLiteral("\n\n") + reason;
        field->setToolTip(description);
        if (auto *envelope = field->parentWidget(); envelope && envelope->property("dcThemeTooltip").toBool())
            envelope->setToolTip(description);
        field->setAccessibleDescription(description);
        if (auto *input = field->findChild<QWidget *>(QStringLiteral("themeOption_") + id)) {
            input->setToolTip(description);
            input->setAccessibleDescription(description);
        }
        const bool enabled = reason.isEmpty() && !field->property("dcThemePlatformDisabled").toBool();
        field->setEnabled(enabled);
        if (style && field->property("dcElementResponse").toBool()) {
            auto *spin = qobject_cast<QSpinBox *>(field);
            const auto role = it->elementResponseRole;
            const bool action = role == QStringLiteral("primary") || role == QStringLiteral("destructive");
            const auto fallback = style->elementResponse(action ? QStringLiteral("buttons") : QString(), it->elementResponse);
            spin->setSpecialValueText(tr("%1% (shared)").arg(qRound(fallback * 100)));
        }
        if (auto *colorButton = field->findChild<QPushButton *>(QStringLiteral("themeOption_") + id);
            colorButton && colorButton->property("dcThemeColor").toBool()) {
            const auto value = m_appearance->effectiveParamValue(theme, id).toString();
            const QColor stored(value);
            colorButton->setProperty("dcThemeStoredColor", value);
            const QColor color = style && !it->controlColorRole.isEmpty()
                ? style->effectiveElementColor(*it, QApplication::palette()) : stored;
            const auto colorKey = color.isValid() ? color.name(QColor::HexArgb) : value;
            if (!colorButton->property("dcThemeColorValue").isValid()
                || colorButton->property("dcThemeColorValue").toString() != colorKey) {
                colorButton->setProperty("dcThemeColorValue", colorKey);
                colorButton->setText(color.isValid()
                    ? color.name(color.alpha() == 255 ? QColor::HexRgb : QColor::HexArgb) : tr("Choose Color…"));
                QPixmap swatch(14, 14);
                swatch.fill(color.isValid() ? color : Qt::transparent);
                colorButton->setIcon(color.isValid() ? QIcon(swatch) : QIcon());
            }
            if (auto *inherit = field->findChild<QToolButton *>(QStringLiteral("themeInherit_") + id))
                inherit->setVisible(overrides.contains(id));
            if (auto *warning = field->findChild<QToolButton *>(QStringLiteral("themeWarning_") + id)) {
                showWarning(static_cast<PropertyWarning *>(warning), it->label,
                            enabled ? warnings.value(id) : QVector<ThemeContrastIssue>());
            }
        }
    }
}

void AppearancePage::updateButtonsAndMeta()
{
    if (!m_appearance)
        return;
    const bool dirty = m_appearance->hasPendingChanges();
    const bool customizing = m_sections->currentWidget() == m_optionsPage;
    const bool showThemeActions = !customizing && m_sections->currentWidget() != m_labPage;
    m_applyBtn->setVisible(showThemeActions);
    m_revertBtn->setVisible(showThemeActions);
    m_resetBtn->setVisible(showThemeActions);
    updateOptionAvailability();
    m_applyBtn->setEnabled(dirty && !m_compositorSetup);
    m_revertBtn->setEnabled(dirty && !m_compositorSetup);
    m_resetBtn->setEnabled(!m_compositorSetup);

    const auto active = m_appearance->findAppTheme(m_appearance->activeSelection().appThemeId);
    const auto groups = customizationGroups();
    if (m_sections->currentWidget() == m_optionsPage && groups.isEmpty()) {
        setProperty("activeOptionGroup", {});
        m_sections->setCurrentWidget(m_appPage);
    }
    const QSignalBlocker block(m_themeTabs);
    if (m_availableGroups != groups) {
        m_availableGroups = groups;
        while (m_themeTabs->count())
            m_themeTabs->removeTab(0);
        m_themeTabs->addTab(tr("Themes"));
        for (const auto &group : groups) {
            const int tab = m_themeTabs->addTab(group);
            m_themeTabs->setTabData(tab, group);
            m_themeTabs->setTabToolTip(tab, group);
        }
    }
    const bool options = m_sections->currentWidget() == m_optionsPage;
    m_themeTabs->setVisible(!groups.isEmpty() && (options || m_sections->currentWidget() == m_appPage));
    m_themeTabs->setEnabled(!m_compositorSetup);
    m_themeTabs->setCurrentIndex(options ? groups.indexOf(property("activeOptionGroup").toString()) + 1 : 0);
    if (options && active.id != m_lastOptionsThemeId)
        rebuildThemeOptions();
}

bool AppearancePage::confirmLeaveIfDirty()
{
    if (m_compositorSetup) {
        m_statusLabel->setText(tr("Wait for the compositor setup to finish or cancel system authorization."));
        m_statusLabel->show();
        return false;
    }
    if (!persistPendingOptions())
        return false;
    if (!m_appearance || !m_appearance->hasPendingChanges())
        return true;

    const auto reply = QMessageBox::question(
        this,
        QStringLiteral("Unapplied Appearance Changes"),
        QStringLiteral("Apply your appearance changes before leaving?"),
        QMessageBox::Apply | QMessageBox::Discard | QMessageBox::Cancel,
        QMessageBox::Apply);

    if (reply == QMessageBox::Cancel)
        return false;
    if (reply == QMessageBox::Apply) {
        QString err;
        if (!m_appearance->commit(m_appearance->activeSelection(), &err)) {
            QMessageBox::warning(this, QStringLiteral("Appearance"), err);
            return false;
        }
    } else {
        m_appearance->revertPreview();
    }
    m_statusLabel->clear();
    m_statusLabel->hide();
    return true;
}
