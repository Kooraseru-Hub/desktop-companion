#include "AppearanceManager.h"
#include "AppearancePage.h"
#include "BackdropWidget.h"
#include "MainWindow.h"
#include "WindowEffects.h"
#include "WindowChrome.h"
#include "DesktopIcon.h"
#include "HelpPage.h"
#ifdef DC_ENABLE_PLASMA
#include "PlasmaManagement.h"
#endif
#include "SplitterPersistence.h"
#include "SidebarNavigation.h"

#include <QApplication>
#include <QCloseEvent>
#include <QColorDialog>
#include <QDesktopServices>
#include <QDir>
#include <QDirIterator>
#include <QDialogButtonBox>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontMetrics>
#include <QFormLayout>
#include <QFrame>
#include <QGroupBox>
#include <QGridLayout>
#include <QHeaderView>
#include <QHBoxLayout>
#include <QInputDialog>
#include <QRegularExpression>
#include <QMenu>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QPointer>
#include <QProcessEnvironment>
#include <QScrollArea>
#include <QScrollBar>
#include <QScreen>
#include <QSettings>
#include <QSignalBlocker>
#include <QWindow>
#include <QSet>
#include <QShortcut>
#include <QSplitter>
#include <QStandardItemModel>
#include <QStandardPaths>
#include <QTabBar>
#include <QStyle>
#include <QStyleOption>
#include <QTreeWidgetItem>
#include <QSysInfo>
#include <QTextBrowser>
#include <QUrl>
#include <QUuid>
#include <QWhatsThis>

#include <algorithm>
#include <functional>

namespace {

// Preview mode and older runtimes can still supply the pre-collection shape.
QVariantMap boneGrouping(const QVariantMap &rig)
{
    const QVariantMap saved = rig.value(QStringLiteral("boneGrouping")).toMap();
    if (!saved.isEmpty())
        return saved;
    QVariantList groups, collisions;
    QVariantMap assignments;
    for (const QVariant &value : rig.value(QStringLiteral("springGroups")).toList()) {
        const QVariantMap spring = value.toMap();
        const QString id = spring.value(QStringLiteral("id")).toString();
        if (id == QStringLiteral("default")) continue;
        const QVariantList nodes = spring.value(QStringLiteral("nodeIds")).toList();
        groups.append(QVariantMap{{QStringLiteral("id"), id},
                                  {QStringLiteral("name"), spring.value(QStringLiteral("name"))},
                                  {QStringLiteral("nodeIds"), nodes}});
        for (const QVariant &node : nodes)
            assignments[node.toString()] = id;
        if (spring.value(QStringLiteral("enabled"), true).toBool()
            && spring.value(QStringLiteral("collisionEnabled"), true).toBool())
            collisions.append(QVariantMap{{QStringLiteral("first"), QStringLiteral("default")},
                                          {QStringLiteral("second"), id}});
    }
    return {{QStringLiteral("groups"), groups}, {QStringLiteral("assignments"), assignments},
            {QStringLiteral("collisions"), collisions}};
}

QVariantMap boneOrganization(const QVariantMap &rig)
{
    const QVariantMap stored = rig.value(QStringLiteral("organization")).toMap();
    // Older configs may contain an explicitly empty organization snapshot
    // alongside legacy groups. Treat those groups as the one-time migration
    // source so Rig and Physics don't show unrelated group sets.
    if (!stored.isEmpty() && !stored.value(QStringLiteral("groups")).toList().isEmpty()) {
        QVariantMap result{{QStringLiteral("groups"), stored.value(QStringLiteral("groups"))},
                           {QStringLiteral("assignments"), stored.value(QStringLiteral("assignments"))}};
        QVariantList groups = result.value(QStringLiteral("groups")).toList();
        for (QVariant &value : groups) {
            QVariantMap group = value.toMap();
            QStringList nodes;
            const QString id = group.value(QStringLiteral("id")).toString();
            const QVariantMap assignments = stored.value(QStringLiteral("assignments")).toMap();
            for (auto it = assignments.cbegin(); it != assignments.cend(); ++it)
                if (it.value().toString() == id) nodes.append(it.key());
            group[QStringLiteral("nodeIds")] = nodes;
            value = group;
        }
        result[QStringLiteral("groups")] = groups;
        return result;
    }
    const QVariantMap legacy = boneGrouping(rig);
    const QVariantList legacyGroups = legacy.value(QStringLiteral("groups")).toList();
    const QVariantMap primary = legacy.value(QStringLiteral("primary")).toMap();
    QVariantList groups;
    QVariantMap assignments;
    QMap<QString, QVariantMap> userGroups;
    QStringList groupOrder;
    for (const QVariant &value : legacyGroups) {
        const QVariantMap group = value.toMap();
        if (group.value(QStringLiteral("autoHumanoid"), false).toBool()) continue;
        const QString id = group.value(QStringLiteral("id")).toString();
        QVariantMap userGroup = group;
        userGroup[QStringLiteral("nodeIds")] = QStringList{};
        userGroups.insert(id, userGroup);
        groupOrder.append(id);
    }
    for (const QVariant &value : legacyGroups) {
        const QVariantMap group = value.toMap();
        if (group.value(QStringLiteral("autoHumanoid"), false).toBool()) continue;
        const QString id = group.value(QStringLiteral("id")).toString();
        for (const QVariant &nodeValue : group.value(QStringLiteral("nodeIds")).toList()) {
            const QString node = nodeValue.toString();
            const QString preferred = primary.value(node).toString();
            if (!assignments.contains(node)) assignments.insert(node, id);
            if (preferred == id && userGroups.contains(preferred)) assignments.insert(node, id);
        }
    }
    for (const QString &id : groupOrder) {
        QStringList nodes;
        for (auto assignment = assignments.cbegin(); assignment != assignments.cend(); ++assignment)
            if (assignment.value().toString() == id) nodes.append(assignment.key());
        QVariantMap group = userGroups.value(id);
        group[QStringLiteral("nodeIds")] = nodes;
        groups.append(group);
    }
    return {{QStringLiteral("groups"), groups}, {QStringLiteral("assignments"), assignments}};
}

void storeBoneOrganization(QVariantMap &rig, const QVariantMap &ui)
{
    QVariantMap assignments;
    for (const QVariant &value : ui.value(QStringLiteral("groups")).toList()) {
        const QVariantMap group = value.toMap();
        for (const QVariant &node : group.value(QStringLiteral("nodeIds")).toList())
            assignments[node.toString()] = group.value(QStringLiteral("id"));
    }
    rig[QStringLiteral("organization")] = QVariantMap{
        {QStringLiteral("groups"), ui.value(QStringLiteral("groups"))},
        {QStringLiteral("assignments"), assignments},
    };
    rig[QStringLiteral("boneGrouping")] = QVariant();
}

QVariantMap collisionFilter(const QVariantMap &rig)
{
    const QVariantMap saved = rig.value(QStringLiteral("collisionFilter")).toMap();
    if (!saved.isEmpty())
        return {{QStringLiteral("groups"), saved.value(QStringLiteral("groups"))},
                {QStringLiteral("collisions"), saved.value(QStringLiteral("collisions"))}};
    const QVariantMap legacy = boneGrouping(rig);
    return {{QStringLiteral("groups"), legacy.value(QStringLiteral("groups"))},
            {QStringLiteral("collisions"), legacy.value(QStringLiteral("collisions"))}};
}

void storeCollisionFilter(QVariantMap &rig, const QVariantMap &filter)
{
    rig[QStringLiteral("collisionFilter")] = QVariantMap{
        {QStringLiteral("groups"), filter.value(QStringLiteral("groups"))},
        {QStringLiteral("collisions"), filter.value(QStringLiteral("collisions"))},
    };
}

bool hasCollisionPair(const QVariantList &pairs, const QString &first, const QString &second)
{
    return std::any_of(pairs.cbegin(), pairs.cend(), [&](const QVariant &value) {
        const QVariantMap pair = value.toMap();
        const QString a = pair.value(QStringLiteral("first")).toString();
        const QString b = pair.value(QStringLiteral("second")).toString();
        return (a == first && b == second) || (a == second && b == first);
    });
}

void ensureBasicCollisionGroup(QVariantMap &rig, const QString &id, const QString &name)
{
    QVariantMap filter = collisionFilter(rig);
    QVariantList groups = filter.value(QStringLiteral("groups")).toList();
    const auto existing = std::find_if(groups.cbegin(), groups.cend(), [&](const QVariant &value) {
        return value.toMap().value(QStringLiteral("id")).toString() == id;
    });
    if (existing != groups.cend())
        return;

    groups.append(QVariantMap{{QStringLiteral("id"), id},
                              {QStringLiteral("name"), name},
                              {QStringLiteral("nodeIds"), QVariantList()}});
    filter[QStringLiteral("groups")] = groups;

    // A new Basic group starts with the same useful collision behavior as the
    // imported groups. Only pairs involving this new group are added, so an
    // existing Advanced matrix remains intact.
    QVariantList pairs = filter.value(QStringLiteral("collisions")).toList();
    const auto addPair = [&](const QString &other) {
        if (!hasCollisionPair(pairs, id, other))
            pairs.append(QVariantMap{{QStringLiteral("first"), id},
                                     {QStringLiteral("second"), other}});
    };
    addPair(QStringLiteral("default"));
    for (const QVariant &value : rig.value(QStringLiteral("springGroups")).toList()) {
        const QVariantMap spring = value.toMap();
        const QString other = spring.value(QStringLiteral("id")).toString();
        if (!other.isEmpty() && other != id
            && spring.value(QStringLiteral("enabled"), true).toBool()
            && spring.value(QStringLiteral("collisionEnabled"), true).toBool())
            addPair(other);
    }
    filter[QStringLiteral("collisions")] = pairs;
    storeCollisionFilter(rig, filter);
}

void ensureBasicMotionGroup(QVariantMap &rig, const QString &id, const QString &name)
{
    QVariantList groups = rig.value(QStringLiteral("springGroups")).toList();
    const auto existing = std::find_if(groups.cbegin(), groups.cend(), [&](const QVariant &value) {
        return value.toMap().value(QStringLiteral("id")).toString() == id;
    });
    if (existing != groups.cend())
        return;

    // A Rig group is available in Physics immediately, but motion remains off
    // until the user enables it. Existing records (including Advanced tuning)
    // are never rewritten by this group-oriented convenience path.
    groups.append(QVariantMap{
        {QStringLiteral("id"), id},
        {QStringLiteral("name"), name},
        {QStringLiteral("nodeIds"), QVariantList{}},
        {QStringLiteral("presetId"), QStringLiteral("standard.hair")},
        {QStringLiteral("enabled"), false},
        {QStringLiteral("influence"), 1.0},
        {QStringLiteral("damping"), 0.45},
        {QStringLiteral("gravityScale"), 1.0},
        {QStringLiteral("collisionEnabled"), true},
        {QStringLiteral("collisionScale"), 1.0},
    });
    rig[QStringLiteral("springGroups")] = groups;
}

QStringList effectiveGroupNodes(const QVariantMap &group, const QVariantMap &tree)
{
    if (!group.value(QStringLiteral("autoHumanoid"), false).toBool())
        return group.value(QStringLiteral("nodeIds")).toStringList();
    static const QSet<QString> bodyBones = {
        QStringLiteral("Hips"), QStringLiteral("Spine"), QStringLiteral("Chest"),
        QStringLiteral("Neck"), QStringLiteral("Head"), QStringLiteral("LeftUpperLeg"),
        QStringLiteral("LeftLowerLeg"), QStringLiteral("LeftFoot"), QStringLiteral("RightUpperLeg"),
        QStringLiteral("RightLowerLeg"), QStringLiteral("RightFoot"), QStringLiteral("LeftUpperArm"),
        QStringLiteral("LeftLowerArm"), QStringLiteral("RightUpperArm"), QStringLiteral("RightLowerArm")
    };
    QStringList nodes;
    for (const QVariant &value : tree.value(QStringLiteral("nodes")).toList()) {
        const QVariantMap node = value.toMap();
        if (bodyBones.contains(node.value(QStringLiteral("canonicalId")).toString()))
            nodes.append(node.value(QStringLiteral("id")).toString());
    }
    return nodes;
}

QScrollArea *makeVerticalScroll(QWidget *parent)
{
    auto *scroll = new QScrollArea(parent);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    return scroll;
}

QString buildExtensionFilter(const QVariantMap &provider)
{
    const QString name = provider.value(QStringLiteral("name")).toString();
    const QStringList exts = provider.value(QStringLiteral("extensions")).toStringList();
    if (exts.isEmpty())
        return QStringLiteral("%1 (*)").arg(name);
    QStringList patterns;
    for (const QString &ext : exts)
        patterns << QStringLiteral("*.%1").arg(ext);
    return QStringLiteral("%1 (%2)").arg(name, patterns.join(QLatin1Char(' ')));
}

QString buildCombinedFilter(const QString &allLabel, const QVariantList &providers, const QString &fallbackPatterns)
{
    QStringList allPatterns;
    QStringList individual;
    for (const auto &entry : providers) {
        const QVariantMap p = entry.toMap();
        individual << buildExtensionFilter(p);
        for (const QString &ext : p.value(QStringLiteral("extensions")).toStringList()) {
            const QString pat = QStringLiteral("*.%1").arg(ext);
            if (!allPatterns.contains(pat))
                allPatterns << pat;
        }
    }
    QStringList filters;
    if (!allPatterns.isEmpty())
        filters << QStringLiteral("%1 (%2)").arg(allLabel, allPatterns.join(QLatin1Char(' ')));
    else if (!fallbackPatterns.isEmpty())
        filters << QStringLiteral("%1 (%2)").arg(allLabel, fallbackPatterns);
    filters << individual;
    filters << QStringLiteral("All files (*)");
    return filters.join(QStringLiteral(";;"));
}

double parseTimeInput(const QString &raw, double durationSeconds)
{
    QString text = raw.trimmed();
    const bool fromEnd = text.startsWith(QLatin1Char('-'));
    if (fromEnd)
        text = text.mid(1).trimmed();

    double seconds = -1.0;
    if (text.contains(QLatin1Char(':'))) {
        const QStringList parts = text.split(QLatin1Char(':'));
        if (parts.size() == 2) {
            bool okM = false, okS = false;
            const int mins = parts[0].toInt(&okM);
            const double secs = parts[1].toDouble(&okS);
            if (okM && okS && mins >= 0 && secs >= 0.0)
                seconds = mins * 60.0 + secs;
        }
    } else {
        bool ok = false;
        const double val = text.toDouble(&ok);
        if (ok && val >= 0.0)
            seconds = val;
    }

    if (seconds < 0.0)
        return -1.0;
    if (fromEnd && durationSeconds > 0.0)
        seconds = qMax(0.0, durationSeconds - seconds);
    return seconds;
}

} // namespace

MainWindow::MainWindow(RuntimeBridge *bridge, AppearanceManager *appearance, QWidget *parent)
    : QMainWindow(parent)
    , m_bridge(bridge)
    , m_appearance(appearance)
{
    setWindowTitle(QStringLiteral("Desktop Companion"));
    {
        QSettings prefs;
        m_autoResizeWindow = prefs.value(QStringLiteral("ui/autoResizeWindow"), true).toBool();
    }
    resize(preferredPageSize(Page_Home));

    setupUi();
    if (m_appearance) {
        connect(m_appearance, &AppearanceManager::appearanceChanged,
                this, &MainWindow::refreshAppearanceIcons);
        connect(m_appearance, &AppearanceManager::guiGpuChanged,
                this, &MainWindow::syncGraphicsSelectors);
        connect(m_appearance, &AppearanceManager::effectsChanged,
                this, &MainWindow::applyWindowEffects);
        applyWindowEffects();
    }

    connect(m_bridge, &RuntimeBridge::stateChanged, this, &MainWindow::syncFromBridge);
    connect(m_bridge, &RuntimeBridge::emoteChanged, this, &MainWindow::syncEmotesFromBridge);
    connect(m_bridge, &RuntimeBridge::errorChanged, this, [this] {
        const QString err = m_bridge->error();
        if (err.isEmpty()) return;
        if (m_pickingWanderArea) {
            m_pickingWanderArea = false;
            show();
        }
        QMessageBox::warning(this, QStringLiteral("Desktop Companion"), err);
    });
    connect(m_bridge, &RuntimeBridge::busyChanged, this, [this] {
        if (!m_bridge->busy() && m_pickingWanderArea) {
            m_pickingWanderArea = false;
            show();
            activateWindow();
        }
        m_selectAreaButton->setEnabled(!m_bridge->busy() && m_bridge->runtimeAvailable());
        if (m_characterSyncButton)
            m_characterSyncButton->setEnabled(!m_bridge->busy() && m_bridge->runtimeAvailable()
                && (!currentCharacter().value(QStringLiteral("overrides")).toMap().isEmpty()
                    || !currentCharacter().value(QStringLiteral("scaleOverride")).toMap().isEmpty()));
    });
    connect(m_bridge, &RuntimeBridge::environmentChanged, this, &MainWindow::syncEnvironmentFromBridge);
    connect(m_bridge, &RuntimeBridge::characterPositionReset, this, [this](const QString &id) {
        const int page = m_stack->currentIndex();
        if (page != Page_Characters && (page != Page_CharacterDetail || m_selectedCharacterId != id))
            return;
        for (const QVariant &entry : m_bridge->companions()) {
            const QVariantMap character = entry.toMap();
            if (character.value(QStringLiteral("id")).toString() == id) {
                showFeedback(QStringLiteral("Reset position for %1.").arg(character.value(QStringLiteral("name")).toString()));
                return;
            }
        }
    });

    syncFromBridge();
    syncEmotesFromBridge();
    syncEnvironmentFromBridge();
    navigateTo(Page_Home);
}

void MainWindow::setupUi()
{
    auto *central = new QWidget(this);
    setCentralWidget(central);
    m_backdrop = new BackdropWidget(central);
    auto *root = new QVBoxLayout(central);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    m_chrome = new WindowChrome(this, central);
    root->addWidget(m_chrome);

    m_stack = new QStackedWidget(central);
    m_stack->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Ignored);
    m_stack->addWidget(buildHomePage());
    m_stack->addWidget(buildEmotesPage());
    m_stack->addWidget(buildEnvironmentPage());
    m_stack->addWidget(buildCharactersPage());
    m_stack->addWidget(buildCharacterDetailPage());
    m_stack->addWidget(buildLightingSettingsPage());
    m_appearancePage = new AppearancePage(m_appearance, m_stack);
    m_stack->addWidget(buildSettingsPage());
    m_stack->addWidget(new QWidget(m_stack)); // Reserved appearance route for existing callers.
    m_stack->addWidget(buildAboutPage());
    m_stack->addWidget(buildContributorsPage());
    m_stack->addWidget(buildAcknowledgmentsPage());
    m_stack->addWidget(buildSystemInformationPage());
    m_helpPage = new HelpPage(QDir(QCoreApplication::applicationDirPath()).absoluteFilePath(QStringLiteral("../share/desktop-companion/help")), m_stack);
    m_stack->addWidget(m_helpPage);
    root->addWidget(m_stack, 1);

    m_footer = new QWidget(central);
    auto *actions = new QHBoxLayout(m_footer);
    actions->setContentsMargins(12, 0, 12, 10);
    m_backButton = new QPushButton(DesktopIcon::icon(QStringLiteral("go-previous")),
                                   QStringLiteral("Back"), m_footer);
    m_backButton->setProperty("dcButtonRole", QStringLiteral("navigation"));
    connect(m_backButton, &QPushButton::clicked, this, [this] {
        switch (m_stack->currentIndex()) {
        case Page_LightingSettings: navigateTo(Page_CharacterDetail); break;
        case Page_CharacterDetail: navigateTo(Page_Characters); break;
        case Page_Settings:
            if (m_settingsContent->currentWidget() == m_appearancePage && m_appearancePage->isCustomizing())
                m_appearancePage->showSection(QStringLiteral("application"));
            else
                navigateTo(Page_Home);
            break;
        case Page_Contributors:
        case Page_Acknowledgments:
        case Page_SystemInformation: navigateTo(Page_About); break;
        default: navigateTo(Page_Home); break;
        }
    });
    actions->addWidget(m_backButton);
    m_feedback = new QLabel(m_footer);
    m_feedback->setTextFormat(Qt::PlainText);
    actions->addWidget(m_feedback, 1);
    auto *themeReset = m_appearancePage->themeResetButton();
    actions->addWidget(themeReset);
    m_resetAccessibility = new QPushButton(tr("Reset Accessibility Settings"), m_footer);
    m_resetAccessibility->hide();
    actions->addWidget(m_resetAccessibility);
    connect(m_resetAccessibility, &QPushButton::clicked, m_appearance, &AppearanceManager::resetAccessibility);
    const auto updateThemeReset = [this, themeReset] {
        const bool settings = m_stack->currentIndex() == Page_Settings;
        themeReset->setVisible(settings && m_settingsContent->currentWidget() == m_appearancePage
                               && m_appearancePage->isCustomizing());
        m_resetAccessibility->setVisible(settings && m_settingsContent->currentWidget() == m_accessibilityPage);
    };
    connect(m_appearancePage, &AppearancePage::customizationChanged, this, updateThemeReset);
    connect(m_stack, &QStackedWidget::currentChanged, this, updateThemeReset);
    connect(m_settingsContent, &QStackedWidget::currentChanged, this, updateThemeReset);
    root->addWidget(m_footer);
    m_feedbackTimer.setSingleShot(true);
    connect(&m_feedbackTimer, &QTimer::timeout, m_feedback, &QLabel::clear);
}

void MainWindow::showFeedback(const QString &message)
{
    m_feedback->setText(message);
    m_feedbackTimer.start(4200);
}

void MainWindow::closeEvent(QCloseEvent *event)
{
    if (m_appearancePage && !m_appearancePage->confirmLeaveIfDirty()) {
        event->ignore();
        return;
    }
#ifdef DC_ENABLE_PLASMA
    if (!m_quitting && PlasmaManagement::trayAvailable()) {
        hide();
        event->ignore();
        return;
    }
#endif
    m_bridge->shutdownRuntime();
    QMainWindow::closeEvent(event);
}

QWidget *MainWindow::buildHomePage()
{
    auto *scroll = new QScrollArea(m_stack);
    scroll->setWidgetResizable(true);
    scroll->setFocusPolicy(Qt::NoFocus);
    scroll->setFrameShape(QFrame::NoFrame);
    scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    auto *page = new QWidget(scroll);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(18, 18, 18, 18);
    layout->setSpacing(10);

    const auto addDestination = [this, page, layout](const QString &title,
                                                    const QString &description,
                                                    const QString &icon,
                                                    int targetPage,
                                                    int iconSize = 22) {
        auto *button = new QPushButton(page);
        button->setObjectName(QStringLiteral("destination%1").arg(targetPage));
        button->setProperty("dcButtonRole", QStringLiteral("navigation"));
        button->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
        button->setAccessibleName(title);
        button->setAccessibleDescription(description);
        button->setMinimumHeight(fontMetrics().lineSpacing() * 3 + 24);
        button->setAutoDefault(false);
        connect(button, &QPushButton::clicked, this, [this, targetPage] {
            navigateTo(targetPage);
        });
        for (auto key : {Qt::Key_Return, Qt::Key_Enter}) {
            auto *shortcut = new QShortcut(QKeySequence(key), button);
            shortcut->setContext(Qt::WidgetShortcut);
            connect(shortcut, &QShortcut::activated, button, &QPushButton::click);
        }

        auto *content = new QHBoxLayout(button);
        content->setContentsMargins(16, 12, 16, 12);
        content->setSpacing(12);
        auto *leading = new QLabel(button);
        leading->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
        leading->setAlignment(Qt::AlignCenter);
        DesktopIcon::setLabelIcon(leading, DesktopIcon::icon(icon), QSize(iconSize, iconSize));
        m_homeIconLabels.append({leading, {icon, iconSize}});
        content->addWidget(leading);

        auto *text = new QLabel(QStringLiteral("%1\n%2").arg(title, description), button);
        text->setTextFormat(Qt::PlainText);
        text->setWordWrap(true);
        content->addWidget(text, 1);

        auto *arrow = new QLabel(button);
        const auto direction = layoutDirection() == Qt::RightToLeft
            ? QStringLiteral("go-previous") : QStringLiteral("go-next");
        DesktopIcon::setLabelIcon(arrow, DesktopIcon::icon(direction), QSize(16, 16));
        m_homeIconLabels.append({arrow, {direction, 16}});
        content->addWidget(arrow);
        for (auto *label : {leading, text, arrow}) {
            label->setAttribute(Qt::WA_TransparentForMouseEvents);
            label->setForegroundRole(QPalette::ButtonText);
        }
        layout->addWidget(button, 1);
    };

    addDestination(QStringLiteral("Characters"), QStringLiteral("Manage and customize your companions"),
                   DesktopIcon::nameForRole(DesktopIcon::Role::Characters), Page_Characters);
    addDestination(QStringLiteral("Emotes"), QStringLiteral("Manage animations and synchronized performances"),
                   DesktopIcon::nameForRole(DesktopIcon::Role::Emotes), Page_Emotes, 22);
    addDestination(QStringLiteral("Environment"), QStringLiteral("Set up desktop space and interaction"),
                   DesktopIcon::nameForRole(DesktopIcon::Role::Environment), Page_Environment);
    addDestination(QStringLiteral("Settings"), QStringLiteral("Set application preferences"),
                   DesktopIcon::nameForRole(DesktopIcon::Role::Settings), Page_Settings);

    auto *footer = new QHBoxLayout();
    m_homeAboutButton = new QPushButton(DesktopIcon::icon(DesktopIcon::Role::About),
                                        QStringLiteral("About"), page);
    m_homeHelpButton = new QPushButton(DesktopIcon::icon(DesktopIcon::Role::Help),
                                       QStringLiteral("Help && Support"), page);
    m_homeAboutButton->setObjectName(QStringLiteral("destination%1").arg(Page_About));
    connect(m_homeAboutButton, &QPushButton::clicked, this, [this] { navigateTo(Page_About); });
    m_homeHelpButton->setObjectName(QStringLiteral("destination%1").arg(Page_Help));
    connect(m_homeHelpButton, &QPushButton::clicked, this, [this] { navigateTo(Page_Help); });
    footer->addWidget(m_homeAboutButton);
    footer->addStretch();
    footer->addWidget(m_homeHelpButton);
    layout->addLayout(footer);
    scroll->setWidget(page);
    return scroll;
}

QWidget *MainWindow::buildEmotesPage()
{
    m_emotesPage = new EmotesPage(m_bridge, m_stack);
    return m_emotesPage;
}

QWidget *MainWindow::buildEnvironmentPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(28, 16, 28, 20);
    layout->setSpacing(14);

    // Screen Area
    auto *wanderGroup = new QGroupBox(QStringLiteral("Screen Area"), content);
    auto *wanderForm = new QFormLayout(wanderGroup);
    m_wanderModeCombo = new QComboBox(wanderGroup);
    m_wanderModeCombo->addItem(QStringLiteral("Selected area"), QStringLiteral("inArea"));
    m_wanderModeCombo->addItem(QStringLiteral("Full screen"), QStringLiteral("fullScreen"));
    m_wanderModeCombo->addItem(QStringLiteral("Unbounded"), QStringLiteral("offScreen"));
    connect(m_wanderModeCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("wanderMode"), m_wanderModeCombo->itemData(idx)}});
    });

    auto *regionContainer = new QWidget(wanderGroup);
    m_wanderRegionRow = regionContainer;
    auto *regionRow = new QHBoxLayout(regionContainer);
    regionRow->setContentsMargins(0, 0, 0, 0);
    m_wanderRegionLabel = new QLabel(wanderGroup);
    m_wanderRegionLabel->setWordWrap(true);
    m_selectAreaButton = new QPushButton(DesktopIcon::icon(QStringLiteral("video-display")),
                                       QStringLiteral("Select area…"), wanderGroup);
    connect(m_selectAreaButton, &QPushButton::clicked, this, [this] {
        if (m_bridge->pickWanderArea()) {
            m_pickingWanderArea = true;
            hide();
        }
    });
    regionRow->addWidget(m_wanderRegionLabel, 1);
    regionRow->addWidget(m_selectAreaButton);

    wanderForm->addRow(QStringLiteral("Area boundary:"), m_wanderModeCombo);
    wanderForm->addRow(QStringLiteral("Active region:"), regionContainer);
    m_wanderRegionCaption = wanderForm->labelForField(regionContainer);
    layout->addWidget(wanderGroup);

    auto *windowRenderingGroup = new QGroupBox(QStringLiteral("Window Rendering"), content);
    auto *windowRenderingLayout = new QVBoxLayout(windowRenderingGroup);
    m_alwaysOnTopCheck = new QCheckBox(QStringLiteral("Always on top of windows"), windowRenderingGroup);
    m_alwaysOnTopCheck->setToolTip(QStringLiteral("Render the full character over application windows instead of clipping the parts behind them."));
    connect(m_alwaysOnTopCheck, &QCheckBox::toggled, this, [this](bool enabled) {
        if (!m_updatingUi)
            m_bridge->updateEnvironment({{QStringLiteral("alwaysOnTop"), enabled}});
    });
    windowRenderingLayout->addWidget(m_alwaysOnTopCheck);
    auto *projRow = new QHBoxLayout();
    projRow->addWidget(new QLabel(QStringLiteral("3D projection:"), windowRenderingGroup));
    m_cameraProjectionCombo = new QComboBox(windowRenderingGroup);
    m_cameraProjectionCombo->addItem(QStringLiteral("Perspective (3D depth)"), QStringLiteral("perspective"));
    m_cameraProjectionCombo->addItem(QStringLiteral("Orthographic (exact pixels)"), QStringLiteral("orthographic"));
    connect(m_cameraProjectionCombo, &QComboBox::activated, this, [this](int idx) {
        if (!m_updatingUi)
            m_bridge->updateEnvironment({{QStringLiteral("cameraProjection"), m_cameraProjectionCombo->itemData(idx)}});
    });
    projRow->addWidget(m_cameraProjectionCombo, 1);
    windowRenderingLayout->addLayout(projRow);
    m_pickingDebugCheck = new QCheckBox(QStringLiteral("Log pointer picking & Z-depth debug info"), windowRenderingGroup);
    m_pickingDebugCheck->setToolTip(QStringLiteral("Print overlapping candidates, Z depth, and selected character on every click in the shared world renderer log."));
    connect(m_pickingDebugCheck, &QCheckBox::toggled, this, [this](bool enabled) {
        if (!m_updatingUi)
            m_bridge->updateEnvironment({{QStringLiteral("pickingDebug"), enabled}});
    });
    windowRenderingLayout->addWidget(m_pickingDebugCheck);
    layout->addWidget(windowRenderingGroup);

    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}



