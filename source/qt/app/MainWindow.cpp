#include "MainWindow.h"
#include "LucideIcon.h"

#include <QApplication>
#include <QCloseEvent>
#include <QColorDialog>
#include <QDesktopServices>
#include <QDir>
#include <QDirIterator>
#include <QFileDialog>
#include <QFileInfo>
#include <QFont>
#include <QFormLayout>
#include <QFrame>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QInputDialog>
#include <QRegularExpression>
#include <QMenu>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QProcessEnvironment>
#include <QScrollArea>
#include <QScrollBar>
#include <QSignalBlocker>
#include <QSet>
#include <QStandardPaths>
#include <QStyle>
#include <QStyleOptionSlider>
#include <QTreeWidgetItem>
#include <QUrl>
#include <QUuid>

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

/// Label that automatically elides overflowing text with `...` instead of stretching layouts.
class ElidedLabel : public QLabel {
public:
    explicit ElidedLabel(const QString &text = QString(), Qt::TextElideMode mode = Qt::ElideRight, QWidget *parent = nullptr)
        : QLabel(text, parent)
        , m_mode(mode)
    {
        setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
        setMinimumWidth(40);
    }

    void setElideMode(Qt::TextElideMode mode)
    {
        m_mode = mode;
        update();
    }

protected:
    void paintEvent(QPaintEvent *event) override
    {
        Q_UNUSED(event);
        QPainter p(this);
        const QString elided = fontMetrics().elidedText(text(), m_mode, width());
        p.drawText(rect(), alignment() | Qt::AlignVCenter, elided);
    }

private:
    Qt::TextElideMode m_mode;
};

/// Slider that jumps immediately to the clicked mouse position instead of stepping.
class JumpSlider : public QSlider {
public:
    explicit JumpSlider(Qt::Orientation orientation, QWidget *parent = nullptr)
        : QSlider(orientation, parent)
    {}

protected:
    void mousePressEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton) {
            setSliderDown(true);
            jumpToPosition(event->pos());
            event->accept();
            return;
        }
        QSlider::mousePressEvent(event);
    }

    void mouseMoveEvent(QMouseEvent *event) override
    {
        if (event->buttons() & Qt::LeftButton) {
            jumpToPosition(event->pos());
            event->accept();
            return;
        }
        QSlider::mouseMoveEvent(event);
    }

    void mouseReleaseEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton && isSliderDown()) {
            jumpToPosition(event->pos());
            setSliderDown(false);
            emit sliderReleased();
            event->accept();
            return;
        }
        QSlider::mouseReleaseEvent(event);
    }

private:
    void jumpToPosition(const QPoint &pos)
    {
        QStyleOptionSlider opt;
        initStyleOption(&opt);
        const QRect groove = style()->subControlRect(QStyle::CC_Slider, &opt, QStyle::SC_SliderGroove, this);
        const QRect handle = style()->subControlRect(QStyle::CC_Slider, &opt, QStyle::SC_SliderHandle, this);
        const int span = groove.width() - handle.width();
        if (span <= 0)
            return;
        const int rel = qBound(0, pos.x() - groove.x() - handle.width() / 2, span);
        const int newVal = QStyle::sliderValueFromPosition(minimum(), maximum(), rel, span, opt.upsideDown);
        setValue(newVal);
        emit sliderMoved(newVal);
    }
};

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

MainWindow::MainWindow(RuntimeBridge *bridge, QWidget *parent)
    : QMainWindow(parent)
    , m_bridge(bridge)
{
    setWindowTitle(QStringLiteral("Desktop Companion"));
    resize(520, 580);
    setMinimumSize(420, 460);

    setupUi();
    setupTray();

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
        if (m_characterSyncButton)
            m_characterSyncButton->setEnabled(!m_bridge->busy() && m_bridge->runtimeAvailable()
                && !currentCharacter().value(QStringLiteral("overrides")).toMap().isEmpty());
    });
    connect(m_bridge, &RuntimeBridge::environmentChanged, this, &MainWindow::syncEnvironmentFromBridge);

    syncFromBridge();
    syncEmotesFromBridge();
    syncEnvironmentFromBridge();
    navigateTo(Page_Home);
}

void MainWindow::setupUi()
{
    auto *central = new QWidget(this);
    setCentralWidget(central);

    auto *root = new QVBoxLayout(central);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    // Native header bar
    auto *header = new QWidget(central);
    auto *headerLayout = new QHBoxLayout(header);
    headerLayout->setContentsMargins(10, 8, 12, 8);
    headerLayout->setSpacing(8);

    m_backButton = new QPushButton(LucideIcon::icon(QStringLiteral("arrow-left"), palette(), 18), QString(), header);
    m_backButton->setFlat(true);
    m_backButton->setFixedSize(32, 32);
    m_backButton->setIconSize(QSize(18, 18));
    m_backButton->setToolTip(QStringLiteral("Back"));
    connect(m_backButton, &QPushButton::clicked, this, [this] {
        const int cur = m_stack->currentIndex();
        if (cur == Page_LightingSettings)
            navigateTo(Page_CharacterDetail);
        else if (cur == Page_CharacterDetail)
            navigateTo(Page_Characters);
        else
            navigateTo(Page_Home);
    });

    m_pageTitle = new QLabel(QStringLiteral("Desktop Companion"), header);
    QFont titleFont = m_pageTitle->font();
    titleFont.setPointSize(titleFont.pointSize() + 2);
    titleFont.setBold(true);
    m_pageTitle->setFont(titleFont);

    headerLayout->addWidget(m_backButton);
    headerLayout->addWidget(m_pageTitle, 1);
    root->addWidget(header);

    auto *line = new QFrame(central);
    line->setFrameShape(QFrame::HLine);
    line->setFrameShadow(QFrame::Sunken);
    root->addWidget(line);

    m_stack = new QStackedWidget(central);
    m_stack->addWidget(buildHomePage());
    m_stack->addWidget(buildEmotesPage());
    m_stack->addWidget(buildEnvironmentPage());
    m_stack->addWidget(buildCharactersPage());
    m_stack->addWidget(buildCharacterDetailPage());
    m_stack->addWidget(buildLightingSettingsPage());
    m_stack->addWidget(buildSettingsPage());
    root->addWidget(m_stack, 1);
}

void MainWindow::setupTray()
{
    if (!QSystemTrayIcon::isSystemTrayAvailable())
        return;

    m_trayIcon = new QSystemTrayIcon(QIcon(QStringLiteral(":/icons/icon.png")), this);
    m_trayIcon->setToolTip(QStringLiteral("Desktop Companion"));

    auto *menu = new QMenu(this);
    auto *openAction = menu->addAction(QStringLiteral("Open Desktop Companion"));
    connect(openAction, &QAction::triggered, this, [this] {
        showNormal();
        raise();
        activateWindow();
    });
    menu->addSeparator();
    auto *quitAction = menu->addAction(QStringLiteral("Quit"));
    connect(quitAction, &QAction::triggered, this, [this] {
        m_quitting = true;
        m_bridge->shutdownRuntime();
        qApp->quit();
    });

    m_trayIcon->setContextMenu(menu);
    connect(m_trayIcon, &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason reason) {
        if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick) {
            if (isVisible()) {
                hide();
            } else {
                showNormal();
                raise();
                activateWindow();
            }
        }
    });
    m_trayIcon->show();
}

void MainWindow::closeEvent(QCloseEvent *event)
{
    if (!m_quitting && m_trayIcon && m_trayIcon->isVisible()) {
        hide();
        event->ignore();
        return;
    }
    m_bridge->shutdownRuntime();
    QMainWindow::closeEvent(event);
}

