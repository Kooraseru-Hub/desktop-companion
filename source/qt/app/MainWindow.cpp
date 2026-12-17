#include "MainWindow.h"
#include "LucideIcon.h"

#include <QApplication>
#include <QDesktopServices>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QFormLayout>
#include <QFrame>
#include <QGroupBox>
#include <QHBoxLayout>
#include <QInputDialog>
#include <QMouseEvent>
#include <QPainter>
#include <QProcessEnvironment>
#include <QScrollArea>
#include <QStandardPaths>
#include <QStyle>
#include <QStyleOptionSlider>
#include <QUrl>

namespace {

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
            jumpToPosition(event->pos());
            event->accept();
        }
        QSlider::mousePressEvent(event);
    }

    void mouseMoveEvent(QMouseEvent *event) override
    {
        if (event->buttons() & Qt::LeftButton) {
            jumpToPosition(event->pos());
            event->accept();
        }
        QSlider::mouseMoveEvent(event);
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

    connect(m_bridge, &RuntimeBridge::stateChanged, this, &MainWindow::syncFromBridge);
    connect(m_bridge, &RuntimeBridge::emoteChanged, this, &MainWindow::syncEmotesFromBridge);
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
        if (cur == Page_CharacterDetail)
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
    m_stack->addWidget(buildSettingsPage());
    root->addWidget(m_stack, 1);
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
    auto *playbackLayout = new QVBoxLayout(playbackGroup);
    playbackLayout->setSpacing(10);

    m_timelineSlider = new JumpSlider(Qt::Horizontal, playbackGroup);
    m_timelineSlider->setRange(0, 100);
    connect(m_timelineSlider, &QSlider::sliderMoved, this, [this](int val) {
        m_bridge->emoteControl(QStringLiteral("seek"), val);
    });
    playbackLayout->addWidget(m_timelineSlider);

    auto *controlsRow = new QHBoxLayout();
    controlsRow->setSpacing(8);

    m_playButton = new QPushButton(LucideIcon::icon(QStringLiteral("play"), palette(), 16),
                                   QStringLiteral("Play"), playbackGroup);
    m_playButton->setIconSize(QSize(16, 16));
    connect(m_playButton, &QPushButton::clicked, this, [this] {
        const bool playing = m_bridge->emoteSession().value(QStringLiteral("playing")).toBool();
        m_bridge->emoteControl(playing ? QStringLiteral("pause") : QStringLiteral("play"));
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
                                        QStringLiteral("New Dance"), danceGroup);
    newDanceBtn->setIconSize(QSize(16, 16));
    connect(newDanceBtn, &QPushButton::clicked, this, [this] {
        bool ok = false;
        const QString name = QInputDialog::getText(
            this, QStringLiteral("New Dance"), QStringLiteral("Dance name:"),
            QLineEdit::Normal, QString(), &ok);
        if (ok && !name.trimmed().isEmpty())
            m_bridge->createDance(name);
    });
    danceRow->addWidget(m_danceCombo, 1);
    danceRow->addWidget(newDanceBtn);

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

    m_emoteFormatCombo = new QComboBox(danceGroup);

    danceForm->addRow(QStringLiteral("Dance:"), danceRow);
    danceForm->addRow(QStringLiteral("Paired audio:"), audioRow);
    danceForm->addRow(QStringLiteral("Motion format:"), m_emoteFormatCombo);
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

    // Wander Area
    auto *wanderGroup = new QGroupBox(QStringLiteral("Wander Area"), content);
    auto *wanderForm = new QFormLayout(wanderGroup);
    m_wanderModeCombo = new QComboBox(wanderGroup);
    m_wanderModeCombo->addItem(QStringLiteral("Selected area"), QStringLiteral("inArea"));
    m_wanderModeCombo->addItem(QStringLiteral("Full screen"), QStringLiteral("fullScreen"));
    m_wanderModeCombo->addItem(QStringLiteral("Unbounded"), QStringLiteral("offScreen"));
    connect(m_wanderModeCombo, &QComboBox::activated, this, [this](int idx) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("wanderMode"), m_wanderModeCombo->itemData(idx)}});
    });

    auto *regionRow = new QHBoxLayout();
    m_wanderRegionLabel = new ElidedLabel(QString(), Qt::ElideRight, wanderGroup);
    auto *selectAreaBtn = new QPushButton(QStringLiteral("Select Area…"), wanderGroup);
    connect(selectAreaBtn, &QPushButton::clicked, this, [this] {
        m_bridge->updateEnvironment({
            {QStringLiteral("wanderArea"), QVariantMap{
                {QStringLiteral("x"), 160}, {QStringLiteral("y"), 100},
                {QStringLiteral("width"), 1600}, {QStringLiteral("height"), 880},
            }}
        });
    });
    regionRow->addWidget(m_wanderRegionLabel, 1);
    regionRow->addWidget(selectAreaBtn);

    wanderForm->addRow(QStringLiteral("Travel boundary:"), m_wanderModeCombo);
    wanderForm->addRow(QStringLiteral("Active region:"), regionRow);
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

    // Shared Boundaries
    auto *sharedGroup = new QGroupBox(QStringLiteral("Shared Boundaries"), content);
    auto *sharedLayout = new QVBoxLayout(sharedGroup);
    m_sharedBoundsCheck = new QCheckBox(QStringLiteral("Share environment across characters"), sharedGroup);
    m_perCharOverrideCheck = new QCheckBox(QStringLiteral("Allow per-character overrides"), sharedGroup);

    connect(m_sharedBoundsCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("sharedBoundaries"), val}});
    });
    connect(m_perCharOverrideCheck, &QCheckBox::toggled, this, [this](bool val) {
        if (m_updatingUi) return;
        m_bridge->updateEnvironment({{QStringLiteral("allowPerCharacterOverride"), val}});
    });

    sharedLayout->addWidget(m_sharedBoundsCheck);
    sharedLayout->addWidget(m_perCharOverrideCheck);
    layout->addWidget(sharedGroup);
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

    m_newCharProviderCombo = new QComboBox(addGroup);
    connect(m_newCharProviderCombo, &QComboBox::activated, this, [this] {
        m_newCharModelPath.clear();
        m_newCharModelLabel->setText(QStringLiteral("No file selected"));
        m_newCharModelLabel->setToolTip(QString());
    });

    auto *modelRow = new QHBoxLayout();
    m_newCharModelLabel = new ElidedLabel(QStringLiteral("No file selected"), Qt::ElideMiddle, addGroup);
    auto *browseModelBtn = new QPushButton(LucideIcon::icon(QStringLiteral("folder-open"), palette(), 16),
                                           QStringLiteral("Browse…"), addGroup);
    browseModelBtn->setIconSize(QSize(16, 16));
    connect(browseModelBtn, &QPushButton::clicked, this, [this] {
        const QVariantMap provider = m_newCharProviderCombo->currentData().toMap();
        const QString filter = buildExtensionFilter(provider);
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
        const QString providerId = m_newCharProviderCombo->currentData().toMap().value(QStringLiteral("id")).toString();
        m_bridge->addCharacter(m_newCharNameEdit->text(), m_newCharModelPath, providerId);
        m_newCharNameEdit->clear();
        m_newCharModelPath.clear();
        m_newCharModelLabel->setText(QStringLiteral("No file selected"));
        m_newCharModelLabel->setToolTip(QString());
        m_addCharacterBox->setVisible(false);
    });

    addForm->addRow(QStringLiteral("Name:"), m_newCharNameEdit);
    addForm->addRow(QStringLiteral("Format:"), m_newCharProviderCombo);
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

    m_charTabs = new QTabWidget(page);
    root->addWidget(m_charTabs);

    // 1. Behavior tab
    {
        auto *scroll = makeVerticalScroll(m_charTabs);
        auto *w = new QWidget(scroll);
        auto *form = new QFormLayout(w);
        form->setContentsMargins(12, 12, 12, 12);

        m_charSizeSpin = new QSpinBox(w);
        m_charSizeSpin->setRange(25, 200);
        m_charSizeSpin->setSuffix(QStringLiteral("%"));
        connect(m_charSizeSpin, QOverload<int>::of(&QSpinBox::valueChanged), this, [this](int val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("size"), val}});
        });

        m_charPresetCombo = new QComboBox(w);
        m_charPresetCombo->addItem(QStringLiteral("Interactive"), QStringLiteral("interactive"));
        m_charPresetCombo->addItem(QStringLiteral("Ambient"), QStringLiteral("ambient"));
        m_charPresetCombo->addItem(QStringLiteral("Stationary"), QStringLiteral("stationary"));
        connect(m_charPresetCombo, &QComboBox::activated, this, [this](int idx) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("behaviorProfile"), m_charPresetCombo->itemData(idx)}});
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

        form->addRow(QStringLiteral("Size:"), m_charSizeSpin);
        form->addRow(QStringLiteral("Behavior preset:"), m_charPresetCombo);
        form->addRow(QStringLiteral("While hovering:"), m_charHoverCombo);
        form->addRow(QString(), m_charFollowCursorCheck);
        form->addRow(QStringLiteral("Look transition:"), m_charLookTransitionSpin);
        form->addRow(QStringLiteral("Lighting:"), m_charLightingCombo);

        scroll->setWidget(w);
        m_charTabs->addTab(scroll, QStringLiteral("Behavior"));
    }

    // 2. Animations tab
    {
        auto *w = new QWidget(m_charTabs);
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);
        v->setSpacing(8);

        m_charAnimCategoryCombo = new QComboBox(w);
        m_charAnimCategoryCombo->addItem(QStringLiteral("Idle"), QStringLiteral("idlePlaylist"));
        m_charAnimCategoryCombo->addItem(QStringLiteral("Movement"), QStringLiteral("walkPlaylist"));
        m_charAnimCategoryCombo->addItem(QStringLiteral("Reactions"), QStringLiteral("reactionPlaylist"));
        m_charAnimCategoryCombo->addItem(QStringLiteral("Gestures"), QStringLiteral("gesturePlaylist"));
        m_charAnimCategoryCombo->addItem(QStringLiteral("Dance"), QStringLiteral("dancePlaylist"));
        connect(m_charAnimCategoryCombo, &QComboBox::activated, this, &MainWindow::syncCharacterDetailFromBridge);

        m_charAnimList = new QListWidget(w);

        auto *animActionsRow = new QHBoxLayout();
        m_charAnimFormatCombo = new QComboBox(w);
        auto *addAnimBtn = new QPushButton(LucideIcon::icon(QStringLiteral("plus"), palette(), 16),
                                           QStringLiteral("Add Animation…"), w);
        addAnimBtn->setIconSize(QSize(16, 16));
        connect(addAnimBtn, &QPushButton::clicked, this, [this] {
            const QVariantMap provider = m_charAnimFormatCombo->currentData().toMap();
            const QString filter = buildExtensionFilter(provider);
            const QStringList files = QFileDialog::getOpenFileNames(
                this, QStringLiteral("Add Animation Clips"), QString(), filter);
            if (files.isEmpty())
                return;

            const QString catKey = m_charAnimCategoryCombo->currentData().toString();
            const QVariantMap source = m_editingDefaults
                ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
            for (const QString &f : files) {
                if (!clips.contains(f))
                    clips.append(f);
            }
            playlist[QStringLiteral("clips")] = clips;
            applyCharacterOrDefaultPatch({{catKey, playlist}});
        });

        auto *removeAnimBtn = new QPushButton(LucideIcon::icon(QStringLiteral("trash-2"), palette(), 16),
                                              QString(), w);
        removeAnimBtn->setFixedSize(30, 30);
        removeAnimBtn->setIconSize(QSize(16, 16));
        removeAnimBtn->setToolTip(QStringLiteral("Remove selected animation"));
        connect(removeAnimBtn, &QPushButton::clicked, this, [this] {
            const int row = m_charAnimList->currentRow();
            if (row < 0)
                return;
            const QString catKey = m_charAnimCategoryCombo->currentData().toString();
            const QVariantMap source = m_editingDefaults
                ? m_bridge->defaults()
                : currentCharacter().value(QStringLiteral("settings")).toMap();
            QVariantMap playlist = source.value(catKey).toMap();
            QStringList clips = playlist.value(QStringLiteral("clips")).toStringList();
            if (row < clips.size()) {
                clips.removeAt(row);
                playlist[QStringLiteral("clips")] = clips;
                applyCharacterOrDefaultPatch({{catKey, playlist}});
            }
        });

        animActionsRow->addWidget(m_charAnimFormatCombo, 1);
        animActionsRow->addWidget(addAnimBtn);
        animActionsRow->addWidget(removeAnimBtn);

        v->addWidget(m_charAnimCategoryCombo);
        v->addWidget(m_charAnimList, 1);
        v->addLayout(animActionsRow);

        m_charTabs->addTab(w, QStringLiteral("Animations"));
    }

    // 3. Physics & IK tab
    {
        auto *scroll = makeVerticalScroll(m_charTabs);
        auto *w = new QWidget(scroll);
        auto *form = new QFormLayout(w);
        form->setContentsMargins(12, 12, 12, 12);

        m_charGravitySpin = new QDoubleSpinBox(w);
        m_charGravitySpin->setRange(0.0, 4000.0);
        m_charGravitySpin->setSingleStep(50.0);
        m_charGravitySpin->setSuffix(QStringLiteral(" px/s²"));
        connect(m_charGravitySpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("dragGravity"), val}});
        });

        m_charFootIkCheck = new QCheckBox(QStringLiteral("Enable Foot IK"), w);
        connect(m_charFootIkCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("footIk"), val}});
        });

        m_charWalkAroundCheck = new QCheckBox(QStringLiteral("Walk around desktop"), w);
        connect(m_charWalkAroundCheck, &QCheckBox::toggled, this, [this](bool val) {
            m_charTravelSpeedSpin->setEnabled(val);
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

        m_charWanderModeCombo = new QComboBox(w);
        m_charWanderModeCombo->addItem(QStringLiteral("Selected area"), QStringLiteral("inArea"));
        m_charWanderModeCombo->addItem(QStringLiteral("Full screen"), QStringLiteral("fullScreen"));
        m_charWanderModeCombo->addItem(QStringLiteral("Off screen"), QStringLiteral("offScreen"));
        connect(m_charWanderModeCombo, &QComboBox::activated, this, [this](int idx) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("wanderMode"), m_charWanderModeCombo->itemData(idx)}});
        });

        form->addRow(QStringLiteral("Drop gravity:"), m_charGravitySpin);
        form->addRow(QString(), m_charFootIkCheck);
        form->addRow(QString(), m_charWalkAroundCheck);
        form->addRow(QStringLiteral("Travel speed:"), m_charTravelSpeedSpin);
        form->addRow(QStringLiteral("Wander bounds:"), m_charWanderModeCombo);

        scroll->setWidget(w);
        m_charTabs->addTab(scroll, QStringLiteral("Physics & IK"));
    }

    // 4. Debug tab
    {
        auto *w = new QWidget(m_charTabs);
        auto *v = new QVBoxLayout(w);
        v->setContentsMargins(12, 12, 12, 12);

        m_charDebugIkCheck = new QCheckBox(QStringLiteral("Foot IK joints and targets"), w);
        m_charDebugSkeletonCheck = new QCheckBox(QStringLiteral("Humanoid skeleton (purple)"), w);
        m_charDebugGazeCheck = new QCheckBox(QStringLiteral("Gaze target and direction"), w);

        connect(m_charDebugIkCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugIk"), val}});
        });
        connect(m_charDebugSkeletonCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugSkeleton"), val}});
        });
        connect(m_charDebugGazeCheck, &QCheckBox::toggled, this, [this](bool val) {
            if (!m_updatingUi)
                applyCharacterOrDefaultPatch({{QStringLiteral("debugGaze"), val}});
        });

        v->addWidget(m_charDebugIkCheck);
        v->addWidget(m_charDebugSkeletonCheck);
        v->addWidget(m_charDebugGazeCheck);
        v->addStretch(1);
        m_charTabs->addTab(w, QStringLiteral("Debug"));
    }

    // 5. Details tab
    {
        auto *w = new QWidget(m_charTabs);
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
        auto *changeModelBtn = new QPushButton(QStringLiteral("Browse…"), w);
        connect(changeModelBtn, &QPushButton::clicked, this, [this] {
            const QString file = QFileDialog::getOpenFileName(
                this, QStringLiteral("Select VRM Model"), QString(),
                QStringLiteral("VRM models (*.vrm);;All files (*)"));
            if (!file.isEmpty() && !m_selectedCharacterId.isEmpty())
                m_bridge->setCharacterModel(m_selectedCharacterId, file);
        });
        modelRow->addWidget(m_charModelPathLabel, 1);
        modelRow->addWidget(changeModelBtn);

        auto *actionsRow = new QHBoxLayout();
        auto *resetBtn = new QPushButton(LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 16),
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

        form->addRow(QStringLiteral("Name:"), renameRow);
        form->addRow(QStringLiteral("Model:"), modelRow);
        form->addRow(QString(), actionsRow);

        m_charTabs->addTab(w, QStringLiteral("Details"));
    }

    return page;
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

    genForm->addRow(QStringLiteral("Interface language:"), m_languageCombo);
    genForm->addRow(QStringLiteral("Drag hit area:"), m_dragHitCombo);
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
    case Page_Settings:
        refreshActiveApps();
        m_pageTitle->setText(QStringLiteral("Settings"));
        break;
    default: m_pageTitle->setText(QStringLiteral("Desktop Companion")); break;
    }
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
    m_charTabs->setTabVisible(m_charTabs->indexOf(m_detailsTab), true);
    syncCharacterDetailFromBridge();
    navigateTo(Page_CharacterDetail);
}