QWidget *MainWindow::buildCharactersPage()
{
    auto *page = new QWidget(m_stack);
    auto *layout = new QVBoxLayout(page);

    auto *toolbar = new QHBoxLayout();
    toolbar->addStretch(1);
    const auto addAction = [page, toolbar](const QString &label, const QString &symbol) {
        auto *button = new QPushButton(DesktopIcon::icon(symbol), label, page);
        DesktopIcon::setButtonSize(button, QSize(16, 16));
        toolbar->addWidget(button);
        return button;
    };
    auto *refresh = addAction(QStringLiteral("Refresh"), QStringLiteral("view-refresh"));
    refresh->setEnabled(!m_bridge->busy());
    connect(m_bridge, &RuntimeBridge::busyChanged, refresh, [this, refresh] {
        refresh->setEnabled(!m_bridge->busy());
        refresh->setText(m_bridge->busy() ? QStringLiteral("Working…") : QStringLiteral("Refresh"));
    });
    connect(refresh, &QPushButton::clicked, m_bridge, &RuntimeBridge::refresh);
    auto *defaults = m_rosterDefaults = addAction(QStringLiteral("Defaults"), QStringLiteral("configure"));
    defaults->setToolTip(QStringLiteral("Configure default character settings"));
    connect(defaults, &QPushButton::clicked, this, &MainWindow::openDefaultCharacter);
    auto *add = m_rosterAdd = addAction(QStringLiteral("Add character"), QStringLiteral("list-add"));
    connect(add, &QPushButton::clicked, this, &MainWindow::addCharacter);
    layout->addLayout(toolbar);

    auto *tools = new QHBoxLayout();
    tools->setSpacing(8);
    m_characterSearch = new QLineEdit(page);
    m_characterSearch->setObjectName(QStringLiteral("characterSearch"));
    m_characterSearch->setPlaceholderText(QStringLiteral("Search names or model files"));
    m_characterSearch->setAccessibleName(QStringLiteral("Search characters"));
    m_characterSearch->setClearButtonEnabled(true);
    m_characterSearch->addAction(DesktopIcon::icon(QStringLiteral("edit-find")),
                                 QLineEdit::LeadingPosition);
    connect(m_characterSearch, &QLineEdit::textChanged, this, &MainWindow::syncRoster);
    tools->addWidget(m_characterSearch, 1);
    m_rosterFilter = new QComboBox(page);
    m_rosterFilter->addItems({QStringLiteral("All characters"), QStringLiteral("Active"), QStringLiteral("Inactive")});
    auto *showLabel = new QLabel(QStringLiteral("&Show:"), page);
    showLabel->setBuddy(m_rosterFilter);
    tools->addWidget(showLabel);
    tools->addWidget(m_rosterFilter);
    connect(m_rosterFilter, &QComboBox::currentIndexChanged, this, &MainWindow::syncRoster);
    layout->addLayout(tools);

    auto *characters = new QGroupBox(QStringLiteral("Characters"), page);
    auto *characterLayout = new QVBoxLayout(characters);
    m_rosterList = new QListWidget(characters);
    m_rosterList->setObjectName(QStringLiteral("characterRoster"));
    m_rosterList->setAccessibleName(QStringLiteral("Characters"));
    m_rosterList->setUniformItemSizes(true);
    characterLayout->addWidget(m_rosterList);

    auto *rosterActions = new QHBoxLayout();
    const auto addRosterAction = [page, rosterActions](const QString &text, const QString &icon) {
        auto *button = new QPushButton(DesktopIcon::icon(icon), text, page);
        DesktopIcon::setButtonSize(button, QSize(16, 16));
        rosterActions->addWidget(button);
        return button;
    };
    m_rosterConfigure = addRosterAction(QStringLiteral("Configure"), QStringLiteral("configure"));
    m_rosterReset = addRosterAction(QStringLiteral("Reset position"), QStringLiteral("edit-undo"));
    m_rosterDelete = addRosterAction(QStringLiteral("Delete character"), QStringLiteral("edit-delete"));
    m_rosterDelete->setProperty("dcButtonRole", QStringLiteral("destructive"));
    rosterActions->addStretch(1);
    characterLayout->addLayout(rosterActions);
    layout->addWidget(characters, 1);

    connect(m_rosterList, &QListWidget::currentItemChanged, this, &MainWindow::syncRosterDetails);
    connect(m_rosterList, &QListWidget::itemChanged, this, [this](const QListWidgetItem *item) {
        const QString id = item->data(Qt::UserRole).toString();
        const bool enabled = item->checkState() == Qt::Checked;
        // Process the change after Qt finishes dispatching the delegate event.
        QMetaObject::invokeMethod(this, [this, id, enabled] {
            if (m_bridge->runtimeAvailable())
                m_bridge->setCharacterEnabled(id, enabled);
        }, Qt::QueuedConnection);
    });
    connect(m_rosterList, &QListWidget::itemActivated, this, [this](const QListWidgetItem *item) {
        if (m_bridge->runtimeAvailable())
            openCharacterDetail(item->data(Qt::UserRole).toString());
    });
    connect(m_rosterConfigure, &QPushButton::clicked, this, [this] {
        openCharacterDetail(selectedRosterCharacter().value(QStringLiteral("id")).toString());
    });
    connect(m_rosterReset, &QPushButton::clicked, this, [this] {
        m_bridge->resetCharacterPosition(selectedRosterCharacter().value(QStringLiteral("id")).toString());
    });
    connect(m_rosterDelete, &QPushButton::clicked, this, [this] {
        const QVariantMap character = selectedRosterCharacter();
        confirmDeleteCharacter(character.value(QStringLiteral("id")).toString(),
                               character.value(QStringLiteral("name")).toString());
    });
    syncRoster();
    return page;
}

void MainWindow::addCharacter()
{
    QDialog dialog(this);
    dialog.setWindowTitle(QStringLiteral("Add character"));
    dialog.setObjectName(QStringLiteral("addCharacterDialog"));
    dialog.setMinimumWidth(470);
    auto *layout = new QVBoxLayout(&dialog);
    layout->setContentsMargins(20, 20, 20, 20);
    layout->setSpacing(14);
    auto *form = new QFormLayout();
    auto *name = new QLineEdit(&dialog);
    name->setPlaceholderText(QStringLiteral("Character name"));
    name->setMaxLength(100);
    form->addRow(QStringLiteral("Name"), name);
    auto *modelRow = new QHBoxLayout();
    auto *model = new QLabel(QStringLiteral("Choose a model file"), &dialog);
    auto *browse = new QPushButton(DesktopIcon::icon(QStringLiteral("document-open")),
                                   QStringLiteral("Browse…"), &dialog);
    model->setWordWrap(true);
    model->setTextFormat(Qt::PlainText);
    modelRow->addWidget(model, 1);
    modelRow->addWidget(browse);
    form->addRow(QStringLiteral("Model"), modelRow);
    layout->addLayout(form);
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Cancel, &dialog);
    auto *create = buttons->addButton(QStringLiteral("Create character"), QDialogButtonBox::AcceptRole);
    create->setEnabled(false);
    layout->addWidget(buttons);

    QString modelPath;
    const auto updateCreateButton = [create, name, &modelPath] {
        create->setEnabled(!name->text().trimmed().isEmpty() && !modelPath.isEmpty());
    };
    connect(browse, &QPushButton::clicked, &dialog, [this, &dialog, name, model, &modelPath, updateCreateButton] {
        const QString filter = buildCombinedFilter(QStringLiteral("Supported models"), m_bridge->modelProviders(),
                                                  QStringLiteral("*.vrm *.pmx"));
        const QString path = QFileDialog::getOpenFileName(&dialog, QStringLiteral("Select model file"), {}, filter);
        if (path.isEmpty())
            return;
        modelPath = path;
        model->setText(QFileInfo(path).fileName());
        model->setToolTip(path);
        if (name->text().trimmed().isEmpty())
            name->setText(QFileInfo(path).completeBaseName());
        updateCreateButton();
    });
    connect(name, &QLineEdit::textChanged, &dialog, updateCreateButton);
    connect(buttons, &QDialogButtonBox::accepted, &dialog, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);
    name->setFocus();
    if (dialog.exec() != QDialog::Accepted)
        return;

    m_characterSearch->clear();
    m_rosterFilter->setCurrentIndex(0);
    m_bridge->addCharacter(name->text(), modelPath, QString());
}

void MainWindow::confirmDeleteCharacter(const QString &id, const QString &name)
{
    QMessageBox confirmation(QMessageBox::Warning, QStringLiteral("Delete character"),
        QStringLiteral("Remove %1 from your roster?").arg(name), QMessageBox::Cancel, this);
    confirmation.setTextFormat(Qt::PlainText);
    auto *confirm = confirmation.addButton(QStringLiteral("Delete character"), QMessageBox::DestructiveRole);
    confirm->setProperty("dcButtonRole", QStringLiteral("destructive"));
    confirmation.setDefaultButton(QMessageBox::Cancel);
    confirmation.exec();
    if (confirmation.clickedButton() != confirm)
        return;
    if (m_stack->currentIndex() == Page_CharacterDetail)
        navigateTo(Page_Characters);
    m_bridge->removeCharacter(id);
}

void MainWindow::syncRoster()
{
    const auto *current = m_rosterList->currentItem();
    const QString currentId = current ? current->data(Qt::UserRole).toString() : QString();
    const int previousRow = m_rosterList->currentRow();
    m_rosterSnapshot = m_bridge->companions();
    m_rosterRuntimeAvailable = m_bridge->runtimeAvailable();
    m_rosterAdd->setEnabled(m_rosterRuntimeAvailable);
    m_rosterDefaults->setEnabled(m_rosterRuntimeAvailable);
    const QString query = m_characterSearch->text().trimmed();
    const int filter = m_rosterFilter->currentIndex();

    const QSignalBlocker blocker(m_rosterList);
    m_rosterList->clear();
    QListWidgetItem *selection = nullptr;
    for (const QVariant &entry : m_rosterSnapshot) {
        const QVariantMap character = entry.toMap();
        const QString id = character.value(QStringLiteral("id")).toString();
        const QString name = character.value(QStringLiteral("name")).toString();
        const QString model = QFileInfo(character.value(QStringLiteral("model")).toString()).fileName();
        const bool enabled = character.value(QStringLiteral("enabled")).toBool();
        if ((filter == 1 && !enabled) || (filter == 2 && enabled)
            || (!name.contains(query, Qt::CaseInsensitive) && !model.contains(query, Qt::CaseInsensitive)))
            continue;

        const QString modelName = model.isEmpty() ? QStringLiteral("Default model") : model;
        const bool customBehavior = !character.value(QStringLiteral("overrides")).toMap().isEmpty();
        const bool customScale = !character.value(QStringLiteral("scaleOverride")).toMap().isEmpty();
        const QString settingsSummary = customBehavior ? QStringLiteral("Custom settings")
            : customScale ? QStringLiteral("Custom scale") : QStringLiteral("Follows defaults");
        auto *item = new QListWidgetItem(
            QStringLiteral("%1\n%2\n%3").arg(name, modelName, settingsSummary), m_rosterList);
        item->setData(Qt::UserRole, id);
        item->setData(Qt::AccessibleTextRole, name);
        item->setData(Qt::AccessibleDescriptionRole,
                      QStringLiteral("Model: %1. Settings: %2.").arg(modelName, settingsSummary));
        item->setToolTip(QStringLiteral("%1\nModel: %2\nSettings: %3")
                             .arg(name, modelName, settingsSummary));
        item->setSizeHint(QSize(0, QFontMetrics(m_rosterList->font()).lineSpacing() * 3 + 10));
        item->setCheckState(enabled ? Qt::Checked : Qt::Unchecked);
        if (!m_rosterRuntimeAvailable)
            item->setFlags(item->flags() & ~Qt::ItemIsUserCheckable);
        if (id == currentId)
            selection = item;
    }
    if (selection)
        m_rosterList->setCurrentItem(selection);
    else if (m_rosterList->count() > 0)
        m_rosterList->setCurrentRow(qBound(0, previousRow, m_rosterList->count() - 1));
    syncRosterDetails();
}

QVariantMap MainWindow::selectedRosterCharacter() const
{
    const auto *item = m_rosterList->currentItem();
    if (!item)
        return {};
    const QString id = item->data(Qt::UserRole).toString();
    for (const QVariant &entry : m_rosterSnapshot) {
        const QVariantMap character = entry.toMap();
        if (character.value(QStringLiteral("id")).toString() == id)
            return character;
    }
    return {};
}

void MainWindow::syncRosterDetails()
{
    const QVariantMap character = selectedRosterCharacter();
    const bool hasSelection = !character.isEmpty();
    const bool enabled = character.value(QStringLiteral("enabled")).toBool();
    m_rosterConfigure->setEnabled(hasSelection && m_rosterRuntimeAvailable);
    m_rosterDelete->setEnabled(hasSelection && m_rosterRuntimeAvailable);
    m_rosterReset->setEnabled(hasSelection && enabled && m_rosterRuntimeAvailable);
    m_rosterReset->setToolTip(enabled ? QString() : QStringLiteral("Activate this character to reset its position."));
}