QWidget *MainWindow::buildHomePage()
{
    auto *page = new QWidget(m_stack);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(18, 18, 18, 18);
    layout->setSpacing(14);

    // Top 2-box configuration: Emotes & Environment
    auto *boxRow = new QHBoxLayout();
    boxRow->setSpacing(12);

    auto makeTile = [this, page](const QString &title, const QString &iconName, int targetPage) {
        auto *tile = new QToolButton(page);
        tile->setText(title);
        tile->setIcon(LucideIcon::icon(iconName, palette(), 28));
        tile->setIconSize(QSize(28, 28));
        tile->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
        tile->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Fixed);
        tile->setMinimumHeight(116);
        QFont f = tile->font();
        f.setBold(true);
        tile->setFont(f);
        connect(tile, &QToolButton::clicked, this, [this, targetPage] { navigateTo(targetPage); });
        return tile;
    };

    m_emotesTile = makeTile(QStringLiteral("Emotes"), QStringLiteral("music"), Page_Emotes);
    m_environmentTile = makeTile(QStringLiteral("Environment"), QStringLiteral("monitor"), Page_Environment);
    boxRow->addWidget(m_emotesTile);
    boxRow->addWidget(m_environmentTile);
    layout->addLayout(boxRow);

    // Two primary navigation buttons underneath
    m_charactersButton = new QPushButton(LucideIcon::icon(QStringLiteral("users"), palette(), 18),
                                         QStringLiteral("Characters"), page);
    m_charactersButton->setIconSize(QSize(18, 18));
    m_charactersButton->setMinimumHeight(42);
    m_charactersButton->setStyleSheet(QStringLiteral("text-align: left; padding-left: 14px;"));
    connect(m_charactersButton, &QPushButton::clicked, this, [this] { navigateTo(Page_Characters); });

    m_settingsButton = new QPushButton(LucideIcon::icon(QStringLiteral("settings"), palette(), 18),
                                       QStringLiteral("Settings"), page);
    m_settingsButton->setIconSize(QSize(18, 18));
    m_settingsButton->setMinimumHeight(42);
    m_settingsButton->setStyleSheet(QStringLiteral("text-align: left; padding-left: 14px;"));
    connect(m_settingsButton, &QPushButton::clicked, this, [this] { navigateTo(Page_Settings); });

    layout->addWidget(m_charactersButton);
    layout->addWidget(m_settingsButton);
    layout->addStretch(1);

    return page;
}

QWidget *MainWindow::buildEmotesPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(14);

    // YouTube-style Playback Transport
    auto *playbackGroup = new QGroupBox(QStringLiteral("Playback"), content);
    m_playbackGroup = playbackGroup;
    playbackGroup->setObjectName(QStringLiteral("emotePlayback"));
    playbackGroup->hide();
    auto *playbackLayout = new QVBoxLayout(playbackGroup);
    playbackLayout->setSpacing(10);

    m_timelineSlider = new JumpSlider(Qt::Horizontal, playbackGroup);
    m_timelineSlider->setRange(0, 100);
    connect(m_timelineSlider, &QSlider::sliderMoved, this, [this](int val) {
        const double dur = m_bridge->emoteSession().value(QStringLiteral("durationSeconds")).toDouble();
        m_timeDisplayLabel->setText(QStringLiteral("%1 / %2").arg(formatTime(val), formatTime(dur)));
    });
    connect(m_timelineSlider, &QSlider::sliderReleased, this, [this] {
        m_bridge->emoteControl(QStringLiteral("seek"), m_timelineSlider->value());
    });
    playbackLayout->addWidget(m_timelineSlider);

    auto *controlsRow = new QHBoxLayout();
    controlsRow->setSpacing(8);

    m_playButton = new QPushButton(LucideIcon::icon(QStringLiteral("play"), palette(), 16),
                                   QStringLiteral("Play"), playbackGroup);
    m_playButton->setIconSize(QSize(16, 16));
    connect(m_playButton, &QPushButton::clicked, this, [this] {
        const QVariantMap session = m_bridge->emoteSession();
        const bool playing = session.value(QStringLiteral("playing")).toBool();
        if (playing) {
            m_bridge->emoteControl(QStringLiteral("pause"));
        } else if (session.value(QStringLiteral("hasActiveDance")).toBool()) {
            m_bridge->emoteControl(QStringLiteral("resume"));
        } else {
            m_bridge->emoteControl(QStringLiteral("play"));
        }
    });

    m_stopButton = new QPushButton(LucideIcon::icon(QStringLiteral("square"), palette(), 16),
                                   QStringLiteral("Stop"), playbackGroup);
    m_stopButton->setIconSize(QSize(16, 16));
    connect(m_stopButton, &QPushButton::clicked, this, [this] {
        m_bridge->emoteControl(QStringLiteral("stop"));
    });

    m_muteButton = new QPushButton(LucideIcon::icon(QStringLiteral("volume-2"), palette(), 16),
                                   QString(), playbackGroup);
    m_muteButton->setFlat(true);
    m_muteButton->setFixedSize(28, 28);
    m_muteButton->setIconSize(QSize(16, 16));
    m_muteButton->setToolTip(QStringLiteral("Mute / Unmute"));
    connect(m_muteButton, &QPushButton::clicked, this, [this] {
        const double current = m_bridge->emoteSession().value(QStringLiteral("volume")).toDouble();
        if (current > 0.001) {
            m_unmutedVolume = current;
            m_bridge->emoteControl(QStringLiteral("setVolume"), 0.0);
        } else {
            m_bridge->emoteControl(QStringLiteral("setVolume"), m_unmutedVolume > 0.05 ? m_unmutedVolume : 0.8);
        }
    });

    m_volumeSlider = new JumpSlider(Qt::Horizontal, playbackGroup);
    m_volumeSlider->setRange(0, 100);
    m_volumeSlider->setMaximumWidth(96);
    connect(m_volumeSlider, &QSlider::sliderMoved, this, [this](int val) {
        if (val > 0)
            m_unmutedVolume = val / 100.0;
        m_bridge->emoteControl(QStringLiteral("setVolume"), val / 100.0);
    });

    m_timeDisplayLabel = new QLabel(QStringLiteral("0:00 / 0:00"), playbackGroup);

    controlsRow->addWidget(m_playButton);
    controlsRow->addWidget(m_stopButton);
    controlsRow->addWidget(m_muteButton);
    controlsRow->addWidget(m_volumeSlider);
    controlsRow->addStretch(1);
    controlsRow->addWidget(m_timeDisplayLabel);
    playbackLayout->addLayout(controlsRow);

    layout->addWidget(playbackGroup);

    // Dance Setup (Audio + Multi-Character Pairing tied to each Dance)
    auto *danceGroup = new QGroupBox(QStringLiteral("Dance Setup"), content);
    auto *danceForm = new QFormLayout(danceGroup);

    auto *danceRow = new QHBoxLayout();
    m_danceCombo = new QComboBox(danceGroup);
    connect(m_danceCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        const QString id = m_danceCombo->itemData(idx).toString();
        if (!id.isEmpty())
            m_bridge->selectDance(id);
    });
    auto *newDanceBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                        QStringLiteral("New Dance…"), danceGroup);
    newDanceBtn->setIconSize(QSize(16, 16));
    connect(newDanceBtn, &QPushButton::clicked, this, [this] {
        const QString filter = buildCombinedFilter(
            QStringLiteral("Supported Motions"), m_bridge->motionProviders(), QStringLiteral("*.vrma *.dcmotion *.vmd *.anim"));
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Select Dance Motion File"), QString(), filter);
        if (!file.isEmpty())
            m_bridge->createDance(QFileInfo(file).completeBaseName(), file);
    });
    auto *deleteDanceBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 14),
                                           QString(), danceGroup);
    deleteDanceBtn->setFixedSize(28, 28);
    deleteDanceBtn->setIconSize(QSize(14, 14));
    deleteDanceBtn->setToolTip(QStringLiteral("Remove dance"));
    connect(deleteDanceBtn, &QPushButton::clicked, this, [this] {
        const QString id = m_bridge->activeDanceId();
        if (!id.isEmpty())
            m_bridge->deleteDance(id);
    });

    danceRow->addWidget(m_danceCombo, 1);
    danceRow->addWidget(newDanceBtn);
    danceRow->addWidget(deleteDanceBtn);

    auto *audioRow = new QHBoxLayout();
    m_danceAudioLabel = new ElidedLabel(QStringLiteral("No paired audio"), Qt::ElideMiddle, danceGroup);
    auto *pairAudioBtn = new QPushButton(LucideIcon::icon(QStringLiteral("folder-open"), palette(), 16),
                                         QStringLiteral("Pair Audio…"), danceGroup);
    pairAudioBtn->setIconSize(QSize(16, 16));
    connect(pairAudioBtn, &QPushButton::clicked, this, [this] {
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Pair Audio to Dance"), QString(),
            QStringLiteral("Audio files (*.wav *.mp3 *.ogg *.flac)"));
        if (!file.isEmpty())
            m_bridge->setDanceAudio(m_bridge->activeDanceId(), file);
    });
    auto *clearAudioBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 14),
                                          QString(), danceGroup);
    clearAudioBtn->setFixedSize(28, 28);
    clearAudioBtn->setIconSize(QSize(14, 14));
    clearAudioBtn->setToolTip(QStringLiteral("Clear paired audio"));
    connect(clearAudioBtn, &QPushButton::clicked, this, [this] {
        m_bridge->setDanceAudio(m_bridge->activeDanceId(), QString());
    });
    audioRow->addWidget(m_danceAudioLabel, 1);
    audioRow->addWidget(pairAudioBtn);
    audioRow->addWidget(clearAudioBtn);

    auto *axisRow = new QHBoxLayout();
    axisRow->setSpacing(12);
    m_emoteLockXCheck = new QCheckBox(QStringLiteral("Lock X"), danceGroup);
    m_emoteLockYCheck = new QCheckBox(QStringLiteral("Lock Y"), danceGroup);
    m_emoteLockZCheck = new QCheckBox(QStringLiteral("Lock Z"), danceGroup);
    connect(m_emoteLockXCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("danceLockX"), val}});
    });
    connect(m_emoteLockYCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("danceLockY"), val}});
    });
    connect(m_emoteLockZCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("danceLockZ"), val}});
    });
    axisRow->addWidget(m_emoteLockXCheck);
    axisRow->addWidget(m_emoteLockYCheck);
    axisRow->addWidget(m_emoteLockZCheck);
    axisRow->addStretch(1);

    danceForm->addRow(QStringLiteral("Dance:"), danceRow);
    danceForm->addRow(QStringLiteral("Paired audio:"), audioRow);
    danceForm->addRow(QStringLiteral("Axis constraint:"), axisRow);
    layout->addWidget(danceGroup);

    // Character Assignments (pair multiple characters for the selected dance)
    auto *assignGroup = new QGroupBox(QStringLiteral("Character Pairing"), content);
    m_assignmentsLayout = new QVBoxLayout(assignGroup);
    m_assignmentsLayout->setSpacing(8);
    layout->addWidget(assignGroup);
    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}