void MainWindow::openDefaultCharacter()
{
    m_editingDefaults = true;
    m_selectedCharacterId.clear();
    m_charTabs->setTabVisible(m_charTabs->indexOf(m_detailsTab), false);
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

    auto populateProviderCombo = [](QComboBox *combo, const QVariantList &providers) {
        if (!combo) return;
        const QString prevId = combo->currentData().toMap().value(QStringLiteral("id")).toString();
        combo->clear();
        for (const auto &entry : providers) {
            const QVariantMap p = entry.toMap();
            const QString name = p.value(QStringLiteral("name")).toString();
            const QStringList exts = p.value(QStringLiteral("extensions")).toStringList();
            const QString label = exts.isEmpty()
                ? name
                : QStringLiteral("%1 (.%2)").arg(name, exts.join(QStringLiteral(", .")));
            combo->addItem(label, p);
        }
        if (!prevId.isEmpty()) {
            for (int i = 0; i < combo->count(); ++i) {
                if (combo->itemData(i).toMap().value(QStringLiteral("id")).toString() == prevId) {
                    combo->setCurrentIndex(i);
                    break;
                }
            }
        }
    };

    populateProviderCombo(m_newCharProviderCombo, m_bridge->modelProviders());
    populateProviderCombo(m_emoteFormatCombo, m_bridge->motionProviders());
    populateProviderCombo(m_charAnimFormatCombo, m_bridge->motionProviders());

    // Rebuild roster with proper elided filenames (no horizontal overflow!)
    while (QLayoutItem *item = m_rosterLayout->takeAt(0)) {
        delete item->widget();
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

        auto *configureBtn = new QPushButton(LucideIcon::icon(QStringLiteral("settings"), palette(), 14),
                                             QStringLiteral("Configure"), rowWidget);
        configureBtn->setIconSize(QSize(14, 14));
        connect(configureBtn, &QPushButton::clicked, this, [this, id] { openCharacterDetail(id); });

        auto *resetBtn = new QPushButton(LucideIcon::icon(QStringLiteral("rotate-ccw"), palette(), 14),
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
        delete item->widget();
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
        delete item->widget();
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

    const int lightIdx = m_charLightingCombo->findData(s.value(QStringLiteral("lightingTechnology"), QStringLiteral("auto")));
    if (lightIdx >= 0) m_charLightingCombo->setCurrentIndex(lightIdx);

    // Animations playlist
    m_charAnimList->clear();
    const QString catKey = m_charAnimCategoryCombo->currentData().toString();
    const QStringList clips = s.value(catKey).toMap().value(QStringLiteral("clips")).toStringList();
    for (const QString &clip : clips)
        m_charAnimList->addItem(QFileInfo(clip).fileName().isEmpty() ? clip : QFileInfo(clip).fileName());

    // Physics & IK
    m_charGravitySpin->setValue(s.value(QStringLiteral("dragGravity"), 0.0).toDouble());
    m_charFootIkCheck->setChecked(s.value(QStringLiteral("footIk"), false).toBool());
    const bool roaming = s.value(QStringLiteral("behavior"), QStringLiteral("roam")).toString() == QStringLiteral("roam");
    m_charWalkAroundCheck->setChecked(roaming);
    m_charTravelSpeedSpin->setEnabled(roaming);
    m_charTravelSpeedSpin->setValue(s.value(QStringLiteral("roamingSpeed"), 50).toInt());

    const int wIdx = m_charWanderModeCombo->findData(s.value(QStringLiteral("wanderMode"), QStringLiteral("fullScreen")));
    if (wIdx >= 0) m_charWanderModeCombo->setCurrentIndex(wIdx);

    // Debug
    m_charDebugIkCheck->setChecked(s.value(QStringLiteral("debugIk"), false).toBool());
    m_charDebugSkeletonCheck->setChecked(s.value(QStringLiteral("debugSkeleton"), false).toBool());
    m_charDebugGazeCheck->setChecked(s.value(QStringLiteral("debugGaze"), false).toBool());

    // Details
    if (!m_editingDefaults) {
        m_charRenameEdit->setText(c.value(QStringLiteral("name")).toString());
        const QString modelPath = c.value(QStringLiteral("model")).toString();
        m_charModelPathLabel->setText(QFileInfo(modelPath).fileName().isEmpty() ? modelPath : QFileInfo(modelPath).fileName());
        m_charModelPathLabel->setToolTip(modelPath);
    }

    m_updatingUi = false;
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
    }

    const QString audioName = session.value(QStringLiteral("audioName"), QStringLiteral("No paired audio")).toString();
    if (m_danceAudioLabel) {
        m_danceAudioLabel->setText(audioName);
        m_danceAudioLabel->setToolTip(session.value(QStringLiteral("audioPath")).toString());
    }

    m_timelineSlider->setMaximum(qMax(1, static_cast<int>(dur)));
    if (!m_timelineSlider->isSliderDown())
        m_timelineSlider->setValue(static_cast<int>(pos));
    m_timeDisplayLabel->setText(QStringLiteral("%1 / %2").arg(formatTime(pos), formatTime(dur)));

    m_playButton->setText(playing ? QStringLiteral("Pause") : QStringLiteral("Play"));
    m_playButton->setIcon(LucideIcon::icon(playing ? QStringLiteral("pause") : QStringLiteral("play"), palette(), 16));

    m_muteButton->setIcon(LucideIcon::icon(vol <= 0.001 ? QStringLiteral("volume-x") : QStringLiteral("volume-2"), palette(), 16));
    if (!m_volumeSlider->isSliderDown())
        m_volumeSlider->setValue(static_cast<int>(vol * 100.0));

    // Rebuild character pairing rows for the active dance
    while (QLayoutItem *item = m_assignmentsLayout->takeAt(0)) {
        delete item->widget();
        delete item;
    }

    const QVariantMap assignments = session.value(QStringLiteral("assignments")).toMap();
    const QVariantList emotes = m_bridge->availableEmotes();
    const QString danceId = m_bridge->activeDanceId();

    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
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
            const QVariantMap provider = m_emoteFormatCombo->currentData().toMap();
            const QString filter = buildExtensionFilter(provider);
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
    m_updatingUi = false;
}

void MainWindow::syncEnvironmentFromBridge()
{
    m_updatingUi = true;
    const QVariantMap env = m_bridge->environment();

    const int modeIdx = m_wanderModeCombo->findData(env.value(QStringLiteral("wanderMode")).toString());
    if (modeIdx >= 0) m_wanderModeCombo->setCurrentIndex(modeIdx);

    const QVariantMap area = env.value(QStringLiteral("wanderArea")).toMap();
    m_wanderRegionLabel->setText(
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

    m_sharedBoundsCheck->setChecked(env.value(QStringLiteral("sharedBoundaries")).toBool());
    m_perCharOverrideCheck->setChecked(env.value(QStringLiteral("allowPerCharacterOverride")).toBool());

    m_updatingUi = false;
}