QWidget *MainWindow::buildCharacterDetailPage()
{
    auto *page = new QWidget(m_stack);
    auto *root = new QVBoxLayout(page);
    root->setContentsMargins(28, 16, 28, 16);

    auto *splitter = new QSplitter(Qt::Horizontal, page);
    splitter->setObjectName(QStringLiteral("characterDetailSplitter"));
    splitter->setChildrenCollapsible(false);
    m_charNavigation = new SidebarNavigation(splitter);
    m_charNavigation->setHeaderHidden(true);
    m_charNavigation->setObjectName(QStringLiteral("characterNavigation"));
    m_charNavigation->setSelectionMode(QAbstractItemView::SingleSelection);
    m_charNavigation->setIndentation(17);
    m_charNavigation->setAccessibleName(QStringLiteral("Character settings sections"));
    m_charNavigation->setMinimumWidth(142);
    m_charContentStack = new QStackedWidget(splitter);
    splitter->addWidget(m_charNavigation);
    splitter->addWidget(m_charContentStack);
    splitter->setStretchFactor(0, 0);
    splitter->setStretchFactor(1, 1);
    splitter->setSizes({180, 580});
    SplitterPersistence::bind(splitter, QStringLiteral("characterDetailSplitter"));
    root->addWidget(splitter, 1);

    const auto addNavigationPage = [this](QTreeWidgetItem *item, QWidget *content) {
        const int index = m_charContentStack->addWidget(content);
        item->setData(0, Qt::UserRole, index);
    };

    m_resetDefaultsFactoryBtn = new QPushButton(
        DesktopIcon::icon(QStringLiteral("edit-undo")),
        QStringLiteral("Reset to Factory"),
        page);
    DesktopIcon::setButtonSize(m_resetDefaultsFactoryBtn, QSize(16, 16));
    m_resetDefaultsFactoryBtn->setToolTip(QStringLiteral("Reset Default Character settings back to factory defaults"));
    m_resetDefaultsFactoryBtn->setVisible(false);
    connect(m_resetDefaultsFactoryBtn, &QPushButton::clicked, this, [this] {
        m_bridge->resetDefaultsToFactory();
    });
    auto *defaultsFooter = new QHBoxLayout();
    defaultsFooter->addStretch(1);
    defaultsFooter->addWidget(m_resetDefaultsFactoryBtn);
    root->addLayout(defaultsFooter);

    // 1. Behavior tab
    {
        auto *scroll = makeVerticalScroll(m_charContentStack);
        auto *w = new QWidget(scroll);
        auto *behaviorLayout = new QVBoxLayout(w);
        behaviorLayout->setContentsMargins(12, 12, 12, 12);
        behaviorLayout->setSpacing(12);

        auto *motionPage = new QWidget(m_charContentStack);
        auto *motionLayout = new QVBoxLayout(motionPage);
        motionLayout->setContentsMargins(8, 8, 8, 8);
        auto *appearancePage = new QWidget(m_charContentStack);
        auto *appearanceLayout = new QVBoxLayout(appearancePage);
        appearanceLayout->setContentsMargins(8, 8, 8, 8);
        auto *attachmentPage = new QWidget(m_charContentStack);
        auto *attachmentLayout = new QVBoxLayout(attachmentPage);
        attachmentLayout->setContentsMargins(8, 8, 8, 8);
        auto *generalGroup = new QGroupBox(QStringLiteral("General behavior"), w);
        auto *form = new QFormLayout(generalGroup);

        m_charPresetCombo = new QComboBox(w);
        m_charPresetCombo->addItem(QStringLiteral("Interactive"), QStringLiteral("interactive"));
        m_charPresetCombo->addItem(QStringLiteral("Stationary"), QStringLiteral("stationary"));
        connect(m_charPresetCombo, &QComboBox::activated, this, [this](int idx) {
            updateDependentControlStates();
            if (!m_updatingUi) {
                const bool stationary = m_charPresetCombo->itemData(idx).toString() == QStringLiteral("stationary");
                applyCharacterOrDefaultPatch({
                    {QStringLiteral("behaviorProfile"), m_charPresetCombo->itemData(idx)},
                    {QStringLiteral("behavior"), stationary ? QStringLiteral("idle") : QStringLiteral("roam")},
                });
            }
        });

        m_charHoverCombo = new QComboBox(w);
        m_charHoverCombo->addItem(QStringLiteral("Stop wandering"), QStringLiteral("stop"));
        m_charHoverCombo->addItem(QStringLiteral("Ignore pointer"), QStringLiteral("ignore"));
        connect(m_charHoverCombo, &QComboBox::activated, this, [this](int idx) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("hoverBehavior"), m_charHoverCombo->itemData(idx)}});
        });

        m_charFollowCursorCheck = new QCheckBox(QStringLiteral("Look toward cursor"), w);
        connect(m_charFollowCursorCheck, &QCheckBox::toggled, this, [this](bool val) {
            m_charLookTransitionSpin->setEnabled(val);
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("followCursor"), val}});
        });

        m_charLookTransitionSpin = new QDoubleSpinBox(w);
        m_charLookTransitionSpin->setRange(0.2, 3.0);
        m_charLookTransitionSpin->setSingleStep(0.1);
        m_charLookTransitionSpin->setSuffix(QStringLiteral(" s"));
        connect(m_charLookTransitionSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("lookTransition"), val}});
        });

        m_charLightingCombo = new QComboBox(w);
        m_charLightingCombo->addItem(QStringLiteral("Automatic"), QStringLiteral("auto"));
        m_charLightingCombo->addItem(QStringLiteral("MToon"), QStringLiteral("mtoon"));
        m_charLightingCombo->addItem(QStringLiteral("PBR"), QStringLiteral("pbr"));
        m_charLightingCombo->addItem(QStringLiteral("Unlit"), QStringLiteral("unlit"));
        connect(m_charLightingCombo, &QComboBox::activated, this, [this](int idx) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("lightingTechnology"), m_charLightingCombo->itemData(idx)}});
        });

        auto *lightingRow = new QHBoxLayout();
        lightingRow->setSpacing(8);
        lightingRow->addWidget(m_charLightingCombo, 1);

        m_lightingSettingsBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("configure")),
                                                QStringLiteral("Settings…"), w);
        DesktopIcon::setButtonSize(m_lightingSettingsBtn, QSize(14, 14));
        connect(m_lightingSettingsBtn, &QPushButton::clicked, this, [this] {
            syncLightingSettingsFromBridge();
            navigateTo(Page_LightingSettings);
        });
        lightingRow->addWidget(m_lightingSettingsBtn);

        m_charWalkAroundCheck = new QCheckBox(QStringLiteral("Walk around desktop"), w);
        connect(m_charWalkAroundCheck, &QCheckBox::toggled, this, [this](bool val) {
            updateDependentControlStates();
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("behavior"), val ? QStringLiteral("roam") : QStringLiteral("idle")}});
        });

        m_charTravelSpeedSpin = new QSpinBox(w);
        m_charTravelSpeedSpin->setRange(1, 2000);
        m_charTravelSpeedSpin->setSuffix(QStringLiteral(" px/s"));
        connect(m_charTravelSpeedSpin, QOverload<int>::of(&QSpinBox::valueChanged), this, [this](int val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("roamingSpeed"), val}});
        });

        form->addRow(QStringLiteral("Behavior preset:"), m_charPresetCombo);
        form->addRow(QStringLiteral("While hovering:"), m_charHoverCombo);
        behaviorLayout->addWidget(generalGroup);
        behaviorLayout->addStretch(1);

        auto *motionForm = new QFormLayout();
        motionForm->addRow(QString(), m_charWalkAroundCheck);
        motionForm->addRow(QStringLiteral("Travel speed:"), m_charTravelSpeedSpin);
        motionLayout->addLayout(motionForm);
        motionLayout->addStretch(1);

        auto *appearanceForm = new QFormLayout();
        appearanceForm->addRow(QStringLiteral("Lighting:"), lightingRow);
        appearanceLayout->addLayout(appearanceForm);
        appearanceLayout->addStretch(1);

        auto *lookForm = new QFormLayout();
        lookForm->addRow(QString(), m_charFollowCursorCheck);
        lookForm->addRow(QStringLiteral("Look transition:"), m_charLookTransitionSpin);
        appearanceLayout->insertLayout(0, lookForm);

        m_canvasPositionGroup = new QGroupBox(QStringLiteral("Canvas Position"), attachmentPage);
        auto *canvasForm = new QFormLayout(m_canvasPositionGroup);
        const auto positionSpin = [this](const QString &label, double limit, int decimals) {
            auto *spin = new QDoubleSpinBox(m_canvasPositionGroup);
            spin->setRange(-limit, limit);
            spin->setDecimals(decimals);
            spin->setKeyboardTracking(false);
            spin->setAccessibleName(label);
            return spin;
        };
        m_canvasX = positionSpin(QStringLiteral("Canvas X in desktop pixels"), 100000.0, 0);
        m_canvasY = positionSpin(QStringLiteral("Canvas Y in desktop pixels"), 100000.0, 0);
        m_canvasZ = positionSpin(QStringLiteral("Canvas Z in scene units"), 10.0, 2);
        m_canvasZ->setSingleStep(0.1);
        canvasForm->addRow(QStringLiteral("X (desktop px):"), m_canvasX);
        canvasForm->addRow(QStringLiteral("Y (desktop px):"), m_canvasY);
        canvasForm->addRow(QStringLiteral("Z (scene units):"), m_canvasZ);
        auto *positionReference = new QLabel(QStringLiteral("X and Y are measured at the character’s feet."), m_canvasPositionGroup);
        positionReference->setWordWrap(true);
        canvasForm->addRow(positionReference);
        auto *applyPosition = new QPushButton(QStringLiteral("Apply Position"), m_canvasPositionGroup);
        applyPosition->setProperty("dcButtonRole", QStringLiteral("primary"));
        applyPosition->setToolTip(QStringLiteral("Move this character and release any window attachment."));
        connect(applyPosition, &QPushButton::clicked, this, [this] {
            m_bridge->setCanvasPosition(m_selectedCharacterId, {
                {QStringLiteral("x"), m_canvasX->value()},
                {QStringLiteral("y"), m_canvasY->value()},
                {QStringLiteral("z"), m_canvasZ->value()},
            });
        });
        canvasForm->addRow(QString(), applyPosition);
        attachmentLayout->addWidget(m_canvasPositionGroup);

        auto *followRow = new QWidget(attachmentPage);
        auto *followLayout = new QHBoxLayout(followRow);
        followLayout->setContentsMargins(0, 0, 0, 0);
        m_charWindowFollowStatus = new QLabel(QStringLiteral("Drag onto a window to follow it"), followRow);
        m_charWindowReleaseBtn = new QPushButton(QStringLiteral("Release"), followRow);
        connect(m_charWindowReleaseBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->releaseCharacterWindow(m_selectedCharacterId);
        });
        followLayout->addWidget(m_charWindowFollowStatus, 1);
        followLayout->addWidget(m_charWindowReleaseBtn);
        attachmentLayout->addWidget(followRow);

        auto *windowGroup = new QGroupBox(QStringLiteral("Window Attachment Offsets"), attachmentPage);
        auto *windowForm = new QFormLayout(windowGroup);
        m_charWindowOffsetCheck = new QCheckBox(QStringLiteral("Apply window attachment offsets"), windowGroup);
        m_charWindowOffsetCheck->setToolTip(QStringLiteral("Apply Y and Z model-space offsets to supported sitting and lying poses, including window and taskbar placement."));
        connect(m_charWindowOffsetCheck, &QCheckBox::toggled, this, [this](bool enabled) {
            m_charWindowOffsetYSpin->setEnabled(enabled);
            m_charWindowOffsetZSpin->setEnabled(enabled);
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("windowOffsetEnabled"), enabled}});
        });
        windowForm->addRow(QString(), m_charWindowOffsetCheck);
        m_charWindowOffsetYSpin = new QDoubleSpinBox(windowGroup);
        m_charWindowOffsetYSpin->setRange(-10.0, 10.0);
        m_charWindowOffsetYSpin->setSingleStep(0.01);
        m_charWindowOffsetYSpin->setDecimals(2);
        m_charWindowOffsetYSpin->setPrefix(QStringLiteral("Y "));
        m_charWindowOffsetZSpin = new QDoubleSpinBox(windowGroup);
        m_charWindowOffsetZSpin->setRange(-10.0, 10.0);
        m_charWindowOffsetZSpin->setSingleStep(0.01);
        m_charWindowOffsetZSpin->setDecimals(2);
        m_charWindowOffsetZSpin->setPrefix(QStringLiteral("Z "));
        auto *offsetRow = new QWidget(windowGroup);
        auto *offsetLayout = new QHBoxLayout(offsetRow);
        offsetLayout->setContentsMargins(0, 0, 0, 0);
        offsetLayout->addWidget(m_charWindowOffsetYSpin);
        offsetLayout->addWidget(m_charWindowOffsetZSpin);
        connect(m_charWindowOffsetYSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double value) {
            if (!m_updatingUi) applyCharacterOrDefaultPatch({{QStringLiteral("windowOffsetY"), value}});
        });
        connect(m_charWindowOffsetZSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double value) {
            if (!m_updatingUi) {
                const auto key = m_bridge->renderMode() == QStringLiteral("sharedWorld")
                    ? QStringLiteral("windowPaneDepth") : QStringLiteral("windowOffsetZ");
                applyCharacterOrDefaultPatch({{key, value}});
            }
        });
        windowForm->addRow(QStringLiteral("Window offsets (model units)"), offsetRow);
        attachmentLayout->addWidget(windowGroup);
        attachmentLayout->addStretch(1);

        scroll->setWidget(w);
        m_behaviorNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Behavior")});
        m_behaviorNavigationItem->setFlags(m_behaviorNavigationItem->flags() & ~Qt::ItemIsSelectable);
        m_behaviorNavigationItem->setExpanded(true);
        m_generalNavigationItem = new QTreeWidgetItem(m_behaviorNavigationItem, {QStringLiteral("General")});
        auto *motionNavigationItem = new QTreeWidgetItem(m_behaviorNavigationItem, {QStringLiteral("Motion")});
        auto *appearanceNavigationItem = new QTreeWidgetItem(m_behaviorNavigationItem, {QStringLiteral("Appearance")});
        auto *windowNavigationItem = new QTreeWidgetItem(m_behaviorNavigationItem, {QStringLiteral("Pose & Offsets")});
        auto *ikNavigationItem = new QTreeWidgetItem(m_behaviorNavigationItem, {QStringLiteral("IK")});
        auto *ikPage = new QWidget(m_charContentStack);
        auto *ikLayout = new QVBoxLayout(ikPage);
        m_behaviorIkLayout = ikLayout;
        ikLayout->setContentsMargins(8, 8, 8, 8);
        ikLayout->addStretch(1);
        addNavigationPage(ikNavigationItem, ikPage);
        addNavigationPage(m_generalNavigationItem, scroll);
        addNavigationPage(motionNavigationItem, motionPage);
        addNavigationPage(appearanceNavigationItem, appearancePage);
        addNavigationPage(windowNavigationItem, attachmentPage);
    }

    {
        auto *page = new QWidget(m_charContentStack);
        auto *layout = new QVBoxLayout(page);
        auto *group = new QGroupBox(QStringLiteral("Character scale"), page);
        auto *form = new QFormLayout(group);
        form->setFieldGrowthPolicy(QFormLayout::ExpandingFieldsGrow);

        m_inheritScaleCheck = new QCheckBox(QStringLiteral("Use Default Character scale"), group);
        m_inheritScaleCheck->setObjectName(QStringLiteral("inheritCharacterScale"));
        form->addRow(m_inheritScaleCheck);

        m_scaleModeCombo = new QComboBox(group);
        m_scaleModeCombo->addItem(QStringLiteral("Fit to height"), QStringLiteral("fitToHeight"));
        m_scaleModeCombo->addItem(QStringLiteral("Use model scale"), QStringLiteral("modelScale"));
        auto *methodLabel = new QLabel(QStringLiteral("&Method:"), group);
        methodLabel->setBuddy(m_scaleModeCombo);
        form->addRow(methodLabel, m_scaleModeCombo);

        m_scaleModeDescription = new QLabel(group);
        m_scaleModeDescription->setWordWrap(true);
        m_scaleModeDescription->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
        form->addRow(QString(), m_scaleModeDescription);

        auto *sizeRow = new QWidget(group);
        sizeRow->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
        auto *sizeLayout = new QHBoxLayout(sizeRow);
        sizeLayout->setContentsMargins(0, 0, 0, 0);
        m_scaleSlider = new QSlider(Qt::Horizontal, sizeRow);
        // The slider has 5% stops. The spin box also supports exact percentages.
        m_scaleSlider->setRange(5, 40);
        m_scaleSlider->setTickInterval(5);
        m_scaleSlider->setTickPosition(QSlider::TicksBelow);
        m_scaleSlider->setPageStep(5);
        m_scaleSlider->setTracking(false);
        m_scaleSlider->setAccessibleName(QStringLiteral("Size in 5 percent steps"));
        m_scaleSlider->setToolTip(QStringLiteral("25% to 200% in 5% steps"));
        m_charSizeSpin = new QSpinBox(sizeRow);
        m_charSizeSpin->setRange(25, 200);
        m_charSizeSpin->setSuffix(QStringLiteral("%"));
        m_charSizeSpin->setKeyboardTracking(false);
        sizeLayout->addWidget(m_scaleSlider, 1);
        sizeLayout->addWidget(m_charSizeSpin);
        auto *sizeLabel = new QLabel(QStringLiteral("&Size:"), group);
        sizeLabel->setBuddy(m_charSizeSpin);
        form->addRow(sizeLabel, sizeRow);

        const auto applyScale = [this] {
            if (m_updatingUi || (!m_editingDefaults && m_inheritScaleCheck->isChecked()))
                return;
            const auto mode = m_scaleModeCombo->currentData();
            const int size = m_charSizeSpin->value();
            if (m_editingDefaults)
                m_bridge->updateDefaults({{QStringLiteral("scaleMode"), mode}, {QStringLiteral("size"), size}});
            else
                m_bridge->setCharacterScale(m_selectedCharacterId,
                    {{QStringLiteral("mode"), mode}, {QStringLiteral("percent"), size}});
        };
        connect(m_scaleModeCombo, &QComboBox::activated, this, applyScale);
        connect(m_inheritScaleCheck, &QCheckBox::toggled, this, [this, applyScale](bool inherit) {
            if (m_updatingUi || m_editingDefaults)
                return;
            if (inherit)
                m_bridge->setCharacterScale(m_selectedCharacterId, {});
            else
                applyScale();
        });
        connect(m_scaleSlider, &QSlider::sliderMoved, this, [this](int step) {
            const QSignalBlocker blocker(m_charSizeSpin);
            m_charSizeSpin->setValue(step * 5);
        });
        connect(m_scaleSlider, &QSlider::valueChanged, this, [this](int step) {
            if (!m_updatingUi)
                m_charSizeSpin->setValue(step * 5);
        });
        connect(m_scaleSlider, &QSlider::sliderReleased, this, applyScale);
        connect(m_charSizeSpin, &QSpinBox::valueChanged, this, [this, applyScale](int size) {
            if (m_updatingUi)
                return;
            const QSignalBlocker blocker(m_scaleSlider);
            m_scaleSlider->setValue((size + 2) / 5);
            applyScale();
        });

        layout->addWidget(group);
        layout->addStretch();
        auto *scaleItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Scale")});
        addNavigationPage(scaleItem, page);
    }

    // 2. Animations tab
    {
        auto *w = new QWidget(m_charContentStack);
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);
        v->setSpacing(8);

        m_charAnimCategoryCombo = new QTabWidget(w);
        const QStringList playlistLabels{QStringLiteral("Idle"), QStringLiteral("Walk"), QStringLiteral("Sit"), QStringLiteral("Lay")};
        for (const QString &label : playlistLabels) {
            auto *playlistPage = new QWidget(m_charAnimCategoryCombo);
            auto *playlistLayout = new QVBoxLayout(playlistPage);
            playlistLayout->setContentsMargins(4, 4, 4, 4);
            m_charAnimCategoryCombo->addTab(playlistPage, label);
        }
        m_charAnimList = new QListWidget(m_charAnimCategoryCombo->widget(0));
        qobject_cast<QVBoxLayout *>(m_charAnimCategoryCombo->widget(0)->layout())->addWidget(m_charAnimList);
        connect(m_charAnimCategoryCombo, &QTabWidget::currentChanged, this, [this](int index) {
            if (index < 0) return;
            auto *page = m_charAnimCategoryCombo->widget(index);
            m_charAnimList->setParent(page);
            qobject_cast<QVBoxLayout *>(page->layout())->addWidget(m_charAnimList);
            syncCharacterDetailFromBridge();
        });
        m_animationSearch = new QLineEdit(w);
        m_animationSearch->setPlaceholderText(QStringLiteral("Search animations…"));
        connect(m_animationSearch, &QLineEdit::textChanged, this, [this](const QString &query) {
            const QString needle = query.trimmed();
            for (int i = 0; i < m_charAnimList->count(); ++i) {
                auto *item = m_charAnimList->item(i);
                item->setHidden(!needle.isEmpty()
                    && !item->data(Qt::UserRole + 1).toString().contains(needle, Qt::CaseInsensitive)
                    && !item->toolTip().contains(needle, Qt::CaseInsensitive));
            }
        });
        auto *weightControls = new QFormLayout();
        m_animationWeight = new QSpinBox(w);
        m_animationWeight->setRange(1, 100);
        m_animationWeight->setToolTip(QStringLiteral("Relative chance within the current playlist."));
        weightControls->addRow(QStringLiteral("Selected animation weight:"), m_animationWeight);
        connect(m_charAnimList, &QListWidget::currentItemChanged, this, &MainWindow::syncAnimationWeight);
        connect(m_animationWeight, &QSpinBox::editingFinished, this, [this] {
            const auto *item = m_charAnimList->currentItem();
            if (!item || !m_animationWeight->isEnabled())
                return;
            const QString key = animationPlaylistKey();
            const auto settings = m_editingDefaults ? m_bridge->defaults() : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = settings.value(key).toMap();
            const QStringList paths = playlist.value(QStringLiteral("clips")).toStringList();
            const int index = paths.indexOf(item->data(Qt::UserRole).toString());
            if (index < 0)
                return;
            QVariantList weights = playlist.value(QStringLiteral("weights")).toList();
            while (weights.size() < paths.size())
                weights.append(1);
            if (weights.at(index).toInt() == m_animationWeight->value())
                return;
            weights[index] = m_animationWeight->value();
            playlist[QStringLiteral("weights")] = weights;
            applyCharacterOrDefaultPatch({{key, playlist}});
        });
        connect(m_charAnimList, &QListWidget::itemChanged, this, [this](QListWidgetItem *item) {
            const QString key = animationPlaylistKey();
            const auto settings = m_editingDefaults ? m_bridge->defaults() : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = settings.value(key).toMap();
            QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
            QVariantList weights = playlist.value(QStringLiteral("weights")).toList();
            QStringList names = playlist.value(QStringLiteral("names")).toStringList();
            const QString path = item->data(Qt::UserRole).toString();
            const int oldIndex = clips.indexOf(path);
            const bool checked = item->checkState() == Qt::Checked;
            if (checked == (oldIndex >= 0))
                return;
            if (!checked && clips.size() == 1 && (key == QStringLiteral("idlePlaylist") || key == QStringLiteral("walkPlaylist"))) {
                const QSignalBlocker blocker(m_charAnimList);
                item->setCheckState(Qt::Checked);
                showFeedback(QStringLiteral("This playlist needs at least one animation."));
                return;
            }
            while (weights.size() < clips.size()) weights.append(1);
            while (names.size() < clips.size()) names.append(QString());
            if (checked) {
                clips.append(path);
                weights.append(1);
                names.append(QString());
            } else {
                clips.removeAt(oldIndex);
                weights.removeAt(oldIndex);
                names.removeAt(oldIndex);
            }
            playlist[QStringLiteral("clips")] = clips;
            playlist[QStringLiteral("weights")] = weights;
            playlist[QStringLiteral("names")] = names;
            // The snapshot can rebuild the list. Let the checkbox delegate finish first.
            const bool defaults = m_editingDefaults;
            const QString id = m_selectedCharacterId;
            QMetaObject::invokeMethod(this, [this, key, playlist, defaults, id] {
                if (defaults)
                    m_bridge->updateDefaults({{key, playlist}});
                else if (!id.isEmpty())
                    m_bridge->updateCharacterSettings(id, {{key, playlist}});
            }, Qt::QueuedConnection);
        });
        connect(m_charAnimList, &QListWidget::itemDoubleClicked, this, [this](QListWidgetItem *item) {
            const QString catKey = animationPlaylistKey();
            const QVariantMap source = m_editingDefaults ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList names = playlist.value(QStringLiteral("names")).toStringList();
            const int row = playlist.value(QStringLiteral("clips")).toStringList().indexOf(item->data(Qt::UserRole).toString());
            if (row < 0) return;
            while (names.size() < playlist.value(QStringLiteral("clips")).toStringList().size()) names.append(QString());
            const QString name = QInputDialog::getText(this, QStringLiteral("Animation name"),
                QStringLiteral("Display name:"), QLineEdit::Normal, item->data(Qt::UserRole + 1).toString());
            if (name.trimmed().isEmpty()) return;
            names[row] = name.trimmed();
            playlist[QStringLiteral("names")] = names;
            applyCharacterOrDefaultPatch({{catKey, playlist}});
        });
        auto *animActionsRow = new QHBoxLayout();
        auto *addAnimBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                           QStringLiteral("Add Animation…"), w);
        DesktopIcon::setButtonSize(addAnimBtn, QSize(16, 16));
        connect(addAnimBtn, &QPushButton::clicked, this, [this] {
            const QString filter = buildCombinedFilter(
                QStringLiteral("Supported Motions"), m_bridge->motionProviders(), QStringLiteral("*.vrma *.dcmotion *.vmd *.anim"));
            const QStringList files = QFileDialog::getOpenFileNames(
                this, QStringLiteral("Add Animation Clips"), QString(), filter);
            if (files.isEmpty())
                return;

            const QString catKey = animationPlaylistKey();
            const QVariantMap source = m_editingDefaults
                ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
            QStringList names = playlist.value(QStringLiteral("names")).toStringList();
            QVariantList weights = playlist.value(QStringLiteral("weights")).toList();
            for (const QString &f : files) {
                if (!clips.contains(f)) {
                    clips.append(f);
                    names.append(QString());
                }
            }
            while (weights.size() < clips.size()) weights.append(1);
            while (weights.size() > clips.size()) weights.removeLast();
            for (QVariant &weight : weights) {
                const int value = weight.toInt();
                if (value < 1 || value > 100) weight = 1;
            }
            playlist[QStringLiteral("weights")] = weights;
            playlist[QStringLiteral("clips")] = clips;
            while (names.size() < clips.size()) names.append(QString());
            playlist[QStringLiteral("names")] = names;
            applyCharacterOrDefaultPatch({{catKey, playlist}});
        });

        animActionsRow->addStretch(1);
        animActionsRow->addWidget(addAnimBtn);

        v->addWidget(m_animationSearch);
        v->addWidget(m_charAnimCategoryCombo, 1);
        v->addLayout(weightControls);
        v->addLayout(animActionsRow);

        addNavigationPage(new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Animations")}), w);
    }

    // 3. Rig tab: source hierarchy, semantic mapping labels, and viewport overlays.
    {
        auto *scroll = makeVerticalScroll(m_charContentStack);
        auto *w = new QWidget(scroll);
        m_rigPage = scroll;
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);
        v->setSpacing(8);

        auto *rigOptions = new QHBoxLayout();
        auto *policyLabel = new QLabel(QStringLiteral("Assignment policy:"), w);
        auto *policyCombo = new QComboBox(w);
        policyCombo->setObjectName(QStringLiteral("boneAssignmentPolicyCombo"));
        policyCombo->addItem(QStringLiteral("Auto"), QStringLiteral("auto"));
        policyCombo->addItem(QStringLiteral("Control bones"), QStringLiteral("control"));
        policyCombo->addItem(QStringLiteral("Deform bones"), QStringLiteral("deform"));
        policyCombo->addItem(QStringLiteral("Custom rules"), QStringLiteral("custom"));
        policyCombo->setToolTip(QStringLiteral(
            "Controls which bones receive canonical humanoid mapping. "
            "Native skeletal constraints (e.g. PMX append/grant links) always remain active."));
        connect(policyCombo, &QComboBox::activated, this, [this, policyCombo] {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("boneAssignmentPolicy"), policyCombo->currentData().toString()}});
        });
        rigOptions->addWidget(policyLabel);
        rigOptions->addWidget(policyCombo);
        rigOptions->addStretch(1);
        m_rigSkeletonCheck = new QCheckBox(QStringLiteral("Skeleton"), w);
        m_rigNamesCheck = new QCheckBox(QStringLiteral("Bone labels"), w);
        connect(m_rigSkeletonCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi && !m_editingDefaults)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugSkeleton"), val}});
        });
        connect(m_rigNamesCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (m_updatingUi || m_editingDefaults)
                return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            rig[QStringLiteral("showBoneNames")] = val;
            saveRigSettings(rig);
        });
        rigOptions->addWidget(m_rigSkeletonCheck);
        rigOptions->addWidget(m_rigNamesCheck);
        v->addLayout(rigOptions);

        auto *treeTools = new QHBoxLayout();
        m_rigSearchEdit = new QLineEdit(w);
        m_rigSearchEdit->setPlaceholderText(QStringLiteral("Search bones…"));
        m_rigViewCombo = new QComboBox(w);
        m_rigViewCombo->addItem(QStringLiteral("Hierarchy"), QStringLiteral("hierarchy"));
        m_rigViewCombo->addItem(QStringLiteral("Semantic"), QStringLiteral("semantic"));
        treeTools->addWidget(m_rigSearchEdit, 1);
        treeTools->addWidget(m_rigViewCombo);
        v->addLayout(treeTools);

        m_rigTree = new DisclosureTree<QTreeWidget>(w);
        m_rigTree->setObjectName(QStringLiteral("rigBoneTree"));
        m_rigTree->setColumnCount(3);
        m_rigTree->setHeaderLabels({QStringLiteral("Model bones"), QStringLiteral("Mapping"), QStringLiteral("Group")});
        m_rigTree->header()->setStretchLastSection(false);
        m_rigTree->header()->setSectionResizeMode(0, QHeaderView::Stretch);
        m_rigTree->header()->setSectionResizeMode(1, QHeaderView::Interactive);
        m_rigTree->header()->setSectionResizeMode(2, QHeaderView::Interactive);
        m_rigTree->setColumnWidth(1, 160);
        m_rigTree->setColumnWidth(2, 120);
        m_rigTree->setSelectionMode(QAbstractItemView::ExtendedSelection);
        m_rigTree->setMinimumHeight(220);
        m_rigTree->setContextMenuPolicy(Qt::CustomContextMenu);
        auto editMapping = [this](QTreeWidgetItem *item) {
            if (m_editingDefaults || m_selectedCharacterId.isEmpty() || !item)
                return;
            const QVariantMap node = item->data(0, Qt::UserRole + 1).toMap();
            const QString nodeId = node.value(QStringLiteral("id")).toString();
            if (nodeId.isEmpty())
                return;

            QStringList targets;
            for (const QVariant &entry : m_bridge->rigTree().value(QStringLiteral("mappingTargets")).toList())
                targets.append(entry.toString());
            if (targets.isEmpty()) {
                QMessageBox::warning(this, QStringLiteral("Assign canonical mapping"),
                    QStringLiteral("Mapping suggestions are unavailable. Refresh the rig and try again."));
                return;
            }

            const QString current = node.value(QStringLiteral("canonicalId")).toString();
            QStringList mappingOptions = targets;
            if (!current.isEmpty() && !mappingOptions.contains(current))
                mappingOptions.prepend(current);
            bool accepted = false;
            const QString value = QInputDialog::getItem(
                this, QStringLiteral("Assign canonical mapping"),
                QStringLiteral("Choose a canonical joint or type a standardized chain ID:"),
                mappingOptions, mappingOptions.indexOf(current), true, &accepted).trimmed();
            if (!accepted || value.isEmpty())
                return;

            QStringList chainBases;
            for (const QString &target : targets) {
                if (target.endsWith(QStringLiteral(".0")))
                    chainBases.append(QRegularExpression::escape(target.left(target.size() - 2)));
            }
            const QString chainPattern = QStringLiteral("^(?:%1)(?:\\.[^.]+)?\\.(0|[1-9][0-9]*)$")
                .arg(chainBases.join(QLatin1Char('|')));
            const QRegularExpressionMatch chainMatch = QRegularExpression(chainPattern).match(value);
            bool validChain = chainMatch.hasMatch();
            if (validChain) {
                bool indexOk = false;
                const qulonglong index = chainMatch.captured(1).toULongLong(&indexOk);
                validChain = indexOk && index <= 4294967295ULL;
            }
            if (!targets.contains(value) && !validChain) {
                QMessageBox::warning(this, QStringLiteral("Invalid mapping"),
                    QStringLiteral("Choose a canonical joint from the suggestions or enter a standardized chain such as Hair.0."));
                return;
            }

            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap overrides = rig.value(QStringLiteral("mappingOverrides")).toMap();
            overrides[nodeId] = value;
            rig[QStringLiteral("mappingOverrides")] = overrides;
            saveRigSettings(rig);
            m_renderedRigTree.clear();
        };
        connect(m_rigTree, &QTreeWidget::itemDoubleClicked, this,
                [editMapping](QTreeWidgetItem *item, int) { editMapping(item); });
        connect(m_rigTree, &QWidget::customContextMenuRequested, this, [this, editMapping](const QPoint &position) {
            if (m_editingDefaults || m_selectedCharacterId.isEmpty()) return;
            QTreeWidgetItem *item = m_rigTree->itemAt(position);
            if (!item) return;
            const QString nodeId = item->data(0, Qt::UserRole).toString();
            if (nodeId.isEmpty()) return;
            QMenu menu(this);
            QAction *assign = menu.addAction(QStringLiteral("Assign mapping…"));
            QAction *unmapped = menu.addAction(QStringLiteral("Mark unmapped"));
            QAction *automatic = menu.addAction(QStringLiteral("Restore automatic mapping"));

            menu.addSeparator();
            QMenu *groupMenu = menu.addMenu(QStringLiteral("Assign group"));
            QAction *unassignGroup = groupMenu->addAction(QStringLiteral("Unassigned"));
            unassignGroup->setData(QString());
            QAction *restoreMotion = groupMenu->addAction(QStringLiteral("Restore automatic motion"));
            groupMenu->addSeparator();
            QVariantMap rigNow = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            const QVariantMap orgNow = boneOrganization(rigNow);
            const QVariantList orgGroups = orgNow.value(QStringLiteral("groups")).toList();
            for (const QVariant &gv : orgGroups) {
                const QVariantMap gm = gv.toMap();
                const QString gid = gm.value(QStringLiteral("id")).toString();
                if (gid.isEmpty() || gid == QStringLiteral("default"))
                    continue;
                QAction *act = groupMenu->addAction(gm.value(QStringLiteral("name")).toString());
                act->setData(gid);
            }

            QAction *chosen = menu.exec(m_rigTree->viewport()->mapToGlobal(position));
            if (!chosen)
                return;
            if (chosen == assign) {
                editMapping(item);
                return;
            }
            if (chosen->parent() == groupMenu) {
                const QString targetGroupId = chosen->data().toString();
                QStringList targetNodes = m_rigSelectionIds;
                if (!targetNodes.contains(nodeId))
                    targetNodes = QStringList{nodeId};

                QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
                QVariantMap grouping = boneOrganization(rig);
                QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
                QVariantMap owners = rig.value(QStringLiteral("motionOwners")).toMap();
                QVariantMap filter = collisionFilter(rig);
                QVariantList collisionGroups = filter.value(QStringLiteral("groups")).toList();

                for (QVariant &value : groups) {
                    QVariantMap group = value.toMap();
                    const QString gid = group.value(QStringLiteral("id")).toString();
                    QStringList nodes = effectiveGroupNodes(group, m_bridge->rigTree());
                    for (const QString &n : targetNodes)
                        nodes.removeAll(n);
                    if (!targetGroupId.isEmpty() && gid == targetGroupId) {
                        for (const QString &n : targetNodes) {
                            if (!nodes.contains(n))
                                nodes.append(n);
                        }
                    }
                    group[QStringLiteral("nodeIds")] = nodes;
                    group[QStringLiteral("autoHumanoid")] = false;
                    value = group;
                }
                for (QVariant &fv : collisionGroups) {
                    QVariantMap fg = fv.toMap();
                    const QString gid = fg.value(QStringLiteral("id")).toString();
                    QStringList nodes = effectiveGroupNodes(fg, m_bridge->rigTree());
                    for (const QString &n : targetNodes)
                        nodes.removeAll(n);
                    if (!targetGroupId.isEmpty() && gid == targetGroupId) {
                        for (const QString &n : targetNodes) {
                            if (!nodes.contains(n))
                                nodes.append(n);
                        }
                    }
                    fg[QStringLiteral("nodeIds")] = nodes;
                    fg[QStringLiteral("autoHumanoid")] = false;
                    fv = fg;
                }
                for (const QString &n : targetNodes) {
                    if (chosen == restoreMotion)
                        owners.remove(n);
                    else if (targetGroupId.isEmpty())
                        owners[n] = QStringLiteral("default");
                    else
                        owners[n] = targetGroupId;
                }
                grouping[QStringLiteral("groups")] = groups;
                rig[QStringLiteral("motionOwners")] = owners;
                storeCollisionFilter(rig, filter);
                storeBoneOrganization(rig, grouping);
                saveRigSettings(rig);
                m_renderedRigTree.clear();
                return;
            }
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap overrides = rig.value(QStringLiteral("mappingOverrides")).toMap();
            if (chosen == unmapped) {
                overrides[nodeId] = QVariant();
            } else if (chosen == automatic) {
                overrides.remove(nodeId);
            } else {
                return;
            }
            rig[QStringLiteral("mappingOverrides")] = overrides;
            saveRigSettings(rig);
            m_renderedRigTree.clear();
        });
        connect(m_rigSearchEdit, &QLineEdit::textChanged, this, [this](const QString &query) {
            std::function<bool(QTreeWidgetItem *)> filter = [&](QTreeWidgetItem *item) {
                bool childMatch = false;
                for (int i = 0; i < item->childCount(); ++i)
                    childMatch = filter(item->child(i)) || childMatch;
                const bool selfMatch = item->text(0).contains(query, Qt::CaseInsensitive)
                    || item->text(1).contains(query, Qt::CaseInsensitive)
                    || item->text(2).contains(query, Qt::CaseInsensitive);
                item->setHidden(!query.isEmpty() && !selfMatch && !childMatch);
                return selfMatch || childMatch;
            };
            for (int i = 0; i < m_rigTree->topLevelItemCount(); ++i)
                filter(m_rigTree->topLevelItem(i));
        });
        connect(m_rigViewCombo, &QComboBox::currentIndexChanged, this, [this] {
            if (m_updatingUi)
                return;
            const QVariantMap c = currentCharacter();
            const QString selected = c.value(QStringLiteral("settings")).toMap()
                .value(QStringLiteral("rig")).toMap().value(QStringLiteral("selectedNode")).toString();
            rebuildRigTree(m_bridge->rigTree(), selected);
        });
        connect(m_rigTree, &QTreeWidget::itemSelectionChanged, this, [this] {
            m_rigSelectionIds.clear();
            for (QTreeWidgetItem *item : m_rigTree->selectedItems())
                m_rigSelectionIds.append(item->data(0, Qt::UserRole).toString());
            if (m_updatingUi || m_editingDefaults)
                return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            rig[QStringLiteral("selectedNodes")] = m_rigSelectionIds;
            rig[QStringLiteral("selectedNode")] = QVariant();
            saveRigSettings(rig);
        });
        v->addWidget(m_rigTree, 1);

        m_rigStatusLabel = new QLabel(w);
        m_rigStatusLabel->setObjectName(QStringLiteral("rigMappingHealthLabel"));
        m_rigStatusLabel->setWordWrap(true);
        m_rigStatusLabel->hide();
        v->addWidget(m_rigStatusLabel);

        auto *groupsBox = new QGroupBox(QStringLiteral("Bone group"), w);
        auto *groupsLayout = new QVBoxLayout(groupsBox);
        groupsLayout->setContentsMargins(8, 6, 8, 6);
        groupsLayout->setSpacing(6);
        auto *groupRow = new QHBoxLayout();
        m_boneGroupCombo = new QComboBox(groupsBox);
        m_boneGroupCombo->setObjectName(QStringLiteral("boneGroupSelector"));
        auto *newGroup = new QPushButton(QStringLiteral("New"), groupsBox);
        newGroup->setObjectName(QStringLiteral("createBoneGroup"));
        auto *renameGroup = new QPushButton(QStringLiteral("Rename"), groupsBox);
        renameGroup->setObjectName(QStringLiteral("renameBoneGroup"));
        auto *deleteGroup = new QPushButton(QStringLiteral("Delete"), groupsBox);
        deleteGroup->setProperty("dcButtonRole", QStringLiteral("destructive"));
        deleteGroup->setObjectName(QStringLiteral("deleteBoneGroup"));
        groupRow->addWidget(m_boneGroupCombo, 1);
        groupRow->addWidget(newGroup);
        groupRow->addWidget(renameGroup);
        groupRow->addWidget(deleteGroup);
        auto *groupHelpBtn = new QToolButton(groupsBox);
        groupHelpBtn->setObjectName(QStringLiteral("boneGroupHelpButton"));
        groupHelpBtn->setIcon(DesktopIcon::icon(QStringLiteral("help-contextual")));
        groupHelpBtn->setAccessibleName(QStringLiteral("Bone group help"));
        groupHelpBtn->setAutoRaise(true);
        connect(groupHelpBtn, &QToolButton::clicked, groupHelpBtn, [groupHelpBtn] {
            const QString tip = groupHelpBtn->toolTip();
            if (!tip.isEmpty())
                QWhatsThis::showText(groupHelpBtn->mapToGlobal(groupHelpBtn->rect().bottomLeft()), tip, groupHelpBtn);
        });
        groupRow->addWidget(groupHelpBtn);
        groupsLayout->addLayout(groupRow);
        auto *membershipRow = new QHBoxLayout();
        auto *addMembers = new QPushButton(QStringLiteral("Assign selected"), groupsBox);
        addMembers->setObjectName(QStringLiteral("assignSelectedBones"));
        auto *removeMembers = new QPushButton(QStringLiteral("Remove selected"), groupsBox);
        removeMembers->setObjectName(QStringLiteral("removeSelectedBones"));
        membershipRow->addWidget(addMembers);
        membershipRow->addWidget(removeMembers);
        groupsLayout->addLayout(membershipRow);
        m_boneGroupInfo = new QLabel(groupsBox);
        m_boneGroupInfo->setObjectName(QStringLiteral("boneGroupSummary"));
        m_boneGroupInfo->setWordWrap(true);
        groupsLayout->addWidget(m_boneGroupInfo);
        v->addWidget(groupsBox);
        auto *resetRigBtn = new QPushButton(QStringLiteral("Reset Rig"), w);
        resetRigBtn->setObjectName(QStringLiteral("resetCharacterRig"));
        resetRigBtn->setToolTip(QStringLiteral("Restore automatic mappings and clear custom bone organization"));
        connect(resetRigBtn, &QPushButton::clicked, this, [this] {
            if (m_editingDefaults || m_selectedCharacterId.isEmpty()) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            // A missing organization asks the provider migration to rebuild the
            // automatically interpreted groups from this model's saved rig.
            rig[QStringLiteral("organization")] = QVariant();
            rig[QStringLiteral("mappingOverrides")] = QVariantMap{};
            rig[QStringLiteral("selectedNodes")] = QVariantList{};
            rig[QStringLiteral("selectedNode")] = QVariant();
            m_rigSelectionIds.clear();
            if (m_rigTree) m_rigTree->clearSelection();
            saveRigSettings(rig);
        });
        v->addWidget(resetRigBtn);

        connect(m_boneGroupCombo, &QComboBox::currentIndexChanged, this, [this] {
            if (!m_updatingUi)
                syncRigUi(currentCharacter(), currentCharacter().value(QStringLiteral("settings")).toMap());
        });
        connect(newGroup, &QPushButton::clicked, this, [this] {
            if (m_editingDefaults) return;
            bool ok = false;
            const QString name = QInputDialog::getText(this, QStringLiteral("New bone group"),
                QStringLiteral("Group name:"), QLineEdit::Normal, QString(), &ok).trimmed();
            if (!ok || name.isEmpty() || name.toUtf8().size() > 128) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap grouping = boneOrganization(rig);
            QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
            if (groups.size() >= 65) return;
            const QString id = QUuid::createUuid().toString(QUuid::WithoutBraces);
            groups.append(QVariantMap{{QStringLiteral("id"), id}, {QStringLiteral("name"), name},
                                      {QStringLiteral("nodeIds"), QVariantList()}});
            grouping[QStringLiteral("groups")] = groups;
            ensureBasicCollisionGroup(rig, id, name);
            ensureBasicMotionGroup(rig, id, name);
            storeBoneOrganization(rig, grouping);
            {
                const QSignalBlocker blocker(m_boneGroupCombo);
                m_boneGroupCombo->addItem(name, id);
                m_boneGroupCombo->setCurrentIndex(m_boneGroupCombo->count() - 1);
            }
            saveRigSettings(rig);
        });
        connect(renameGroup, &QPushButton::clicked, this, [this] {
            const QString id = m_boneGroupCombo->currentData().toString();
            if (m_editingDefaults || id.isEmpty() || id == QStringLiteral("default")) return;
            bool ok = false;
            const QString name = QInputDialog::getText(this, QStringLiteral("Rename bone group"),
                QStringLiteral("Group name:"), QLineEdit::Normal, m_boneGroupCombo->currentText(), &ok).trimmed();
            if (!ok || name.isEmpty() || name.toUtf8().size() > 128) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap grouping = boneOrganization(rig);
            QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
            for (QVariant &value : groups) {
                QVariantMap group = value.toMap();
                if (group.value(QStringLiteral("id")).toString() == id) {
                    group[QStringLiteral("name")] = name;
                    value = group;
                }
            }
            QVariantList springs = rig.value(QStringLiteral("springGroups")).toList();
            for (QVariant &value : springs) {
                QVariantMap spring = value.toMap();
                if (spring.value(QStringLiteral("id")).toString() == id) {
                    spring[QStringLiteral("name")] = name;
                    value = spring;
                }
            }
            rig[QStringLiteral("springGroups")] = springs;
            QVariantMap filter = collisionFilter(rig);
            QVariantList collisionGroups = filter.value(QStringLiteral("groups")).toList();
            for (QVariant &value : collisionGroups) {
                QVariantMap filterGroup = value.toMap();
                if (filterGroup.value(QStringLiteral("id")).toString() == id) {
                    filterGroup[QStringLiteral("name")] = name;
                    value = filterGroup;
                }
            }
            filter[QStringLiteral("groups")] = collisionGroups;
            storeCollisionFilter(rig, filter);
            grouping[QStringLiteral("groups")] = groups;
            storeBoneOrganization(rig, grouping);
            saveRigSettings(rig);
        });
        connect(deleteGroup, &QPushButton::clicked, this, [this] {
            const QString id = m_boneGroupCombo->currentData().toString();
            if (m_editingDefaults || id.isEmpty() || id == QStringLiteral("default")) return;
            if (QMessageBox::question(this, QStringLiteral("Delete bone group"),
                QStringLiteral("Delete %1 and its physics settings?").arg(m_boneGroupCombo->currentText())) != QMessageBox::Yes) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap grouping = boneOrganization(rig);
            QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
            groups.erase(std::remove_if(groups.begin(), groups.end(), [&](const QVariant &value) { return value.toMap().value(QStringLiteral("id")).toString() == id; }), groups.end());
            grouping[QStringLiteral("groups")] = groups;
            QVariantMap owners = rig.value(QStringLiteral("motionOwners")).toMap();
            for (auto it = owners.begin(); it != owners.end();) {
                if (it.value().toString() == id) it = owners.erase(it);
                else ++it;
            }
            rig[QStringLiteral("motionOwners")] = owners;
            QVariantList springs = rig.value(QStringLiteral("springGroups")).toList();
            springs.erase(std::remove_if(springs.begin(), springs.end(), [&](const QVariant &value) {
                return value.toMap().value(QStringLiteral("id")).toString() == id;
            }), springs.end());
            rig[QStringLiteral("springGroups")] = springs;
            QVariantMap filter = collisionFilter(rig);
            QVariantList collisionGroups = filter.value(QStringLiteral("groups")).toList();
            collisionGroups.erase(std::remove_if(collisionGroups.begin(), collisionGroups.end(), [&](const QVariant &value) {
                return value.toMap().value(QStringLiteral("id")).toString() == id;
            }), collisionGroups.end());
            filter[QStringLiteral("groups")] = collisionGroups;
            QVariantList pairs = filter.value(QStringLiteral("collisions")).toList();
            pairs.erase(std::remove_if(pairs.begin(), pairs.end(), [&](const QVariant &value) {
                const QVariantMap pair = value.toMap();
                return pair.value(QStringLiteral("first")).toString() == id
                    || pair.value(QStringLiteral("second")).toString() == id;
            }), pairs.end());
            filter[QStringLiteral("collisions")] = pairs;
            storeCollisionFilter(rig, filter);
            storeBoneOrganization(rig, grouping);
            {
                const QSignalBlocker blocker(m_boneGroupCombo);
                m_boneGroupCombo->setCurrentIndex(0);
            }
            saveRigSettings(rig);
        });
        const auto changeMembership = [this](bool add) {
            const QString id = m_boneGroupCombo->currentData().toString();
            if (m_editingDefaults || id.isEmpty() || id == QStringLiteral("default") || m_rigSelectionIds.isEmpty()) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap grouping = boneOrganization(rig);
            QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
            QVariantMap owners = rig.value(QStringLiteral("motionOwners")).toMap();
            QVariantMap filter = collisionFilter(rig);
            if (add) {
                ensureBasicCollisionGroup(rig, id, m_boneGroupCombo->currentText());
                ensureBasicMotionGroup(rig, id, m_boneGroupCombo->currentText());
            }
            filter = collisionFilter(rig);
            QVariantList collisionGroups = filter.value(QStringLiteral("groups")).toList();
            for (QVariant &value : groups) {
                QVariantMap group = value.toMap();
                if (add) {
                    QStringList nodes = group.value(QStringLiteral("nodeIds")).toStringList();
                    for (const QString &node : m_rigSelectionIds)
                        nodes.removeAll(node);
                    group[QStringLiteral("nodeIds")] = nodes;
                    const QString previousId = group.value(QStringLiteral("id")).toString();
                    if (previousId != id) {
                        value = group;
                        // Keep the matching collision category with this user
                        // group in step when a bone is moved. Other Advanced
                        // memberships and matrix relationships stay untouched.
                        for (QVariant &filterValue : collisionGroups) {
                            QVariantMap previousFilter = filterValue.toMap();
                            if (previousFilter.value(QStringLiteral("id")).toString() != previousId)
                                continue;
                            QStringList previousNodes = effectiveGroupNodes(previousFilter, m_bridge->rigTree());
                            for (const QString &node : m_rigSelectionIds)
                                previousNodes.removeAll(node);
                            previousFilter[QStringLiteral("nodeIds")] = previousNodes;
                            previousFilter[QStringLiteral("autoHumanoid")] = false;
                            filterValue = previousFilter;
                            break;
                        }
                    }
                }
                if (group.value(QStringLiteral("id")).toString() != id) continue;
                if (group.value(QStringLiteral("autoHumanoid"), false).toBool()
                    && m_bridge->rigTree().value(QStringLiteral("nodes")).toList().isEmpty()) {
                    m_rigStatusLabel->setText(QStringLiteral("Wait for the model rig to load before editing Body."));
                    m_rigStatusLabel->show();
                    return;
                }
                QStringList nodes = effectiveGroupNodes(group, m_bridge->rigTree());
                QVariantMap filterGroup;
                int filterGroupIndex = -1;
                for (int i = 0; i < collisionGroups.size(); ++i) {
                    const QVariantMap candidate = collisionGroups[i].toMap();
                    if (candidate.value(QStringLiteral("id")).toString() == id) {
                        filterGroup = candidate;
                        filterGroupIndex = i;
                        break;
                    }
                }
                QStringList collisionNodes = effectiveGroupNodes(filterGroup, m_bridge->rigTree());
                for (const QString &node : m_rigSelectionIds) {
                    if (add && !nodes.contains(node)) nodes.append(node);
                    if (!add) {
                        nodes.removeAll(node);
                    }
                    if (add) {
                        owners[node] = id;
                        if (!collisionNodes.contains(node)) collisionNodes.append(node);
                    } else {
                        if (owners.value(node).toString() == id) owners[node] = QStringLiteral("default");
                        collisionNodes.removeAll(node);
                    }
                }
                group[QStringLiteral("nodeIds")] = nodes;
                group[QStringLiteral("autoHumanoid")] = false;
                value = group;
                if (!filterGroup.isEmpty()) {
                    filterGroup[QStringLiteral("nodeIds")] = collisionNodes;
                    filterGroup[QStringLiteral("autoHumanoid")] = false;
                    if (filterGroupIndex < 0) collisionGroups.append(filterGroup);
                    else collisionGroups[filterGroupIndex] = filterGroup;
                }
                break;
            }
            grouping[QStringLiteral("groups")] = groups;
            rig[QStringLiteral("motionOwners")] = owners;
            filter[QStringLiteral("groups")] = collisionGroups;
            storeCollisionFilter(rig, filter);
            storeBoneOrganization(rig, grouping);
            saveRigSettings(rig);
            m_renderedRigTree.clear();
        };
        connect(addMembers, &QPushButton::clicked, this, [changeMembership] { changeMembership(true); });
        connect(removeMembers, &QPushButton::clicked, this, [changeMembership] { changeMembership(false); });

        scroll->setWidget(w);
        m_rigNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Rig")});
        m_rigNavigationItem->setExpanded(true);
        m_rigBonesNavigationItem = new QTreeWidgetItem(m_rigNavigationItem, {QStringLiteral("Bones")});
        addNavigationPage(m_rigBonesNavigationItem, scroll);

        m_rigRulesPage = new RigRulesPage(m_charContentStack);
        m_rigRulesNavigationItem = new QTreeWidgetItem(m_rigNavigationItem, {QStringLiteral("Rules")});
        addNavigationPage(m_rigRulesNavigationItem, m_rigRulesPage);
        addNavigationPage(m_rigNavigationItem, m_rigRulesPage);

        connect(m_rigRulesPage, &RigRulesPage::policyChanged, this, [this](const QString &policy) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("boneAssignmentPolicy"), policy}});
        });
        connect(m_rigRulesPage, &RigRulesPage::rulesChanged, this, [this](const QVariantList &rules) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("boneAssignmentRules"), rules}});
        });
        connect(m_rigRulesPage, &RigRulesPage::inheritDefaultToggled, this, [this](bool useDefault) {
            if (m_updatingUi || m_editingDefaults || m_selectedCharacterId.isEmpty())
                return;
            if (useDefault) {
                applyCharacterOrDefaultPatch({
                    {QStringLiteral("boneAssignmentPolicy"), QVariant()},
                    {QStringLiteral("boneAssignmentRules"), QVariant()},
                });
            } else {
                const QVariantMap defaults = m_bridge->defaults();
                applyCharacterOrDefaultPatch({
                    {QStringLiteral("boneAssignmentPolicy"), defaults.value(QStringLiteral("boneAssignmentPolicy"), QStringLiteral("auto"))},
                    {QStringLiteral("boneAssignmentRules"), defaults.value(QStringLiteral("boneAssignmentRules")).toList()},
                });
            }
        });
        connect(m_rigRulesPage, &RigRulesPage::resetRulesRequested, this, [this] {
            if (m_updatingUi)
                return;
            if (m_editingDefaults) {
                applyCharacterOrDefaultPatch({
                    {QStringLiteral("boneAssignmentPolicy"), QStringLiteral("auto")},
                    {QStringLiteral("boneAssignmentRules"), QVariantList{}},
                });
            } else if (!m_selectedCharacterId.isEmpty()) {
                applyCharacterOrDefaultPatch({
                    {QStringLiteral("boneAssignmentPolicy"), QVariant()},
                    {QStringLiteral("boneAssignmentRules"), QVariant()},
                });
            }
        });
        connect(m_rigRulesPage, &RigRulesPage::matchedNodeIdsSelected, this, [this](const QStringList &nodeIds) {
            if (m_updatingUi || m_editingDefaults || m_selectedCharacterId.isEmpty())
                return;
            if (m_charNavigation->currentItem() != m_rigRulesNavigationItem)
                return;
            if (m_rigSelectionIds == nodeIds)
                return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            rig[QStringLiteral("selectedNodes")] = nodeIds;
            m_rigSelectionIds = nodeIds;
            saveRigSettings(rig);
        });
    }

    // 4. Physics settings and collision relationships for Rig bone groups.
    {
        auto *scroll = makeVerticalScroll(m_charContentStack);
        auto *w = new QWidget(scroll);
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);
        v->setSpacing(8);
        auto *form = new QFormLayout();
        m_charGravitySpin = new QDoubleSpinBox(w);
        m_charGravitySpin->setRange(0.0, 3.0);
        m_charGravitySpin->setSingleStep(0.1);
        m_charGravitySpin->setSuffix(QStringLiteral(" x"));
        connect(m_charGravitySpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
            if (!m_updatingUi) applyCharacterOrDefaultPatch({{QStringLiteral("dragGravity"), val}});
        });
        m_charGravitySpin->setSpecialValueText(QStringLiteral("Off"));
        m_charGravitySpin->setToolTip(QStringLiteral("Gravity after releasing the character over the desktop."));
        form->addRow(QStringLiteral("Release gravity:"), m_charGravitySpin);
        m_charFootIkCheck = new QCheckBox(QStringLiteral("Foot IK (humanoid legs)"), w);
        connect(m_charFootIkCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("footIk"), val}});
        });
        m_behaviorIkLayout->insertWidget(0, m_charFootIkCheck);
        v->addLayout(form);

        m_modelPhysicsControls = new QWidget(w);
        auto *modelPhysicsLayout = new QVBoxLayout(m_modelPhysicsControls);
        modelPhysicsLayout->setContentsMargins(0, 0, 0, 0);
        auto *motionGroup = new QGroupBox(QStringLiteral("Group motion"), m_modelPhysicsControls);
        auto *motionLayout = new QVBoxLayout(motionGroup);
        m_springGroupsList = new QListWidget(motionGroup);
        m_springGroupsList->setObjectName(QStringLiteral("physicsGroupList"));
        m_springGroupsList->setMaximumHeight(110);
        m_springPresetCombo = new QComboBox(motionGroup);
        m_springEnabledCheck = new QCheckBox(QStringLiteral("Enable spring motion"), motionGroup);
        m_springCollisionScale = new QDoubleSpinBox(motionGroup);
        m_springCollisionScale->setRange(0.25, 2.0);
        m_springCollisionScale->setSingleStep(0.1);
        m_springInfluenceSpin = new QDoubleSpinBox(motionGroup);
        m_springInfluenceSpin->setRange(0.0, 1.0);
        m_springInfluenceSpin->setSingleStep(0.05);
        m_springDampingSpin = new QDoubleSpinBox(motionGroup);
        m_springDampingSpin->setRange(0.0, 1.0);
        m_springDampingSpin->setSingleStep(0.05);
        m_springGravitySpin = new QDoubleSpinBox(motionGroup);
        m_springGravitySpin->setRange(0.0, 3.0);
        m_springGravitySpin->setSingleStep(0.1);
        auto *settingsForm = new QFormLayout();
        settingsForm->addRow(QStringLiteral("Preset:"), m_springPresetCombo);
        settingsForm->addRow(QStringLiteral("Influence:"), m_springInfluenceSpin);
        settingsForm->addRow(QStringLiteral("Damping:"), m_springDampingSpin);
        settingsForm->addRow(QStringLiteral("Gravity:"), m_springGravitySpin);
        settingsForm->addRow(QStringLiteral("Collision size:"), m_springCollisionScale);
        motionLayout->addWidget(m_springGroupsList);
        motionLayout->addWidget(m_springEnabledCheck);
        motionLayout->addLayout(settingsForm);
        auto *motionHelp = new QLabel(QStringLiteral("Each bone uses the motion settings of its assigned group. Manage group membership in Rig."), motionGroup);
        motionHelp->setWordWrap(true);
        motionLayout->addWidget(motionHelp);
        modelPhysicsLayout->addWidget(motionGroup);

        connect(m_springGroupsList, &QListWidget::currentItemChanged, this, [this] {
            if (m_updatingUi) return;
            if (m_springGroupsList->currentItem())
                m_selectedSpringGroupId = m_springGroupsList->currentItem()->data(Qt::UserRole).toString();
            syncRigUi(currentCharacter(), currentCharacter().value(QStringLiteral("settings")).toMap());
        });
        const auto updateSpringGroup = [this] {
            if (m_updatingUi || m_editingDefaults || m_selectedSpringGroupId.isEmpty() || m_springPresetCombo->currentData().toString().isEmpty()) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantList springs = rig.value(QStringLiteral("springGroups")).toList();
            QVariantMap spring;
            int index = -1;
            for (int i = 0; i < springs.size(); ++i) {
                if (springs[i].toMap().value(QStringLiteral("id")).toString() == m_selectedSpringGroupId) {
                    spring = springs[i].toMap(); index = i; break;
                }
            }
            spring[QStringLiteral("id")] = m_selectedSpringGroupId;
            spring[QStringLiteral("name")] = m_springGroupsList->currentItem()->text();
            if (!spring.contains(QStringLiteral("nodeIds"))) spring[QStringLiteral("nodeIds")] = QVariantList();
            spring[QStringLiteral("presetId")] = m_springPresetCombo->currentData().toString();
            spring[QStringLiteral("enabled")] = m_springEnabledCheck->isChecked();
            spring[QStringLiteral("influence")] = m_springInfluenceSpin->value();
            spring[QStringLiteral("damping")] = m_springDampingSpin->value();
            spring[QStringLiteral("gravityScale")] = m_springGravitySpin->value();
            if (!spring.contains(QStringLiteral("collisionEnabled")))
                spring[QStringLiteral("collisionEnabled")] = true;
            spring[QStringLiteral("collisionScale")] = m_springCollisionScale->value();
            if (index < 0) springs.append(spring); else springs[index] = spring;
            rig[QStringLiteral("springGroups")] = springs;
            saveRigSettings(rig);
        };
        connect(m_springPresetCombo, QOverload<int>::of(&QComboBox::currentIndexChanged), this, [this, updateSpringGroup] {
            if (m_updatingUi) return;
            const QVariantMap preset = m_springPresetCombo->currentData(Qt::UserRole + 1).toMap();
            {
                const QSignalBlocker blocker(m_springDampingSpin);
                m_springDampingSpin->setValue(preset.value(QStringLiteral("damping"), 0.45).toDouble());
            }
            updateSpringGroup();
        });
        connect(m_springEnabledCheck, &QCheckBox::toggled, this, [updateSpringGroup] { updateSpringGroup(); });
        connect(m_springInfluenceSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [updateSpringGroup](double) { updateSpringGroup(); });
        connect(m_springDampingSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [updateSpringGroup](double) { updateSpringGroup(); });
        connect(m_springGravitySpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [updateSpringGroup](double) { updateSpringGroup(); });
        connect(m_springCollisionScale, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [updateSpringGroup](double) { updateSpringGroup(); });

        auto *collisionsPage = new QWidget(m_charContentStack);
        auto *collisionsLayout = new QVBoxLayout(collisionsPage);
        collisionsLayout->setContentsMargins(12, 12, 12, 12);
        auto *collisionBox = new QGroupBox(QStringLiteral("Bone group collisions"), collisionsPage);
        auto *collisionLayout = new QVBoxLayout(collisionBox);
        auto *collisionHelp = new QLabel(QStringLiteral("Choose which bone groups can collide. Each cell links the groups in its row and column."), collisionBox);
        collisionHelp->setWordWrap(true);
        collisionLayout->addWidget(collisionHelp);
        m_collisionMatrix = new QTableWidget(collisionBox);
        m_collisionMatrix->setObjectName(QStringLiteral("boneCollisionMatrix"));
        m_collisionMatrix->setMinimumHeight(180);
        m_collisionMatrix->setSelectionMode(QAbstractItemView::NoSelection);
        m_collisionMatrix->setEditTriggers(QAbstractItemView::NoEditTriggers);
        m_collisionMatrix->setFocusPolicy(Qt::NoFocus);
        m_collisionMatrix->setCursor(Qt::PointingHandCursor);
        m_collisionMatrix->setShowGrid(false);
        m_collisionMatrix->setAlternatingRowColors(true);
        collisionLayout->addWidget(m_collisionMatrix);
        collisionsLayout->addWidget(collisionBox);
        collisionsLayout->addStretch(1);
        connect(m_collisionMatrix, &QTableWidget::cellChanged, this, [this](int row, int column) {
            if (m_updatingUi || m_editingDefaults) return;
            auto *rowHeader = m_collisionMatrix->verticalHeaderItem(row);
            auto *columnHeader = m_collisionMatrix->horizontalHeaderItem(column);
            auto *cell = m_collisionMatrix->item(row, column);
            if (!rowHeader || !columnHeader || !cell) return;
            const QString first = rowHeader->data(Qt::UserRole).toString();
            const QString second = columnHeader->data(Qt::UserRole).toString();
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            QVariantMap grouping = collisionFilter(rig);
            QVariantList pairs = grouping.value(QStringLiteral("collisions")).toList();
            pairs.erase(std::remove_if(pairs.begin(), pairs.end(), [&](const QVariant &value) {
                const QVariantMap pair = value.toMap();
                const QString a = pair.value(QStringLiteral("first")).toString();
                const QString b = pair.value(QStringLiteral("second")).toString();
                return (a == first && b == second) || (a == second && b == first);
            }), pairs.end());
            if (cell->checkState() == Qt::Checked)
                pairs.append(QVariantMap{{QStringLiteral("first"), first}, {QStringLiteral("second"), second}});
            grouping[QStringLiteral("collisions")] = pairs;
            storeCollisionFilter(rig, grouping);
            saveRigSettings(rig);
        });
        connect(m_collisionMatrix, &QTableWidget::cellClicked, this, [this](int row, int column) {
            if (m_updatingUi || m_editingDefaults)
                return;
            auto *cell = m_collisionMatrix->item(row, column);
            if (!cell)
                return;
            cell->setCheckState(cell->checkState() == Qt::Checked ? Qt::Unchecked : Qt::Checked);
        });
        auto *resetPhysicsBtn = new QPushButton(QStringLiteral("Reset Physics"), w);
        resetPhysicsBtn->setObjectName(QStringLiteral("resetCharacterPhysics"));
        resetPhysicsBtn->setToolTip(QStringLiteral("Restore imported physics and clear custom spring and collision settings"));
        connect(resetPhysicsBtn, &QPushButton::clicked, this, [this] {
            if (m_editingDefaults || m_selectedCharacterId.isEmpty()) return;
            QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
            rig[QStringLiteral("springGroups")] = QVariantList{};
            QVariantMap organization = boneOrganization(rig);
            storeBoneOrganization(rig, organization);
            rig[QStringLiteral("boneGrouping")] = QVariant();
            rig[QStringLiteral("motionOwners")] = QVariantMap{};
            QVariantMap grouping = collisionFilter(rig);
            grouping[QStringLiteral("collisions")] = QVariantList{};
            storeCollisionFilter(rig, grouping);
            saveRigSettings(rig);
        });
        modelPhysicsLayout->addWidget(resetPhysicsBtn);
        v->addWidget(m_modelPhysicsControls);
        v->addStretch();
        scroll->setWidget(w);
        auto *physicsNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Physics")});
        physicsNavigationItem->setFlags(physicsNavigationItem->flags() & ~Qt::ItemIsSelectable);
        physicsNavigationItem->setExpanded(true);
        auto *dynamicsNavigationItem = new QTreeWidgetItem(physicsNavigationItem, {QStringLiteral("Dynamics")});
        m_physicsCollisionNavigationItem = new QTreeWidgetItem(physicsNavigationItem, {QStringLiteral("Collisions")});
        addNavigationPage(dynamicsNavigationItem, scroll);
        addNavigationPage(m_physicsCollisionNavigationItem, collisionsPage);
    }

    // 5. Debug tab
    {
        auto *w = new QWidget(m_charContentStack);
        m_debugTab = w;
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);

        auto *debugIkPage = new QWidget(m_charContentStack);
        auto *debugIkLayout = new QVBoxLayout(debugIkPage);
        debugIkLayout->setContentsMargins(12, 12, 12, 12);
        m_charDebugIkCheck = new QCheckBox(QStringLiteral("Show IK joints and targets"), debugIkPage);
        debugIkLayout->addWidget(m_charDebugIkCheck);
        debugIkLayout->addStretch(1);
        auto *debugGazePage = new QWidget(m_charContentStack);
        auto *debugGazeLayout = new QVBoxLayout(debugGazePage);
        debugGazeLayout->setContentsMargins(12, 12, 12, 12);
        m_charDebugGazeCheck = new QCheckBox(QStringLiteral("Show gaze target and direction"), debugGazePage);
        debugGazeLayout->addWidget(m_charDebugGazeCheck);
        debugGazeLayout->addStretch(1);

        connect(m_charDebugIkCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugIk"), val}});
        });
        connect(m_charDebugGazeCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugGaze"), val}});
        });

        m_debugNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Debug")});
        m_debugNavigationItem->setFlags(m_debugNavigationItem->flags() & ~Qt::ItemIsSelectable);
        auto *debugIkNavigationItem = new QTreeWidgetItem(m_debugNavigationItem, {QStringLiteral("IK")});
        auto *debugGazeNavigationItem = new QTreeWidgetItem(m_debugNavigationItem, {QStringLiteral("Gaze")});
        m_debugNavigationItem->setExpanded(true);
        addNavigationPage(debugIkNavigationItem, debugIkPage);
        addNavigationPage(debugGazeNavigationItem, debugGazePage);
    }

    // 6. Details tab
    {
        auto *w = new QWidget(m_charContentStack);
        m_detailsTab = w;
        auto *form = new QFormLayout(w);
        form->setContentsMargins(12, 12, 12, 12);

        auto *renameRow = new QHBoxLayout();
        m_charRenameEdit = new QLineEdit(w);
        auto *saveNameBtn = new QPushButton(QStringLiteral("Save"), w);
        saveNameBtn->setProperty("dcButtonRole", QStringLiteral("primary"));
        connect(saveNameBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->renameCharacter(m_selectedCharacterId, m_charRenameEdit->text());
        });
        renameRow->addWidget(m_charRenameEdit, 1);
        renameRow->addWidget(saveNameBtn);

        auto *modelRow = new QHBoxLayout();
        m_charModelPathLabel = new QLabel(w);
        m_charModelPathLabel->setWordWrap(true);
        m_charModelPathLabel->setTextFormat(Qt::PlainText);
        m_charChangeModelBtn = new QPushButton(QStringLiteral("Browse…"), w);
        connect(m_charChangeModelBtn, &QPushButton::clicked, this, [this] {
            const QVariantMap c = currentCharacter();
            const QString currentModel = c.value(QStringLiteral("model")).toString();
            const bool missing = !QFileInfo(currentModel).isFile();
            const QString startDir = QFileInfo(currentModel).absolutePath();
            const QString filter = buildCombinedFilter(
                QStringLiteral("Supported Models"), m_bridge->modelProviders(), QStringLiteral("*.vrm *.pmx"));
            const QString file = QFileDialog::getOpenFileName(
                this, missing ? QStringLiteral("Locate Missing Model") : QStringLiteral("Select Model File"), startDir, filter);
            if (!file.isEmpty() && !m_selectedCharacterId.isEmpty())
                m_bridge->setCharacterModel(m_selectedCharacterId, file);
        });
        modelRow->addWidget(m_charModelPathLabel, 1);
        modelRow->addWidget(m_charChangeModelBtn);

        auto *actionsRow = new QHBoxLayout();
        m_detailResetButton = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-undo")),
                                              QStringLiteral("Reset position"), w);
        DesktopIcon::setButtonSize(m_detailResetButton, QSize(16, 16));
        connect(m_detailResetButton, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->resetCharacterPosition(m_selectedCharacterId);
        });

        auto *removeBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-delete")),
                                        QStringLiteral("Delete character"), w);
        DesktopIcon::setButtonSize(removeBtn, QSize(16, 16));
        connect(removeBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                confirmDeleteCharacter(m_selectedCharacterId, currentCharacter().value(QStringLiteral("name")).toString());
        });
        actionsRow->addWidget(m_detailResetButton);
        actionsRow->addWidget(removeBtn);

        auto *syncBox = new QGroupBox(QStringLiteral("Synchronization"), w);
        auto *syncLayout = new QVBoxLayout(syncBox);
        m_characterSyncStatus = new QLabel(syncBox);
        m_characterSyncStatus->setObjectName(QStringLiteral("characterDetailSyncStatus"));
        m_characterSyncStatus->setWordWrap(true);
        syncLayout->addWidget(m_characterSyncStatus);
        auto *syncBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-undo")),
                                        QStringLiteral("Sync to Defaults"), syncBox);
        m_characterSyncButton = syncBtn;
        syncBtn->setObjectName(QStringLiteral("syncCharacterToDefaults"));
        DesktopIcon::setButtonSize(syncBtn, QSize(16, 16));
        syncBtn->setToolTip(QStringLiteral("Discard independent shared settings and synchronize with Default Character"));
        connect(syncBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->resetCharacterToDefaults(m_selectedCharacterId);
        });
        syncLayout->addWidget(syncBtn, 0, Qt::AlignRight);

        form->addRow(QStringLiteral("Name:"), renameRow);
        form->addRow(QStringLiteral("Model:"), modelRow);
        form->addRow(QString(), actionsRow);
        form->addRow(syncBox);

        m_detailsNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Character")});
        addNavigationPage(m_detailsNavigationItem, w);
    }

    connect(m_charNavigation, &QTreeWidget::currentItemChanged, this,
            [this](QTreeWidgetItem *current, QTreeWidgetItem *) {
        if (!current) return;
        if (current == m_behaviorNavigationItem) {
            m_charNavigation->setCurrentItem(m_generalNavigationItem);
            return;
        }
        if (current == m_debugNavigationItem) {
            m_charNavigation->setCurrentItem(m_debugNavigationItem->child(0));
            return;
        }
        if (current->text(0) == QStringLiteral("Physics") && current->childCount() > 0) {
            m_charNavigation->setCurrentItem(current->child(0));
            return;
        }
        if (current == m_rigNavigationItem && !m_editingDefaults && m_rigBonesNavigationItem && !m_rigBonesNavigationItem->isHidden()) {
            m_charNavigation->setCurrentItem(m_rigBonesNavigationItem);
            return;
        }
        if (!current->data(0, Qt::UserRole).isValid()) return;
        m_charContentStack->setCurrentIndex(current->data(0, Qt::UserRole).toInt());
        if (current != m_rigNavigationItem && current->parent() != m_rigNavigationItem)
            clearRigSelection();
    });
    m_charNavigation->setCurrentItem(m_generalNavigationItem);

    return page;
}