QWidget *MainWindow::buildEnvironmentPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(16, 16, 16, 16);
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
    m_wanderRegionLabel = new ElidedLabel(QString(), Qt::ElideRight, wanderGroup);
    auto *selectAreaBtn = new QPushButton(QStringLiteral("Select Area…"), wanderGroup);
    connect(selectAreaBtn, &QPushButton::clicked, this, [this] {
        if (m_bridge->pickWanderArea()) {
            m_pickingWanderArea = true;
            hide();
        }
    });
    regionRow->addWidget(m_wanderRegionLabel, 1);
    regionRow->addWidget(selectAreaBtn);

    wanderForm->addRow(QStringLiteral("Area boundary:"), m_wanderModeCombo);
    wanderForm->addRow(QStringLiteral("Active region:"), regionContainer);
    layout->addWidget(wanderGroup);

    // Collision Surfaces
    auto *collisionGroup = new QGroupBox(QStringLiteral("Collision Surfaces"), content);
    auto *collisionLayout = new QVBoxLayout(collisionGroup);
    m_collisionCheck = new QCheckBox(QStringLiteral("Enable surface collisions"), collisionGroup);
    m_collideWindowsCheck = new QCheckBox(QStringLiteral("Window titlebars and edges"), collisionGroup);
    m_collidePanelsCheck = new QCheckBox(QStringLiteral("Desktop panels and taskbars"), collisionGroup);

    connect(m_collisionCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("collisionSurfaces"), val}});
    });
    connect(m_collideWindowsCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("collideWindows"), val}});
    });
    connect(m_collidePanelsCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("collidePanels"), val}});
    });

    collisionLayout->addWidget(m_collisionCheck);
    collisionLayout->addWidget(m_collideWindowsCheck);
    collisionLayout->addWidget(m_collidePanelsCheck);
    layout->addWidget(collisionGroup);

    auto *windowRenderingGroup = new QGroupBox(QStringLiteral("Window Rendering"), content);
    auto *windowRenderingLayout = new QVBoxLayout(windowRenderingGroup);
    m_alwaysOnTopCheck = new QCheckBox(QStringLiteral("Always on top of windows"), windowRenderingGroup);
    m_alwaysOnTopCheck->setToolTip(QStringLiteral("Render the full character over application windows instead of clipping the parts behind them."));
    connect(m_alwaysOnTopCheck, &QCheckBox::toggled, this, [this](bool enabled) {
        if (!m_updatingUi)
            m_bridge->updateEnvironment({{QStringLiteral("alwaysOnTop"), enabled}});
    });
    windowRenderingLayout->addWidget(m_alwaysOnTopCheck);
    layout->addWidget(windowRenderingGroup);

    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}

QWidget *MainWindow::buildCharactersPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(12);

    auto *topRow = new QHBoxLayout();
    auto *defaultCharBtn = new QPushButton(LucideIcon::icon(QStringLiteral("settings"), palette(), 16),
                                           QStringLiteral("Default Character"), content);
    defaultCharBtn->setIconSize(QSize(16, 16));
    connect(defaultCharBtn, &QPushButton::clicked, this, &MainWindow::openDefaultCharacter);

    auto *addToggleBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                         QStringLiteral("Add Character"), content);
    addToggleBtn->setIconSize(QSize(16, 16));
    topRow->addWidget(defaultCharBtn);
    topRow->addStretch(1);
    topRow->addWidget(addToggleBtn);
    layout->addLayout(topRow);

    // Add Character Box
    auto *addGroup = new QGroupBox(QStringLiteral("Setup New Character"), content);
    m_addCharacterBox = addGroup;
    m_addCharacterBox->setVisible(false);
    auto *addForm = new QFormLayout(addGroup);

    m_newCharNameEdit = new QLineEdit(addGroup);
    m_newCharNameEdit->setPlaceholderText(QStringLiteral("Character name"));

    auto *modelRow = new QHBoxLayout();
    m_newCharModelLabel = new ElidedLabel(QStringLiteral("No file selected"), Qt::ElideMiddle, addGroup);
    auto *browseModelBtn = new QPushButton(LucideIcon::icon(QStringLiteral("folder-open"), palette(), 16),
                                           QStringLiteral("Browse…"), addGroup);
    browseModelBtn->setIconSize(QSize(16, 16));
    connect(browseModelBtn, &QPushButton::clicked, this, [this] {
        const QString filter = buildCombinedFilter(
            QStringLiteral("Supported Models"), m_bridge->modelProviders(), QStringLiteral("*.vrm *.pmx"));
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Select Model File"), QString(), filter);
        if (!file.isEmpty()) {
            m_newCharModelPath = file;
            m_newCharModelLabel->setText(QFileInfo(file).fileName());
            m_newCharModelLabel->setToolTip(file);
            if (m_newCharNameEdit->text().trimmed().isEmpty())
                m_newCharNameEdit->setText(QFileInfo(file).completeBaseName());
        }
    });
    modelRow->addWidget(m_newCharModelLabel, 1);
    modelRow->addWidget(browseModelBtn);

    auto *createBtn = new QPushButton(QStringLiteral("Create Companion"), addGroup);
    connect(createBtn, &QPushButton::clicked, this, [this] {
        if (m_newCharNameEdit->text().trimmed().isEmpty())
            return;
        m_bridge->addCharacter(m_newCharNameEdit->text(), m_newCharModelPath, QString());
        m_newCharNameEdit->clear();
        m_newCharModelPath.clear();
        m_newCharModelLabel->setText(QStringLiteral("No file selected"));
        m_newCharModelLabel->setToolTip(QString());
        m_addCharacterBox->setVisible(false);
    });

    addForm->addRow(QStringLiteral("Name:"), m_newCharNameEdit);
    addForm->addRow(QStringLiteral("Model:"), modelRow);
    addForm->addRow(QString(), createBtn);
    layout->addWidget(addGroup);

    connect(addToggleBtn, &QPushButton::clicked, this, [this] {
        m_addCharacterBox->setVisible(!m_addCharacterBox->isVisible());
    });

    // Roster
    auto *rosterGroup = new QGroupBox(QStringLiteral("Companions"), content);
    m_rosterLayout = new QVBoxLayout(rosterGroup);
    m_rosterLayout->setSpacing(8);
    layout->addWidget(rosterGroup);
    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}