static QIcon colorSwatchIcon(const QColor &color)
{
    QPixmap pm(14, 14);
    pm.fill(color.isValid() ? color : Qt::white);
    QPainter p(&pm);
    p.setPen(QApplication::palette().color(QPalette::Mid));
    p.drawRect(0, 0, 13, 13);
    return QIcon(pm);
}

QWidget *MainWindow::buildLightingSettingsPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(28, 16, 28, 20);
    layout->setSpacing(14);

    // Key Light (Sun)
    auto *sunGroup = new QGroupBox(QStringLiteral("Key Light"), content);
    auto *lightForm = new QFormLayout(sunGroup);

    m_sunIntensitySpin = new QSpinBox(sunGroup);
    m_sunIntensitySpin->setRange(0, 100000);
    m_sunIntensitySpin->setSingleStep(500);
    m_sunIntensitySpin->setSuffix(QStringLiteral(" lx"));
    connect(m_sunIntensitySpin, QOverload<int>::of(&QSpinBox::valueChanged), this, [this](int val) {
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        ls[QStringLiteral("sunIntensity")] = static_cast<double>(val);
        applyLightingSettings(ls);
    });

    m_sunColorBtn = new QPushButton(QStringLiteral("Sun Color…"), sunGroup);
    DesktopIcon::setButtonSize(m_sunColorBtn, QSize(14, 14));
    connect(m_sunColorBtn, &QPushButton::clicked, this, [this] {
        QVariantMap ls = currentLightingSettings();
        const QVariantList c = ls.value(QStringLiteral("sunColor")).toList();
        const QColor init = c.size() >= 3
            ? QColor::fromRgbF(c[0].toDouble(), c[1].toDouble(), c[2].toDouble())
            : QColor(Qt::white);
        const QColor picked = QColorDialog::getColor(init, this, QStringLiteral("Select Key Light Color"));
        if (!picked.isValid()) return;
        ls[QStringLiteral("sunColor")] = QVariantList{picked.redF(), picked.greenF(), picked.blueF()};
        applyLightingSettings(ls);
    });

    auto *sunDirRow = new QHBoxLayout();
    m_sunYawSpin = new QDoubleSpinBox(sunGroup);
    m_sunYawSpin->setRange(-3.14, 3.14);
    m_sunYawSpin->setSingleStep(0.1);
    m_sunYawSpin->setPrefix(QStringLiteral("Yaw "));
    connect(m_sunYawSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        ls[QStringLiteral("sunYaw")] = val;
        applyLightingSettings(ls);
    });
    m_sunPitchSpin = new QDoubleSpinBox(sunGroup);
    m_sunPitchSpin->setRange(-1.55, 1.55);
    m_sunPitchSpin->setSingleStep(0.1);
    m_sunPitchSpin->setPrefix(QStringLiteral("Pitch "));
    connect(m_sunPitchSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        ls[QStringLiteral("sunPitch")] = val;
        applyLightingSettings(ls);
    });
    sunDirRow->addWidget(m_sunYawSpin);
    sunDirRow->addWidget(m_sunPitchSpin);

    m_ambientStrengthSpin = new QDoubleSpinBox(sunGroup);
    m_ambientStrengthSpin->setRange(0.0, 2.0);
    m_ambientStrengthSpin->setSingleStep(0.05);
    connect(m_ambientStrengthSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        ls[QStringLiteral("ambientStrength")] = val;
        applyLightingSettings(ls);
    });

    lightForm->addRow(QStringLiteral("Intensity:"), m_sunIntensitySpin);
    lightForm->addRow(QStringLiteral("Color:"), m_sunColorBtn);
    lightForm->addRow(QStringLiteral("Direction:"), sunDirRow);
    lightForm->addRow(QStringLiteral("Ambient fill:"), m_ambientStrengthSpin);
    layout->addWidget(sunGroup);

    // Backdrop Lighting
    auto *backdropGroup = new QGroupBox(QStringLiteral("Backdrop Lighting"), content);
    auto *backdropLayout = new QVBoxLayout(backdropGroup);
    backdropLayout->setSpacing(8);

    m_backdropEnabledCheck = new QCheckBox(QStringLiteral("Use desktop backdrop as light source"), backdropGroup);
    connect(m_backdropEnabledCheck, &QCheckBox::toggled, this, [this](bool val) {
        updateDependentControlStates();
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        QVariantMap bd = ls.value(QStringLiteral("backdrop")).toMap();
        bd[QStringLiteral("enabled")] = val;
        ls[QStringLiteral("backdrop")] = bd;
        applyLightingSettings(ls);
    });

    auto *bdForm = new QFormLayout();
    m_backdropSourceCombo = new QComboBox(backdropGroup);
    m_backdropSourceCombo->addItem(QStringLiteral("Wallpaper (no prompt)"), QStringLiteral("wallpaper"));
    m_backdropSourceCombo->addItem(QStringLiteral("Live Screen (Wayland Portal)"), QStringLiteral("screen"));
    connect(m_backdropSourceCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        QVariantMap bd = ls.value(QStringLiteral("backdrop")).toMap();
        bd[QStringLiteral("source")] = m_backdropSourceCombo->itemData(idx);
        ls[QStringLiteral("backdrop")] = bd;
        applyLightingSettings(ls);
    });

    auto *bdStrengthRow = new QHBoxLayout();
    m_backdropStrengthSlider = new QSlider(Qt::Horizontal, backdropGroup);
    m_backdropStrengthSlider->setRange(0, 100);
    m_backdropStrengthLabel = new QLabel(QStringLiteral("45%"), backdropGroup);
    m_backdropStrengthLabel->setMinimumWidth(36);
    connect(m_backdropStrengthSlider, &QSlider::valueChanged, this, [this](int val) {
        m_backdropStrengthLabel->setText(QStringLiteral("%1%").arg(val));
        if (m_updatingUi) return;
        QVariantMap ls = currentLightingSettings();
        QVariantMap bd = ls.value(QStringLiteral("backdrop")).toMap();
        bd[QStringLiteral("strength")] = val / 100.0;
        ls[QStringLiteral("backdrop")] = bd;
        applyLightingSettings(ls);
    });
    bdStrengthRow->addWidget(m_backdropStrengthSlider, 1);
    bdStrengthRow->addWidget(m_backdropStrengthLabel);

    bdForm->addRow(QStringLiteral("Source:"), m_backdropSourceCombo);
    bdForm->addRow(QStringLiteral("Strength:"), bdStrengthRow);
    backdropLayout->addWidget(m_backdropEnabledCheck);
    backdropLayout->addLayout(bdForm);
    layout->addWidget(backdropGroup);

    // Light Points
    auto *pointsGroup = new QGroupBox(QStringLiteral("Light Points"), content);
    auto *pointsLayout = new QVBoxLayout(pointsGroup);
    pointsLayout->setSpacing(8);

    auto *plHeader = new QHBoxLayout();
    auto *addWarmBtn = new QPushButton(QStringLiteral("+ Warm Key"), pointsGroup);
    auto *addRimBtn = new QPushButton(QStringLiteral("+ Cool Rim"), pointsGroup);
    auto *addPointBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                        QStringLiteral("Add Point"), pointsGroup);
    DesktopIcon::setButtonSize(addPointBtn, QSize(14, 14));
    auto addPresetLight = [this](const QString &label, const QVariantList &pos, const QVariantList &color, double intensity) {
        QVariantMap ls = currentLightingSettings();
        QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
        pts.append(QVariantMap{
            {QStringLiteral("id"), QUuid::createUuid().toString(QUuid::WithoutBraces).left(8)},
            {QStringLiteral("enabled"), true},
            {QStringLiteral("label"), label},
            {QStringLiteral("position"), pos},
            {QStringLiteral("color"), color},
            {QStringLiteral("intensity"), intensity},
            {QStringLiteral("range"), 6.0},
        });
        ls[QStringLiteral("pointLights")] = pts;
        applyLightingSettings(ls);
    };
    connect(addWarmBtn, &QPushButton::clicked, this, [addPresetLight] {
        addPresetLight(QStringLiteral("Warm Key"), {1.0, 1.2, 1.0}, {1.0, 0.85, 0.7}, 90000.0);
    });
    connect(addRimBtn, &QPushButton::clicked, this, [addPresetLight] {
        addPresetLight(QStringLiteral("Cool Rim"), {-0.9, 1.3, -0.8}, {0.45, 0.75, 1.0}, 110000.0);
    });
    connect(addPointBtn, &QPushButton::clicked, this, [addPresetLight] {
        addPresetLight(QStringLiteral("Point Light"), {0.8, 1.1, 0.9}, {1.0, 0.95, 0.9}, 80000.0);
    });
    plHeader->addWidget(addWarmBtn);
    plHeader->addWidget(addRimBtn);
    plHeader->addWidget(addPointBtn);
    plHeader->addStretch(1);
    pointsLayout->addLayout(plHeader);

    m_pointLightsLayout = new QVBoxLayout();
    m_pointLightsLayout->setSpacing(6);
    pointsLayout->addLayout(m_pointLightsLayout);
    layout->addWidget(pointsGroup);
    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}