QWidget *MainWindow::buildCharacterDetailPage()
{
    auto *page = new QWidget(m_stack);
    auto *root = new QVBoxLayout(page);
    root->setContentsMargins(12, 12, 12, 12);

    auto *configurationRow = new QHBoxLayout();
    configurationRow->setSpacing(10);
    m_charNavigation = new QTreeWidget(page);
    m_charNavigation->setHeaderHidden(true);
    m_charNavigation->setRootIsDecorated(true);
    m_charNavigation->setSelectionMode(QAbstractItemView::SingleSelection);
    m_charNavigation->setIndentation(16);
    m_charNavigation->setMinimumWidth(142);
    m_charNavigation->setMaximumWidth(190);
    m_charContentStack = new QStackedWidget(page);
    configurationRow->addWidget(m_charNavigation);
    configurationRow->addWidget(m_charContentStack, 1);
    root->addLayout(configurationRow, 1);

    const auto addNavigationPage = [this](QTreeWidgetItem *item, QWidget *content) {
        const int index = m_charContentStack->addWidget(content);
        item->setData(0, Qt::UserRole, index);
    };

    m_resetDefaultsFactoryBtn = new QPushButton(
        LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 16),
        QStringLiteral("Reset to Factory"),
        page);
    m_resetDefaultsFactoryBtn->setIconSize(QSize(16, 16));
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
        auto *form = new QFormLayout();
        form->setContentsMargins(0, 0, 0, 0);

        m_charSizeSpin = new QSpinBox(w);
        m_charSizeSpin->setRange(25, 200);
        m_charSizeSpin->setSuffix(QStringLiteral("%"));
        connect(m_charSizeSpin, QOverload<int>::of(&QSpinBox::valueChanged), this, [this](int val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("size"), val}});
        });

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

        m_lightingSettingsBtn = new QPushButton(LucideIcon::icon(QStringLiteral("settings"), palette(), 14),
                                                QStringLiteral("Settings…"), w);
        m_lightingSettingsBtn->setIconSize(QSize(14, 14));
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

        form->addRow(QStringLiteral("Size:"), m_charSizeSpin);
        form->addRow(QStringLiteral("Behavior preset:"), m_charPresetCombo);
        form->addRow(QStringLiteral("While hovering:"), m_charHoverCombo);
        behaviorLayout->addLayout(form);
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

        auto *windowGroup = new QGroupBox(w);
        auto *windowForm = new QFormLayout(windowGroup);
        auto *followRow = new QWidget(windowGroup);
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
        windowForm->addRow(QStringLiteral("Attachment:"), followRow);

        m_charWindowOffsetCheck = new QCheckBox(QStringLiteral("Apply pose offsets"), windowGroup);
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
        windowForm->addRow(QStringLiteral("Attachment offsets (model units)"), offsetRow);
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
                    && !item->text().contains(needle, Qt::CaseInsensitive)
                    && !item->toolTip().contains(needle, Qt::CaseInsensitive));
            }
        });
        connect(m_charAnimList, &QListWidget::itemChanged, this, [this](QListWidgetItem *item) {
            const QString catKey = QStringList{QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"), QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist")}.value(m_charAnimCategoryCombo->currentIndex());
            const QVariantMap source = m_editingDefaults ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
            QVariantList weights = playlist.value(QStringLiteral("weights")).toList();
            QStringList names = playlist.value(QStringLiteral("names")).toStringList();
            const QString path = item->data(Qt::UserRole).toString();
            const int oldIndex = clips.indexOf(path);
            if (item->checkState() == Qt::Checked && oldIndex < 0) {
                clips.append(path); weights.append(1); names.append(QString());
            } else if (item->checkState() != Qt::Checked && oldIndex >= 0) {
                if ((catKey == QStringLiteral("idlePlaylist") || catKey == QStringLiteral("walkPlaylist")) && clips.size() == 1) {
                    const QSignalBlocker blocker(m_charAnimList);
                    item->setCheckState(Qt::Checked);
                    return;
                }
                clips.removeAt(oldIndex);
                if (oldIndex < weights.size()) weights.removeAt(oldIndex);
                if (oldIndex < names.size()) names.removeAt(oldIndex);
            } else return;
            playlist[QStringLiteral("clips")] = clips;
            playlist[QStringLiteral("weights")] = weights;
            playlist[QStringLiteral("names")] = names;
            applyCharacterOrDefaultPatch({{catKey, playlist}});
        });
        connect(m_charAnimList, &QListWidget::itemDoubleClicked, this, [this](QListWidgetItem *item) {
            const QString catKey = QStringList{QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"), QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist")}.value(m_charAnimCategoryCombo->currentIndex());
            const QVariantMap source = m_editingDefaults ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList names = playlist.value(QStringLiteral("names")).toStringList();
            const int row = playlist.value(QStringLiteral("clips")).toStringList().indexOf(item->data(Qt::UserRole).toString());
            if (row < 0) return;
            while (names.size() < playlist.value(QStringLiteral("clips")).toStringList().size()) names.append(QString());
            const QString name = QInputDialog::getText(this, QStringLiteral("Animation name"),
                QStringLiteral("Display name:"), QLineEdit::Normal, item->text());
            if (name.trimmed().isEmpty()) return;
            names[row] = name.trimmed();
            playlist[QStringLiteral("names")] = names;
            if (auto *rowWidget = m_charAnimList->itemWidget(item))
                if (auto *nameLabel = rowWidget->findChild<QLabel *>()) nameLabel->setText(name.trimmed());
            applyCharacterOrDefaultPatch({{catKey, playlist}});
        });
        auto *animActionsRow = new QHBoxLayout();
        auto *addAnimBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                           QStringLiteral("Add Animation…"), w);
        addAnimBtn->setIconSize(QSize(16, 16));
        connect(addAnimBtn, &QPushButton::clicked, this, [this] {
            const QString filter = buildCombinedFilter(
                QStringLiteral("Supported Motions"), m_bridge->motionProviders(), QStringLiteral("*.vrma *.dcmotion *.vmd *.anim"));
            const QStringList files = QFileDialog::getOpenFileNames(
                this, QStringLiteral("Add Animation Clips"), QString(), filter);
            if (files.isEmpty())
                return;

            const QString catKey = QStringList{QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"), QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist")}.value(m_charAnimCategoryCombo->currentIndex());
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

        m_rigTree = new QTreeWidget(w);
        m_rigTree->setObjectName(QStringLiteral("rigBoneTree"));
        m_rigTree->setColumnCount(2);
        m_rigTree->setHeaderLabels({QStringLiteral("Model bones"), QStringLiteral("Mapping")});
        m_rigTree->setSelectionMode(QAbstractItemView::ExtendedSelection);
        m_rigTree->setMinimumHeight(180);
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
            QAction *chosen = menu.exec(m_rigTree->viewport()->mapToGlobal(position));
            if (chosen == assign) {
                editMapping(item);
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
                    || item->text(1).contains(query, Qt::CaseInsensitive);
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
        m_rigStatusLabel->setWordWrap(true);
        m_rigStatusLabel->hide();
        v->addWidget(m_rigStatusLabel);

        auto *boneGroupsPage = new QWidget(m_charContentStack);
        auto *boneGroupsLayout = new QVBoxLayout(boneGroupsPage);
        boneGroupsLayout->setContentsMargins(12, 12, 12, 12);
        auto *groupsBox = new QGroupBox(boneGroupsPage);
        auto *groupsLayout = new QVBoxLayout(groupsBox);
        auto *groupRow = new QHBoxLayout();
        m_boneGroupCombo = new QComboBox(groupsBox);
        m_boneGroupCombo->setObjectName(QStringLiteral("boneGroupSelector"));
        auto *newGroup = new QPushButton(QStringLiteral("New"), groupsBox);
        newGroup->setObjectName(QStringLiteral("createBoneGroup"));
        auto *renameGroup = new QPushButton(QStringLiteral("Rename"), groupsBox);
        renameGroup->setObjectName(QStringLiteral("renameBoneGroup"));
        auto *deleteGroup = new QPushButton(QStringLiteral("Delete"), groupsBox);
        deleteGroup->setObjectName(QStringLiteral("deleteBoneGroup"));
        groupRow->addWidget(m_boneGroupCombo, 1);
        groupRow->addWidget(newGroup);
        groupRow->addWidget(renameGroup);
        groupRow->addWidget(deleteGroup);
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
        m_boneGroupInfo->setWordWrap(true);
        groupsLayout->addWidget(m_boneGroupInfo);
        boneGroupsLayout->addWidget(groupsBox);
        boneGroupsLayout->addStretch(1);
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
                        if (owners.value(node).toString() == id) owners.remove(node);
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
        };
        connect(addMembers, &QPushButton::clicked, this, [changeMembership] { changeMembership(true); });
        connect(removeMembers, &QPushButton::clicked, this, [changeMembership] { changeMembership(false); });

        scroll->setWidget(w);
        m_rigNavigationItem = new QTreeWidgetItem(m_charNavigation, {QStringLiteral("Rig")});
        m_rigNavigationItem->setFlags(m_rigNavigationItem->flags() & ~Qt::ItemIsSelectable);
        m_rigNavigationItem->setExpanded(true);
        auto *mappingNavigationItem = new QTreeWidgetItem(m_rigNavigationItem, {QStringLiteral("Mapping")});
        auto *groupsNavigationItem = new QTreeWidgetItem(m_rigNavigationItem, {QStringLiteral("Bone Groups")});
        addNavigationPage(mappingNavigationItem, scroll);
        addNavigationPage(groupsNavigationItem, boneGroupsPage);
    }

    // 4. Physics settings and collision relationships for Rig bone groups.
    {
        auto *scroll = makeVerticalScroll(m_charContentStack);
        auto *w = new QWidget(scroll);
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);
        v->setSpacing(8);
        auto *form = new QFormLayout();
        auto *physicsMode = new QComboBox(w);
        physicsMode->addItem(QStringLiteral("Basic"), QStringLiteral("basic"));
        physicsMode->addItem(QStringLiteral("Advanced"), QStringLiteral("advanced"));
        physicsMode->setObjectName(QStringLiteral("physicsConfigurationMode"));
        m_charGravitySpin = new QDoubleSpinBox(w);
        m_charGravitySpin->setRange(0.0, 3.0);
        m_charGravitySpin->setSingleStep(0.1);
        m_charGravitySpin->setSuffix(QStringLiteral(" x"));
        connect(m_charGravitySpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
            if (!m_updatingUi) applyCharacterOrDefaultPatch({{QStringLiteral("dragGravity"), val}});
        });
        form->addRow(QStringLiteral("Drag gravity:"), m_charGravitySpin);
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
        auto *modeForm = new QFormLayout();
        modeForm->addRow(QStringLiteral("Configuration:"), physicsMode);
        modelPhysicsLayout->addLayout(modeForm);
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
        auto *collisionBox = new QGroupBox(collisionsPage);
        auto *collisionLayout = new QVBoxLayout(collisionBox);
        auto *collisionHelp = new QLabel(QStringLiteral("Advanced collision relationships are preserved independently of bone organization. Shapes approximate the body and clothing."), collisionBox);
        collisionHelp->setWordWrap(true);
        collisionLayout->addWidget(collisionHelp);
        m_collisionMatrix = new QTableWidget(collisionBox);
        m_collisionMatrix->setObjectName(QStringLiteral("boneCollisionMatrix"));
        m_collisionMatrix->setMinimumHeight(180);
        m_collisionMatrix->setSelectionMode(QAbstractItemView::NoSelection);
        m_collisionMatrix->setEditTriggers(QAbstractItemView::NoEditTriggers);
        collisionLayout->addWidget(m_collisionMatrix);
        collisionsLayout->addWidget(collisionBox);
        collisionsLayout->addStretch(1);
        collisionBox->setVisible(false);
        connect(physicsMode, QOverload<int>::of(&QComboBox::currentIndexChanged), this, [physicsMode, collisionBox](int) {
            collisionBox->setVisible(physicsMode->currentData().toString() == QStringLiteral("advanced"));
        });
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
        connect(saveNameBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->renameCharacter(m_selectedCharacterId, m_charRenameEdit->text());
        });
        renameRow->addWidget(m_charRenameEdit, 1);
        renameRow->addWidget(saveNameBtn);

        auto *modelRow = new QHBoxLayout();
        m_charModelPathLabel = new ElidedLabel(QString(), Qt::ElideMiddle, w);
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
        auto *resetBtn = new QPushButton(LucideIcon::icon(QStringLiteral("person-ellipse"), palette(), 16),
                                         QStringLiteral("Reset Position"), w);
        resetBtn->setIconSize(QSize(16, 16));
        connect(resetBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty())
                m_bridge->resetCharacterPosition(m_selectedCharacterId);
        });

        auto *removeBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 16),
                                          QStringLiteral("Remove Character"), w);
        removeBtn->setIconSize(QSize(16, 16));
        connect(removeBtn, &QPushButton::clicked, this, [this] {
            if (!m_selectedCharacterId.isEmpty()) {
                m_bridge->removeCharacter(m_selectedCharacterId);
                navigateTo(Page_Characters);
            }
        });
        actionsRow->addWidget(resetBtn);
        actionsRow->addWidget(removeBtn);

        auto *syncBox = new QGroupBox(QStringLiteral("Synchronization"), w);
        auto *syncLayout = new QVBoxLayout(syncBox);
        m_characterSyncStatus = new QLabel(syncBox);
        m_characterSyncStatus->setObjectName(QStringLiteral("characterDetailSyncStatus"));
        m_characterSyncStatus->setWordWrap(true);
        syncLayout->addWidget(m_characterSyncStatus);
        auto *syncBtn = new QPushButton(LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 16),
                                        QStringLiteral("Sync to Defaults"), syncBox);
        m_characterSyncButton = syncBtn;
        syncBtn->setObjectName(QStringLiteral("syncCharacterToDefaults"));
        syncBtn->setIconSize(QSize(16, 16));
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
        if (current == m_rigNavigationItem) {
            m_charNavigation->setCurrentItem(m_rigNavigationItem->child(0));
            return;
        }
        if (current->text(0) == QStringLiteral("Physics") && current->childCount() > 0) {
            m_charNavigation->setCurrentItem(current->child(0));
            return;
        }
        if (!current->data(0, Qt::UserRole).isValid()) return;
        m_charContentStack->setCurrentIndex(current->data(0, Qt::UserRole).toInt());
        if (current->parent() != m_rigNavigationItem)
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
    p.setPen(QColor(80, 80, 80));
    p.drawRect(0, 0, 13, 13);
    return QIcon(pm);
}

QWidget *MainWindow::buildLightingSettingsPage()
{
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(16, 16, 16, 16);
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
    m_sunColorBtn->setIconSize(QSize(14, 14));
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
    auto *addPointBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 14),
                                        QStringLiteral("Add Point"), pointsGroup);
    addPointBtn->setIconSize(QSize(14, 14));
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
    auto *scroll = makeVerticalScroll(m_stack);
    auto *content = new QWidget(scroll);
    auto *layout = new QVBoxLayout(content);
    layout->setContentsMargins(16, 16, 16, 16);
    layout->setSpacing(14);

    // General
    auto *genGroup = new QGroupBox(QStringLiteral("General"), content);
    auto *genForm = new QFormLayout(genGroup);

    m_languageCombo = new QComboBox(genGroup);
    m_languageCombo->addItem(QStringLiteral("System default"), QStringLiteral("system"));
    m_languageCombo->addItem(QStringLiteral("English"), QStringLiteral("en"));
    connect(m_languageCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setLanguage(m_languageCombo->itemData(idx).toString());
    });

    m_dragHitCombo = new QComboBox(genGroup);
    m_dragHitCombo->addItem(QStringLiteral("Character silhouette"), QStringLiteral("silhouette"));
    m_dragHitCombo->addItem(QStringLiteral("Bounding box"), QStringLiteral("bounds"));
    connect(m_dragHitCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setDragHitArea(m_dragHitCombo->itemData(idx).toString());
    });

    m_renderModeCombo = new QComboBox(genGroup);
    m_renderModeCombo->addItem(QStringLiteral("Per-Character (isolated windows)"), QStringLiteral("perCharacter"));
    m_renderModeCombo->addItem(QStringLiteral("Shared World (low memory, no crop)"), QStringLiteral("sharedWorld"));
    m_renderModeCombo->setToolTip(QStringLiteral("Switching render mode reloads all active characters"));
    connect(m_renderModeCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->setRenderMode(m_renderModeCombo->itemData(idx).toString());
    });

    m_renderScaleCombo = new QComboBox(genGroup);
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

    genForm->addRow(QStringLiteral("Interface language:"), m_languageCombo);
    genForm->addRow(QStringLiteral("Drag hit area:"), m_dragHitCombo);
    genForm->addRow(QStringLiteral("Render mode:"), m_renderModeCombo);
    genForm->addRow(QStringLiteral("Render scale:"), m_renderScaleCombo);
    layout->addWidget(genGroup);

    // Pause Rendering for Apps
    auto *pauseGroup = new QGroupBox(QStringLiteral("Pause Rendering for Apps"), content);
    auto *pauseLayout = new QVBoxLayout(pauseGroup);

    auto *activeRow = new QHBoxLayout();
    m_activeAppsCombo = new QComboBox(pauseGroup);
    m_activeAppsCombo->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
    m_activeAppsCombo->setMinimumContentsLength(18);

    auto *refreshAppsBtn = new QPushButton(LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 16),
                                           QString(), pauseGroup);
    refreshAppsBtn->setFixedSize(30, 30);
    refreshAppsBtn->setIconSize(QSize(16, 16));
    refreshAppsBtn->setToolTip(QStringLiteral("Refresh active apps"));
    connect(refreshAppsBtn, &QPushButton::clicked, this, &MainWindow::refreshActiveApps);

    auto *addActiveBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                         QStringLiteral("Add"), pauseGroup);
    addActiveBtn->setIconSize(QSize(16, 16));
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
    auto *addProcBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                       QStringLiteral("Add"), pauseGroup);
    addProcBtn->setIconSize(QSize(16, 16));
    connect(addProcBtn, &QPushButton::clicked, this, [this] {
        m_bridge->addPauseProcess(m_pauseProcEdit->text());
        m_pauseProcEdit->clear();
    });
    addProcRow->addWidget(m_pauseProcEdit, 1);
    addProcRow->addWidget(addProcBtn);
    pauseLayout->addLayout(addProcRow);

    m_pauseListLayout = new QVBoxLayout();
    pauseLayout->addLayout(m_pauseListLayout);
    layout->addWidget(pauseGroup);

    refreshActiveApps();

    // Built-in Plugins & Additional Plugins Folder
    auto *pluginsGroup = new QGroupBox(QStringLiteral("Plugins"), content);
    auto *pluginsOuter = new QVBoxLayout(pluginsGroup);
    m_pluginsListLayout = new QVBoxLayout();
    pluginsOuter->addLayout(m_pluginsListLayout);

    auto *openPluginsBtn = new QPushButton(LucideIcon::icon(QStringLiteral("folder-open"), palette(), 16),
                                           QStringLiteral("Open Plugins Folder…"), pluginsGroup);
    openPluginsBtn->setIconSize(QSize(16, 16));
    connect(openPluginsBtn, &QPushButton::clicked, this, [] {
        const QString dataRoot = QProcessEnvironment::systemEnvironment().value(
            QStringLiteral("DESKTOP_COMPANION_DATA"),
            QDir::cleanPath(QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation)
                            + QStringLiteral("/desktop-companion")));
        const QString pluginsDir = QDir::cleanPath(dataRoot + QStringLiteral("/plugins"));
        QDir().mkpath(pluginsDir);
        QDesktopServices::openUrl(QUrl::fromLocalFile(pluginsDir));
    });
    pluginsOuter->addWidget(openPluginsBtn);
    layout->addWidget(pluginsGroup);

    // Runtime
    auto *runtimeGroup = new QGroupBox(QStringLiteral("Runtime"), content);
    auto *runtimeRow = new QHBoxLayout(runtimeGroup);
    m_runtimeStatusLabel = new ElidedLabel(QString(), Qt::ElideRight, runtimeGroup);
    auto *refreshBtn = new QPushButton(LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 16),
                                       QStringLiteral("Refresh"), runtimeGroup);
    refreshBtn->setIconSize(QSize(16, 16));
    connect(refreshBtn, &QPushButton::clicked, m_bridge, &RuntimeBridge::refresh);
    runtimeRow->addWidget(m_runtimeStatusLabel, 1);
    runtimeRow->addWidget(refreshBtn);
    layout->addWidget(runtimeGroup);
    layout->addStretch(1);

    scroll->setWidget(content);
    return scroll;
}