QWidget *MainWindow::buildSettingsPage()
{
    auto *splitter = new QSplitter(Qt::Horizontal, m_stack);
    splitter->setObjectName(QStringLiteral("settingsSplitter"));
    splitter->setHandleWidth(9);
    splitter->setChildrenCollapsible(false);
    m_settingsNavigation = new SidebarNavigation(splitter);
    m_settingsNavigation->setObjectName(QStringLiteral("settingsNavigation"));
    m_settingsNavigation->setAccessibleName(tr("Settings sections"));
    m_settingsNavigation->setHeaderHidden(true);
    m_settingsNavigation->setIndentation(16);
    m_settingsNavigation->setMinimumWidth(164);
    m_settingsContent = new QStackedWidget(splitter);
    m_settingsContent->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
    m_settingsContent->setMinimumWidth(320);
    splitter->addWidget(m_settingsNavigation);
    splitter->addWidget(m_settingsContent);
    splitter->setStretchFactor(0, 0);
    splitter->setStretchFactor(1, 1);
    splitter->setSizes({180, 450});
    SplitterPersistence::bind(splitter, QStringLiteral("settingsSplitter"));

    const auto tab = [this](const QString &label, const QString &route) {
        auto *scroll = makeVerticalScroll(m_settingsContent);
        scroll->setProperty("dcMaterialScrollPane", true);
        auto *page = new QWidget(scroll);
        auto *layout = new QVBoxLayout(page);
        const QMargins margins(14, 12, 14, 12);
        layout->setProperty("dcBaseMargins", QVariant::fromValue(margins));
        const double factor = qApp->property("dcUiScale").toDouble();
        layout->setContentsMargins(qRound(margins.left() * factor), qRound(margins.top() * factor),
                                   qRound(margins.right() * factor), qRound(margins.bottom() * factor));
        scroll->setWidget(page);
        auto *item = new QTreeWidgetItem(m_settingsNavigation, {label});
        item->setData(0, Qt::UserRole, m_settingsContent->addWidget(scroll));
        item->setData(0, Qt::UserRole + 1, route);
        return layout;
    };
    auto *general = tab(tr("General"), QStringLiteral("general"));
    auto *rendering = tab(tr("Rendering"), QStringLiteral("rendering"));
    auto *interaction = tab(tr("Interaction"), QStringLiteral("interaction"));
    auto *genGroup = general->parentWidget();
    auto *genForm = new QFormLayout();
    auto *renderForm = new QFormLayout();
    auto *interactionForm = new QFormLayout();
    general->addLayout(genForm);
    rendering->addLayout(renderForm);
    interaction->addLayout(interactionForm);
    interaction->addStretch();

    m_languageCombo = new QComboBox(genGroup);
    m_languageCombo->addItem(QStringLiteral("System default"), QStringLiteral("system"));
    m_languageCombo->addItem(QStringLiteral("English"), QStringLiteral("en"));
    connect(m_languageCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setLanguage(m_languageCombo->itemData(idx).toString());
    });

    m_dragHitCombo = new QComboBox(interaction->parentWidget());
    m_dragHitCombo->addItem(QStringLiteral("Character silhouette"), QStringLiteral("silhouette"));
    m_dragHitCombo->addItem(QStringLiteral("Bounding box"), QStringLiteral("bounds"));
    connect(m_dragHitCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setDragHitArea(m_dragHitCombo->itemData(idx).toString());
    });

    m_renderModeCombo = new QComboBox(rendering->parentWidget());
    m_renderModeCombo->addItem(QStringLiteral("Per-Character (isolated windows)"), QStringLiteral("perCharacter"));
    m_renderModeCombo->addItem(QStringLiteral("Shared World (low memory, no crop)"), QStringLiteral("sharedWorld"));
    m_renderModeCombo->setToolTip(QStringLiteral("Switching render mode reloads all active characters"));
    connect(m_renderModeCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setRenderMode(m_renderModeCombo->itemData(idx).toString());
    });

    m_renderScaleCombo = new QComboBox(rendering->parentWidget());
    m_renderScaleCombo->addItem(QStringLiteral("50%"), 0.5);
    m_renderScaleCombo->addItem(QStringLiteral("75%"), 0.75);
    m_renderScaleCombo->addItem(QStringLiteral("100% (Native)"), 1.0);
    m_renderScaleCombo->addItem(QStringLiteral("125%"), 1.25);
    m_renderScaleCombo->addItem(QStringLiteral("150%"), 1.5);
    m_renderScaleCombo->setToolTip(QStringLiteral("Internal rendering resolution scale for Shared World"));
    connect(m_renderScaleCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setRenderScale(m_renderScaleCombo->itemData(idx).toDouble());
    });

    auto *guiGpuBox = new QGroupBox(tr("GUI graphics"), rendering->parentWidget());
    auto *guiGpuForm = new QFormLayout(guiGpuBox);
    guiGpuForm->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
    m_guiGpuCombo = new QComboBox(guiGpuBox);
    m_guiGpuCombo->setObjectName(QStringLiteral("guiGpuCombo"));
    m_guiGpuCombo->setToolTip(QStringLiteral("Selects the graphics card used for hardware-accelerated UI components and GPU material rendering."));
    connect(m_guiGpuCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi || !m_appearance) return;
        m_appearance->setGuiGpu(m_guiGpuCombo->itemData(idx).toString());
    });
    m_guiGpuDeviceLabel = new QLabel(guiGpuBox);
    m_guiGpuDeviceLabel->setWordWrap(true);
    m_guiGpuDeviceLabel->setTextFormat(Qt::PlainText);
    m_guiGpuBackendLabel = new QLabel(guiGpuBox);
    m_guiGpuBackendLabel->setTextFormat(Qt::PlainText);
    m_guiGpuDriverLabel = new QLabel(guiGpuBox);
    m_guiGpuDriverLabel->setTextFormat(Qt::PlainText);
    m_guiGpuStatusLabel = new QLabel(guiGpuBox);
    m_guiGpuStatusLabel->setObjectName(QStringLiteral("guiGpuStatusLabel"));
    m_guiGpuStatusLabel->setWordWrap(true);
    m_guiGpuStatusLabel->setTextFormat(Qt::PlainText);
    guiGpuForm->addRow(tr("Graphics card:"), m_guiGpuCombo);
    guiGpuForm->addRow(tr("Active device:"), m_guiGpuDeviceLabel);
    guiGpuForm->addRow(tr("Backend:"), m_guiGpuBackendLabel);
    guiGpuForm->addRow(tr("Driver:"), m_guiGpuDriverLabel);
    guiGpuForm->addRow(tr("Status:"), m_guiGpuStatusLabel);

    auto *modelGpuBox = new QGroupBox(tr("Model graphics"), rendering->parentWidget());
    auto *modelGpuForm = new QFormLayout(modelGpuBox);
    modelGpuForm->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
    m_modelGpuCombo = new QComboBox(modelGpuBox);
    m_modelGpuCombo->setObjectName(QStringLiteral("modelGpuCombo"));
    m_modelGpuCombo->setToolTip(QStringLiteral("Selects the graphics card used for Shared World and Per-Character 3D model renderers."));
    connect(m_modelGpuCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setModelGpu(m_modelGpuCombo->itemData(idx).toString());
    });
    m_modelGpuDeviceLabel = new QLabel(modelGpuBox);
    m_modelGpuDeviceLabel->setWordWrap(true);
    m_modelGpuDeviceLabel->setTextFormat(Qt::PlainText);
    m_modelGpuBackendLabel = new QLabel(modelGpuBox);
    m_modelGpuBackendLabel->setTextFormat(Qt::PlainText);
    m_modelGpuDriverLabel = new QLabel(modelGpuBox);
    m_modelGpuDriverLabel->setTextFormat(Qt::PlainText);
    m_modelGpuStatusLabel = new QLabel(modelGpuBox);
    m_modelGpuStatusLabel->setObjectName(QStringLiteral("modelGpuStatusLabel"));
    m_modelGpuStatusLabel->setWordWrap(true);
    m_modelGpuStatusLabel->setTextFormat(Qt::PlainText);
    modelGpuForm->addRow(tr("Graphics card:"), m_modelGpuCombo);
    modelGpuForm->addRow(tr("Active device:"), m_modelGpuDeviceLabel);
    modelGpuForm->addRow(tr("Backend:"), m_modelGpuBackendLabel);
    modelGpuForm->addRow(tr("Driver:"), m_modelGpuDriverLabel);
    modelGpuForm->addRow(tr("Status:"), m_modelGpuStatusLabel);

    m_windowSizingCombo = new QComboBox(genGroup);
    m_windowSizingCombo->addItem(QStringLiteral("Auto-fit window to page"), QStringLiteral("auto"));
    m_windowSizingCombo->addItem(QStringLiteral("Manual (keep user size)"), QStringLiteral("manual"));
    m_windowSizingCombo->setCurrentIndex(m_autoResizeWindow ? 0 : 1);
    m_windowSizingCombo->setToolTip(QStringLiteral("Choose whether switching pages adjusts the window size to fit page content or keeps the size you set."));
    connect(m_windowSizingCombo, &QComboBox::activated, this, [this](int idx) {
        m_autoResizeWindow = (m_windowSizingCombo->itemData(idx).toString() == QStringLiteral("auto"));
        QSettings prefs;
        prefs.setValue(QStringLiteral("ui/autoResizeWindow"), m_autoResizeWindow);
        applyPageMinimumSize(m_stack->currentIndex());
    });

    genForm->addRow(QStringLiteral("Interface language:"), m_languageCombo);
    interactionForm->addRow(tr("Drag hit area:"), m_dragHitCombo);
    renderForm->addRow(tr("Render mode:"), m_renderModeCombo);
    renderForm->addRow(tr("Render scale:"), m_renderScaleCombo);
    rendering->addWidget(guiGpuBox);
    rendering->addWidget(modelGpuBox);
    genForm->addRow(tr("Window sizing:"), m_windowSizingCombo);

    auto *pauseGroup = rendering->parentWidget();
    auto *pauseLayout = rendering;
    pauseLayout->addWidget(new QLabel(tr("Apps that suspend rendering"), pauseGroup));

    auto *activeRow = new QHBoxLayout();
    m_activeAppsCombo = new QComboBox(pauseGroup);
    m_activeAppsCombo->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
    m_activeAppsCombo->setMinimumContentsLength(18);

    auto *refreshAppsBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("view-refresh")),
                                           QString(), pauseGroup);
    refreshAppsBtn->setAccessibleName(QStringLiteral("Refresh active apps"));
    DesktopIcon::setButtonSize(refreshAppsBtn, QSize(16, 16));
    refreshAppsBtn->setToolTip(QStringLiteral("Refresh active apps"));
    connect(refreshAppsBtn, &QPushButton::clicked, this, &MainWindow::refreshActiveApps);

    auto *addActiveBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                         QStringLiteral("Add"), pauseGroup);
    DesktopIcon::setButtonSize(addActiveBtn, QSize(16, 16));
    connect(addActiveBtn, &QPushButton::clicked, this, [this] {
        const QString proc = m_activeAppsCombo->currentData().toString();
        if (!proc.isEmpty())
            m_bridge->addPauseProcess(proc);
    });
    activeRow->addWidget(m_activeAppsCombo, 1);
    activeRow->addWidget(refreshAppsBtn);
    activeRow->addWidget(addActiveBtn);
    pauseLayout->addLayout(activeRow);

    auto *addProcRow = new QHBoxLayout();
    m_pauseProcEdit = new QLineEdit(pauseGroup);
    m_pauseProcEdit->setPlaceholderText(QStringLiteral("Or enter process / app ID (e.g. slurp)"));
    auto *addProcBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("list-add")),
                                       QStringLiteral("Add"), pauseGroup);
    DesktopIcon::setButtonSize(addProcBtn, QSize(16, 16));
    connect(addProcBtn, &QPushButton::clicked, this, [this] {
        m_bridge->addPauseProcess(m_pauseProcEdit->text());
        m_pauseProcEdit->clear();
    });
    addProcRow->addWidget(m_pauseProcEdit, 1);
    addProcRow->addWidget(addProcBtn);
    pauseLayout->addLayout(addProcRow);

    auto *pauseRules = new QHBoxLayout();
    m_pauseRuleList = new QListWidget(pauseGroup);
    m_pauseRuleList->setAccessibleName(QStringLiteral("Apps that pause rendering"));
    m_pauseRuleList->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    const int pauseLine = m_pauseRuleList->fontMetrics().lineSpacing();
    m_pauseRuleList->setMinimumHeight(pauseLine * 3);
    m_pauseRuleList->setMaximumHeight(pauseLine * 6);
    pauseRules->addWidget(m_pauseRuleList, 1);
    auto *removeRule = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-delete")),
                                      QStringLiteral("Remove"), pauseGroup);
    removeRule->setProperty("dcButtonRole", QStringLiteral("destructive"));
    removeRule->setEnabled(false);
    connect(m_pauseRuleList, &QListWidget::currentItemChanged, removeRule,
            [removeRule](const QListWidgetItem *item) { removeRule->setEnabled(item != nullptr); });
    connect(removeRule, &QPushButton::clicked, this, [this] {
        if (const auto *item = m_pauseRuleList->currentItem())
            m_bridge->removePauseProcess(item->text());
    });
    pauseRules->addWidget(removeRule, 0, Qt::AlignTop);
    pauseLayout->addLayout(pauseRules);
    rendering->addStretch();

    refreshActiveApps();

    // Built-in Plugins & Additional Plugins Folder
    auto *pluginsGroup = new QWidget(genGroup);
    auto *pluginsOuter = new QVBoxLayout(pluginsGroup);
    m_pluginsList = new QTreeWidget(pluginsGroup);
    m_pluginsList->setRootIsDecorated(false);
    m_pluginsList->setHeaderLabels({QStringLiteral("Plugin"), QStringLiteral("Models"),
                                    QStringLiteral("Motions"), QStringLiteral("Source")});
    m_pluginsList->setAccessibleName(QStringLiteral("Built-in plugins"));
    m_pluginsList->header()->setSectionResizeMode(QHeaderView::ResizeToContents);
    m_pluginsList->header()->setStretchLastSection(true);
    m_pluginsList->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Preferred);
    const int pluginLine = m_pluginsList->fontMetrics().lineSpacing();
    m_pluginsList->setMinimumHeight(pluginLine * 4);
    m_pluginsList->setMaximumHeight(pluginLine * 7);
    pluginsOuter->setContentsMargins(0, 0, 0, 0);
    pluginsOuter->addWidget(new QLabel(tr("Plugins"), pluginsGroup));
    pluginsOuter->addWidget(m_pluginsList);

    auto *openPluginsBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("document-open")),
                                           QStringLiteral("Open Plugins Folder…"), pluginsGroup);
    DesktopIcon::setButtonSize(openPluginsBtn, QSize(16, 16));
    connect(openPluginsBtn, &QPushButton::clicked, this, [this] {
        const QString dataRoot = QProcessEnvironment::systemEnvironment().value(
            QStringLiteral("DESKTOP_COMPANION_DATA"),
            QDir::cleanPath(QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
                            + QStringLiteral("/desktop-companion")));
        const QString pluginsDir = QDir::cleanPath(dataRoot + QStringLiteral("/plugins"));
        QDir().mkpath(pluginsDir);
        QDesktopServices::openUrl(QUrl::fromLocalFile(pluginsDir));
    });
    pluginsOuter->addWidget(openPluginsBtn);
    general->addWidget(pluginsGroup);

    // Runtime
    auto *runtimeGroup = new QWidget(genGroup);
    auto *runtimeRow = new QHBoxLayout(runtimeGroup);
    m_runtimeStatusLabel = new QLabel(runtimeGroup);
    m_runtimeStatusLabel->setWordWrap(true);
    auto *refreshBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("view-refresh")),
                                       QStringLiteral("Refresh"), runtimeGroup);
    DesktopIcon::setButtonSize(refreshBtn, QSize(16, 16));
    connect(refreshBtn, &QPushButton::clicked, m_bridge, &RuntimeBridge::refresh);
    runtimeRow->addWidget(m_runtimeStatusLabel, 1);
    runtimeRow->addWidget(refreshBtn);
    runtimeRow->setContentsMargins(0, 0, 0, 0);
    general->addWidget(runtimeGroup);
    general->addStretch();

    const int appearanceIndex = m_settingsContent->addWidget(m_appearancePage);
    auto *appearance = new QTreeWidgetItem(m_settingsNavigation, {tr("Appearance")});
    appearance->setFlags(Qt::ItemIsEnabled);
    const auto addAppearanceItem = [appearanceIndex](QTreeWidgetItem *parent, const QString &label, const QString &route) {
        auto *item = new QTreeWidgetItem(parent, {label});
        item->setData(0, Qt::UserRole, appearanceIndex);
        item->setData(0, Qt::UserRole + 1, route);
        return item;
    };
    m_applicationThemeItem = addAppearanceItem(appearance, tr("Application Theme"), QStringLiteral("application"));
    addAppearanceItem(appearance, tr("Icon Theme"), QStringLiteral("icons"));
    auto *accessibility = tab(tr("Accessibility"), QStringLiteral("accessibility"));
    m_accessibilityPage = m_settingsContent->widget(m_settingsContent->count() - 1);
    m_appearance->buildAccessibilityControls(accessibility);

    connect(m_settingsNavigation, &QTreeWidget::currentItemChanged, this,
            [this](QTreeWidgetItem *item, QTreeWidgetItem *previous) {
        if (!item || !(item->flags() & Qt::ItemIsSelectable))
            return;
        const int index = item->data(0, Qt::UserRole).toInt();
        const bool appearancePage = m_settingsContent->widget(index) == m_appearancePage;
        const bool ready = appearancePage
            ? m_appearancePage->showSection(item->data(0, Qt::UserRole + 1).toString())
            : m_appearancePage->persistPendingOptions();
        if (!ready) {
            const QSignalBlocker blocker(m_settingsNavigation);
            m_settingsNavigation->setCurrentItem(previous);
            return;
        }
        m_settingsContent->setCurrentIndex(index);
    });
    m_settingsNavigation->setCurrentItem(m_settingsNavigation->topLevelItem(0));
    appearance->setExpanded(true);
    return splitter;
}

QWidget *MainWindow::buildAboutPage()
{
    auto *scroll = new QScrollArea(m_stack);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    auto *page = new QWidget(scroll);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(18, 14, 18, 12);
    layout->setSpacing(7);

    auto *logo = new QLabel(page);
    DesktopIcon::setLabelIcon(logo, DesktopIcon::adaptive(windowIcon()), QSize(56, 56));
    layout->addWidget(logo, 0, Qt::AlignHCenter);

    const auto centeredLabel = [page, layout](const QString &text) {
        auto *label = new QLabel(text, page);
        label->setTextFormat(Qt::PlainText);
        layout->addWidget(label, 0, Qt::AlignHCenter);
        return label;
    };
    centeredLabel(QStringLiteral("Desktop Companion"));
    auto *version = centeredLabel({});
    const auto updateVersion = [this, version] {
        const QString runtime = m_bridge->runtimeVersion();
        version->setText(runtime.isEmpty() ? QStringLiteral("Version unavailable")
                                           : QStringLiteral("Version %1").arg(runtime));
    };
    connect(m_bridge, &RuntimeBridge::stateChanged, page, updateVersion);
    updateVersion();
    layout->addSpacing(6);

    const auto navigationRow = [page, layout](const QString &text, const QIcon &icon) {
        auto *button = new QPushButton(page);
        button->setAccessibleName(text);
        button->setMinimumHeight(34);
        auto *row = new QHBoxLayout(button);
        row->setContentsMargins(12, 4, 12, 4);
        auto *label = new QLabel(text, button);
        auto *indicator = new QLabel(button);
        indicator->setPixmap(icon.pixmap(QSize(16, 16)));
        for (auto *item : {label, indicator}) {
            item->setAttribute(Qt::WA_TransparentForMouseEvents);
            item->setForegroundRole(QPalette::ButtonText);
        }
        row->addWidget(label, 1);
        row->addWidget(indicator);
        layout->addWidget(button);
        auto *enter = new QShortcut(QKeySequence(Qt::Key_Return), button);
        enter->setContext(Qt::WidgetShortcut);
        QObject::connect(enter, &QShortcut::activated, button, &QPushButton::click);
        return button;
    };

    const QIcon external = DesktopIcon::icon(QStringLiteral("open-link"));
    auto *project = navigationRow(QStringLiteral("Project on GitHub"), external);
    connect(project, &QPushButton::clicked, page, [] {
        QDesktopServices::openUrl(QUrl(QStringLiteral("https://github.com/Kooraseru-Hub/desktop-companion")));
    });

    layout->addSpacing(6);
    layout->addWidget(new QLabel(QStringLiteral("Application Information"), page));
    auto *separator = new QFrame(page);
    separator->setFrameShape(QFrame::HLine);
    separator->setFrameShadow(QFrame::Sunken);
    layout->addWidget(separator);

    auto *info = new QGridLayout();
    const auto addInfo = [page, info](int index, const QString &name, const QString &value) {
        info->addWidget(new QLabel(name, page), index, 0);
        auto *field = new QLabel(value, page);
        field->setTextFormat(Qt::PlainText);
        field->setTextInteractionFlags(Qt::TextSelectableByMouse);
        field->setAlignment(Qt::AlignTrailing | Qt::AlignVCenter);
        info->addWidget(field, index, 1);
    };
    const QString revision = QStringLiteral(DC_BUILD_REVISION);
    addInfo(0, QStringLiteral("Build"), revision.isEmpty() ? QStringLiteral("Unavailable") : revision);
    addInfo(1, QStringLiteral("License"), QStringLiteral("Undetermined"));
    layout->addLayout(info);
    layout->addSpacing(6);

    const auto addDetail = [this, navigationRow](const QString &text, int destination) {
        const auto arrow = layoutDirection() == Qt::RightToLeft
            ? QStringLiteral("go-previous") : QStringLiteral("go-next");
        auto *button = navigationRow(text, DesktopIcon::icon(arrow));
        button->setObjectName(QStringLiteral("destination%1").arg(destination));
        connect(button, &QPushButton::clicked, this, [this, destination] { navigateTo(destination); });
    };
    addDetail(QStringLiteral("Contributors"), Page_Contributors);
    addDetail(QStringLiteral("Licenses & Acknowledgments"), Page_Acknowledgments);
    addDetail(QStringLiteral("System Information"), Page_SystemInformation);
    layout->addStretch();
    scroll->setWidget(page);
    return scroll;
}

QWidget *MainWindow::buildContributorsPage()
{
    auto *list = new QListWidget(m_stack);
    list->setAccessibleName(QStringLiteral("Contributors"));
    QFile file(QStringLiteral(":/app-about/contributors.txt"));
    QStringList names;
    if (file.open(QIODevice::ReadOnly)) {
        for (const QString &line : QString::fromUtf8(file.readAll()).split(u'\n')) {
            const QString name = line.trimmed();
            if (!name.isEmpty() && !name.endsWith(QStringLiteral("[bot]")) && !names.contains(name))
                names.append(name);
        }
    }
    names.sort(Qt::CaseInsensitive);
    if (names.isEmpty())
        names.append(QStringLiteral("Contributor information is unavailable."));
    list->addItems(names);
    return list;
}

QWidget *MainWindow::buildAcknowledgmentsPage()
{
    auto *page = new QWidget(m_stack);
    auto *layout = new QVBoxLayout(page);
    auto *notice = new QTextBrowser(page);
    notice->setOpenExternalLinks(true);
    notice->setAccessibleName(QStringLiteral("Licenses and acknowledgments"));
    QFile file(QStringLiteral(":/app-about/walk.md"));
    if (file.open(QIODevice::ReadOnly))
        notice->document()->setMarkdown(QString::fromUtf8(file.readAll()),
            QTextDocument::MarkdownFeatures(QTextDocument::MarkdownDialectGitHub) | QTextDocument::MarkdownNoHTML);
    layout->addWidget(notice, 1);
    auto *aboutQt = new QPushButton(QStringLiteral("About Qt"), page);
    connect(aboutQt, &QPushButton::clicked, qApp, &QApplication::aboutQt);
    layout->addWidget(aboutQt, 0, Qt::AlignLeading);
    return page;
}

QWidget *MainWindow::buildSystemInformationPage()
{
    auto *page = new QWidget(m_stack);
    auto *layout = new QFormLayout(page);
    layout->setContentsMargins(18, 18, 18, 18);
    const auto addInfo = [page, layout](const QString &key, const QString &value) {
        auto *label = new QLabel(value, page);
        label->setTextFormat(Qt::PlainText);
        label->setWordWrap(true);
        label->setTextInteractionFlags(Qt::TextSelectableByMouse);
        layout->addRow(key, label);
        return label;
    };
    addInfo(QStringLiteral("Operating system"), QSysInfo::prettyProductName());
    addInfo(QStringLiteral("Architecture"), QSysInfo::currentCpuArchitecture());
    addInfo(QStringLiteral("Qt"), QString::fromLatin1(qVersion()));
    auto *mode = addInfo(QStringLiteral("Renderer mode"), {});
    auto *guiGpuInfo = addInfo(QStringLiteral("GUI acceleration device"), {});
    auto *modelGpuInfo = addInfo(QStringLiteral("Model renderer device"), {});
    const auto formatGpuStatus = [](const QVariantMap &status, const QString &inactiveText) {
        const QString requested = status.value(QStringLiteral("requestedId")).toString();
        const QString activeName = status.value(QStringLiteral("activeName")).toString();
        const QString backend = status.value(QStringLiteral("activeBackend")).toString();
        const QString driver = status.value(QStringLiteral("activeDriver")).toString();
        const QString fallback = status.value(QStringLiteral("fallbackReason")).toString();
        const bool verified = status.value(QStringLiteral("verified")).toBool();
        if (!verified || activeName.isEmpty()) {
            return fallback.isEmpty() ? inactiveText : QStringLiteral("%1 (%2)").arg(inactiveText, fallback);
        }
        QString text = activeName;
        if (!backend.isEmpty())
            text += QStringLiteral(" [%1]").arg(backend);
        if (!driver.isEmpty())
            text += QStringLiteral("\nDriver: %1").arg(driver);
        if (!requested.isEmpty() && requested != status.value(QStringLiteral("activeId")).toString())
            text += QStringLiteral("\nRequested: %1").arg(requested);
        if (!fallback.isEmpty())
            text += QStringLiteral("\nFallback: %1").arg(fallback);
        return text;
    };
    const auto syncMode = [this, mode, guiGpuInfo, modelGpuInfo, formatGpuStatus] {
        if (!m_bridge->runtimeAvailable()) {
            mode->setText(QStringLiteral("Unavailable"));
            modelGpuInfo->setText(QStringLiteral("Unavailable"));
        } else {
            mode->setText(m_bridge->renderMode() == QStringLiteral("sharedWorld")
                ? QStringLiteral("Shared World") : QStringLiteral("Per Character"));
            modelGpuInfo->setText(formatGpuStatus(
                m_bridge->modelGpuStatus(),
                QStringLiteral("Not yet initialized")));
        }
        if (m_appearance) {
            guiGpuInfo->setText(formatGpuStatus(
                m_appearance->guiGpuStatus(),
                QStringLiteral("Inactive (2D widgets use CPU raster; activates for GPU material rendering)")));
        } else {
            guiGpuInfo->setText(QStringLiteral("CPU raster"));
        }
    };
    connect(m_bridge, &RuntimeBridge::stateChanged, page, syncMode);
    if (m_appearance)
        connect(m_appearance, &AppearanceManager::guiGpuChanged, page, syncMode);
    syncMode();
    return page;
}

void MainWindow::refreshAppearanceIcons()
{
    for (const auto &entry : m_homeIconLabels) {
        if (entry.first)
            DesktopIcon::setLabelIcon(entry.first, DesktopIcon::icon(entry.second.first), QSize(entry.second.second, entry.second.second));
    }
    if (m_homeAboutButton)
        m_homeAboutButton->setIcon(DesktopIcon::icon(DesktopIcon::Role::About));
    if (m_homeHelpButton)
        m_homeHelpButton->setIcon(DesktopIcon::icon(DesktopIcon::Role::Help));
    if (m_backButton)
        m_backButton->setIcon(DesktopIcon::icon(DesktopIcon::Role::Back));
    if (m_helpPage)
        m_helpPage->refreshIcons();
}

void MainWindow::resizeEvent(QResizeEvent *event)
{
    QMainWindow::resizeEvent(event);
    updateWindowEffectsGeometry();
}

void MainWindow::showEvent(QShowEvent *event)
{
    QMainWindow::showEvent(event);
    updateWindowEffectsGeometry();
}

void MainWindow::changeEvent(QEvent *event)
{
    QMainWindow::changeEvent(event);
    if (!m_chrome)
        return;
    if (event->type() == QEvent::WindowStateChange || event->type() == QEvent::ActivationChange) {
        m_chrome->updateButtons();
        updateWindowEffectsGeometry();
    }
}

void MainWindow::updateWindowEffectsGeometry()
{
    if (!m_backdrop || !m_appearance)
        return;
    const bool floating = m_csdActive && !isMaximized() && !isFullScreen();
    auto *central = centralWidget();
    central->layout()->setContentsMargins(floating ? QMargins(5, 5, 5, 5) : QMargins());
    m_chrome->updateFrame(m_csdActive);
    m_backdrop->setGeometry(central->rect());
    m_backdrop->setRounded(floating);
    if (!windowHandle())
        return;

    const bool blur = m_translucentActive && m_appearance->resolvedBlurBehind();
    const QRegion region = m_backdrop->blurRegion();
    WindowEffects::applyBlurBehind(this, blur && !region.isEmpty(), region);
    const bool clientShadow = floating && !m_appearance->resolvedBackground().compositorOwnsMaterial;
    WindowEffects::applyFrameShadow(this, clientShadow ? m_backdrop->cornerRadius() : 0);
}

void MainWindow::applyWindowEffects()
{
    if (!m_appearance)
        return;

    const auto bg = m_appearance->resolvedBackground();
    const bool translucent = m_appearance->resolvedTranslucentWindow();
    const bool clientFrame = m_appearance->resolvedClientSideDecoration();
    const bool remap = translucent != m_translucentActive || clientFrame != m_csdActive;
    const bool visible = isVisible();
    const auto state = windowState();
    const auto previousGeometry = geometry();
    const QPointer<QWidget> previousFocus = focusWidget();
    if (remap) {
        if (windowHandle()) {
            WindowEffects::applyBlurBehind(this, false);
            WindowEffects::applyFrameShadow(this, 0);
        }
        if (visible)
            hide();
        if (windowHandle())
            destroy(true, false); // Keep the QWidget tree and replace only its platform window.
        setAttribute(Qt::WA_TranslucentBackground, translucent);
        setAttribute(Qt::WA_NoSystemBackground, translucent);
        setWindowFlag(Qt::FramelessWindowHint, clientFrame);
        m_translucentActive = translucent;
        m_csdActive = clientFrame;
    }

    centralWidget()->setAutoFillBackground(!bg.enabled && !translucent);

    // QScrollArea::setWidget() enables automatic background fills on the content.
    // Save and restore that policy for containers so native editor controls keep their palettes.
    if (remap) {
        for (auto *area : centralWidget()->findChildren<QScrollArea *>()) {
            for (auto *surface : {area->viewport(), area->widget()}) {
                if (!surface)
                    continue;
                const auto attribute = "desktopCompanionOriginalAutoFill";
                if (translucent) {
                    surface->setProperty(attribute, surface->autoFillBackground());
                    surface->setAutoFillBackground(false);
                } else if (surface->property(attribute).isValid()) {
                    surface->setAutoFillBackground(surface->property(attribute).toBool());
                    surface->setProperty(attribute, {});
                }
            }
        }
    }
    if (bg.enabled)
        m_backdrop->setBackground(bg);
    else if (m_backdrop->hasBackground())
        m_backdrop->clearBackground();
    updateWindowEffectsGeometry();

    if (remap && visible) {
        if (!state.testFlag(Qt::WindowMaximized) && !state.testFlag(Qt::WindowFullScreen))
            setGeometry(previousGeometry);
        setWindowState(state & ~Qt::WindowActive);
        show();
        if (previousFocus && previousFocus->isVisibleTo(this))
            previousFocus->setFocus(Qt::OtherFocusReason);
    }
    update();
}

QSize MainWindow::preferredPageSize(int pageIndex) const
{
    switch (pageIndex) {
    case Page_Home: return QSize(520, 580);
    case Page_About:
    case Page_Contributors:
    case Page_Acknowledgments:
    case Page_SystemInformation: return QSize(560, 540);
    case Page_Help: return QSize(860, 620);
    case Page_Environment: return QSize(560, 560);
    case Page_Settings: return QSize(620, 620);
    case Page_Appearance: return QSize(600, 600);
    case Page_Characters: return QSize(720, 560);
    case Page_CharacterDetail: return QSize(840, 640);
    case Page_LightingSettings: return QSize(680, 600);
    case Page_Emotes: return QSize(900, 640);
    default: return QSize(600, 560);
    }
}

void MainWindow::applyPageMinimumSize(int pageIndex)
{
    QSize minimum(460, 480);
    switch (pageIndex) {
    case Page_Home:
    case Page_About:
    case Page_Contributors:
    case Page_Acknowledgments:
    case Page_SystemInformation: minimum = QSize(340, 340); break;
    case Page_Settings: minimum = QSize(590, 480); break;
    case Page_Help: minimum = QSize(460, 380); break;
    case Page_Appearance: minimum = QSize(460, 420); break;
    case Page_Characters: minimum = QSize(660, 500); break;
    case Page_CharacterDetail: minimum = QSize(720, 540); break;
    case Page_Emotes: minimum = QSize(780, 540); break;
    default: break;
    }

    if (!m_autoResizeWindow) {
        // Keep the window under user control with a compact floor.
        setMinimumSize(pageIndex == Page_Appearance ? minimum : QSize(340, 340));
        return;
    }

    setMinimumSize(minimum);
    QSize target = preferredPageSize(pageIndex).expandedTo(minimum);
    if (QScreen *activeScreen = screen() ? screen() : QGuiApplication::primaryScreen()) {
        const QSize available = activeScreen->availableGeometry().size() - QSize(40, 60);
        target = target.boundedTo(available).expandedTo(minimum);
    }
    if (size() != target)
        resize(target);
}

void MainWindow::navigateTo(int pageIndex)
{
    const bool openAppearance = pageIndex == Page_Appearance;
    if (openAppearance)
        pageIndex = Page_Settings;
    const int previousPage = m_stack->currentIndex();
    if (previousPage == Page_Settings && pageIndex != Page_Settings
        && m_appearancePage && !m_appearancePage->confirmLeaveIfDirty()) {
        return;
    }
    if (pageIndex != Page_CharacterDetail && previousPage == Page_CharacterDetail)
        clearRigSelection();
    m_feedback->clear();
    m_stack->setCurrentIndex(pageIndex);
    if (openAppearance) {
        m_applicationThemeItem->parent()->setExpanded(true);
        m_settingsNavigation->setCurrentItem(m_applicationThemeItem);
    }
    applyPageMinimumSize(pageIndex);
    m_footer->setVisible(pageIndex != Page_Home);
    if (pageIndex == Page_Home || pageIndex == Page_About) {
        const QString previousDestination = QStringLiteral("destination%1").arg(previousPage);
        if (auto *destination = m_stack->currentWidget()->findChild<QPushButton *>(previousDestination))
            destination->setFocus(Qt::OtherFocusReason);
    }
    m_bridge->setEmotesPageActive(pageIndex == Page_Emotes);

    QString section;
    QString subtitle = QApplication::applicationDisplayName();
    switch (pageIndex) {
    case Page_Emotes:
        m_bridge->refresh();
        section = QStringLiteral("Emotes");
        break;
    case Page_About: section = QStringLiteral("About"); break;
    case Page_Contributors: section = QStringLiteral("Contributors"); break;
    case Page_Acknowledgments: section = QStringLiteral("Licenses & Acknowledgments"); break;
    case Page_SystemInformation: section = QStringLiteral("System Information"); break;
    case Page_Help: section = QStringLiteral("Help & Support"); break;
    case Page_Environment: section = QStringLiteral("Environment"); break;
    case Page_Characters: section = QStringLiteral("Characters"); break;
    case Page_CharacterDetail:
    case Page_LightingSettings: {
        const QString name = m_editingDefaults ? QStringLiteral("Default Character")
            : currentCharacter().value(QStringLiteral("name")).toString();
        if (pageIndex == Page_LightingSettings) {
            section = tr("Lighting");
            subtitle = name;
        } else {
            section = name;
        }
        break;
    }
    case Page_Settings:
        if (m_appearancePage) m_appearancePage->reload();
        refreshActiveApps();
        section = QStringLiteral("Settings");
        break;
    default: break;
    }
    setWindowTitle(section.isEmpty() ? QApplication::applicationDisplayName() : section);
    m_chrome->setSubtitle(section.isEmpty() ? QString() : subtitle);
}

void MainWindow::clearRigSelection()
{
    if (m_rigSelectionIds.isEmpty())
        return;
    m_rigSelectionIds.clear();
    if (m_rigTree)
        m_rigTree->clearSelection();
    if (m_editingDefaults || m_selectedCharacterId.isEmpty())
        return;
    QVariantMap rig = currentCharacter().value(QStringLiteral("settings")).toMap().value(QStringLiteral("rig")).toMap();
    rig[QStringLiteral("selectedNodes")] = QVariantList{};
    rig[QStringLiteral("selectedNode")] = QVariant();
    saveRigSettings(rig);
}

void MainWindow::refreshActiveApps()
{
    if (!m_activeAppsCombo)
        return;

    const QString previous = m_activeAppsCombo->currentData().toString();
    m_activeAppsCombo->clear();

    const QVariantList apps = m_bridge->listActiveApps();
    for (const auto &entry : apps) {
        const QVariantMap app = entry.toMap();
        const QString label = app.value(QStringLiteral("displayLabel")).toString();
        const QString proc = app.value(QStringLiteral("processName")).toString();
        const QString appId = app.value(QStringLiteral("appId")).toString();
        m_activeAppsCombo->addItem(label, proc);
        const int idx = m_activeAppsCombo->count() - 1;
        m_activeAppsCombo->setItemData(idx, QStringLiteral("App ID: %1\nProcess: %2").arg(appId, proc), Qt::ToolTipRole);
    }

    if (!previous.isEmpty()) {
        const int idx = m_activeAppsCombo->findData(previous);
        if (idx >= 0)
            m_activeAppsCombo->setCurrentIndex(idx);
    }
}

void MainWindow::openCharacterDetail(const QString &characterId)
{
    m_editingDefaults = false;
    m_selectedCharacterId = characterId;
    m_rigSelectionIds.clear();
    m_renderedRigTree.clear();
    m_rigNavigationItem->setHidden(false);
    m_rigBonesNavigationItem->setHidden(false);
    m_rigRulesNavigationItem->setHidden(false);
    m_rigNavigationItem->setExpanded(true);
    m_physicsCollisionNavigationItem->setHidden(false);
    m_modelPhysicsControls->setVisible(true);
    m_debugNavigationItem->setHidden(false);
    m_detailsNavigationItem->setHidden(false);
    if (m_resetDefaultsFactoryBtn)
        m_resetDefaultsFactoryBtn->setVisible(false);
    m_charNavigation->setCurrentItem(m_generalNavigationItem);
    m_bridge->loadRigTree(characterId);
    syncCharacterDetailFromBridge();
    navigateTo(Page_CharacterDetail);
}

void MainWindow::openDefaultCharacter()
{
    m_editingDefaults = true;
    m_selectedCharacterId.clear();
    m_rigSelectionIds.clear();
    m_renderedRigTree.clear();
    m_bridge->loadRigTree(QString());
    m_rigNavigationItem->setHidden(false);
    m_rigBonesNavigationItem->setHidden(true);
    m_rigRulesNavigationItem->setHidden(true);
    m_rigNavigationItem->setExpanded(true);
    m_physicsCollisionNavigationItem->setHidden(true);
    m_modelPhysicsControls->setVisible(false);
    m_debugNavigationItem->setHidden(true);
    m_detailsNavigationItem->setHidden(true);
    if (m_resetDefaultsFactoryBtn)
        m_resetDefaultsFactoryBtn->setVisible(true);
    m_charNavigation->setCurrentItem(m_generalNavigationItem);
    syncCharacterDetailFromBridge();
    navigateTo(Page_CharacterDetail);
}

void MainWindow::applyCharacterOrDefaultPatch(const QVariantMap &patch)
{
    if (m_editingDefaults)
        m_bridge->updateDefaults(patch);
    else if (!m_selectedCharacterId.isEmpty())
        m_bridge->updateCharacterSettings(m_selectedCharacterId, patch);
}

QVariantMap MainWindow::currentLightingSettings() const
{
    const QVariantMap source = m_editingDefaults
        ? m_bridge->defaults()
        : currentCharacter().value(QStringLiteral("settings")).toMap();
    QVariantMap ls = source.value(QStringLiteral("lightingSettings")).toMap();
    if (ls.isEmpty())
        ls = m_bridge->defaults().value(QStringLiteral("lightingSettings")).toMap();
    return ls;
}

void MainWindow::applyLightingSettings(const QVariantMap &lightingSettings)
{
    applyCharacterOrDefaultPatch({{QStringLiteral("lightingSettings"), lightingSettings}});
}

void MainWindow::rebuildPointLightsUi(const QVariantList &lights)
{
    if (!m_pointLightsLayout)
        return;

    QStringList keyParts;
    for (int i = 0; i < lights.size(); ++i) {
        const QVariantMap pt = lights[i].toMap();
        const QVariantList pos = pt.value(QStringLiteral("position")).toList();
        const QVariantList col = pt.value(QStringLiteral("color")).toList();
        keyParts << QStringLiteral("%1:%2:%3:%4:%5,%6,%7:%8,%9,%10")
                        .arg(pt.value(QStringLiteral("id")).toString())
                        .arg(pt.value(QStringLiteral("enabled"), true).toBool())
                        .arg(pt.value(QStringLiteral("label")).toString())
                        .arg(pt.value(QStringLiteral("intensity"), 80000.0).toDouble())
                        .arg(pos.value(0, 0.0).toDouble())
                        .arg(pos.value(1, 0.0).toDouble())
                        .arg(pos.value(2, 0.0).toDouble())
                        .arg(col.value(0, 1.0).toDouble())
                        .arg(col.value(1, 1.0).toDouble())
                        .arg(col.value(2, 1.0).toDouble());
    }
    const QString key = keyParts.join(QLatin1Char('|'));
    if (key == m_lastPointLightsKey)
        return;
    m_lastPointLightsKey = key;

    while (QLayoutItem *item = m_pointLightsLayout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }

    if (lights.isEmpty()) {
        auto *empty = new QLabel(QStringLiteral("No light points added."), m_stack->widget(Page_LightingSettings));
        empty->setEnabled(false);
        m_pointLightsLayout->addWidget(empty);
        return;
    }

    for (int i = 0; i < lights.size(); ++i) {
        const QVariantMap pt = lights[i].toMap();
        const QVariantList pos = pt.value(QStringLiteral("position")).toList();
        const QVariantList col = pt.value(QStringLiteral("color")).toList();

        auto *card = new QFrame(m_stack->widget(Page_LightingSettings));
        card->setFrameShape(QFrame::StyledPanel);
        auto *cardLayout = new QVBoxLayout(card);
        cardLayout->setContentsMargins(8, 6, 8, 6);
        cardLayout->setSpacing(4);

        auto *topRow = new QHBoxLayout();
        auto *enableCheck = new QCheckBox(pt.value(QStringLiteral("label"), QStringLiteral("Point Light")).toString(), card);
        enableCheck->setChecked(pt.value(QStringLiteral("enabled"), true).toBool());
        connect(enableCheck, &QCheckBox::toggled, this, [this, i](bool val) {
            if (m_updatingUi) return;
            QVariantMap ls = currentLightingSettings();
            QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
            if (i >= 0 && i < pts.size()) {
                QVariantMap p = pts[i].toMap();
                p[QStringLiteral("enabled")] = val;
                pts[i] = p;
                ls[QStringLiteral("pointLights")] = pts;
                applyLightingSettings(ls);
            }
        });

        auto *colorBtn = new QPushButton(QStringLiteral("Color"), card);
        const QColor swatch = col.size() >= 3
            ? QColor::fromRgbF(col[0].toDouble(), col[1].toDouble(), col[2].toDouble())
            : QColor(Qt::white);
        colorBtn->setIcon(colorSwatchIcon(swatch));
        DesktopIcon::setButtonSize(colorBtn, QSize(14, 14));
        connect(colorBtn, &QPushButton::clicked, this, [this, i, swatch] {
            const QColor picked = QColorDialog::getColor(swatch, this, QStringLiteral("Point Light Color"));
            if (!picked.isValid()) return;
            QVariantMap ls = currentLightingSettings();
            QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
            if (i >= 0 && i < pts.size()) {
                QVariantMap p = pts[i].toMap();
                p[QStringLiteral("color")] = QVariantList{picked.redF(), picked.greenF(), picked.blueF()};
                pts[i] = p;
                ls[QStringLiteral("pointLights")] = pts;
                applyLightingSettings(ls);
            }
        });

        auto *removeBtn = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-delete")), QString(), card);
        removeBtn->setAccessibleName(QStringLiteral("Remove light point"));
        DesktopIcon::setButtonSize(removeBtn, QSize(14, 14));
        connect(removeBtn, &QPushButton::clicked, this, [this, i] {
            QVariantMap ls = currentLightingSettings();
            QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
            if (i >= 0 && i < pts.size()) {
                pts.removeAt(i);
                ls[QStringLiteral("pointLights")] = pts;
                applyLightingSettings(ls);
            }
        });

        topRow->addWidget(enableCheck, 1);
        topRow->addWidget(colorBtn);
        topRow->addWidget(removeBtn);
        cardLayout->addLayout(topRow);

        auto *coordsRow = new QHBoxLayout();
        auto makeAxisSpin = [this, i, card](const QString &prefix, int axis, double val) {
            auto *spin = new QDoubleSpinBox(card);
            spin->setRange(-5.0, 5.0);
            spin->setSingleStep(0.1);
            spin->setPrefix(prefix);
            spin->setValue(val);
            connect(spin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this, i, axis](double v) {
                if (m_updatingUi) return;
                QVariantMap ls = currentLightingSettings();
                QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
                if (i >= 0 && i < pts.size()) {
                    QVariantMap p = pts[i].toMap();
                    QVariantList ppos = p.value(QStringLiteral("position")).toList();
                    while (ppos.size() < 3) ppos.append(0.0);
                    ppos[axis] = v;
                    p[QStringLiteral("position")] = ppos;
                    pts[i] = p;
                    ls[QStringLiteral("pointLights")] = pts;
                    applyLightingSettings(ls);
                }
            });
            return spin;
        };
        coordsRow->addWidget(makeAxisSpin(QStringLiteral("X "), 0, pos.value(0, 0.8).toDouble()));
        coordsRow->addWidget(makeAxisSpin(QStringLiteral("Y "), 1, pos.value(1, 1.2).toDouble()));
        coordsRow->addWidget(makeAxisSpin(QStringLiteral("Z "), 2, pos.value(2, 1.0).toDouble()));

        auto *intSpin = new QSpinBox(card);
        intSpin->setRange(0, 500000);
        intSpin->setSingleStep(5000);
        intSpin->setSuffix(QStringLiteral(" lm"));
        intSpin->setValue(pt.value(QStringLiteral("intensity"), 80000.0).toInt());
        connect(intSpin, QOverload<int>::of(&QSpinBox::valueChanged), this, [this, i](int v) {
            if (m_updatingUi) return;
            QVariantMap ls = currentLightingSettings();
            QVariantList pts = ls.value(QStringLiteral("pointLights")).toList();
            if (i >= 0 && i < pts.size()) {
                QVariantMap p = pts[i].toMap();
                p[QStringLiteral("intensity")] = static_cast<double>(v);
                pts[i] = p;
                ls[QStringLiteral("pointLights")] = pts;
                applyLightingSettings(ls);
            }
        });
        coordsRow->addWidget(intSpin);
        cardLayout->addLayout(coordsRow);

        m_pointLightsLayout->addWidget(card);
    }
}