void MainWindow::navigateTo(int pageIndex)
{
    if (pageIndex != Page_CharacterDetail && m_stack->currentIndex() == Page_CharacterDetail)
        clearRigSelection();
    m_stack->setCurrentIndex(pageIndex);
    m_backButton->setVisible(pageIndex != Page_Home);

    switch (pageIndex) {
    case Page_Emotes: m_pageTitle->setText(QStringLiteral("Emotes")); break;
    case Page_Environment: m_pageTitle->setText(QStringLiteral("Environment")); break;
    case Page_Characters: m_pageTitle->setText(QStringLiteral("Characters")); break;
    case Page_CharacterDetail: {
        if (m_editingDefaults) {
            m_pageTitle->setText(QStringLiteral("Default Character"));
        } else {
            const QString name = currentCharacter().value(QStringLiteral("name")).toString();
            m_pageTitle->setText(name.isEmpty() ? QStringLiteral("Character Settings") : name);
        }
        break;
    }
    case Page_LightingSettings: {
        if (m_editingDefaults) {
            m_pageTitle->setText(QStringLiteral("Default Lighting"));
        } else {
            const QString name = currentCharacter().value(QStringLiteral("name")).toString();
            m_pageTitle->setText(name.isEmpty() ? QStringLiteral("Lighting Settings")
                                                : QStringLiteral("%1: Lighting").arg(name));
        }
        break;
    }
    case Page_Settings:
        refreshActiveApps();
        m_pageTitle->setText(QStringLiteral("Settings"));
        break;
    default: m_pageTitle->setText(QStringLiteral("Desktop Companion")); break;
    }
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
    m_rigNavigationItem->setHidden(true);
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
        colorBtn->setIconSize(QSize(14, 14));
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

        auto *removeBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 14), QString(), card);
        removeBtn->setFixedSize(26, 26);
        removeBtn->setIconSize(QSize(14, 14));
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

QString MainWindow::formatTime(double seconds) const
{
    const int whole = qMax(0, static_cast<int>(seconds));
    return QStringLiteral("%1:%2").arg(whole / 60).arg(whole % 60, 2, 10, QLatin1Char('0'));
}