QVariantMap MainWindow::currentCharacter() const
{
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (c.value(QStringLiteral("id")).toString() == m_selectedCharacterId)
            return c;
    }
    return {};
}

void MainWindow::syncFromBridge()
{
    m_updatingUi = true;

    m_runtimeStatusLabel->setText(m_bridge->runtimeStatusText());
    m_languageCombo->parentWidget()->setEnabled(m_bridge->runtimeAvailable());
    m_pauseRuleList->parentWidget()->setEnabled(m_bridge->runtimeAvailable());
    m_selectAreaButton->setEnabled(!m_bridge->busy() && m_bridge->runtimeAvailable());
    m_stack->widget(Page_Environment)->setEnabled(m_bridge->runtimeAvailable());
    m_stack->widget(Page_Emotes)->setEnabled(m_bridge->runtimeAvailable());
    m_stack->widget(Page_CharacterDetail)->setEnabled(m_bridge->runtimeAvailable());
    m_stack->widget(Page_LightingSettings)->setEnabled(m_bridge->runtimeAvailable());

    const int langIdx = m_languageCombo->findData(m_bridge->language());
    if (langIdx >= 0) m_languageCombo->setCurrentIndex(langIdx);

    const int hitIdx = m_dragHitCombo->findData(m_bridge->dragHitArea());
    if (hitIdx >= 0) m_dragHitCombo->setCurrentIndex(hitIdx);
    if (m_renderModeCombo) {
        const int rmIdx = m_renderModeCombo->findData(m_bridge->renderMode());
        if (rmIdx >= 0) m_renderModeCombo->setCurrentIndex(rmIdx);
    }
    if (m_renderScaleCombo) {
        int bestIdx = 2;
        double bestDiff = 999.0;
        for (int i = 0; i < m_renderScaleCombo->count(); ++i) {
            const double diff = qAbs(m_renderScaleCombo->itemData(i).toDouble() - m_bridge->renderScale());
            if (diff < bestDiff) {
                bestDiff = diff;
                bestIdx = i;
            }
        }
        m_renderScaleCombo->setCurrentIndex(bestIdx);
        m_renderScaleCombo->setEnabled(m_bridge->renderMode() == QStringLiteral("sharedWorld"));
    }
    syncGraphicsSelectors();

    if (m_rosterSnapshot != m_bridge->companions() || m_rosterRuntimeAvailable != m_bridge->runtimeAvailable())
        syncRoster();

    const QString selectedApp = m_pauseRuleList->currentItem() ? m_pauseRuleList->currentItem()->text() : QString();
    m_pauseRuleList->clear();
    m_pauseRuleList->addItems(m_bridge->pauseProcesses());
    const auto matches = m_pauseRuleList->findItems(selectedApp, Qt::MatchExactly);
    if (!matches.isEmpty())
        m_pauseRuleList->setCurrentItem(matches.first());

    const auto extensions = [](const QVariantMap &plugin, const QString &key) {
        QStringList result;
        for (const QString &extension : plugin.value(key).toStringList())
            result.append(QStringLiteral(".%1").arg(extension));
        return result.join(QStringLiteral(", "));
    };
    m_pluginsList->clear();
    for (const QVariant &entry : m_bridge->builtInPlugins()) {
        const QVariantMap plugin = entry.toMap();
        new QTreeWidgetItem(m_pluginsList, {plugin.value(QStringLiteral("name")).toString(),
            extensions(plugin, QStringLiteral("modelExtensions")),
            extensions(plugin, QStringLiteral("motionExtensions")),
            extensions(plugin, QStringLiteral("sourceExtensions"))});
    }

    m_updatingUi = false;
    syncEmotesFromBridge();
    if (m_stack->currentIndex() == Page_CharacterDetail)
        syncCharacterDetailFromBridge();
    else if (m_stack->currentIndex() == Page_LightingSettings)
        syncLightingSettingsFromBridge();
}

void MainWindow::syncCharacterDetailFromBridge()
{
    QVariantMap c;
    QVariantMap s;
    if (m_editingDefaults) {
        s = m_bridge->defaults();
    } else {
        c = currentCharacter();
        if (c.isEmpty())
            return;
        s = c.value(QStringLiteral("settings")).toMap();
    }

    m_updatingUi = true;

    const bool inheritsScale = !m_editingDefaults && c.value(QStringLiteral("scaleOverride")).toMap().isEmpty();
    const auto scaleMode = s.value(QStringLiteral("scaleMode"), QStringLiteral("fitToHeight")).toString();
    const int size = s.value(QStringLiteral("size"), 100).toInt();
    m_inheritScaleCheck->setVisible(!m_editingDefaults);
    m_inheritScaleCheck->setChecked(inheritsScale);
    m_scaleModeCombo->setCurrentIndex(m_scaleModeCombo->findData(scaleMode));
    m_scaleModeCombo->setEnabled(!inheritsScale);
    m_scaleModeDescription->setText(scaleMode == QStringLiteral("modelScale")
        ? QStringLiteral("Uses the model’s imported dimensions, so taller models appear taller.")
        : QStringLiteral("Fits each model into the same on-screen frame."));
    if (!m_scaleSlider->isSliderDown()) {
        m_charSizeSpin->setValue(size);
        m_scaleSlider->setValue((size + 2) / 5);
    }
    m_charSizeSpin->setEnabled(!inheritsScale);
    m_scaleSlider->setEnabled(!inheritsScale);

    const int presetIdx = m_charPresetCombo->findData(s.value(QStringLiteral("behaviorProfile"), QStringLiteral("interactive")));
    if (presetIdx >= 0) m_charPresetCombo->setCurrentIndex(presetIdx);

    const int hoverIdx = m_charHoverCombo->findData(s.value(QStringLiteral("hoverBehavior"), QStringLiteral("stop")));
    if (hoverIdx >= 0) m_charHoverCombo->setCurrentIndex(hoverIdx);

    const bool follow = s.value(QStringLiteral("followCursor"), false).toBool();
    m_charFollowCursorCheck->setChecked(follow);
    m_charLookTransitionSpin->setEnabled(follow);
    m_charLookTransitionSpin->setValue(s.value(QStringLiteral("lookTransition"), 0.2).toDouble());

    m_canvasPositionGroup->setVisible(!m_editingDefaults);
    const auto position = c.value(QStringLiteral("canvasPosition")).toMap();
    if (m_canvasCharacter != m_selectedCharacterId || m_canvasSnapshot != position) {
        m_canvasCharacter = m_selectedCharacterId;
        m_canvasSnapshot = position;
        m_canvasX->setValue(position.value(QStringLiteral("x")).toDouble());
        m_canvasY->setValue(position.value(QStringLiteral("y")).toDouble());
        m_canvasZ->setValue(position.value(QStringLiteral("z")).toDouble());
    }
    const bool sharedWorld = m_bridge->renderMode() == QStringLiteral("sharedWorld");
    m_canvasZ->setEnabled(sharedWorld);
    m_canvasZ->setToolTip(sharedWorld ? QStringLiteral("Positive Z moves the character toward the camera.")
                                     : QStringLiteral("Canvas depth is available in Shared World."));
    const QVariantMap taskbarPlacement = c.value(QStringLiteral("taskbarPlacement")).toMap();
    const bool followsWindow = !taskbarPlacement.value(QStringLiteral("window")).toString().isEmpty();
    const bool followsPanel = !taskbarPlacement.value(QStringLiteral("panel")).toMap().isEmpty();
    m_charWindowFollowStatus->setText(followsWindow
        ? QStringLiteral("Following a window")
        : followsPanel
            ? QStringLiteral("Following a panel")
            : QStringLiteral("Drag onto a window or panel to follow it"));
    m_charWindowFollowStatus->parentWidget()->setVisible(!m_editingDefaults);
    m_charWindowReleaseBtn->setVisible(followsWindow || followsPanel);
    m_charWindowOffsetCheck->setChecked(s.value(QStringLiteral("windowOffsetEnabled"), false).toBool());
    m_charWindowOffsetYSpin->setValue(s.value(QStringLiteral("windowOffsetY"), 0.0).toDouble());
    const bool hasDepthPane = m_bridge->renderMode() == QStringLiteral("sharedWorld");
    const auto zKey = hasDepthPane ? QStringLiteral("windowPaneDepth") : QStringLiteral("windowOffsetZ");
    m_charWindowOffsetZSpin->setPrefix(hasDepthPane ? QStringLiteral("Pane depth ") : QStringLiteral("Z "));
    m_charWindowOffsetZSpin->setValue(s.value(zKey, 0.0).toDouble());
    m_charWindowOffsetZSpin->setToolTip(hasDepthPane
        ? QStringLiteral("Pane depth. Positive values move the pane away from the camera.")
        : QStringLiteral("Legacy foreground clipping offset."));


    const QString lightingTech = s.value(QStringLiteral("lightingTechnology"), QStringLiteral("auto")).toString();
    const int lightIdx = m_charLightingCombo->findData(lightingTech);
    if (lightIdx >= 0) m_charLightingCombo->setCurrentIndex(lightIdx);
    if (m_lightingSettingsBtn)
        m_lightingSettingsBtn->setVisible(lightingTech != QStringLiteral("unlit"));

    // Animations playlist
    const QString selectedAnimationPath = m_charAnimList->currentItem()
        ? m_charAnimList->currentItem()->data(Qt::UserRole).toString() : QString();
    const QSignalBlocker listBlocker(m_charAnimList);
    m_charAnimList->clear();
    const QString catKey = animationPlaylistKey();
    const QVariantMap playlist = s.value(catKey).toMap();
    const QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
    const QStringList names = playlist.value(QStringLiteral("names")).toStringList();
    QStringList assets = clips;
    QStringList supportedExtensions;
    for (const QVariant &providerValue : m_bridge->motionProviders()) {
        for (const QVariant &extensionValue : providerValue.toMap().value(QStringLiteral("extensions")).toList()) {
            QString extension = extensionValue.toString().toLower();
            if (extension.startsWith(QStringLiteral("*."))) extension.remove(0, 2);
            else if (extension.startsWith('.')) extension.remove(0, 1);
            if (!extension.isEmpty() && !supportedExtensions.contains(extension)) supportedExtensions.append(extension);
        }
    }
    if (supportedExtensions.isEmpty())
        supportedExtensions = {QStringLiteral("vrma"), QStringLiteral("vmd"), QStringLiteral("anim"), QStringLiteral("dcmotion")};
    if (!m_bridge->animationDirectory().isEmpty()) {
        QDirIterator iterator(m_bridge->animationDirectory(), QDir::Files, QDirIterator::Subdirectories);
        while (iterator.hasNext()) {
            const QString path = iterator.next();
            const QString extension = QFileInfo(path).suffix().toLower();
            if (supportedExtensions.contains(extension)
                && !assets.contains(path)) assets.append(path);
        }
    }
    std::stable_sort(assets.begin(), assets.end(), [&clips](const QString &left, const QString &right) {
        const bool leftActive = clips.contains(left);
        const bool rightActive = clips.contains(right);
        if (leftActive != rightActive) return leftActive;
        return QString::compare(QFileInfo(left).completeBaseName(), QFileInfo(right).completeBaseName(), Qt::CaseInsensitive) < 0;
    });
    for (const QString &path : assets) {
        const int playlistIndex = clips.indexOf(path);
        const QString fallback = path == QStringLiteral("bundled:idle") ? QStringLiteral("Idle")
            : path == QStringLiteral("bundled:walk") ? QStringLiteral("Walk") : QFileInfo(path).completeBaseName();
        const QString displayName = playlistIndex >= 0 && playlistIndex < names.size() && !names.at(playlistIndex).trimmed().isEmpty()
            ? names.at(playlistIndex) : fallback;
        auto *item = new QListWidgetItem(displayName, m_charAnimList);
        item->setToolTip(path);
        item->setData(Qt::UserRole, path);
        item->setData(Qt::UserRole + 1, displayName);
        item->setCheckState(playlistIndex >= 0 ? Qt::Checked : Qt::Unchecked);
    }
    for (int i = 0; i < m_charAnimList->count(); ++i)
        if (!selectedAnimationPath.isEmpty() && m_charAnimList->item(i)->data(Qt::UserRole).toString() == selectedAnimationPath)
            m_charAnimList->setCurrentRow(i);
    if (m_animationSearch) {
        const QString query = m_animationSearch->text().trimmed();
        for (int i = 0; i < m_charAnimList->count(); ++i) {
            auto *item = m_charAnimList->item(i);
            item->setHidden(!query.isEmpty() && !item->text().contains(query, Qt::CaseInsensitive)
                && !item->toolTip().contains(query, Qt::CaseInsensitive));
        }
    }

    syncAnimationWeight();

    // Physics and leg-only IK
    m_charGravitySpin->setValue(s.value(QStringLiteral("dragGravity"), 0.0).toDouble());
    m_charFootIkCheck->setChecked(s.value(QStringLiteral("footIk"), false).toBool());
    const bool stationary = s.value(QStringLiteral("behaviorProfile"), QStringLiteral("interactive")).toString() == QStringLiteral("stationary");
    const bool roaming = !stationary && s.value(QStringLiteral("behavior"), QStringLiteral("roam")).toString() == QStringLiteral("roam");
    m_charWalkAroundCheck->setChecked(roaming);
    m_charTravelSpeedSpin->setEnabled(roaming);
    m_charTravelSpeedSpin->setValue(s.value(QStringLiteral("roamingSpeed"), 50).toInt());

    // Debug
    m_charDebugIkCheck->setChecked(s.value(QStringLiteral("debugIk"), false).toBool());
    m_charDebugGazeCheck->setChecked(s.value(QStringLiteral("debugGaze"), false).toBool());
    syncRigUi(c, s);

    updateDependentControlStates();

    // Details
    if (!m_editingDefaults) {
        const QString name = c.value(QStringLiteral("name")).toString();
        m_charRenameEdit->setText(name);
        if (m_stack->currentIndex() == Page_CharacterDetail)
            setWindowTitle(name.isEmpty() ? QApplication::applicationDisplayName() : name);
        const bool enabled = c.value(QStringLiteral("enabled")).toBool();
        m_detailResetButton->setEnabled(enabled && m_bridge->runtimeAvailable());
        const QString modelPath = c.value(QStringLiteral("model")).toString();
        m_charModelPathLabel->setText(QFileInfo(modelPath).fileName().isEmpty() ? modelPath : QFileInfo(modelPath).fileName());
        m_charModelPathLabel->setToolTip(modelPath);
        if (m_charChangeModelBtn) {
            const bool missing = !QFileInfo(modelPath).isFile();
            m_charChangeModelBtn->setText(missing ? QStringLiteral("Locate Model…") : QStringLiteral("Browse…"));
            m_charChangeModelBtn->setToolTip(missing
                ? QStringLiteral("The model file is missing. Locate it to restore this character.")
                : QStringLiteral("Choose a different model file"));
        }
        if (m_characterSyncStatus) {
            const bool customBehavior = !c.value(QStringLiteral("overrides")).toMap().isEmpty();
            const bool customScale = !c.value(QStringLiteral("scaleOverride")).toMap().isEmpty();
            const bool synced = !customBehavior && !customScale;
            m_characterSyncButton->setEnabled(!synced && !m_bridge->busy() && m_bridge->runtimeAvailable());
            m_characterSyncStatus->setText(synced
                ? QStringLiteral("Synced with defaults. Shared settings follow future default changes.")
                : customBehavior
                    ? QStringLiteral("Uses independent behavior settings. See Scale for scale inheritance.")
                    : QStringLiteral("Uses a custom scale. Other settings follow defaults."));
        }
    }

    m_updatingUi = false;
}