void MainWindow::syncFromBridge()
{
    m_updatingUi = true;

    m_charactersButton->setText(
        QStringLiteral("Characters (%1 of %2 active)")
            .arg(m_bridge->enabledCount())
            .arg(m_bridge->totalCount()));

    m_runtimeStatusLabel->setText(m_bridge->runtimeStatusText());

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

    // Rebuild roster with proper elided filenames (no horizontal overflow!)
    while (QLayoutItem *item = m_rosterLayout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        const QString id = c.value(QStringLiteral("id")).toString();
        const QString name = c.value(QStringLiteral("name")).toString();
        const QString modelPath = c.value(QStringLiteral("model")).toString();
        const QString modelFile = QFileInfo(modelPath).fileName();

        auto *rowWidget = new QWidget(this);
        auto *row = new QHBoxLayout(rowWidget);
        row->setContentsMargins(0, 2, 0, 2);
        row->setSpacing(8);

        auto *enableCheck = new QCheckBox(rowWidget);
        enableCheck->setChecked(c.value(QStringLiteral("enabled")).toBool());
        connect(enableCheck, &QCheckBox::toggled, this, [this, id](bool checked) {
            m_bridge->setCharacterEnabled(id, checked);
        });

        auto *infoCol = new QVBoxLayout();
        infoCol->setSpacing(1);
        auto *nameLabel = new ElidedLabel(name, Qt::ElideRight, rowWidget);
        QFont nf = nameLabel->font();
        nf.setBold(true);
        nameLabel->setFont(nf);

        auto *modelLabel = new ElidedLabel(modelFile.isEmpty() ? modelPath : modelFile, Qt::ElideMiddle, rowWidget);
        modelLabel->setToolTip(modelPath);
        QFont mf = modelLabel->font();
        mf.setPointSize(qMax(8, mf.pointSize() - 1));
        modelLabel->setFont(mf);

        infoCol->addWidget(nameLabel);
        infoCol->addWidget(modelLabel);
        auto *syncLabel = new QLabel(c.value(QStringLiteral("overrides")).toMap().isEmpty()
            ? QStringLiteral("Synced with defaults") : QStringLiteral("Independent settings"), rowWidget);
        syncLabel->setObjectName(QStringLiteral("characterSyncStatus"));
        QFont syncFont = syncLabel->font();
        syncFont.setPointSize(qMax(8, syncFont.pointSize() - 1));
        syncLabel->setFont(syncFont);
        infoCol->addWidget(syncLabel);

        auto *configureBtn = new QPushButton(LucideIcon::icon(QStringLiteral("settings"), palette(), 14),
                                             QStringLiteral("Configure"), rowWidget);
        configureBtn->setIconSize(QSize(14, 14));
        connect(configureBtn, &QPushButton::clicked, this, [this, id] { openCharacterDetail(id); });

        auto *resetBtn = new QPushButton(LucideIcon::icon(QStringLiteral("person-ellipse"), palette(), 14),
                                         QString(), rowWidget);
        resetBtn->setFixedSize(28, 28);
        resetBtn->setIconSize(QSize(14, 14));
        resetBtn->setToolTip(QStringLiteral("Reset position"));
        connect(resetBtn, &QPushButton::clicked, this, [this, id] { m_bridge->resetCharacterPosition(id); });

        auto *removeBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 14),
                                          QString(), rowWidget);
        removeBtn->setFixedSize(28, 28);
        removeBtn->setIconSize(QSize(14, 14));
        removeBtn->setToolTip(QStringLiteral("Remove character"));
        connect(removeBtn, &QPushButton::clicked, this, [this, id] { m_bridge->removeCharacter(id); });

        row->addWidget(enableCheck);
        row->addLayout(infoCol, 1);
        row->addWidget(configureBtn);
        row->addWidget(resetBtn);
        row->addWidget(removeBtn);
        m_rosterLayout->addWidget(rowWidget);
    }

    // Rebuild pause processes list
    while (QLayoutItem *item = m_pauseListLayout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }
    for (const QString &proc : m_bridge->pauseProcesses()) {
        auto *rowWidget = new QWidget(this);
        auto *row = new QHBoxLayout(rowWidget);
        row->setContentsMargins(0, 2, 0, 2);

        auto *label = new ElidedLabel(proc, Qt::ElideRight, rowWidget);
        auto *removeBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 14),
                                          QString(), rowWidget);
        removeBtn->setFixedSize(28, 28);
        removeBtn->setIconSize(QSize(14, 14));
        removeBtn->setToolTip(QStringLiteral("Remove"));
        connect(removeBtn, &QPushButton::clicked, this, [this, proc] { m_bridge->removePauseProcess(proc); });

        row->addWidget(label, 1);
        row->addWidget(removeBtn);
        m_pauseListLayout->addWidget(rowWidget);
    }

    // Rebuild built-in plugins list
    while (QLayoutItem *item = m_pluginsListLayout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }
    for (const auto &entry : m_bridge->builtInPlugins()) {
        const QVariantMap p = entry.toMap();
        const QStringList models = p.value(QStringLiteral("modelExtensions")).toStringList();
        const QStringList motions = p.value(QStringLiteral("motionExtensions")).toStringList();
        const QStringList sources = p.value(QStringLiteral("sourceExtensions")).toStringList();
        QStringList exts;
        if (!models.isEmpty()) exts << QStringLiteral("Models: .%1").arg(models.join(QStringLiteral(", .")));
        if (!motions.isEmpty()) exts << QStringLiteral("Motions: .%1").arg(motions.join(QStringLiteral(", .")));
        if (!sources.isEmpty()) exts << QStringLiteral("Source: .%1").arg(sources.join(QStringLiteral(", .")));

        const QString pluginName = p.value(QStringLiteral("name")).toString();
        const QString text = exts.isEmpty()
            ? pluginName
            : QStringLiteral("%1 (%2)").arg(pluginName, exts.join(QStringLiteral(" | ")));
        auto *lbl = new ElidedLabel(text, Qt::ElideRight, this);
        lbl->setToolTip(lbl->text());
        m_pluginsListLayout->addWidget(lbl);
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

    m_charSizeSpin->setValue(s.value(QStringLiteral("size"), 100).toInt());

    const int presetIdx = m_charPresetCombo->findData(s.value(QStringLiteral("behaviorProfile"), QStringLiteral("interactive")));
    if (presetIdx >= 0) m_charPresetCombo->setCurrentIndex(presetIdx);

    const int hoverIdx = m_charHoverCombo->findData(s.value(QStringLiteral("hoverBehavior"), QStringLiteral("stop")));
    if (hoverIdx >= 0) m_charHoverCombo->setCurrentIndex(hoverIdx);

    const bool follow = s.value(QStringLiteral("followCursor"), false).toBool();
    m_charFollowCursorCheck->setChecked(follow);
    m_charLookTransitionSpin->setEnabled(follow);
    m_charLookTransitionSpin->setValue(s.value(QStringLiteral("lookTransition"), 0.2).toDouble());

    const QVariantMap taskbarPlacement = c.value(QStringLiteral("taskbarPlacement")).toMap();
    const bool followsWindow = !taskbarPlacement.value(QStringLiteral("window")).toString().isEmpty();
    m_charWindowFollowStatus->setText(followsWindow
        ? QStringLiteral("Following a window")
        : !taskbarPlacement.value(QStringLiteral("panel")).toMap().isEmpty()
            ? QStringLiteral("Following a panel")
            : (taskbarPlacement.isEmpty() ? QStringLiteral("Drag onto a window or panel to follow it")
                                          : QStringLiteral("Attached to the screen bottom")));
    m_charWindowReleaseBtn->setVisible(!m_editingDefaults && !taskbarPlacement.isEmpty());
    m_charWindowOffsetCheck->setChecked(s.value(QStringLiteral("windowOffsetEnabled"), false).toBool());
    m_charWindowOffsetYSpin->setValue(s.value(QStringLiteral("windowOffsetY"), 0.0).toDouble());
    const bool hasDepthPane = m_bridge->renderMode() == QStringLiteral("sharedWorld");
    const auto zKey = hasDepthPane ? QStringLiteral("windowPaneDepth") : QStringLiteral("windowOffsetZ");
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
    m_charAnimList->clear();
    const QString catKey = QStringList{QStringLiteral("idlePlaylist"), QStringLiteral("walkPlaylist"), QStringLiteral("sitPlaylist"), QStringLiteral("layPlaylist")}.value(m_charAnimCategoryCombo->currentIndex());
    const QVariantMap playlist = s.value(catKey).toMap();
    const QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
    const QStringList names = playlist.value(QStringLiteral("names")).toStringList();
    const QVariantList weights = playlist.value(QStringLiteral("weights")).toList();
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
    const QSignalBlocker listBlocker(m_charAnimList);
    for (const QString &path : assets) {
        const int playlistIndex = clips.indexOf(path);
        const QString fallback = path == QStringLiteral("bundled:idle") ? QStringLiteral("Idle")
            : path == QStringLiteral("bundled:walk") ? QStringLiteral("Walk") : QFileInfo(path).completeBaseName();
        const QString displayName = playlistIndex >= 0 && playlistIndex < names.size() && !names.at(playlistIndex).trimmed().isEmpty()
            ? names.at(playlistIndex) : fallback;
        auto *item = new QListWidgetItem(displayName, m_charAnimList);
        item->setFlags(item->flags() | Qt::ItemIsUserCheckable);
        item->setCheckState(playlistIndex >= 0 ? Qt::Checked : Qt::Unchecked);
        item->setToolTip(path);
        item->setData(Qt::UserRole, path);
        auto *rowWidget = new QWidget(m_charAnimList);
        auto *rowLayout = new QHBoxLayout(rowWidget);
        rowLayout->setContentsMargins(4, 1, 4, 1);
        auto *nameLabel = new QLabel(displayName, rowWidget);
        QFont animationFont = nameLabel->font();
        animationFont.setWeight(QFont::Normal);
        nameLabel->setFont(animationFont);
        auto *weight = new QSpinBox(rowWidget);
        auto *weightLabel = new QLabel(QStringLiteral("Weight"), rowWidget);
        QFont weightFont = weightLabel->font();
        weightFont.setWeight(QFont::Normal);
        weightLabel->setFont(weightFont);
        weight->setRange(1, 100);
        weight->setToolTip(QStringLiteral("Relative chance for this animation in the playlist (1–100)."));
        weight->setEnabled(playlistIndex >= 0);
        weight->setVisible(playlistIndex >= 0);
        weight->setFixedWidth(68);
        weight->setValue(playlistIndex >= 0 && playlistIndex < weights.size() ? weights.at(playlistIndex).toInt() : 1);
        rowLayout->addWidget(nameLabel, 1);
        rowLayout->addWidget(weightLabel);
        rowLayout->addWidget(weight);
        weightLabel->setVisible(playlistIndex >= 0);
        m_charAnimList->setItemWidget(item, rowWidget);
        item->setSizeHint(rowWidget->sizeHint());
        connect(weight, &QSpinBox::editingFinished, this, [this, path, weight, catKey] {
            const QVariantMap source = m_editingDefaults ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap updated = source.value(catKey).toMap();
            const QStringList paths = updated.value(QStringLiteral("clips")).toStringList();
            QVariantList values = updated.value(QStringLiteral("weights")).toList();
            while (values.size() < paths.size()) values.append(1);
            const int index = paths.indexOf(path);
            if (index < 0 || index >= values.size()) return;
            values[index] = weight->value();
            updated[QStringLiteral("weights")] = values;
            applyCharacterOrDefaultPatch({{catKey, updated}});
        });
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
        m_charRenameEdit->setText(c.value(QStringLiteral("name")).toString());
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
            const bool synced = c.value(QStringLiteral("overrides")).toMap().isEmpty();
            m_characterSyncButton->setEnabled(!synced && !m_bridge->busy() && m_bridge->runtimeAvailable());
            m_characterSyncStatus->setText(synced
                ? QStringLiteral("Synced with defaults. Shared settings follow future default changes.")
                : QStringLiteral("Independent settings. Shared settings stay unchanged when defaults change."));
        }
    }

    m_updatingUi = false;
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
    m_boneGroupInfo->setText(QStringLiteral("%1 bones assigned. Unassigned contains bones without an organization group. Assign selected moves bones to this group and updates their motion owner.")
        .arg(members));
    if (automaticBody)
        m_boneGroupInfo->setText(m_boneGroupInfo->text() + QStringLiteral(" Body follows mapped humanoid bones until its membership is edited."));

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
    const QVariantList springs = rig.value(QStringLiteral("springGroups")).toList();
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
                cell->setFlags(Qt::ItemIsEnabled | Qt::ItemIsUserCheckable);
                cell->setCheckState(checked ? Qt::Checked : Qt::Unchecked);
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
    m_updatingUi = true;
    const QVariantMap session = m_bridge->emoteSession();
    const bool playing = session.value(QStringLiteral("playing")).toBool();
    const double pos = session.value(QStringLiteral("positionSeconds")).toDouble();
    const double dur = session.value(QStringLiteral("durationSeconds")).toDouble();
    const double vol = session.value(QStringLiteral("volume")).toDouble();

    if (m_danceCombo) {
        m_danceCombo->clear();
        for (const auto &entry : m_bridge->dances()) {
            const QVariantMap d = entry.toMap();
            m_danceCombo->addItem(d.value(QStringLiteral("name")).toString(), d.value(QStringLiteral("id")));
        }
        const int dIdx = m_danceCombo->findData(m_bridge->activeDanceId());
        if (dIdx >= 0)
            m_danceCombo->setCurrentIndex(dIdx);
        else if (m_danceCombo->count() == 0)
            m_danceCombo->addItem(QStringLiteral("No dance selected"), QString());
    }

    const QString audioName = session.value(QStringLiteral("audioName"), QStringLiteral("No paired audio")).toString();
    if (m_danceAudioLabel) {
        m_danceAudioLabel->setText(audioName);
        m_danceAudioLabel->setToolTip(session.value(QStringLiteral("audioPath")).toString());
    }

    m_timelineSlider->setMaximum(qMax(1, static_cast<int>(dur)));
    if (!m_timelineSlider->isSliderDown()) {
        m_timelineSlider->setValue(static_cast<int>(pos));
        m_timeDisplayLabel->setText(QStringLiteral("%1 / %2").arg(formatTime(pos), formatTime(dur)));
    }

    const QVariantMap env = m_bridge->environment();
    if (m_emoteLockXCheck) m_emoteLockXCheck->setChecked(env.value(QStringLiteral("danceLockX")).toBool());
    if (m_emoteLockYCheck) m_emoteLockYCheck->setChecked(env.value(QStringLiteral("danceLockY")).toBool());
    if (m_emoteLockZCheck) m_emoteLockZCheck->setChecked(env.value(QStringLiteral("danceLockZ")).toBool());

    const QVariantMap assignments = session.value(QStringLiteral("assignments")).toMap();
    const QString danceId = m_bridge->activeDanceId();
    bool hasPairedDance = false;
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("enabled")).toBool())
            continue;
        if (!assignments.value(c.value(QStringLiteral("id")).toString()).toString().isEmpty()) {
            hasPairedDance = true;
            break;
        }
    }
    const bool hasActiveDance = session.value(QStringLiteral("hasActiveDance")).toBool();
    const bool canPlay = !danceId.isEmpty() && hasPairedDance;
    const bool canStop = hasActiveDance || playing;

    m_playbackGroup->setVisible(canPlay || canStop);
    m_playButton->setEnabled(canPlay || playing);
    m_stopButton->setEnabled(canStop);
    m_timelineSlider->setEnabled((canPlay || canStop) && dur > 0.0);

    m_playButton->setText(playing ? QStringLiteral("Pause") : QStringLiteral("Play"));
    m_playButton->setIcon(LucideIcon::icon(playing ? QStringLiteral("pause") : QStringLiteral("play"), palette(), 16));

    m_muteButton->setIcon(LucideIcon::icon(vol <= 0.001 ? QStringLiteral("volume-x") : QStringLiteral("volume-2"), palette(), 16));
    if (!m_volumeSlider->isSliderDown())
        m_volumeSlider->setValue(static_cast<int>(vol * 100.0));

    const QVariantList emotes = m_bridge->availableEmotes();

    QStringList keyParts{danceId};
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("enabled")).toBool())
            continue;
        const QString id = c.value(QStringLiteral("id")).toString();
        keyParts << id << c.value(QStringLiteral("name")).toString() << assignments.value(id).toString();
    }
    for (const auto &emoteEntry : emotes) {
        const QVariantMap em = emoteEntry.toMap();
        keyParts << em.value(QStringLiteral("id")).toString() << em.value(QStringLiteral("label")).toString();
    }
    const QString assignmentsKey = keyParts.join(QLatin1Char('|'));
    if (assignmentsKey == m_lastAssignmentsKey) {
        m_updatingUi = false;
        return;
    }
    m_lastAssignmentsKey = assignmentsKey;

    // Rebuild character pairing rows for the active dance
    while (QLayoutItem *item = m_assignmentsLayout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        }
        delete item;
    }

    bool hasActiveCompanion = false;
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("enabled")).toBool())
            continue;
        hasActiveCompanion = true;
        const QString id = c.value(QStringLiteral("id")).toString();
        const QString assignedClip = assignments.value(id).toString();

        auto *rowWidget = new QWidget(this);
        auto *row = new QHBoxLayout(rowWidget);
        row->setContentsMargins(0, 2, 0, 2);
        row->setSpacing(6);

        auto *nameLabel = new ElidedLabel(c.value(QStringLiteral("name")).toString(), Qt::ElideRight, rowWidget);
        auto *combo = new QComboBox(rowWidget);
        combo->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
        combo->setMinimumContentsLength(14);
        combo->addItem(QStringLiteral("None"), QString());
        for (const auto &emoteEntry : emotes) {
            const QVariantMap em = emoteEntry.toMap();
            combo->addItem(em.value(QStringLiteral("label")).toString(), em.value(QStringLiteral("id")).toString());
        }
        const int idx = combo->findData(assignedClip);
        combo->setCurrentIndex(idx >= 0 ? idx : 0);

        connect(combo, &QComboBox::activated, this, [this, danceId, id, combo](int index) {
            m_bridge->assignDanceMotion(danceId, id, combo->itemData(index).toString());
        });

        auto *browseMotionBtn = new QPushButton(LucideIcon::icon(QStringLiteral("folder-open"), palette(), 14),
                                                QString(), rowWidget);
        browseMotionBtn->setFixedSize(28, 28);
        browseMotionBtn->setIconSize(QSize(14, 14));
        browseMotionBtn->setToolTip(QStringLiteral("Assign motion file for %1").arg(c.value(QStringLiteral("name")).toString()));
        connect(browseMotionBtn, &QPushButton::clicked, this, [this, danceId, id, name = c.value(QStringLiteral("name")).toString()] {
            const QString filter = buildCombinedFilter(
                QStringLiteral("Supported Motions"), m_bridge->motionProviders(), QStringLiteral("*.vrma *.dcmotion *.vmd *.anim"));
            const QString file = QFileDialog::getOpenFileName(
                this, QStringLiteral("Assign Motion for %1").arg(name), QString(), filter);
            if (!file.isEmpty())
                m_bridge->assignDanceMotion(danceId, id, file);
        });

        row->addWidget(nameLabel, 1);
        row->addWidget(combo, 1);
        row->addWidget(browseMotionBtn);
        m_assignmentsLayout->addWidget(rowWidget);
    }
    if (!hasActiveCompanion) {
        auto *empty = new QLabel(QStringLiteral("No active characters enabled."), this);
        empty->setEnabled(false);
        m_assignmentsLayout->addWidget(empty);
    }
    m_updatingUi = false;
}