QString MainWindow::animationPlaylistKey() const
{
    return QStringList{QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"),
                       QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist")}
        .value(m_charAnimCategoryCombo->currentIndex());
}

void MainWindow::syncAnimationWeight()
{
    const auto *item = m_charAnimList->currentItem();
    const auto settings = m_editingDefaults ? m_bridge->defaults() : currentCharacter().value(QStringLiteral("settings")).toMap();
    const auto playlist = settings.value(animationPlaylistKey()).toMap();
    const int index = item ? playlist.value(QStringLiteral("clips")).toStringList().indexOf(item->data(Qt::UserRole).toString()) : -1;
    m_animationWeight->setEnabled(index >= 0);
    m_animationWeight->setValue(index >= 0 ? playlist.value(QStringLiteral("weights")).toList().value(index, 1).toInt() : 1);
}

void MainWindow::saveRigSettings(const QVariantMap &rigSettings)
{
    if (m_editingDefaults || m_selectedCharacterId.isEmpty())
        return;
    applyCharacterOrDefaultPatch({{QStringLiteral("rig"), rigSettings}});
}

static QString rigSemanticCategory(const QVariantMap &node)
{
    const QString canonical = node.value(QStringLiteral("canonicalId")).toString().toLower();
    const QString name = (canonical + QLatin1Char(' ') + node.value(QStringLiteral("name")).toString()).toLower();
    if (name.contains(QStringLiteral("eye")) || name.contains(QStringLiteral("jaw"))
        || name.contains(QStringLiteral("nose")) || name.contains(QStringLiteral("mouth"))
        || name.contains(QStringLiteral("tongue")))
        return QStringLiteral("Face");
    if (name.contains(QStringLiteral("finger")) || name.contains(QStringLiteral("thumb"))
        || name.contains(QStringLiteral("hand")))
        return QStringLiteral("Hands");
    if (name.contains(QStringLiteral("leg")) || name.contains(QStringLiteral("foot"))
        || name.contains(QStringLiteral("toe")))
        return QStringLiteral("Legs");
    if (name.contains(QStringLiteral("arm")) || name.contains(QStringLiteral("shoulder")))
        return QStringLiteral("Arms");
    if (name.contains(QStringLiteral("hips")) || name.contains(QStringLiteral("spine"))
        || name.contains(QStringLiteral("chest")) || name.contains(QStringLiteral("neck"))
        || name.contains(QStringLiteral("head")))
        return QStringLiteral("Torso");
    return node.value(QStringLiteral("canonicalId")).toString().isEmpty()
        ? QStringLiteral("Unmapped") : QStringLiteral("Appendages and other");
}

void MainWindow::rebuildRigTree(const QVariantMap &tree, const QString &selectedNode)
{
    if (!m_rigTree)
        return;
    const QString view = m_rigViewCombo->currentData().toString();
    if (tree == m_renderedRigTree && view == m_renderedRigView && m_rigTree->topLevelItemCount() > 0)
        return;
    m_renderedRigTree = tree;
    m_renderedRigView = view;
    const QVariantList nodes = tree.value(QStringLiteral("nodes")).toList();
    const QVariantMap settings = currentCharacter().value(QStringLiteral("settings")).toMap();
    const QVariantMap rigSettings = settings.value(QStringLiteral("rig")).toMap();
    const QVariantMap mappingOverrides = rigSettings.value(QStringLiteral("mappingOverrides")).toMap();
    // Build nodeId -> groupName lookup for the Group column.
    QHash<QString, QString> nodeGroupNames;
    const auto autoSprings = tree.value(QStringLiteral("automaticSprings")).toList();
    for (const QVariant &entry : autoSprings) {
        const auto group = entry.toMap();
        for (const auto &node : group.value(QStringLiteral("nodeIds")).toList())
            nodeGroupNames.insert(node.toString(), group.value(QStringLiteral("name")).toString());
    }
    const QVariantMap org = boneOrganization(rigSettings);
    for (const QVariant &gv : org.value(QStringLiteral("groups")).toList()) {
        const QVariantMap gm = gv.toMap();
        const QString gname = gm.value(QStringLiteral("name")).toString();
        const QString gid = gm.value(QStringLiteral("id")).toString();
        if (gid == QStringLiteral("default") || gname.isEmpty())
            continue;
        for (const QString &nid : effectiveGroupNodes(gm, tree))
            nodeGroupNames.insert(nid, gname);
    }
    const QStringList selection = m_rigSelectionIds.isEmpty() && !selectedNode.isEmpty()
        ? QStringList{selectedNode} : m_rigSelectionIds;
    m_rigTree->blockSignals(true);
    m_rigTree->clear();
    QHash<QString, QTreeWidgetItem *> items;
    for (const QVariant &entry : nodes) {
        const QVariantMap node = entry.toMap();
        const QString id = node.value(QStringLiteral("id")).toString();
        if (id.isEmpty())
            continue;
        auto *item = new QTreeWidgetItem();
        item->setText(0, node.value(QStringLiteral("name")).toString());
        const QString canonical = node.value(QStringLiteral("canonicalId")).toString();
        const QVariantMap spring = node.value(QStringLiteral("springDefault")).toMap();
        const bool manuallyOverridden = mappingOverrides.contains(id);
        const QString mappingStatus = manuallyOverridden
            ? (mappingOverrides.value(id).isNull() ? QStringLiteral("Unmapped") : QStringLiteral("Manual: %1").arg(canonical))
            : (canonical.isEmpty() ? QStringLiteral("Unmapped") : QStringLiteral("Automatic: %1").arg(canonical));
        item->setText(1, mappingStatus);
        item->setText(2, nodeGroupNames.value(id, QStringLiteral("Unassigned")));
        if (!spring.isEmpty()) {
            item->setText(1, item->text(1) + QStringLiteral(" (Spring)"));
            item->setToolTip(0, QStringLiteral("Imported spring settings: stiffness %1, damping %2, gravity %3")
                .arg(spring.value(QStringLiteral("stiffness")).toDouble(), 0, 'f', 2)
                .arg(spring.value(QStringLiteral("damping")).toDouble(), 0, 'f', 2)
                .arg(spring.value(QStringLiteral("gravityPower")).toDouble(), 0, 'f', 2));
        }
        item->setData(0, Qt::UserRole, id);
        item->setData(0, Qt::UserRole + 1, node);
        items.insert(id, item);
    }

    // Update compact core humanoid mapping health summary (e.g. "Core mapping: 22/22 ready" or "Missing core mapping ...").
    if (m_rigStatusLabel && !nodes.isEmpty()) {
        static const QStringList kCoreBones = {
            QStringLiteral("hips"), QStringLiteral("spine"), QStringLiteral("chest"),
            QStringLiteral("upperChest"), QStringLiteral("neck"), QStringLiteral("head"),
            QStringLiteral("leftShoulder"), QStringLiteral("leftUpperArm"), QStringLiteral("leftLowerArm"), QStringLiteral("leftHand"),
            QStringLiteral("rightShoulder"), QStringLiteral("rightUpperArm"), QStringLiteral("rightLowerArm"), QStringLiteral("rightHand"),
            QStringLiteral("leftUpperLeg"), QStringLiteral("leftLowerLeg"), QStringLiteral("leftFoot"), QStringLiteral("leftToes"),
            QStringLiteral("rightUpperLeg"), QStringLiteral("rightLowerLeg"), QStringLiteral("rightFoot"), QStringLiteral("rightToes"),
        };
        QSet<QString> mappedLower;
        for (const QVariant &entry : nodes) {
            const QString cid = entry.toMap().value(QStringLiteral("canonicalId")).toString().toLower();
            if (!cid.isEmpty())
                mappedLower.insert(cid);
        }
        QStringList missing;
        for (const QString &req : kCoreBones) {
            if (!mappedLower.contains(req.toLower()))
                missing.append(req);
        }
        const int nativeConstraints = tree.value(QStringLiteral("appendConstraintsCount")).toInt();
        const int cycleDiag = tree.value(QStringLiteral("cycleDiagnostics")).toInt();
        QString status;
        if (missing.isEmpty()) {
            status = QStringLiteral("Core mapping: %1/%1 ready").arg(kCoreBones.size());
            m_rigStatusLabel->setToolTip(QStringLiteral("All core humanoid bones are mapped."));
        } else {
            status = QStringLiteral("Missing core mapping (%1/%2): %3")
                .arg(kCoreBones.size() - missing.size())
                .arg(kCoreBones.size())
                .arg(missing.join(QStringLiteral(", ")));
            m_rigStatusLabel->setToolTip(status);
        }
        if (nativeConstraints > 0)
            status += QStringLiteral("\nNative constraints: %1").arg(nativeConstraints);
        if (cycleDiag > 0)
            status += QStringLiteral("\nWarning: %1 cyclic constraint(s)").arg(cycleDiag);
        m_rigStatusLabel->setText(status);
        m_rigStatusLabel->show();
    }

    if (m_rigViewCombo && m_rigViewCombo->currentData().toString() == QStringLiteral("semantic")) {
        QMap<QString, QTreeWidgetItem *> categories;
        for (const QVariant &entry : nodes) {
            const QVariantMap node = entry.toMap();
            const QString id = node.value(QStringLiteral("id")).toString();
            QTreeWidgetItem *item = items.value(id, nullptr);
            if (!item)
                continue;
            const QString category = rigSemanticCategory(node);
            if (!categories.contains(category)) {
                auto *group = new QTreeWidgetItem(m_rigTree);
                group->setText(0, category);
                group->setFlags(group->flags() & ~Qt::ItemIsSelectable);
                categories.insert(category, group);
            }
            categories.value(category)->addChild(item);
        }
    } else {
        for (const QVariant &entry : nodes) {
            const QVariantMap node = entry.toMap();
            const QString id = node.value(QStringLiteral("id")).toString();
            QTreeWidgetItem *item = items.value(id, nullptr);
            if (!item)
                continue;
            const QString parentId = node.value(QStringLiteral("parentId")).toString();
            if (items.contains(parentId))
                items.value(parentId)->addChild(item);
            else
                m_rigTree->addTopLevelItem(item);
        }
    }

    QStringList restored;
    for (const QString &id : selection) {
        if (QTreeWidgetItem *item = items.value(id, nullptr)) {
            item->setSelected(true);
            restored.append(id);
        }
    }
    m_rigSelectionIds = restored;
    m_rigTree->expandAll();
    m_rigTree->blockSignals(false);

    const QString query = m_rigSearchEdit ? m_rigSearchEdit->text() : QString();
    if (!query.isEmpty()) {
        std::function<bool(QTreeWidgetItem *)> filter = [&](QTreeWidgetItem *item) {
            bool childMatch = false;
            for (int i = 0; i < item->childCount(); ++i)
                childMatch = filter(item->child(i)) || childMatch;
            const bool selfMatch = item->text(0).contains(query, Qt::CaseInsensitive)
                || item->text(1).contains(query, Qt::CaseInsensitive);
            item->setHidden(!selfMatch && !childMatch);
            return selfMatch || childMatch;
        };
        for (int i = 0; i < m_rigTree->topLevelItemCount(); ++i)
            filter(m_rigTree->topLevelItem(i));
    }
}

void MainWindow::syncRigUi(const QVariantMap &character, const QVariantMap &settings)
{
    if (!m_rigTree)
        return;
    const bool wasUpdatingUi = m_updatingUi;
    m_updatingUi = true;

    if (m_rigRulesPage) {
        const QVariantMap overrides = character.value(QStringLiteral("overrides")).toMap();
        const bool hasLocalOverride = !m_editingDefaults && (
            overrides.contains(QStringLiteral("boneAssignmentPolicy")) ||
            overrides.contains(QStringLiteral("boneAssignmentRules")));
        const bool inheriting = !m_editingDefaults && !hasLocalOverride;
        m_rigRulesPage->setContext(m_editingDefaults, inheriting);

        const QVariantMap source = inheriting ? m_bridge->defaults() : settings;
        const QString policy = source.value(QStringLiteral("boneAssignmentPolicy"), QStringLiteral("auto")).toString();
        const QVariantList rules = source.value(QStringLiteral("boneAssignmentRules")).toList();
        m_rigRulesPage->setState(policy, rules);

        if (!m_editingDefaults) {
            const QVariantMap tree = m_bridge->rigTree();
            QStringList targets;
            for (const QVariant &entry : tree.value(QStringLiteral("mappingTargets")).toList())
                targets.append(entry.toMap().value(QStringLiteral("id")).toString());
            m_rigRulesPage->setRigNodes(tree.value(QStringLiteral("nodes")).toList(), targets);
        } else {
            m_rigRulesPage->setRigNodes({}, {});
        }
    }

    const QVariantMap rig = settings.value(QStringLiteral("rig")).toMap();
    const QVariantMap grouping = boneOrganization(rig);
    const QVariantList groups = grouping.value(QStringLiteral("groups")).toList();
    if (m_rigTree->topLevelItemCount() == 0 && rig.contains(QStringLiteral("selectedNodes")))
        m_rigSelectionIds = rig.value(QStringLiteral("selectedNodes")).toStringList();
    rebuildRigTree(m_bridge->rigTree(), rig.value(QStringLiteral("selectedNode")).toString());
    m_rigSkeletonCheck->setChecked(settings.value(QStringLiteral("debugSkeleton"), false).toBool());
    m_rigNamesCheck->setChecked(rig.value(QStringLiteral("showBoneNames"), false).toBool());

    QVariantList organizationChoices;
    organizationChoices.append(QVariantMap{{QStringLiteral("id"), QStringLiteral("default")},
                                           {QStringLiteral("name"), QStringLiteral("Unassigned")}});
    organizationChoices.append(groups);
    const QString selectedBoneGroup = m_boneGroupCombo->currentData().toString();
    {
        const QSignalBlocker blocker(m_boneGroupCombo);
        m_boneGroupCombo->clear();
        for (const QVariant &value : organizationChoices) {
            const QVariantMap group = value.toMap();
            m_boneGroupCombo->addItem(group.value(QStringLiteral("name")).toString(), group.value(QStringLiteral("id")));
        }
        const int index = m_boneGroupCombo->findData(selectedBoneGroup);
        m_boneGroupCombo->setCurrentIndex(index >= 0 ? index : 0);
    }
    m_boneGroupCombo->setEnabled(!m_editingDefaults);
    const QString groupId = m_boneGroupCombo->currentData().toString();
    int members = 0;
    bool automaticBody = false;
    if (groupId == QStringLiteral("default")) {
        const QVariantList nodes = m_bridge->rigTree().value(QStringLiteral("nodes")).toList();
        QSet<QString> assigned;
        for (const QVariant &value : groups) {
            const QVariantMap group = value.toMap();
            for (const QString &node : effectiveGroupNodes(group, m_bridge->rigTree()))
                assigned.insert(node);
        }
        for (const QVariant &value : nodes)
            if (!assigned.contains(value.toMap().value(QStringLiteral("id")).toString())) ++members;
    } else {
        for (const QVariant &value : groups) {
            const QVariantMap group = value.toMap();
            if (group.value(QStringLiteral("id")).toString() == groupId) {
                members = effectiveGroupNodes(group, m_bridge->rigTree()).size();
                automaticBody = group.value(QStringLiteral("autoHumanoid"), false).toBool();
            }
        }
    }
    const QString groupName = m_boneGroupCombo->currentText();
    m_boneGroupInfo->setText(QStringLiteral("%1 bones in %2.").arg(members).arg(groupName));
    m_boneGroupInfo->setAccessibleName(QStringLiteral("Bone group membership"));
    QString groupHelp = QStringLiteral("Unassigned contains bones without an organization group. Assign selected moves bones to this group and updates their motion owner.");
    if (automaticBody)
        groupHelp += QStringLiteral(" Body follows mapped humanoid bones until its membership is edited.");
    if (auto *helpBtn = findChild<QToolButton *>(QStringLiteral("boneGroupHelpButton")))
        helpBtn->setToolTip(groupHelp);

    const QVariantList presets = m_bridge->springPresets();
    {
        const QSignalBlocker blocker(m_springPresetCombo);
        m_springPresetCombo->clear();
        for (const QVariant &entry : presets) {
            const QVariantMap preset = entry.toMap();
            const int index = m_springPresetCombo->count();
            m_springPresetCombo->addItem(preset.value(QStringLiteral("name")).toString(), preset.value(QStringLiteral("id")));
            m_springPresetCombo->setItemData(index, preset, Qt::UserRole + 1);
        }
    }
    QVariantList springs = rig.value(QStringLiteral("springGroups")).toList();
    for (const auto &entry : m_bridge->rigTree().value(QStringLiteral("automaticSprings")).toList()) {
        const auto id = entry.toMap().value(QStringLiteral("id"));
        if (std::none_of(springs.cbegin(), springs.cend(), [&id](const QVariant &saved) {
            return saved.toMap().value(QStringLiteral("id")) == id;
        }))
            springs.append(entry);
    }
    QVariantList physicsGroups = groups;
    QSet<QString> physicsGroupIds;
    for (const QVariant &value : groups)
        physicsGroupIds.insert(value.toMap().value(QStringLiteral("id")).toString());
    for (const QVariant &value : springs) {
        const QVariantMap spring = value.toMap();
        const QString id = spring.value(QStringLiteral("id")).toString();
        if (id.isEmpty() || id == QStringLiteral("default") || physicsGroupIds.contains(id)) continue;
        physicsGroupIds.insert(id);
        physicsGroups.append(QVariantMap{{QStringLiteral("id"), id},
                                         {QStringLiteral("name"), spring.value(QStringLiteral("name"))}});
    }
    QVariantMap selectedSpring;
    {
        const QSignalBlocker blocker(m_springGroupsList);
        m_springGroupsList->clear();
        int selectedRow = -1;
        for (const QVariant &value : physicsGroups) {
            const QVariantMap group = value.toMap();
            auto *item = new QListWidgetItem(group.value(QStringLiteral("name")).toString(), m_springGroupsList);
            const QString id = group.value(QStringLiteral("id")).toString();
            item->setData(Qt::UserRole, id);
            if (id == m_selectedSpringGroupId) selectedRow = m_springGroupsList->count() - 1;
        }
        if (selectedRow < 0 && m_springGroupsList->count() > 0) selectedRow = 0;
        m_springGroupsList->setCurrentRow(selectedRow);
        m_selectedSpringGroupId = m_springGroupsList->currentItem()
            ? m_springGroupsList->currentItem()->data(Qt::UserRole).toString() : QString();
        for (const QVariant &value : springs) {
            const QVariantMap spring = value.toMap();
            if (spring.value(QStringLiteral("id")).toString() == m_selectedSpringGroupId) {
                selectedSpring = spring;
                break;
            }
        }
    }
    const int presetIndex = m_springPresetCombo->findData(selectedSpring.value(QStringLiteral("presetId")));
    m_springPresetCombo->setCurrentIndex(presetIndex >= 0 ? presetIndex : (m_springPresetCombo->count() ? 0 : -1));
    m_springEnabledCheck->setChecked(selectedSpring.value(QStringLiteral("enabled"), false).toBool());
    m_springInfluenceSpin->setValue(selectedSpring.value(QStringLiteral("influence"), 1.0).toDouble());
    m_springDampingSpin->setValue(selectedSpring.value(QStringLiteral("damping"), 0.45).toDouble());
    m_springGravitySpin->setValue(selectedSpring.value(QStringLiteral("gravityScale"), 1.0).toDouble());
    m_springCollisionScale->setValue(selectedSpring.value(QStringLiteral("collisionScale"), 1.0).toDouble());
    const bool editable = !m_editingDefaults && !m_selectedSpringGroupId.isEmpty()
        && m_springPresetCombo->count() > 0;
    m_springGroupsList->setEnabled(!m_editingDefaults && !physicsGroups.isEmpty());
    m_springEnabledCheck->setEnabled(editable);
    m_springInfluenceSpin->setEnabled(editable);
    m_springDampingSpin->setEnabled(editable);
    m_springGravitySpin->setEnabled(editable);
    m_springCollisionScale->setEnabled(editable);
    m_springPresetCombo->setEnabled(editable);

    const int verticalScroll = m_collisionMatrix->verticalScrollBar()->value();
    const int horizontalScroll = m_collisionMatrix->horizontalScrollBar()->value();
    QVariantMap filter = collisionFilter(rig);
    QVariantList collisionGroups;
    collisionGroups.append(QVariantMap{{QStringLiteral("id"), QStringLiteral("default")},
                                      {QStringLiteral("name"), QStringLiteral("Unassigned")}});
    collisionGroups.append(filter.value(QStringLiteral("groups")).toList());
    if (filter != m_renderedCollisionGrouping || m_collisionMatrix->rowCount() != collisionGroups.size()) {
        m_renderedCollisionGrouping = filter;
        const QSignalBlocker blocker(m_collisionMatrix);
        const int count = collisionGroups.size();
        m_collisionMatrix->clear();
        m_collisionMatrix->setRowCount(count);
        m_collisionMatrix->setColumnCount(count);
        const QVariantList pairs = filter.value(QStringLiteral("collisions")).toList();
        for (int i = 0; i < count; ++i) {
            const QVariantMap group = collisionGroups[i].toMap();
            auto *horizontal = new QTableWidgetItem(group.value(QStringLiteral("name")).toString());
            auto *vertical = new QTableWidgetItem(group.value(QStringLiteral("name")).toString());
            horizontal->setData(Qt::UserRole, group.value(QStringLiteral("id")));
            vertical->setData(Qt::UserRole, group.value(QStringLiteral("id")));
            m_collisionMatrix->setHorizontalHeaderItem(i, horizontal);
            m_collisionMatrix->setVerticalHeaderItem(i, vertical);
            m_collisionMatrix->setColumnWidth(i, 85);
        }
        for (int row = 0; row < count; ++row) {
            const QString first = collisionGroups[row].toMap().value(QStringLiteral("id")).toString();
            for (int column = 0; column < count; ++column) {
                const QString second = collisionGroups[column].toMap().value(QStringLiteral("id")).toString();
                bool checked = false;
                for (const QVariant &value : pairs) {
                    const QVariantMap pair = value.toMap();
                    const QString a = pair.value(QStringLiteral("first")).toString();
                    const QString b = pair.value(QStringLiteral("second")).toString();
                    if ((a == first && b == second) || (a == second && b == first)) { checked = true; break; }
                }
                auto *cell = new QTableWidgetItem();
                cell->setFlags(Qt::ItemIsEnabled | Qt::ItemIsSelectable);
                cell->setCheckState(checked ? Qt::Checked : Qt::Unchecked);
                cell->setTextAlignment(Qt::AlignCenter);
                m_collisionMatrix->setItem(row, column, cell);
            }
        }
    }
    m_collisionMatrix->setEnabled(!m_editingDefaults);
    m_collisionMatrix->verticalScrollBar()->setValue(verticalScroll);
    m_collisionMatrix->horizontalScrollBar()->setValue(horizontalScroll);
    if (m_rigStatusLabel) {
        const bool hasRig = !m_bridge->rigTree().value(QStringLiteral("nodes")).toList().isEmpty();
        const QString status = !m_editingDefaults && !character.isEmpty() && !hasRig
            ? QStringLiteral("No source rig is available for this model.") : QString();
        m_rigStatusLabel->setText(status);
        m_rigStatusLabel->setVisible(!status.isEmpty());
    }
    m_updatingUi = wasUpdatingUi;
}

void MainWindow::syncLightingSettingsFromBridge()
{
    m_updatingUi = true;
    const QVariantMap ls = currentLightingSettings();
    m_sunIntensitySpin->setValue(ls.value(QStringLiteral("sunIntensity"), 10000.0).toInt());
    const QVariantList sc = ls.value(QStringLiteral("sunColor")).toList();
    const QColor sunSwatch = sc.size() >= 3
        ? QColor::fromRgbF(sc[0].toDouble(), sc[1].toDouble(), sc[2].toDouble())
        : QColor(Qt::white);
    m_sunColorBtn->setIcon(colorSwatchIcon(sunSwatch));
    m_sunYawSpin->setValue(ls.value(QStringLiteral("sunYaw"), -0.35).toDouble());
    m_sunPitchSpin->setValue(ls.value(QStringLiteral("sunPitch"), -0.35).toDouble());
    m_ambientStrengthSpin->setValue(ls.value(QStringLiteral("ambientStrength"), 0.25).toDouble());

    const QVariantMap bd = ls.value(QStringLiteral("backdrop")).toMap();
    m_backdropEnabledCheck->setChecked(bd.value(QStringLiteral("enabled"), false).toBool());
    const int bdIdx = m_backdropSourceCombo->findData(bd.value(QStringLiteral("source"), QStringLiteral("wallpaper")));
    if (bdIdx >= 0) m_backdropSourceCombo->setCurrentIndex(bdIdx);
    const int bdPct = qRound(bd.value(QStringLiteral("strength"), 0.45).toDouble() * 100.0);
    m_backdropStrengthSlider->setValue(bdPct);
    m_backdropStrengthLabel->setText(QStringLiteral("%1%").arg(bdPct));

    rebuildPointLightsUi(ls.value(QStringLiteral("pointLights")).toList());
    updateDependentControlStates();
    m_updatingUi = false;
}

void MainWindow::updateDependentControlStates()
{
    const QString perCharTip = m_editingDefaults ? QStringLiteral("Debug overlays are configured per character") : QString();
    if (m_charDebugIkCheck) {
        m_charDebugIkCheck->setEnabled(!m_editingDefaults);
        m_charDebugIkCheck->setToolTip(perCharTip);
    }
    if (m_rigSkeletonCheck) {
        m_rigSkeletonCheck->setEnabled(!m_editingDefaults);
        m_rigSkeletonCheck->setToolTip(perCharTip);
    }
    if (m_rigNamesCheck) {
        m_rigNamesCheck->setEnabled(!m_editingDefaults);
        m_rigNamesCheck->setToolTip(perCharTip);
    }
    if (m_rigTree)
        m_rigTree->setEnabled(!m_editingDefaults);
    if (m_rigSearchEdit)
        m_rigSearchEdit->setEnabled(!m_editingDefaults);
    if (m_rigViewCombo)
        m_rigViewCombo->setEnabled(!m_editingDefaults);
    if (m_springGroupsList)
        m_springGroupsList->setEnabled(!m_editingDefaults);
    if (m_springPresetCombo)
        m_springPresetCombo->setEnabled(!m_editingDefaults && !m_selectedSpringGroupId.isEmpty());
    if (m_springEnabledCheck)
        m_springEnabledCheck->setEnabled(!m_editingDefaults && !m_selectedSpringGroupId.isEmpty());
    if (m_charDebugGazeCheck) {
        m_charDebugGazeCheck->setEnabled(!m_editingDefaults);
        m_charDebugGazeCheck->setToolTip(perCharTip);
    }

    const bool stationary = m_charPresetCombo
        && m_charPresetCombo->currentData().toString() == QStringLiteral("stationary");
    const bool roaming = !stationary && m_charWalkAroundCheck && m_charWalkAroundCheck->isChecked();
    if (m_charWalkAroundCheck)
        m_charWalkAroundCheck->setEnabled(!stationary);
    if (m_charTravelSpeedSpin)
        m_charTravelSpeedSpin->setEnabled(roaming);
    if (m_charHoverCombo)
        m_charHoverCombo->setEnabled(roaming);

    if (m_charLookTransitionSpin && m_charFollowCursorCheck)
        m_charLookTransitionSpin->setEnabled(m_charFollowCursorCheck->isChecked());
    if (m_charWindowOffsetCheck) {
        const bool enabled = m_charWindowOffsetCheck->isChecked();
        if (m_charWindowOffsetYSpin) m_charWindowOffsetYSpin->setEnabled(enabled);
        if (m_charWindowOffsetZSpin) m_charWindowOffsetZSpin->setEnabled(enabled);
    }

    if (m_backdropEnabledCheck) {
        const bool bdOn = m_backdropEnabledCheck->isChecked();
        if (m_backdropSourceCombo) m_backdropSourceCombo->setEnabled(bdOn);
        if (m_backdropStrengthSlider) m_backdropStrengthSlider->setEnabled(bdOn);
    }
}

void MainWindow::syncEmotesFromBridge()
{
    // EmotesPage synchronizes directly from RuntimeBridge::emoteChanged/stateChanged.
}

void MainWindow::syncGraphicsSelectors()
{
    const auto typeLabel = [](const QString &type) {
        if (type == QStringLiteral("discreteGpu")) return QStringLiteral("Discrete");
        if (type == QStringLiteral("integratedGpu")) return QStringLiteral("Integrated");
        if (type == QStringLiteral("virtualGpu")) return QStringLiteral("Virtual");
        if (type == QStringLiteral("cpu")) return QStringLiteral("Software");
        return QString();
    };
    const auto formatBackend = [](const QString &raw) {
        const QString lower = raw.trimmed().toLower();
        if (lower == QStringLiteral("vulkan")) return QStringLiteral("Vulkan");
        if (lower == QStringLiteral("gl") || lower == QStringLiteral("opengl")) return QStringLiteral("OpenGL");
        if (lower == QStringLiteral("dx12")) return QStringLiteral("DirectX 12");
        if (lower == QStringLiteral("metal")) return QStringLiteral("Metal");
        return raw.isEmpty() ? QStringLiteral("Not active") : raw;
    };
    const auto updateGpuFields = [&formatBackend](const QVariantMap &status, const QString &inactiveStatus,
                                                  QLabel *deviceLabel, QLabel *backendLabel,
                                                  QLabel *driverLabel, QLabel *statusLabel) {
        const bool verified = status.value(QStringLiteral("verified")).toBool();
        const QString name = status.value(QStringLiteral("activeName")).toString();
        const QString backend = status.value(QStringLiteral("activeBackend")).toString();
        const QString driver = status.value(QStringLiteral("activeDriver")).toString();
        const QString fallback = status.value(QStringLiteral("fallbackReason")).toString();
        if (deviceLabel)
            deviceLabel->setText(verified && !name.isEmpty() ? name : QStringLiteral("Not active"));
        if (backendLabel)
            backendLabel->setText(verified && !backend.isEmpty() ? formatBackend(backend) : QStringLiteral("Not active"));
        if (driverLabel)
            driverLabel->setText(verified && !driver.isEmpty() ? driver : tr("Unavailable"));
        if (statusLabel) {
            if (verified && !name.isEmpty())
                statusLabel->setText(fallback.isEmpty() ? QStringLiteral("Active")
                                                        : QStringLiteral("Fallback: %1").arg(fallback));
            else
                statusLabel->setText(fallback.isEmpty() ? inactiveStatus : fallback);
        }
    };
    struct SystemDrmGpu {
        QString pciBusId;
        QString name;
        QString deviceType;
        QString kernelDriver;
    };
    const auto detectSystemGpus = []() -> QList<SystemDrmGpu> {
        QList<SystemDrmGpu> found;
#ifdef Q_OS_LINUX
        const QDir drm(QStringLiteral("/sys/class/drm"));
        const QStringList cards = drm.entryList({QStringLiteral("card*")}, QDir::Dirs | QDir::NoDotAndDotDot);
        QSet<QString> seen;
        for (const QString &card : cards) {
            if (card.contains(u'-'))
                continue;
            const QString devPath = drm.filePath(card + QStringLiteral("/device"));
            const QString canonical = QFileInfo(devPath).canonicalFilePath();
            if (canonical.isEmpty())
                continue;
            const QString slot = QFileInfo(canonical).fileName();
            if (slot.isEmpty() || seen.contains(slot))
                continue;
            seen.insert(slot);
            QFile vendorFile(devPath + QStringLiteral("/vendor"));
            QFile deviceFile(devPath + QStringLiteral("/device"));
            QString vendor, device;
            if (vendorFile.open(QIODevice::ReadOnly))
                vendor = QString::fromUtf8(vendorFile.readAll()).trimmed().toLower();
            if (deviceFile.open(QIODevice::ReadOnly))
                device = QString::fromUtf8(deviceFile.readAll()).trimmed().toLower();
            const QString driver = QFileInfo(QFileInfo(devPath + QStringLiteral("/driver")).canonicalFilePath()).fileName();
            QString name = QStringLiteral("GPU [%1:%2]").arg(vendor, device);
            QProcess lspci;
            lspci.start(QStringLiteral("lspci"), {QStringLiteral("-s"), slot});
            if (lspci.waitForFinished(500) && lspci.exitCode() == 0) {
                const QString line = QString::fromUtf8(lspci.readAllStandardOutput()).trimmed();
                const int colon = line.indexOf(QStringLiteral(": "));
                if (colon > 0)
                    name = line.mid(colon + 2).section(QStringLiteral(" (rev"), 0, 0).trimmed();
            }
            const QString devType = (vendor == QStringLiteral("0x8086") || vendor == QStringLiteral("0x1002"))
                && slot.startsWith(QStringLiteral("0000:00:"))
                ? QStringLiteral("integratedGpu") : QStringLiteral("discreteGpu");
            found.append({slot, name, devType, driver});
        }
#endif
        return found;
    };
    const QList<SystemDrmGpu> systemGpus = detectSystemGpus();

    const bool wasUpdating = m_updatingUi;
    m_updatingUi = true;

    if (m_guiGpuCombo && m_appearance) {
        const QSignalBlocker block(m_guiGpuCombo);
        m_guiGpuCombo->clear();
        m_guiGpuCombo->addItem(QStringLiteral("Automatic"), QString());
        auto *guiModel = qobject_cast<QStandardItemModel *>(m_guiGpuCombo->model());
        QSet<QString> seenBuses;
        const QVariantList adapters = m_appearance->guiGpuAdapters();
        for (const QVariant &entry : adapters) {
            const QVariantMap info = entry.toMap();
            const QString id = info.value(QStringLiteral("id")).toString();
            const QString name = info.value(QStringLiteral("name")).toString();
            const QString kind = typeLabel(info.value(QStringLiteral("deviceType")).toString());
            const QString bus = info.value(QStringLiteral("pciBusId")).toString();
            if (!bus.isEmpty())
                seenBuses.insert(bus);
            QString label = kind.isEmpty() ? name : QStringLiteral("%1 (%2)").arg(name, kind);
            if (!bus.isEmpty())
                label += QStringLiteral(" [%1]").arg(bus);
            m_guiGpuCombo->addItem(label, id);
        }
        for (const SystemDrmGpu &gpu : systemGpus) {
            if (seenBuses.contains(gpu.pciBusId))
                continue;
            const QString kind = typeLabel(gpu.deviceType);
            const QString label = QStringLiteral("%1 (%2) [%3] (No Vulkan driver)")
                                      .arg(gpu.name, kind.isEmpty() ? QStringLiteral("GPU") : kind, gpu.pciBusId);
            m_guiGpuCombo->addItem(label, QStringLiteral("drm:%1").arg(gpu.pciBusId));
            if (guiModel) {
                if (auto *item = guiModel->item(m_guiGpuCombo->count() - 1)) {
                    item->setEnabled(false);
                    item->setToolTip(QStringLiteral("Detected via DRM (%1), but no Vulkan ICD/driver is available for wgpu.")
                                         .arg(gpu.kernelDriver.isEmpty() ? QStringLiteral("unknown") : gpu.kernelDriver));
                }
            }
        }
        const QString saved = m_appearance->guiGpuId();
        int idx = m_guiGpuCombo->findData(saved);
        if (idx < 0 && !saved.isEmpty()) {
            m_guiGpuCombo->addItem(QStringLiteral("%1 (Unavailable)").arg(saved), saved);
            idx = m_guiGpuCombo->count() - 1;
        }
        m_guiGpuCombo->setCurrentIndex(qMax(0, idx));
        updateGpuFields(m_appearance->guiGpuStatus(),
                        QStringLiteral("Used for GPU-accelerated UI & material rendering (2D widgets use CPU raster)."),
                        m_guiGpuDeviceLabel, m_guiGpuBackendLabel, m_guiGpuDriverLabel, m_guiGpuStatusLabel);
    }

    if (m_modelGpuCombo) {
        const QSignalBlocker block(m_modelGpuCombo);
        m_modelGpuCombo->clear();
        m_modelGpuCombo->addItem(QStringLiteral("Automatic"), QString());
        QSet<QString> seenBuses;
        const QVariantList adapters = m_bridge->graphicsAdapters();
        auto *model = qobject_cast<QStandardItemModel *>(m_modelGpuCombo->model());
        for (const QVariant &entry : adapters) {
            const QVariantMap info = entry.toMap();
            const QString id = info.value(QStringLiteral("id")).toString();
            const QString name = info.value(QStringLiteral("name")).toString();
            const QString kind = typeLabel(info.value(QStringLiteral("deviceType")).toString());
            const QString bus = info.value(QStringLiteral("pciBusId")).toString();
            if (!bus.isEmpty())
                seenBuses.insert(bus);
            const bool supported = info.value(QStringLiteral("supportsModelRenderer"), true).toBool();
            const QString reason = info.value(QStringLiteral("unusableReason")).toString();
            QString label = kind.isEmpty() ? name : QStringLiteral("%1 (%2)").arg(name, kind);
            if (!bus.isEmpty())
                label += QStringLiteral(" [%1]").arg(bus);
            if (!supported)
                label += QStringLiteral(" (Unsupported)");
            m_modelGpuCombo->addItem(label, id);
            if (model && !supported) {
                if (auto *item = model->item(m_modelGpuCombo->count() - 1)) {
                    item->setEnabled(false);
                    if (!reason.isEmpty())
                        item->setToolTip(reason);
                }
            }
        }
        for (const SystemDrmGpu &gpu : systemGpus) {
            if (seenBuses.contains(gpu.pciBusId))
                continue;
            const QString kind = typeLabel(gpu.deviceType);
            const QString label = QStringLiteral("%1 (%2) [%3] (No Vulkan driver)")
                                      .arg(gpu.name, kind.isEmpty() ? QStringLiteral("GPU") : kind, gpu.pciBusId);
            m_modelGpuCombo->addItem(label, QStringLiteral("drm:%1").arg(gpu.pciBusId));
            if (model) {
                if (auto *item = model->item(m_modelGpuCombo->count() - 1)) {
                    item->setEnabled(false);
                    item->setToolTip(QStringLiteral("Detected via DRM (%1), but no Vulkan ICD/driver is available for wgpu.")
                                         .arg(gpu.kernelDriver.isEmpty() ? QStringLiteral("unknown") : gpu.kernelDriver));
                }
            }
        }
        const QString saved = m_bridge->modelGpu();
        int idx = m_modelGpuCombo->findData(saved);
        if (idx < 0 && !saved.isEmpty()) {
            m_modelGpuCombo->addItem(QStringLiteral("%1 (Unavailable)").arg(saved), saved);
            idx = m_modelGpuCombo->count() - 1;
        }
        m_modelGpuCombo->setCurrentIndex(qMax(0, idx));
        m_modelGpuCombo->setEnabled(m_bridge->runtimeAvailable());
        updateGpuFields(m_bridge->modelGpuStatus(),
                        QStringLiteral("Used for Shared World and Per-Character 3D model renderers."),
                        m_modelGpuDeviceLabel, m_modelGpuBackendLabel, m_modelGpuDriverLabel, m_modelGpuStatusLabel);
    }

    m_updatingUi = wasUpdating;
}

void MainWindow::syncEnvironmentFromBridge()
{
    m_updatingUi = true;
    const QVariantMap env = m_bridge->environment();

    const int modeIdx = m_wanderModeCombo->findData(env.value(QStringLiteral("wanderMode")).toString());
    if (modeIdx >= 0) m_wanderModeCombo->setCurrentIndex(modeIdx);
    const bool hasRegion = m_wanderModeCombo->currentData().toString() == QStringLiteral("inArea");
    m_wanderRegionRow->setVisible(hasRegion);
    m_wanderRegionCaption->setVisible(hasRegion);

    const QVariantMap area = env.value(QStringLiteral("wanderArea")).toMap();
    const bool areaDefined = area.value(QStringLiteral("width")).toInt() > 0
        && area.value(QStringLiteral("height")).toInt() > 0;
    m_wanderRegionLabel->setText(!areaDefined ? QStringLiteral("No area selected") :
        QStringLiteral("%1 x %2 at (%3, %4)")
            .arg(area.value(QStringLiteral("width")).toInt())
            .arg(area.value(QStringLiteral("height")).toInt())
            .arg(area.value(QStringLiteral("x")).toInt())
            .arg(area.value(QStringLiteral("y")).toInt()));

    if (m_alwaysOnTopCheck)
        m_alwaysOnTopCheck->setChecked(env.value(QStringLiteral("alwaysOnTop"), false).toBool());
    if (m_cameraProjectionCombo) {
        const QString proj = env.value(QStringLiteral("cameraProjection"), QStringLiteral("perspective")).toString();
        const int idx = m_cameraProjectionCombo->findData(proj);
        if (idx >= 0) m_cameraProjectionCombo->setCurrentIndex(idx);
    }
    if (m_pickingDebugCheck)
        m_pickingDebugCheck->setChecked(env.value(QStringLiteral("pickingDebug"), false).toBool());

    m_updatingUi = false;
}