void MainWindow::syncEnvironmentFromBridge()
{
    m_updatingUi = true;
    const QVariantMap env = m_bridge->environment();

    const int modeIdx = m_wanderModeCombo->findData(env.value(QStringLiteral("wanderMode")).toString());
    if (modeIdx >= 0) m_wanderModeCombo->setCurrentIndex(modeIdx);
    if (m_wanderRegionRow)
        m_wanderRegionRow->setVisible(m_wanderModeCombo->currentData().toString() == QStringLiteral("inArea"));

    const QVariantMap area = env.value(QStringLiteral("wanderArea")).toMap();
    m_wanderRegionLabel->setText(area.isEmpty() ? QStringLiteral("No area selected") :
        QStringLiteral("%1 x %2 at (%3, %4)")
            .arg(area.value(QStringLiteral("width")).toInt())
            .arg(area.value(QStringLiteral("height")).toInt())
            .arg(area.value(QStringLiteral("x")).toInt())
            .arg(area.value(QStringLiteral("y")).toInt()));

    const bool collisions = env.value(QStringLiteral("collisionSurfaces")).toBool();
    m_collisionCheck->setChecked(collisions);
    m_collideWindowsCheck->setChecked(env.value(QStringLiteral("collideWindows")).toBool());
    m_collidePanelsCheck->setChecked(env.value(QStringLiteral("collidePanels")).toBool());
    m_collideWindowsCheck->setEnabled(collisions);
    m_collidePanelsCheck->setEnabled(collisions);
    if (m_alwaysOnTopCheck)
        m_alwaysOnTopCheck->setChecked(env.value(QStringLiteral("alwaysOnTop"), false).toBool());

    const bool lockX = env.value(QStringLiteral("danceLockX")).toBool();
    const bool lockY = env.value(QStringLiteral("danceLockY")).toBool();
    const bool lockZ = env.value(QStringLiteral("danceLockZ")).toBool();
    if (m_emoteLockXCheck) m_emoteLockXCheck->setChecked(lockX);
    if (m_emoteLockYCheck) m_emoteLockYCheck->setChecked(lockY);
    if (m_emoteLockZCheck) m_emoteLockZCheck->setChecked(lockZ);

    m_updatingUi = false;
}
