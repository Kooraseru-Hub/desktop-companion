#include "EmotesPage.h"
#include "ui_EmotesPage.h"

#include "DesktopIcon.h"
#include "RuntimeBridge.h"
#include "SplitterPersistence.h"

#include <QAbstractItemView>
#include <QCheckBox>
#include <QComboBox>
#include <QDialog>
#include <QDropEvent>
#include <QFormLayout>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QHeaderView>
#include <QIcon>
#include <QListWidget>
#include <QMenu>
#include <QPainter>
#include <QPalette>
#include <QPen>
#include <QPixmap>
#include <QPointer>
#include <QScreen>
#include <QMessageBox>
#include <QSignalBlocker>
#include <QStandardItemModel>
#include <QStyle>
#include <QUuid>
#include <QWhatsThis>
#include <QtMath>
#include <functional>
#include <numeric>

namespace {

QSize cameraAspect(const QVariantMap &value)
{
    const QSize size(value.value(QStringLiteral("width")).toInt(), value.value(QStringLiteral("height")).toInt());
    return size.width() > 0 && size.height() > 0 && size.width() <= 8192 && size.height() <= 8192
        ? size : QSize{};
}

QSize reducedAspect(QSize size)
{
    if (size.isEmpty())
        return {};
    const int divisor = std::gcd(size.width(), size.height());
    return QSize(size.width() / divisor, size.height() / divisor);
}

QString aspectText(QSize size)
{
    const auto ratio = reducedAspect(size);
    return ratio.isEmpty() ? QString() : QStringLiteral("%1:%2").arg(ratio.width()).arg(ratio.height());
}

QString presetKeyFromIndex(int idx)
{
    // Layout dropdown order: 0=Default, 1=Custom, 2=separator, 3=Line, 4=Wedge, 5=Circle, 6=Grid
    switch (idx) {
    case 1: return QStringLiteral("custom");
    case 3: return QStringLiteral("line");
    case 4: return QStringLiteral("vFormation");
    case 5: return QStringLiteral("circle");
    case 6: return QStringLiteral("grid");
    default: return QStringLiteral("none");
    }
}

int indexFromPresetKey(const QString &key)
{
    if (key == QStringLiteral("custom")) return 1;
    if (key == QStringLiteral("line")) return 3;
    if (key == QStringLiteral("vFormation")) return 4;
    if (key == QStringLiteral("circle")) return 5;
    if (key == QStringLiteral("grid")) return 6;
    return 0;
}

QString durationSourceFromIndex(int idx)
{
    switch (idx) {
    case 1: return QStringLiteral("motion");
    case 2: return QStringLiteral("audio");
    default: return QStringLiteral("longest");
    }
}

int indexFromDurationSource(const QString &key)
{
    if (key == QStringLiteral("motion")) return 1;
    if (key == QStringLiteral("audio")) return 2;
    return 0;
}

QString formatVec3(double x, double y, double z)
{
    return QStringLiteral("%1, %2, %3")
        .arg(QString::number(x, 'f', 2), QString::number(y, 'f', 2), QString::number(z, 'f', 2));
}

bool parseVec3(const QString &text, double &x, double &y, double &z)
{
    const QStringList parts = text.split(QLatin1Char(','));
    if (parts.size() != 3) return false;
    bool okX = false, okY = false, okZ = false;
    const double vx = parts[0].trimmed().toDouble(&okX);
    const double vy = parts[1].trimmed().toDouble(&okY);
    const double vz = parts[2].trimmed().toDouble(&okZ);
    if (!okX || !okY || !okZ) return false;
    x = vx;
    y = vy;
    z = vz;
    return true;
}

QIcon makeGripIcon()
{
    return DesktopIcon::icon(QStringLiteral("transform-move-vertical"));
}

void bindHelp(QToolButton *btn, const QString &text)
{
    btn->setToolTip(text);
    QPixmap icon(48, 48);
    icon.setDevicePixelRatio(3.0);
    icon.fill(Qt::transparent);
    {
        QPainter painter(&icon);
        painter.setRenderHint(QPainter::Antialiasing);
        painter.setPen(QPen(btn->palette().color(QPalette::ButtonText), 1.2));
        painter.drawEllipse(QRectF(2.0, 2.0, 12.0, 12.0));
        QFont font = btn->font();
        font.setPixelSize(10);
        font.setBold(true);
        painter.setFont(font);
        painter.drawText(QRectF(2.0, 1.5, 12.0, 12.0), Qt::AlignCenter, QStringLiteral("?"));
    }
    btn->setIcon(QIcon(icon));
    btn->setIconSize(QSize(16, 16));
    btn->setFocusPolicy(Qt::StrongFocus);
    btn->setAccessibleName(QStringLiteral("Help"));
    btn->setAccessibleDescription(text);
    QObject::connect(btn, &QToolButton::clicked, btn, [btn, text] {
        QWhatsThis::showText(btn->mapToGlobal(btn->rect().bottomLeft()), text, btn);
    });
}

class SlotRowReorderFilter : public QObject {
public:
    SlotRowReorderFilter(QTableWidget *table,
                         std::function<QComboBox *(const QString &)> makeCharCombo,
                         std::function<QComboBox *(const QString &)> makeMotionCombo,
                         std::function<void()> onReordered)
        : QObject(table)
        , m_table(table)
        , m_makeCharCombo(std::move(makeCharCombo))
        , m_makeMotionCombo(std::move(makeMotionCombo))
        , m_onReordered(std::move(onReordered))
    {
        table->viewport()->installEventFilter(this);
    }

protected:
    bool eventFilter(QObject *obj, QEvent *event) override
    {
        if (obj != m_table->viewport() || event->type() != QEvent::Drop)
            return QObject::eventFilter(obj, event);

        auto *de = static_cast<QDropEvent *>(event);
        const int src = m_table->currentRow();
        if (src < 0 || src >= m_table->rowCount())
            return true;

        int dst = m_table->indexAt(de->position().toPoint()).row();
        if (dst < 0)
            dst = m_table->rowCount() - 1;
        if (src == dst) {
            de->setDropAction(Qt::IgnoreAction);
            de->accept();
            return true;
        }

        const QString slotId = m_table->item(src, 0) ? m_table->item(src, 0)->data(Qt::UserRole).toString() : QString();
        QString charId;
        if (auto *c = qobject_cast<QComboBox *>(m_table->cellWidget(src, 1)))
            charId = c->currentData().toString();
        QString motionPath;
        if (auto *m = qobject_cast<QComboBox *>(m_table->cellWidget(src, 2)))
            motionPath = m->currentData().toString();
        const QString offsetText = m_table->item(src, 3) ? m_table->item(src, 3)->text() : QStringLiteral("0");
        const QString posText = m_table->item(src, 4) ? m_table->item(src, 4)->text() : QStringLiteral("0.00, 0.00, 0.00");
        const QString yawText = m_table->item(src, 5) ? m_table->item(src, 5)->text() : QStringLiteral("0.0");

        const QSignalBlocker blocker(m_table);
        m_table->removeRow(src);
        m_table->insertRow(dst);

        auto *slotItem = new QTableWidgetItem(makeGripIcon(), QStringLiteral("Pos %1").arg(dst));
        slotItem->setData(Qt::UserRole, slotId);
        slotItem->setFlags(slotItem->flags() & ~Qt::ItemIsEditable);
        slotItem->setToolTip(QStringLiteral("Drag row to reorder"));
        m_table->setItem(dst, 0, slotItem);

        m_table->setCellWidget(dst, 1, m_makeCharCombo(charId));
        m_table->setCellWidget(dst, 2, m_makeMotionCombo(motionPath));
        m_table->setItem(dst, 3, new QTableWidgetItem(offsetText));
        m_table->setItem(dst, 4, new QTableWidgetItem(posText));
        m_table->setItem(dst, 5, new QTableWidgetItem(yawText));

        m_table->selectRow(dst);
        if (m_onReordered)
            m_onReordered();
        // Prevent Qt's default drop handler from deleting additional rows.
        de->setDropAction(Qt::IgnoreAction);
        de->accept();
        return true;
    }

private:
    QTableWidget *m_table = nullptr;
    std::function<QComboBox *(const QString &)> m_makeCharCombo;
    std::function<QComboBox *(const QString &)> m_makeMotionCombo;
    std::function<void()> m_onReordered;
};

} // namespace

EmotesPage::EmotesPage(RuntimeBridge *bridge, QWidget *parent)
    : QWidget(parent)
    , m_bridge(bridge)
    , m_ui(new Ui::Emotes())
{
    m_ui->setupUi(this);
    m_ui->libraryLabel->setText(QStringLiteral("Library"));
    m_ui->importButton->setIcon(DesktopIcon::icon(QStringLiteral("document-open")));
    DesktopIcon::setButtonSize(m_ui->importButton, QSize(16, 16));
    m_ui->seekSlider->setTracking(false);
    m_ui->seekSlider->setSingleStep(1000);
    m_ui->seekSlider->setPageStep(5000);
    m_ui->mainSplitter->setStretchFactor(0, 0);
    m_ui->mainSplitter->setStretchFactor(1, 1);
    m_ui->mainSplitter->setSizes({210, 680});
    SplitterPersistence::bind(m_ui->mainSplitter, QStringLiteral("emotesMainSplitter"));
    m_ui->formationCombo->insertSeparator(2);
    m_ui->missingAssetsBanner->setVisible(false);

    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(0, QHeaderView::ResizeToContents);
    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(1, QHeaderView::ResizeToContents);
    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(2, QHeaderView::Stretch);
    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(3, QHeaderView::ResizeToContents);
    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(4, QHeaderView::ResizeToContents);
    m_ui->performersTable->horizontalHeader()->setSectionResizeMode(5, QHeaderView::ResizeToContents);

    m_ui->playButton->setIcon(DesktopIcon::icon(QStringLiteral("media-playback-start")));
    m_ui->stopButton->setIcon(DesktopIcon::icon(QStringLiteral("media-playback-stop")));
    m_ui->muteButton->setIcon(DesktopIcon::icon(QStringLiteral("audio-volume-high")));

    // Contextual help popups
    bindHelp(m_ui->helpLoop, QStringLiteral("Repeats the entire performance over its computed duration. Individual track repeat flags are independent."));
    bindHelp(m_ui->helpMode, QStringLiteral("Shared motion applies one animation to every performer. Individual motions lets each Fixed Slot use its own motion file (e.g. Pos0..Pos4)."));
    bindHelp(m_ui->helpRootMotion, QStringLiteral("Desktop playback can correct root discontinuities. In Place retains vertical movement. Advanced axis locks apply after the correction and placement. Authored camera playback uses the original motion."));
    bindHelp(m_ui->helpEndBehavior, QStringLiteral("Return to idle resumes normal behavior when the performance ends. Hold final pose freezes the last frame."));
    bindHelp(m_ui->helpAudioOffset, QStringLiteral("Signed offset in milliseconds. Positive delays audio relative to motion; negative starts audio ahead."));
    bindHelp(m_ui->helpEmoteVolume, QStringLiteral("Per-emote volume multiplier. Effective output volume is Global Volume × Emote Volume."));
    bindHelp(m_ui->helpDurationSource, QStringLiteral("Chooses whether the performance length follows the longest track, the motion track, or the audio track."));
    bindHelp(m_ui->helpPerformers, QStringLiteral("Automatic uses checked characters with a shared layout. Fixed slots maps characters to specific roles with individual motions and offsets. Preview is scoped to this tab, disables dragging, and never starts Play/Stop."));
    bindHelp(m_ui->helpCamera, QStringLiteral("The camera uses values from the motion file when available. Edit any property to override it. Reset overrides restores the motion values or defaults."));

    auto *importMenu = new QMenu(m_ui->importButton);
    connect(importMenu->addAction(QStringLiteral("Import Emote Manifest…")), &QAction::triggered, this, &EmotesPage::onImportManifest);
    connect(importMenu->addAction(QStringLiteral("Import Emote Folder…")), &QAction::triggered, this, &EmotesPage::onImportFolder);
    importMenu->addSeparator();
    connect(importMenu->addAction(QStringLiteral("Import Motion File…")), &QAction::triggered, this, &EmotesPage::onImportMotionFile);
    m_ui->importButton->setMenu(importMenu);
    m_ui->importButton->setPopupMode(QToolButton::InstantPopup);

    auto *moreMenu = new QMenu(m_ui->moreButton);
    connect(moreMenu->addAction(QStringLiteral("Duplicate")), &QAction::triggered, this, &EmotesPage::onDuplicateEmote);
    connect(moreMenu->addAction(QStringLiteral("Export…")), &QAction::triggered, this, &EmotesPage::onExportEmote);
    connect(moreMenu->addAction(QStringLiteral("Relink Assets…")), &QAction::triggered, this, &EmotesPage::onRelinkAssets);
    moreMenu->addSeparator();
    connect(moreMenu->addAction(QStringLiteral("Delete")), &QAction::triggered, this, &EmotesPage::onDeleteEmote);
    m_ui->moreButton->setMenu(moreMenu);
    m_ui->moreButton->setPopupMode(QToolButton::InstantPopup);

    new SlotRowReorderFilter(
        m_ui->performersTable,
        [this](const QString &charId) { return makeCharacterCombo(charId); },
        [this](const QString &motionPath) { return makeMotionCombo(motionPath); },
        [this] {
            const QIcon grip = makeGripIcon();
            const QSignalBlocker blocker(m_ui->performersTable);
            for (int r = 0; r < m_ui->performersTable->rowCount(); ++r) {
                if (auto *item = m_ui->performersTable->item(r, 0)) {
                    item->setIcon(grip);
                    item->setText(QStringLiteral("Pos %1").arg(r));
                    item->setFlags(item->flags() & ~Qt::ItemIsEditable);
                }
            }
            saveEditorToEmote();
            pushPreviewIfActive();
        });

    wireSignals();
    connect(m_bridge, &RuntimeBridge::emoteChanged, this, &EmotesPage::syncFromBridge);
    connect(m_bridge, &RuntimeBridge::stateChanged, this, &EmotesPage::syncFromBridge);
    syncFromBridge();
}

EmotesPage::~EmotesPage()
{
    delete m_ui;
}

void EmotesPage::updateModeVisibility()
{
    const bool sharedMotion = m_ui->modeCombo->currentIndex() == 0;
    const bool fixed = m_ui->performerModeCombo->currentIndex() == 1;
    const int layoutIdx = m_ui->formationCombo->currentIndex();
    const bool hasLayout = layoutIdx != 0; // != Default
    const bool isCustom = layoutIdx == 1;  // Custom
    const bool inPlace = m_ui->axisCombo->currentIndex() == 2;

    m_ui->assetLabel->setVisible(sharedMotion);
    m_ui->assetEdit->setVisible(sharedMotion);
    m_ui->browseMotion->setVisible(sharedMotion);
    m_ui->lockXCheck->setEnabled(!inPlace);
    m_ui->lockZCheck->setEnabled(!inPlace);
    m_ui->reviewRootCuts->setEnabled(m_bridge->runtimeAvailable());
    m_ui->spacingLabel->setVisible(hasLayout);
    m_ui->spacingSpin->setVisible(hasLayout);
    m_ui->placementLabel->setVisible(hasLayout);
    m_ui->placementCombo->setVisible(hasLayout);
    if (isCustom && m_ui->placementCombo->currentIndex() != 1) {
        const QSignalBlocker blocker(m_ui->placementCombo);
        m_ui->placementCombo->setCurrentIndex(1);
    }
    m_ui->placementCombo->setEnabled(!isCustom);
    m_ui->automaticPerformersPane->setVisible(!fixed);
    m_ui->fixedSlotsPane->setVisible(fixed);
    const QVariantMap st = m_bridge->emoteAssetStatuses().value(m_selectedEmoteId).toMap();
    const bool missing = st.value(QStringLiteral("missingMotion")).toBool()
        || st.value(QStringLiteral("missingAudio")).toBool()
        || !st.value(QStringLiteral("missingSlotMotions")).toList().isEmpty();
    m_ui->missingAssetsBanner->setVisible(missing);
    refreshCameraControls();

}

void EmotesPage::showEvent(QShowEvent *event)
{
    QWidget::showEvent(event);
    if (auto *display = screen())
        connect(display, &QScreen::geometryChanged, this, &EmotesPage::refreshCameraControls, Qt::UniqueConnection);
    refreshCameraControls();
    refreshCameraSample();
}

double EmotesPage::cameraPlayhead() const
{
    if (m_ui->seekSlider->isSliderDown())
        return m_ui->seekSlider->sliderPosition() / 1000.0;
    return m_bridge->sessionPosition(currentSession());
}

void EmotesPage::refreshCameraSample()
{
    if (m_cameraSamplePending || !isVisible() || !m_bridge->runtimeAvailable()
        || m_ui->editorTabs->currentWidget() != m_ui->cameraTab)
        return;
    const QString path = m_ui->cameraMotionEdit->text();
    const double time = cameraPlayhead();
    if (path.isEmpty() || (m_cameraSamplePath == path && m_cameraSampleTime == time))
        return;
    m_cameraSamplePending = true;
    m_bridge->sampleEmoteCamera(path, time, [page = QPointer<EmotesPage>(this), path, time](const QVariantMap &sample) {
        if (!page)
            return;
        page->m_cameraSamplePending = false;
        if (page->m_ui->cameraMotionEdit->text() != path) {
            page->refreshCameraSample();
            return;
        }
        page->m_cameraSample = sample;
        page->m_cameraSamplePath = path;
        page->m_cameraSampleTime = time;
        page->refreshCameraControls();
    });
}

void EmotesPage::refreshCameraControls()
{
    const auto settings = m_cameraSettings;
    const auto sample = m_cameraSamplePath == m_ui->cameraMotionEdit->text() ? m_cameraSample : QVariantMap{};
    const bool showRig = sample.isEmpty() || sample.value(QStringLiteral("boneRig")).toBool()
        || !m_ui->cameraRigEdit->text().isEmpty();
    m_ui->cameraForm->setRowVisible(m_ui->cameraRigLabel, showRig);

    const auto hasValue = [](const QVariantMap &map, const QString &key) {
        const QVariant val = map.value(key);
        return val.isValid() && !val.isNull();
    };
    const auto number = [&](const QString &key, double fallback) {
        return hasValue(settings, key) ? settings.value(key).toDouble() : fallback;
    };
    const auto showValue = [](QDoubleSpinBox *spin, double value) {
        const auto *field = spin->findChild<QLineEdit *>();
        if (spin->hasFocus() && field && field->isModified())
            return;
        const QSignalBlocker block(spin);
        spin->setValue(value);
    };
    m_ui->snapCameraFov->setEnabled(hasValue(sample, QStringLiteral("nearestFovDeg")));

    const QString projection = hasValue(settings, QStringLiteral("projection"))
        ? settings.value(QStringLiteral("projection")).toString()
        : sample.value(QStringLiteral("projection"), QStringLiteral("perspective")).toString();
    const QSize display = screen() ? screen()->size() : QSize{};
    const bool sharedWorld = m_bridge->renderMode() == QStringLiteral("sharedWorld");
    const bool useEmoteCamera = sharedWorld && m_ui->cameraEnabledCheck->isChecked();
    const bool hasEmoteCamera = useEmoteCamera && !sample.isEmpty();
    const bool perspective = hasEmoteCamera
        ? projection != QStringLiteral("orthographic")
        : !sharedWorld || m_bridge->environment().value(QStringLiteral("cameraProjection")).toString()
            != QStringLiteral("orthographic");
    // Match the Shared World desktop camera's 250 logical pixels per unit at 40 units.
    const double desktopFov = sharedWorld && !display.isEmpty()
        ? qRadiansToDegrees(2.0 * qAtan(display.height() / 20000.0)) : 35.0;
    const double defaultFov = hasEmoteCamera ? sample.value(QStringLiteral("fovDeg"), 35.0).toDouble() : desktopFov;
    showValue(m_ui->cameraFovValue, number(QStringLiteral("fovDeg"), defaultFov));
    m_ui->cameraFovValue->setEnabled(perspective);
    m_ui->cameraFovContext->setText(!perspective ? tr("Orthographic projection")
        : hasEmoteCamera ? tr("Emote camera") : tr("Desktop camera"));
    m_ui->cameraPropertiesBody->setEnabled(useEmoteCamera);
    m_ui->cameraFramingBody->setEnabled(useEmoteCamera);

    if (!m_ui->cameraProjection->view()->isVisible())
        m_ui->cameraProjection->setCurrentIndex(projection == QStringLiteral("orthographic") ? 1 : 0);

    const double distanceScale = number(QStringLiteral("distanceScale"), 1.0);
    showValue(m_ui->cameraDistanceValue, distanceScale);
    m_ui->cameraDistanceReadout->setText(hasValue(sample, QStringLiteral("distanceMeters"))
        ? (sample.value(QStringLiteral("boneRig")).toBool()
            ? QStringLiteral("%1 m from stage origin") : QStringLiteral("%1 m"))
              .arg(sample.value(QStringLiteral("distanceMeters")).toDouble() * distanceScale, 0, 'f', 2)
        : QString());
    const bool showHeight = projection == QStringLiteral("orthographic")
        || (!hasValue(settings, QStringLiteral("projection")) && sample.value(QStringLiteral("hasOrthographic")).toBool());
    m_ui->cameraPropertiesForm->setRowVisible(m_ui->cameraViewHeightLabel, showHeight);
    showValue(m_ui->cameraViewHeightValue, number(QStringLiteral("viewHeight"),
        sample.value(QStringLiteral("viewHeight"), 4.32).toDouble()));
    const auto framing = cameraAspect(settings.value(QStringLiteral("aspectOverride")).toMap());
    m_ui->cameraDisplayAspect->setText(display.isEmpty() ? tr("Unavailable")
        : tr("%1 (%2 × %3)").arg(aspectText(display)).arg(display.width()).arg(display.height()));

    auto *field = m_ui->cameraFramingAspect;
    if (!field->hasFocus() || !field->isModified()) {
        field->setText(aspectText(framing.isEmpty() ? display : framing));
    }
    field->setToolTip(!framing.isEmpty() ? tr("Edit as width:height. Clear the field to use the display ratio.")
        : tr("Using the display ratio. Enter a width:height ratio to change it."));

    const QString mode = settings.value(QStringLiteral("dimensionMode")).toString();
    m_ui->cameraStretch->setChecked(mode == QStringLiteral("stretch"));
    m_ui->cameraCrop->setChecked(mode == QStringLiteral("crop"));
    m_ui->cameraFit->setChecked(mode != QStringLiteral("stretch") && mode != QStringLiteral("crop"));
    m_ui->resetCamera->setEnabled(!framing.isEmpty() || !m_ui->cameraFit->isChecked()
        || hasValue(settings, QStringLiteral("projection")) || hasValue(settings, QStringLiteral("fovDeg"))
        || hasValue(settings, QStringLiteral("distanceScale")) || hasValue(settings, QStringLiteral("viewHeight")));
}

void EmotesPage::storeCameraSettings(const QVariantMap &settings)
{
    if (m_updatingUi || m_selectedEmoteId.isEmpty() || settings == m_cameraSettings)
        return;
    QVariantMap emote = findEmote(m_selectedEmoteId);
    if (emote.isEmpty())
        return;
    m_cameraSettings = settings;
    emote.insert(QStringLiteral("cameraSettings"), settings);
    m_bridge->saveEmote(emote);
}

void EmotesPage::wireCameraSettings()
{
    connect(m_ui->editorTabs, &QTabWidget::currentChanged, this, [this] { refreshCameraSample(); });
    connect(m_bridge, &RuntimeBridge::environmentChanged, this, &EmotesPage::refreshCameraControls);
    connect(m_bridge, &RuntimeBridge::stateChanged, this, &EmotesPage::refreshCameraControls);

    auto set = [this](const QString &key, const QVariant &value) {
        auto settings = m_cameraSettings;
        if (value.isValid())
            settings.insert(key, value);
        else
            settings.remove(key);
        storeCameraSettings(settings);
    };
    connect(m_ui->cameraProjection, &QComboBox::activated, this, [set](int index) {
        set(QStringLiteral("projection"), index == 0 ? QStringLiteral("perspective") : QStringLiteral("orthographic"));
    });
    const auto editValue = [this, set](QDoubleSpinBox *spin, const QString &key) {
        spin->setKeyboardTracking(false);
        connect(spin, &QDoubleSpinBox::valueChanged, this, [set, key](double value) { set(key, value); });
        connect(spin, &QDoubleSpinBox::editingFinished, this, [this] { refreshCameraControls(); });
    };
    editValue(m_ui->cameraFovValue, QStringLiteral("fovDeg"));
    editValue(m_ui->cameraDistanceValue, QStringLiteral("distanceScale"));
    editValue(m_ui->cameraViewHeightValue, QStringLiteral("viewHeight"));
    m_ui->cameraFovValue->setToolTip(tr("Vertical field of view for this emote in either perspective camera."));
    m_ui->cameraDistanceValue->setToolTip(QStringLiteral("Multiplier for the camera distance in the motion file."));
    connect(m_ui->snapCameraFov, &QPushButton::clicked, this, [this] {
        const QString id = m_selectedEmoteId;
        const QString path = m_ui->cameraMotionEdit->text();
        auto originalSettings = m_cameraSettings;
        m_bridge->sampleEmoteCamera(path, cameraPlayhead(),
            [page = QPointer<EmotesPage>(this), id, path, originalSettings](const QVariantMap &sample) {
                const QVariant value = sample.value(QStringLiteral("nearestFovDeg"));
                if (!page || page->m_selectedEmoteId != id || page->m_ui->cameraMotionEdit->text() != path
                    || page->m_cameraSettings != originalSettings || !value.isValid() || value.isNull())
                    return;
                auto settings = page->m_cameraSettings;
                settings.insert(QStringLiteral("fovDeg"), value);
                page->storeCameraSettings(settings);
            });
    });
    m_ui->resetCamera->setIcon(DesktopIcon::icon(QStringLiteral("edit-undo")));
    DesktopIcon::setButtonSize(m_ui->resetCamera, QSize(16, 16));
    m_ui->resetCamera->setAccessibleName(tr("Reset camera settings"));
    m_ui->resetCamera->setToolTip(tr("Restore the default lens, emote camera values, and Fit framing."));
    connect(m_ui->resetCamera, &QPushButton::clicked, this, [this] { storeCameraSettings({}); });

    m_ui->cameraDisplayAspect->setToolTip(tr("Aspect ratio and logical size of the display showing this window."));
    connect(m_ui->cameraFramingAspect, &QLineEdit::editingFinished, this, [this, set] {
        auto *field = m_ui->cameraFramingAspect;
        if (!field->isModified())
            return;
        field->setModified(false);
        const QString text = field->text().trimmed();
        if (text.isEmpty()) {
            set(QStringLiteral("aspectOverride"), {});
            refreshCameraControls();
            return;
        }
        const auto parts = text.split(u':');
        const QSize entered(parts.value(0).toInt(), parts.value(1).toInt());
        const auto ratio = reducedAspect(entered);
        if (parts.size() == 2 && !ratio.isEmpty() && ratio.width() <= 8192 && ratio.height() <= 8192) {
            set(QStringLiteral("aspectOverride"), QVariantMap{
                {QStringLiteral("width"), ratio.width()}, {QStringLiteral("height"), ratio.height()},
            });
        }
        refreshCameraControls();
    });

    m_ui->cameraFit->setToolTip(tr("Show the full frame with empty space where needed."));
    m_ui->cameraStretch->setToolTip(tr("Fill the display by scaling the frame independently on each axis."));
    m_ui->cameraCrop->setToolTip(tr("Fill the display and trim the edges as needed."));
    const QString dimension = QStringLiteral("dimensionMode");
    connect(m_ui->cameraFit, &QRadioButton::clicked, this, [set, dimension] { set(dimension, QStringLiteral("fit")); });
    connect(m_ui->cameraStretch, &QRadioButton::clicked, this, [set, dimension] { set(dimension, QStringLiteral("stretch")); });
    connect(m_ui->cameraCrop, &QRadioButton::clicked, this, [set, dimension] { set(dimension, QStringLiteral("crop")); });
}

void EmotesPage::reviewRootMotion()
{
    if (m_selectedEmoteId.isEmpty())
        return;

    QDialog dialog(this);
    dialog.setWindowTitle(tr("Review Root Motion Cuts"));
    dialog.resize(940, 450);
    auto *layout = new QVBoxLayout(&dialog);
    auto *status = new QLabel(&dialog);
    status->setWordWrap(true);
    layout->addWidget(status);

    auto *table = new QTableWidget(&dialog);
    table->setColumnCount(7);
    table->setHorizontalHeaderLabels({
        tr("Enabled"), tr("Time"), tr("Performer"), tr("Channel"), tr("Evidence"),
        tr("Translation (m)"), tr("Heading"),
    });
    table->horizontalHeader()->setSectionResizeMode(QHeaderView::ResizeToContents);
    table->horizontalHeader()->setSectionResizeMode(2, QHeaderView::Stretch);
    table->verticalHeader()->hide();
    table->setEditTriggers(QAbstractItemView::NoEditTriggers);
    table->setSelectionBehavior(QAbstractItemView::SelectRows);
    layout->addWidget(table, 1);

    auto *form = new QFormLayout;
    auto *timestamp = new QDoubleSpinBox(&dialog);
    timestamp->setDecimals(3);
    timestamp->setSingleStep(1.0 / 30.0);
    timestamp->setSuffix(tr(" s"));
    timestamp->setMaximum(86400.0);
    timestamp->setValue(cameraPlayhead());
    auto *performer = new QComboBox(&dialog);
    auto *channel = new QComboBox(&dialog);
    channel->addItems({tr("Position and rotation"), tr("Position"), tr("Rotation")});
    form->addRow(tr("Timestamp"), timestamp);
    form->addRow(tr("Performer"), performer);
    form->addRow(tr("Channel"), channel);
    layout->addLayout(form);

    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close, &dialog);
    auto *add = buttons->addButton(tr("Add correction"), QDialogButtonBox::ActionRole);
    auto *restore = buttons->addButton(tr("Restore automatic"), QDialogButtonBox::ResetRole);
    restore->setIcon(DesktopIcon::icon(QStringLiteral("edit-undo")));
    DesktopIcon::setButtonSize(restore, QSize(16, 16));
    layout->addWidget(buttons);
    connect(buttons, &QDialogButtonBox::rejected, &dialog, &QDialog::reject);

    const QString id = m_selectedEmoteId;
    const auto saveCuts = [this, id](const QVariantList &cuts) {
        auto emote = findEmote(id);
        auto root = emote.value(QStringLiteral("rootMotion")).toMap();
        root[QStringLiteral("cuts")] = cuts;
        emote[QStringLiteral("rootMotion")] = root;
        m_bridge->saveEmote(emote);
    };
    const auto cutsForEmote = [this, id] {
        return findEmote(id).value(QStringLiteral("rootMotion")).toMap().value(QStringLiteral("cuts")).toList();
    };
    const auto putCut = [](QVariantList &cuts, const QVariantMap &edit) {
        for (auto &entry : cuts) {
            const auto candidate = entry.toMap();
            if (candidate.value(QStringLiteral("role")) == edit.value(QStringLiteral("role"))
                && candidate.value(QStringLiteral("revision")) == edit.value(QStringLiteral("revision"))
                && candidate.value(QStringLiteral("frame")) == edit.value(QStringLiteral("frame"))) {
                entry = edit;
                return;
            }
        }
        cuts.append(edit);
    };

    QVariantList roles;
    const auto refresh = [&, guard = QPointer<QDialog>(&dialog)] {
        table->setEnabled(false);
        add->setEnabled(false);
        restore->setEnabled(false);
        status->setText(tr("Analyzing motion…"));
        QVariantMap slotsByCharacter;
        const auto targets = selectedPerformers(slotsByCharacter);
        m_bridge->reviewRootMotion(id, targets, slotsByCharacter, [&, guard](const QVariantMap &response) {
            if (!guard)
                return;
            const auto error = response.value(QStringLiteral("error")).toString();
            if (!error.isEmpty()) {
                status->setText(error);
                return;
            }
            const auto camera = response.value(QStringLiteral("cameraStatus")).toString();
            roles = response.value(QStringLiteral("roles")).toList();
            if (roles.isEmpty()) {
                status->setText(tr("No VMD root motion is available for the selected tracks."));
            } else if (camera == QStringLiteral("ready")) {
                status->setText(tr("Camera cut cues available. Root Motion settings determine which channels are corrected."));
            } else {
                status->setText(tr("No usable camera cut cues. Motion-only detection is available."));
            }
            const QString previous = performer->currentData().toString();
            performer->clear();
            performer->addItem(tr("All performers"), QString());
            double end = 0.0;
            for (const auto &entry : roles) {
                const auto role = entry.toMap();
                performer->addItem(role.value(QStringLiteral("label")).toString(), role.value(QStringLiteral("role")));
                end = qMax(end, role.value(QStringLiteral("duration")).toDouble()
                    + role.value(QStringLiteral("offsetMs")).toDouble() / 1000.0);
            }
            const int selectedIndex = performer->findData(previous);
            if (selectedIndex >= 0)
                performer->setCurrentIndex(selectedIndex);
            timestamp->setMaximum(end);

            const QSignalBlocker blocker(table);
            table->setRowCount(0);
            for (const auto &entry : response.value(QStringLiteral("rows")).toList()) {
                const auto row = entry.toMap();
                const int index = table->rowCount();
                table->insertRow(index);
                const bool stale = row.value(QStringLiteral("stale")).toBool();
                const bool position = row.value(QStringLiteral("position")).toBool();
                const bool rotation = row.value(QStringLiteral("rotation")).toBool();
                auto *enabled = new QTableWidgetItem;
                enabled->setData(Qt::UserRole, row);
                enabled->setFlags(stale ? Qt::ItemIsSelectable : Qt::ItemIsEnabled | Qt::ItemIsSelectable | Qt::ItemIsUserCheckable);
                enabled->setCheckState(row.value(QStringLiteral("enabled")).toBool() ? Qt::Checked : Qt::Unchecked);
                table->setItem(index, 0, enabled);
                const auto displacement = row.value(QStringLiteral("displacement")).toList();
                const auto evidence = row.value(QStringLiteral("source")).toString();
                const QString label = row.value(QStringLiteral("label")).toString();
                const QStringList columns{
                    tr("%1 s").arg(row.value(QStringLiteral("seconds")).toDouble(), 0, 'f', 3),
                    row.value(QStringLiteral("grouped")).toBool() ? tr("%1 (group)").arg(label) : label,
                    position && rotation ? tr("Position and rotation") : position ? tr("Position") : tr("Rotation"),
                    stale ? tr("Needs review") : evidence == QStringLiteral("manual") ? tr("Manual")
                        : evidence == QStringLiteral("both") ? tr("Camera and motion")
                        : evidence == QStringLiteral("camera") ? tr("Camera") : tr("Motion"),
                    stale ? QString() : QStringLiteral("%1, %2, %3")
                        .arg(displacement.value(0).toDouble(), 0, 'f', 2)
                        .arg(displacement.value(1).toDouble(), 0, 'f', 2)
                        .arg(displacement.value(2).toDouble(), 0, 'f', 2),
                    stale ? QString() : tr("%1°").arg(row.value(QStringLiteral("degrees")).toDouble(), 0, 'f', 1),
                };
                for (int col = 0; col < columns.size(); ++col)
                    table->setItem(index, col + 1, new QTableWidgetItem(columns[col]));
            }
            add->setEnabled(!roles.isEmpty());
            restore->setEnabled(!cutsForEmote().isEmpty());
            table->setEnabled(true);
        });
    };
    connect(table, &QTableWidget::itemChanged, &dialog, [&](QTableWidgetItem *item) {
        if (!item || item->column() != 0)
            return;
        const auto row = item->data(Qt::UserRole).toMap();
        if (row.isEmpty() || row.value(QStringLiteral("stale")).toBool())
            return;
        auto cuts = cutsForEmote();
        putCut(cuts, QVariantMap{
            {QStringLiteral("role"), row.value(QStringLiteral("role"))},
            {QStringLiteral("revision"), row.value(QStringLiteral("revision"))},
            {QStringLiteral("frame"), row.value(QStringLiteral("frame"))},
            {QStringLiteral("position"), row.value(QStringLiteral("position"))},
            {QStringLiteral("rotation"), row.value(QStringLiteral("rotation"))},
            {QStringLiteral("manual"), row.value(QStringLiteral("source")) == QStringLiteral("manual")},
            {QStringLiteral("enabled"), item->checkState() == Qt::Checked},
        });
        saveCuts(cuts);
        refresh();
    });
    connect(add, &QPushButton::clicked, &dialog, [&] {
        auto cuts = cutsForEmote();
        bool added = false;
        const auto selected = performer->currentData().toString();
        for (const auto &entry : roles) {
            const auto role = entry.toMap();
            if (!selected.isEmpty() && role.value(QStringLiteral("role")).toString() != selected)
                continue;
            const double local = timestamp->value() - role.value(QStringLiteral("offsetMs")).toDouble() / 1000.0;
            const int frame = qRound(local * 30.0);
            if (frame < 1 || frame > qCeil(role.value(QStringLiteral("duration")).toDouble() * 30.0))
                continue;
            putCut(cuts, QVariantMap{
                {QStringLiteral("role"), role.value(QStringLiteral("role"))},
                {QStringLiteral("revision"), role.value(QStringLiteral("revision"))},
                {QStringLiteral("frame"), frame},
                {QStringLiteral("position"), channel->currentIndex() != 2},
                {QStringLiteral("rotation"), channel->currentIndex() != 1},
                {QStringLiteral("manual"), true},
                {QStringLiteral("enabled"), true},
            });
            added = true;
        }
        if (added) {
            saveCuts(cuts);
            refresh();
        } else {
            status->setText(tr("Choose a timestamp within the selected motion tracks."));
        }
    });
    connect(restore, &QPushButton::clicked, &dialog, [&] {
        saveCuts({});
        refresh();
    });

    refresh();
    dialog.exec();
}

void EmotesPage::wireSignals()
{
    // Library
    connect(m_ui->searchEdit, &QLineEdit::textChanged, this, &EmotesPage::onSearchChanged);
    connect(m_ui->emoteList, &QListWidget::currentRowChanged, this, &EmotesPage::onEmoteSelected);
    connect(m_ui->relinkBannerButton, &QPushButton::clicked, this, &EmotesPage::onRelinkAssets);

    // Header
    connect(m_ui->nameEdit, &QLineEdit::editingFinished, this, [this] {
        if (!m_updatingUi && !m_selectedEmoteId.isEmpty())
            m_bridge->renameEmote(m_selectedEmoteId, m_ui->nameEdit->text());
    });
    connect(m_ui->loopCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });

    // Motion tab
    connect(m_ui->modeCombo, &QComboBox::activated, this, [this] {
        updateModeVisibility();
        saveEditorToEmote();
    });
    connect(m_ui->browseMotion, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Select Motion File"), QString(), motionFilter());
        if (!file.isEmpty()) {
            m_ui->assetEdit->setText(file);
            saveEditorToEmote();
        }
    });
    connect(m_ui->speedSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this](double val) {
        if (m_updatingUi) return;
        saveEditorToEmote();
        const QVariantMap sess = currentSession();
        if (!sess.isEmpty())
            m_bridge->setPerformanceSpeed(sess.value(QStringLiteral("sessionId")).toString(), val);
    });
    connect(m_ui->axisCombo, &QComboBox::activated, this, [this] {
        updateModeVisibility();
        saveEditorToEmote();
    });
    connect(m_ui->rootRotationCombo, &QComboBox::activated, this, [this] { saveEditorToEmote(); });
    connect(m_ui->detectCameraCuts, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });
    connect(m_ui->detectMotionCuts, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });
    connect(m_ui->reviewRootCuts, &QPushButton::clicked, this, &EmotesPage::reviewRootMotion);
    connect(m_ui->lockXCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });
    connect(m_ui->lockYCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });
    connect(m_ui->lockZCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });
    connect(m_ui->endBehaviorCombo, &QComboBox::activated, this, [this] { saveEditorToEmote(); });
    connect(m_ui->motionLoopCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });

    // Audio tab
    connect(m_ui->pairAudio, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Pair Audio File"), QString(),
            QStringLiteral("Audio files (*.wav *.mp3 *.ogg *.flac)"));
        if (!file.isEmpty()) {
            m_ui->audioEdit->setText(file);
            saveEditorToEmote();
        }
    });
    connect(m_ui->clearAudio, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        m_ui->audioEdit->clear();
        saveEditorToEmote();
    });
    connect(m_ui->audioOffset, QOverload<int>::of(&QSpinBox::valueChanged), this, [this] { saveEditorToEmote(); });
    connect(m_ui->emoteVolumeSlider, &QSlider::valueChanged, this, [this](int val) {
        m_ui->emoteVolumeLabel->setText(QStringLiteral("%1%").arg(val));
        if (m_updatingUi) return;
        saveEditorToEmote();
        const QVariantMap sess = currentSession();
        if (!sess.isEmpty())
            m_bridge->setSessionEmoteVolume(sess.value(QStringLiteral("sessionId")).toString(), val / 100.0);
    });
    connect(m_ui->durationSourceCombo, &QComboBox::activated, this, [this] { saveEditorToEmote(); });
    connect(m_ui->audioLoopCheck, &QCheckBox::toggled, this, [this] { saveEditorToEmote(); });

    // Performers tab
    connect(m_ui->performerModeCombo, &QComboBox::activated, this, [this] {
        updateModeVisibility();
        saveEditorToEmote();
        syncLivePerformers();
        pushPreviewIfActive();
    });
    connect(m_ui->placementCombo, &QComboBox::activated, this, [this] {
        saveEditorToEmote();
        pushPreviewIfActive();
    });
    connect(m_ui->formationCombo, &QComboBox::activated, this, [this](int idx) {
        // Switching away from Custom restores Automatic placement so Preview never
        // stays silently stuck on Manual.
        if (idx != 1 && m_ui->placementCombo->currentIndex() == 1) {
            const QSignalBlocker blocker(m_ui->placementCombo);
            m_ui->placementCombo->setCurrentIndex(0);
        }
        updateModeVisibility();
        saveEditorToEmote();
        pushPreviewIfActive();
    });
    connect(m_ui->spacingSpin, QOverload<double>::of(&QDoubleSpinBox::valueChanged), this, [this] {
        saveEditorToEmote();
        pushPreviewIfActive();
    });
    connect(m_ui->previewLayoutCheck, &QCheckBox::toggled, this, [this](bool enabled) {
        if (m_updatingUi || m_selectedEmoteId.isEmpty()) return;
        if (enabled) {
            m_previewPending = true;
            pushPreviewIfActive();
            saveEditorToEmote();
        } else {
            ++m_previewRevision;
            m_previewPending = false;
            m_bridge->setEmotePreview({});
        }
    });
    const auto selectAll = [this](bool checked) {
        const QSignalBlocker blocker(m_ui->charactersList);
        m_checkedCharacterIds.clear();
        for (int i = 0; i < m_ui->charactersList->count(); ++i) {
            auto *item = m_ui->charactersList->item(i);
            const bool selected = checked && item->flags().testFlag(Qt::ItemIsEnabled);
            item->setCheckState(selected ? Qt::Checked : Qt::Unchecked);
            if (selected)
                m_checkedCharacterIds.insert(item->data(Qt::UserRole).toString());
        }
        syncLivePerformers();
        pushPreviewIfActive();
    };
    connect(m_ui->selectAllButton, &QPushButton::clicked, this, [selectAll] { selectAll(true); });
    connect(m_ui->selectNoneButton, &QPushButton::clicked, this, [selectAll] { selectAll(false); });
    connect(m_ui->charactersList, &QListWidget::itemChanged, this, [this](QListWidgetItem *item) {
        if (m_updatingUi || !item) return;
        const QString id = item->data(Qt::UserRole).toString();
        if (item->checkState() == Qt::Checked)
            m_checkedCharacterIds.insert(id);
        else
            m_checkedCharacterIds.remove(id);
        syncLivePerformers();
        pushPreviewIfActive();
    });
    connect(m_ui->addSlot, &QPushButton::clicked, this, &EmotesPage::onAddSlot);
    connect(m_ui->removeSlot, &QPushButton::clicked, this, &EmotesPage::onRemoveSlot);
    connect(m_ui->performersTable, &QTableWidget::cellChanged, this, [this] {
        if (!m_updatingUi) {
            saveEditorToEmote();
            pushPreviewIfActive();
        }
    });

    // Camera tab
    connect(m_ui->cameraEnabledCheck, &QCheckBox::toggled, this, [this] {
        updateModeVisibility();
        saveEditorToEmote();
    });
    connect(m_ui->browseCameraMotion, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Select Camera Motion (.vmd)"), QString(),
            QStringLiteral("Camera Motion (*.vmd)"));
        if (!file.isEmpty()) {
            m_ui->cameraMotionEdit->setText(file);
            updateModeVisibility();
            saveEditorToEmote();
        }
    });
    connect(m_ui->clearCameraMotion, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        m_ui->cameraMotionEdit->clear();
        updateModeVisibility();
        saveEditorToEmote();
    });
    connect(m_ui->browseCameraRig, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Select Camera Rig (.pmx)"), QString(),
            QStringLiteral("Camera Rig (*.pmx)"));
        if (!file.isEmpty()) {
            m_ui->cameraRigEdit->setText(file);
            saveEditorToEmote();
        }
    });
    connect(m_ui->clearCameraRig, &QPushButton::clicked, this, [this] {
        if (m_selectedEmoteId.isEmpty()) return;
        m_ui->cameraRigEdit->clear();
        saveEditorToEmote();
    });
    wireCameraSettings();
    // Persistent playback bar
    connect(m_ui->playButton, &QPushButton::clicked, this, &EmotesPage::onPlayPauseClicked);
    connect(m_ui->stopButton, &QPushButton::clicked, this, &EmotesPage::onStopClicked);
    connect(m_ui->seekSlider, &QSlider::sliderMoved, this, [this](int value) {
        const double duration = currentSession().value(QStringLiteral("durationSeconds")).toDouble();
        m_ui->timeLabel->setText(QStringLiteral("%1 / %2").arg(formatTime(value / 1000.0), formatTime(duration)));
        refreshCameraSample();
    });
    const auto commitSeek = [this] {
        const QString sessionId = currentSession().value(QStringLiteral("sessionId")).toString();
        if (!sessionId.isEmpty())
            m_bridge->seekSession(sessionId, m_ui->seekSlider->sliderPosition() / 1000.0);
    };
    connect(m_ui->seekSlider, &QSlider::sliderReleased, this, commitSeek);
    connect(m_ui->seekSlider, &QSlider::actionTriggered, this, [this, commitSeek](int action) {
        if (!m_ui->seekSlider->isSliderDown() && action != QAbstractSlider::SliderMove
            && action != QAbstractSlider::SliderNoAction)
            commitSeek();
    });
    connect(m_ui->muteButton, &QPushButton::clicked, this, [this] {
        const double current = m_bridge->globalEmoteVolume();
        if (current > 0.001) {
            m_unmutedVolume = current;
            m_bridge->setGlobalEmoteVolume(0.0);
        } else {
            m_bridge->setGlobalEmoteVolume(m_unmutedVolume > 0.05 ? m_unmutedVolume : 0.8);
        }
    });
    connect(m_ui->volumeSlider, &QSlider::sliderMoved, this, [this](int val) {
        if (val > 0) m_unmutedVolume = val / 100.0;
        m_bridge->setGlobalEmoteVolume(val / 100.0);
    });
}

void EmotesPage::pushPreviewIfActive()
{
    if (!m_ui->previewLayoutCheck->isChecked() || m_selectedEmoteId.isEmpty())
        return;

    const quint64 revision = ++m_previewRevision;
    const QString preset = presetKeyFromIndex(m_ui->formationCombo->currentIndex());
    const double spacing = m_ui->spacingSpin->value() * 100.0;
    const QString placementMode = m_ui->placementCombo->currentIndex() == 1
        ? QStringLiteral("manual") : QStringLiteral("automatic");
    const bool fixed = m_ui->performerModeCombo->currentIndex() == 1;

    QStringList charIds;
    QList<int> poseIndices;
    QStringList motionPaths;
    QVariantList slotDefs;
    const QString sharedMotion = m_ui->assetEdit->text().trimmed();
    for (int i = 0; i < m_ui->performersTable->rowCount(); ++i) {
        auto *combo = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(i, 1));
        auto *labelItem = m_ui->performersTable->item(i, 0);
        auto *motionCombo = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(i, 2));
        auto *posItem = m_ui->performersTable->item(i, 4);
        auto *yawItem = m_ui->performersTable->item(i, 5);
        const QString cid = combo ? combo->currentData().toString() : QString();
        const QString mPath = motionCombo ? motionCombo->currentData().toString() : QString();
        double ox = 0.0, oy = 0.0, oz = 0.0;
        if (posItem) parseVec3(posItem->text(), ox, oy, oz);
        slotDefs.append(QVariantMap{
            {QStringLiteral("id"), labelItem ? labelItem->data(Qt::UserRole).toString() : QString()},
            {QStringLiteral("label"), labelItem ? labelItem->text() : QString()},
            {QStringLiteral("motionPath"), (mPath.isEmpty() || mPath == QStringLiteral("__browse__")) ? QVariant() : QVariant(mPath)},
            {QStringLiteral("offsetX"), ox},
            {QStringLiteral("offsetY"), oy},
            {QStringLiteral("offsetZ"), oz},
            {QStringLiteral("yawDegrees"), yawItem ? yawItem->text().toDouble() : 0.0},
        });
        if (fixed && !cid.isEmpty() && !m_bridge->isCompanionSitting(cid) && !charIds.contains(cid)) {
            charIds << cid;
            poseIndices << i;
            motionPaths << (mPath.isEmpty() || mPath == QStringLiteral("__browse__") ? sharedMotion : mPath);
        }
    }
    if (!fixed) {
        for (const auto &entry : m_bridge->companions()) {
            const QVariantMap cm = entry.toMap();
            const QString cid = cm.value(QStringLiteral("id")).toString();
            if (cm.value(QStringLiteral("enabled")).toBool()
                && m_checkedCharacterIds.contains(cid)
                && !m_bridge->isCompanionSitting(cid)) {
                poseIndices << static_cast<int>(charIds.size());
                const auto slot = slotDefs.value(charIds.size()).toMap();
                charIds << cid;
                const QString individualMotion = slot.value(QStringLiteral("motionPath")).toString();
                motionPaths << (m_ui->modeCombo->currentIndex() == 1 && !individualMotion.isEmpty()
                    ? individualMotion : sharedMotion);
            }
        }
    }

    if (charIds.isEmpty()) {
        m_previewPending = false;
        m_bridge->setEmotePreview({});
        return;
    }

    // Match the runtime's group scale and keep empty fixed slots in the geometry.
    double totalSize = 0.0;
    int sizedCharacters = 0;
    for (const auto &entry : m_bridge->companions()) {
        const auto companion = entry.toMap();
        if (charIds.contains(companion.value(QStringLiteral("id")).toString())) {
            totalSize += companion.value(QStringLiteral("settings")).toMap().value(QStringLiteral("size"), 100).toDouble();
            ++sizedCharacters;
        }
    }
    const double scale = sizedCharacters > 0 ? totalSize / (100.0 * sizedCharacters) : 1.0;
    const int count = static_cast<int>(fixed ? slotDefs.size() : charIds.size());
    QStringList slotIds;
    for (int index : poseIndices)
        slotIds << (fixed ? slotDefs.value(index).toMap().value(QStringLiteral("id")).toString() : QString());
    if (preset == QStringLiteral("none")) {
        slotDefs.clear();
        for (int i = 0; i < motionPaths.size(); ++i) {
            const QString slot = QString::number(i);
            slotDefs.append(QVariantMap{
                {QStringLiteral("id"), slot},
                {QStringLiteral("label"), slot},
                {QStringLiteral("motionPath"), motionPaths[i]},
            });
            poseIndices[i] = i;
        }
    }

    const QString emoteId = m_selectedEmoteId;
    m_previewPending = true;
    m_bridge->computeFormation(preset, count, spacing, scale, slotDefs,
        [this, revision, emoteId, preset, spacing, placementMode, charIds, poseIndices, motionPaths, slotIds](const QVariantList &poses) {
            if (revision != m_previewRevision)
                return;
            m_previewPending = false;
            if (!m_ui->previewLayoutCheck->isChecked() || m_selectedEmoteId != emoteId)
                return;
            QVariantList performers;
            for (int i = 0; i < charIds.size(); ++i) {
                const QVariantMap pose = poses.value(poseIndices[i]).toMap();
                performers.append(QVariantMap{
                    {QStringLiteral("characterId"), charIds[i]},
                    {QStringLiteral("slotId"), slotIds[i].isEmpty() ? QVariant() : QVariant(slotIds[i])},
                    {QStringLiteral("motionPath"), motionPaths[i]},
                    {QStringLiteral("timingOffsetMs"), 0},
                    {QStringLiteral("preStart"), QStringLiteral("holdFirstPose")},
                    {QStringLiteral("offsetX"), pose.value(QStringLiteral("offsetX")).toDouble()},
                    {QStringLiteral("offsetY"), pose.value(QStringLiteral("offsetY")).toDouble()},
                    {QStringLiteral("offsetZ"), pose.value(QStringLiteral("offsetZ")).toDouble()},
                    {QStringLiteral("yawDegrees"), pose.value(QStringLiteral("yawDegrees")).toDouble()},
                });
            }
            m_bridge->setEmotePreview(QVariantMap{
                {QStringLiteral("emoteId"), emoteId},
                {QStringLiteral("formation"), preset},
                {QStringLiteral("spacingPercent"), spacing},
                {QStringLiteral("placementMode"), placementMode},
                {QStringLiteral("performers"), performers},
            });
        });
}

QComboBox *EmotesPage::makeCharacterCombo(const QString &selectedCharId)
{
    auto *combo = new QComboBox(m_ui->performersTable);
    combo->addItem(QStringLiteral("Unassigned"), QString());
    for (const auto &c : m_bridge->companions()) {
        const QVariantMap cm = c.toMap();
        const QString cid = cm.value(QStringLiteral("id")).toString();
        if (!cm.value(QStringLiteral("enabled")).toBool() || m_bridge->isCompanionSitting(cid))
            continue;
        combo->addItem(cm.value(QStringLiteral("name")).toString(), cid);
    }
    if (!selectedCharId.isEmpty()) {
        const int idx = combo->findData(selectedCharId);
        if (idx >= 0) combo->setCurrentIndex(idx);
    }
    connect(combo, &QComboBox::activated, this, [this, combo] {
        const QString id = combo->currentData().toString();
        if (!id.isEmpty()) {
            for (int row = 0; row < m_ui->performersTable->rowCount(); ++row) {
                auto *other = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(row, 1));
                if (other && other != combo && other->currentData().toString() == id)
                    other->setCurrentIndex(0);
            }
        }
        syncLivePerformers();
        pushPreviewIfActive();
    });
    return combo;
}

QStringList EmotesPage::knownMotionPaths(const QVariantMap &emote) const
{
    QStringList list;
    const QString shared = emote.value(QStringLiteral("sharedMotionPath")).toString();
    if (!shared.isEmpty() && !list.contains(shared))
        list << shared;
    for (const auto &s : emote.value(QStringLiteral("slots")).toList()) {
        const QString mp = s.toMap().value(QStringLiteral("motionPath")).toString();
        if (!mp.isEmpty() && !list.contains(mp))
            list << mp;
    }
    for (const auto &p : m_knownMotions) {
        if (!p.isEmpty() && !list.contains(p))
            list << p;
    }
    return list;
}

QComboBox *EmotesPage::makeMotionCombo(const QString &currentPath)
{
    auto *combo = new QComboBox(m_ui->performersTable);
    combo->addItem(QStringLiteral("Shared"), QString());
    for (const QString &p : m_knownMotions) {
        combo->addItem(QFileInfo(p).fileName(), p);
    }
    if (!currentPath.isEmpty() && combo->findData(currentPath) < 0)
        combo->addItem(QFileInfo(currentPath).fileName(), currentPath);
    combo->addItem(QStringLiteral("Browse…"), QStringLiteral("__browse__"));

    const int idx = combo->findData(currentPath);
    combo->setCurrentIndex(idx >= 0 ? idx : 0);

    connect(combo, &QComboBox::activated, this, [this, combo](int i) {
        if (combo->itemData(i).toString() == QStringLiteral("__browse__")) {
            const QString file = QFileDialog::getOpenFileName(
                this, QStringLiteral("Select Slot Motion"), QString(), motionFilter());
            if (!file.isEmpty()) {
                if (!m_knownMotions.contains(file))
                    m_knownMotions.append(file);
                const int existing = combo->findData(file);
                if (existing >= 0) {
                    combo->setCurrentIndex(existing);
                } else {
                    const int ins = combo->count() - 1;
                    combo->insertItem(ins, QFileInfo(file).fileName(), file);
                    combo->setCurrentIndex(ins);
                }
            } else {
                combo->setCurrentIndex(0);
            }
        }
        saveEditorToEmote();
    });
    return combo;
}

void EmotesPage::syncFromBridge()
{
    m_updatingUi = true;
    rebuildEmoteList();
    if (!m_selectedEmoteId.isEmpty()) {
        const QVariantMap emote = findEmote(m_selectedEmoteId);
        if (!emote.isEmpty()) {
            if (m_loadedEmote != emote) {
                m_loadedEmote = emote;
                loadEmoteIntoEditor(emote);
            } else {
                rebuildSlotsTable(emote.value(QStringLiteral("slots")).toList());
            }
        } else {
            m_loadedEmote.clear();
        }
    }
    rebuildCharactersList();
    if (!m_previewPending) {
        const QVariantMap preview = m_bridge->emotePreview();
        const bool previewMatches = !preview.isEmpty()
            && preview.value(QStringLiteral("emoteId")).toString() == m_selectedEmoteId;
        m_ui->previewLayoutCheck->setChecked(previewMatches);
    }
    updateModeVisibility();
    const bool hasSelection = !m_selectedEmoteId.isEmpty();
    m_ui->editorPane->setEnabled(hasSelection);
    m_ui->loopCheck->setEnabled(hasSelection);
    m_ui->helpLoop->setEnabled(hasSelection);
    m_ui->moreButton->setEnabled(hasSelection);
    syncPlaybackBar();
    m_updatingUi = false;
}

void EmotesPage::rebuildEmoteList()
{
    const QVariantList emotes = m_bridge->emotes();
    const QVariantMap statuses = m_bridge->emoteAssetStatuses();
    QStringList keyParts{m_searchText, m_selectedEmoteId};
    for (const auto &entry : emotes) {
        const QVariantMap e = entry.toMap();
        const QString id = e.value(QStringLiteral("id")).toString();
        const QVariantMap st = statuses.value(id).toMap();
        const bool missing = st.value(QStringLiteral("missingMotion")).toBool()
            || st.value(QStringLiteral("missingAudio")).toBool()
            || !st.value(QStringLiteral("missingSlotMotions")).toList().isEmpty();
        keyParts << id << e.value(QStringLiteral("name")).toString() << (missing ? QStringLiteral("!") : QStringLiteral("."));
    }
    const QString key = keyParts.join(QLatin1Char('|'));
    if (key == m_lastListKey)
        return;
    m_lastListKey = key;

    const QSignalBlocker blocker(m_ui->emoteList);
    m_ui->emoteList->clear();
    int selectRow = -1;
    for (const auto &entry : emotes) {
        const QVariantMap e = entry.toMap();
        const QString id = e.value(QStringLiteral("id")).toString();
        const QString name = e.value(QStringLiteral("name")).toString();
        if (!m_searchText.isEmpty() && !name.contains(m_searchText, Qt::CaseInsensitive))
            continue;
        const QVariantMap st = statuses.value(id).toMap();
        const bool missing = st.value(QStringLiteral("missingMotion")).toBool()
            || st.value(QStringLiteral("missingAudio")).toBool()
            || !st.value(QStringLiteral("missingSlotMotions")).toList().isEmpty();
        auto *item = new QListWidgetItem(name, m_ui->emoteList);
        if (missing) {
            item->setIcon(DesktopIcon::icon(QStringLiteral("dialog-warning")));
            item->setToolTip(QStringLiteral("Motion or audio assets are missing."));
            item->setData(Qt::AccessibleDescriptionRole, item->toolTip());
        }
        item->setData(Qt::UserRole, id);
        if (id == m_selectedEmoteId)
            selectRow = m_ui->emoteList->count() - 1;
    }
    if (selectRow < 0 && m_ui->emoteList->count() > 0) {
        selectRow = 0;
        m_selectedEmoteId = m_ui->emoteList->item(0)->data(Qt::UserRole).toString();
    } else if (m_ui->emoteList->count() == 0) {
        m_selectedEmoteId.clear();
    }
    if (selectRow >= 0)
        m_ui->emoteList->setCurrentRow(selectRow);
}

void EmotesPage::rebuildCharactersList()
{
    const QVariantMap sess = currentSession();
    QSet<QString> activeIds;
    for (const auto &p : sess.value(QStringLiteral("performers")).toList())
        activeIds.insert(p.toMap().value(QStringLiteral("characterId")).toString());

    const bool hasActive = !sess.isEmpty();
    if (!m_initializedSelection && !m_bridge->companions().isEmpty()) {
        for (const auto &entry : m_bridge->companions()) {
            const QVariantMap c = entry.toMap();
            const QString id = c.value(QStringLiteral("id")).toString();
            if (c.value(QStringLiteral("enabled")).toBool() && !m_bridge->isCompanionSitting(id))
                m_checkedCharacterIds.insert(id);
        }
        m_initializedSelection = true;
    } else if (hasActive && m_ui->performerModeCombo->currentIndex() == 0
               && !m_bridge->performerSelectionPending(sess.value(QStringLiteral("sessionId")).toString())) {
        m_checkedCharacterIds = activeIds;
    }

    QStringList keyParts{hasActive ? QStringLiteral("A") : QStringLiteral("I")};
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("enabled")).toBool()) continue;
        const QString id = c.value(QStringLiteral("id")).toString();
        keyParts << id << c.value(QStringLiteral("name")).toString()
                 << (m_checkedCharacterIds.contains(id) ? QStringLiteral("1") : QStringLiteral("0"))
                 << (m_bridge->isCompanionSitting(id) ? QStringLiteral("S") : QStringLiteral("F"));
    }
    const QString key = keyParts.join(QLatin1Char('|'));
    if (key == m_lastCharsKey)
        return;
    m_lastCharsKey = key;

    const QSignalBlocker blocker(m_ui->charactersList);
    m_ui->charactersList->clear();
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        if (!c.value(QStringLiteral("enabled")).toBool()) continue;
        const QString id = c.value(QStringLiteral("id")).toString();
        const QString name = c.value(QStringLiteral("name")).toString();
        const bool sitting = m_bridge->isCompanionSitting(id);
        auto *item = new QListWidgetItem(sitting ? QStringLiteral("%1 (sitting)").arg(name) : name, m_ui->charactersList);
        item->setData(Qt::UserRole, id);
        item->setFlags(sitting ? Qt::NoItemFlags : (item->flags() | Qt::ItemIsUserCheckable));
        item->setCheckState(!sitting && m_checkedCharacterIds.contains(id) ? Qt::Checked : Qt::Unchecked);
    }
}

void EmotesPage::loadEmoteIntoEditor(const QVariantMap &emote)
{
    m_knownMotions = knownMotionPaths(emote);
    m_ui->nameEdit->setText(emote.value(QStringLiteral("name")).toString());
    m_ui->loopCheck->setChecked(emote.value(QStringLiteral("looping")).toBool());

    const QString mode = emote.value(QStringLiteral("motionMode"), QStringLiteral("shared")).toString();
    m_ui->modeCombo->setCurrentIndex(mode == QStringLiteral("individual") ? 1 : 0);
    m_ui->assetEdit->setText(emote.value(QStringLiteral("sharedMotionPath")).toString());
    m_ui->assetEdit->setToolTip(m_ui->assetEdit->text());
    m_ui->speedSpin->setValue(emote.value(QStringLiteral("speed"), 1.0).toDouble());

    const QVariantMap rm = emote.value(QStringLiteral("rootMotion")).toMap();
    const bool legacyInPlace = !rm.contains(QStringLiteral("position"))
        && !rm.value(QStringLiteral("preserveMovement"), true).toBool();
    const auto position = rm.value(QStringLiteral("position")).toString();
    const auto rotation = rm.value(QStringLiteral("rotation")).toString();
    m_ui->axisCombo->setCurrentIndex(position == QStringLiteral("correctDiscontinuities") ? 1
        : position == QStringLiteral("inPlace") || legacyInPlace ? 2 : 0);
    m_ui->rootRotationCombo->setCurrentIndex(rotation == QStringLiteral("correctDiscontinuities") ? 1
        : rotation == QStringLiteral("fixedOrientation") ? 2 : 0);
    m_ui->detectCameraCuts->setChecked(rm.value(QStringLiteral("detectCameraCuts"), true).toBool());
    m_ui->detectMotionCuts->setChecked(rm.value(QStringLiteral("detectMotionDiscontinuities"), true).toBool());
    m_ui->lockXCheck->setChecked(rm.value(QStringLiteral("lockX")).toBool());
    m_ui->lockYCheck->setChecked(rm.value(QStringLiteral("lockY")).toBool() || legacyInPlace);
    m_ui->lockZCheck->setChecked(rm.value(QStringLiteral("lockZ")).toBool());

    const QString endBehav = emote.value(QStringLiteral("endBehavior"), QStringLiteral("returnToIdle")).toString();
    m_ui->endBehaviorCombo->setCurrentIndex(endBehav == QStringLiteral("holdFinalPose") ? 1 : 0);
    m_ui->motionLoopCheck->setChecked(emote.value(QStringLiteral("motionLoop")).toBool());

    m_ui->audioEdit->setText(emote.value(QStringLiteral("audioPath")).toString());
    m_ui->audioEdit->setToolTip(m_ui->audioEdit->text());
    m_ui->audioOffset->setValue(emote.value(QStringLiteral("audioOffsetMs")).toInt());
    const int emoteVol = qRound(emote.value(QStringLiteral("audioVolume"), 1.0).toDouble() * 100.0);
    m_ui->emoteVolumeSlider->setValue(emoteVol);
    m_ui->emoteVolumeLabel->setText(QStringLiteral("%1%").arg(emoteVol));
    m_ui->durationSourceCombo->setCurrentIndex(indexFromDurationSource(
        emote.value(QStringLiteral("durationSource"), QStringLiteral("longest")).toString()));
    m_ui->audioLoopCheck->setChecked(emote.value(QStringLiteral("audioLoop")).toBool());

    const QString perfMode = emote.value(QStringLiteral("performerMode"), QStringLiteral("automatic")).toString();
    m_ui->performerModeCombo->setCurrentIndex(perfMode == QStringLiteral("fixedSlots") ? 1 : 0);
    const QString placement = emote.value(QStringLiteral("placementMode"), QStringLiteral("automatic")).toString();
    m_ui->placementCombo->setCurrentIndex(placement == QStringLiteral("manual") ? 1 : 0);
    m_ui->formationCombo->setCurrentIndex(indexFromPresetKey(
        emote.value(QStringLiteral("formation"), QStringLiteral("none")).toString()));
    m_ui->spacingSpin->setValue(emote.value(QStringLiteral("spacingPercent"), 100.0).toDouble() / 100.0);

    m_cameraSettings = emote.value(QStringLiteral("cameraSettings")).toMap();
    m_ui->cameraEnabledCheck->setChecked(emote.value(QStringLiteral("cameraEnabled")).toBool());
    m_ui->cameraMotionEdit->setText(emote.value(QStringLiteral("cameraMotionPath")).toString());
    m_ui->cameraMotionEdit->setToolTip(m_ui->cameraMotionEdit->text());
    m_ui->cameraRigEdit->setText(emote.value(QStringLiteral("cameraRigPath")).toString());
    m_ui->cameraRigEdit->setToolTip(m_ui->cameraRigEdit->text());

    rebuildSlotsTable(emote.value(QStringLiteral("slots")).toList());
}

void EmotesPage::rebuildSlotsTable(const QVariantList &slotDefs)
{
    QStringList keyParts{m_selectedEmoteId};
    for (const auto &c : m_bridge->companions()) {
        const QVariantMap cm = c.toMap();
        if (cm.value(QStringLiteral("enabled")).toBool())
            keyParts << cm.value(QStringLiteral("id")).toString() << cm.value(QStringLiteral("name")).toString();
    }
    for (const auto &s : slotDefs) {
        const QVariantMap m = s.toMap();
        keyParts << m.value(QStringLiteral("id")).toString()
                 << m.value(QStringLiteral("label")).toString()
                 << m.value(QStringLiteral("motionPath")).toString()
                 << QString::number(m.value(QStringLiteral("timingOffsetMs")).toInt())
                 << formatVec3(m.value(QStringLiteral("offsetX")).toDouble(),
                               m.value(QStringLiteral("offsetY")).toDouble(),
                               m.value(QStringLiteral("offsetZ")).toDouble())
                 << QString::number(m.value(QStringLiteral("yawDegrees")).toDouble());
    }
    const QString key = keyParts.join(QLatin1Char('|'));
    if (key == m_lastSlotsKey)
        return;
    QMap<QString, QString> editorChoices;
    if (m_lastSlotsEmoteId == m_selectedEmoteId) {
        for (int row = 0; row < m_ui->performersTable->rowCount(); ++row) {
            auto *label = m_ui->performersTable->item(row, 0);
            auto *combo = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(row, 1));
            if (label && combo)
                editorChoices.insert(label->data(Qt::UserRole).toString(), combo->currentData().toString());
        }
    }
    m_lastSlotsEmoteId = m_selectedEmoteId;
    m_lastSlotsKey = key;

    const QVariantMap session = currentSession();
    QMap<QString, QString> activeBySlot;
    for (const auto &p : session.value(QStringLiteral("performers")).toList()) {
        const QVariantMap pm = p.toMap();
        const QString sid = pm.value(QStringLiteral("slotId")).toString();
        if (!sid.isEmpty())
            activeBySlot[sid] = pm.value(QStringLiteral("characterId")).toString();
    }

    const QIcon grip = makeGripIcon();
    const QSignalBlocker blocker(m_ui->performersTable);
    m_ui->performersTable->setRowCount(static_cast<int>(slotDefs.size()));
    for (int i = 0; i < slotDefs.size(); ++i) {
        const QVariantMap m = slotDefs[i].toMap();
        const QString slotId = m.value(QStringLiteral("id")).toString();
        const QString label = m.value(QStringLiteral("label")).toString();
        auto *labelItem = new QTableWidgetItem(grip, label.isEmpty() ? QStringLiteral("Pos %1").arg(i) : label);
        labelItem->setData(Qt::UserRole, slotId);
        labelItem->setFlags(labelItem->flags() & ~Qt::ItemIsEditable);
        labelItem->setToolTip(QStringLiteral("Drag row to reorder"));
        m_ui->performersTable->setItem(i, 0, labelItem);

        QString assignedChar = editorChoices.value(slotId, activeBySlot.value(slotId));
        if (session.isEmpty() && !editorChoices.contains(slotId) && assignedChar.isEmpty() && i < m_bridge->companions().size()) {
            const QVariantMap cm = m_bridge->companions()[i].toMap();
            const QString cid = cm.value(QStringLiteral("id")).toString();
            if (cm.value(QStringLiteral("enabled")).toBool() && !m_bridge->isCompanionSitting(cid))
                assignedChar = cid;
        }
        m_ui->performersTable->setCellWidget(i, 1, makeCharacterCombo(assignedChar));
        m_ui->performersTable->setCellWidget(i, 2, makeMotionCombo(m.value(QStringLiteral("motionPath")).toString()));
        m_ui->performersTable->setItem(i, 3, new QTableWidgetItem(QString::number(m.value(QStringLiteral("timingOffsetMs")).toInt())));
        m_ui->performersTable->setItem(i, 4, new QTableWidgetItem(formatVec3(
            m.value(QStringLiteral("offsetX")).toDouble(),
            m.value(QStringLiteral("offsetY")).toDouble(),
            m.value(QStringLiteral("offsetZ")).toDouble())));
        m_ui->performersTable->setItem(i, 5, new QTableWidgetItem(QString::number(m.value(QStringLiteral("yawDegrees")).toDouble(), 'f', 1)));
    }
}

void EmotesPage::saveEditorToEmote()
{
    if (m_updatingUi || m_selectedEmoteId.isEmpty())
        return;
    QVariantMap emote = findEmote(m_selectedEmoteId);
    if (emote.isEmpty())
        return;

    emote[QStringLiteral("name")] = m_ui->nameEdit->text().trimmed().isEmpty()
        ? emote.value(QStringLiteral("name")).toString()
        : m_ui->nameEdit->text().trimmed();
    emote[QStringLiteral("looping")] = m_ui->loopCheck->isChecked();
    emote[QStringLiteral("motionMode")] = m_ui->modeCombo->currentIndex() == 1
        ? QStringLiteral("individual") : QStringLiteral("shared");
    emote[QStringLiteral("sharedMotionPath")] = m_ui->assetEdit->text().trimmed().isEmpty()
        ? QVariant() : QVariant(m_ui->assetEdit->text().trimmed());
    emote[QStringLiteral("speed")] = m_ui->speedSpin->value();
    auto root = emote.value(QStringLiteral("rootMotion")).toMap();
    const QStringList positionModes{QStringLiteral("original"), QStringLiteral("correctDiscontinuities"), QStringLiteral("inPlace")};
    const QStringList rotationModes{QStringLiteral("original"), QStringLiteral("correctDiscontinuities"), QStringLiteral("fixedOrientation")};
    root[QStringLiteral("position")] = positionModes.value(m_ui->axisCombo->currentIndex());
    root[QStringLiteral("rotation")] = rotationModes.value(m_ui->rootRotationCombo->currentIndex());
    root[QStringLiteral("detectCameraCuts")] = m_ui->detectCameraCuts->isChecked();
    root[QStringLiteral("detectMotionDiscontinuities")] = m_ui->detectMotionCuts->isChecked();
    root[QStringLiteral("lockX")] = m_ui->lockXCheck->isChecked();
    root[QStringLiteral("lockY")] = m_ui->lockYCheck->isChecked();
    root[QStringLiteral("lockZ")] = m_ui->lockZCheck->isChecked();
    emote[QStringLiteral("rootMotion")] = root;
    emote[QStringLiteral("endBehavior")] = m_ui->endBehaviorCombo->currentIndex() == 1
        ? QStringLiteral("holdFinalPose") : QStringLiteral("returnToIdle");
    emote[QStringLiteral("motionLoop")] = m_ui->motionLoopCheck->isChecked();

    emote[QStringLiteral("audioPath")] = m_ui->audioEdit->text().trimmed().isEmpty()
        ? QVariant() : QVariant(m_ui->audioEdit->text().trimmed());
    emote[QStringLiteral("audioOffsetMs")] = m_ui->audioOffset->value();
    emote[QStringLiteral("audioVolume")] = m_ui->emoteVolumeSlider->value() / 100.0;
    emote[QStringLiteral("durationSource")] = durationSourceFromIndex(m_ui->durationSourceCombo->currentIndex());
    emote[QStringLiteral("audioLoop")] = m_ui->audioLoopCheck->isChecked();

    emote[QStringLiteral("performerMode")] = m_ui->performerModeCombo->currentIndex() == 1
        ? QStringLiteral("fixedSlots") : QStringLiteral("automatic");
    emote[QStringLiteral("placementMode")] = m_ui->placementCombo->currentIndex() == 1
        ? QStringLiteral("manual") : QStringLiteral("automatic");
    emote[QStringLiteral("formation")] = presetKeyFromIndex(m_ui->formationCombo->currentIndex());
    emote[QStringLiteral("spacingPercent")] = m_ui->spacingSpin->value() * 100.0;

    emote[QStringLiteral("cameraEnabled")] = m_ui->cameraEnabledCheck->isChecked();
    emote[QStringLiteral("cameraMotionPath")] = m_ui->cameraMotionEdit->text().trimmed().isEmpty()
        ? QVariant() : QVariant(m_ui->cameraMotionEdit->text().trimmed());
    emote[QStringLiteral("cameraRigPath")] = m_ui->cameraRigEdit->text().trimmed().isEmpty()
        ? QVariant() : QVariant(m_ui->cameraRigEdit->text().trimmed());

    QVariantList slotDefs;
    for (int i = 0; i < m_ui->performersTable->rowCount(); ++i) {
        auto *labelItem = m_ui->performersTable->item(i, 0);
        auto *motionCombo = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(i, 2));
        auto *offsetItem = m_ui->performersTable->item(i, 3);
        auto *posItem = m_ui->performersTable->item(i, 4);
        auto *yawItem = m_ui->performersTable->item(i, 5);
        const QString sid = labelItem ? labelItem->data(Qt::UserRole).toString() : QString();
        const QString mPath = motionCombo ? motionCombo->currentData().toString() : QString();
        double ox = 0.0, oy = 0.0, oz = 0.0;
        if (posItem) parseVec3(posItem->text(), ox, oy, oz);
        slotDefs.append(QVariantMap{
            {QStringLiteral("id"), sid.isEmpty() ? QUuid::createUuid().toString(QUuid::WithoutBraces).left(8) : sid},
            {QStringLiteral("label"), labelItem ? labelItem->text() : QStringLiteral("Pos %1").arg(i)},
            {QStringLiteral("motionPath"), (mPath.isEmpty() || mPath == QStringLiteral("__browse__")) ? QVariant() : QVariant(mPath)},
            {QStringLiteral("timingOffsetMs"), offsetItem ? offsetItem->text().toInt() : 0},
            {QStringLiteral("preStart"), QStringLiteral("holdFirstPose")},
            {QStringLiteral("offsetX"), ox},
            {QStringLiteral("offsetY"), oy},
            {QStringLiteral("offsetZ"), oz},
            {QStringLiteral("yawDegrees"), yawItem ? yawItem->text().toDouble() : 0.0},
        });
    }
    emote[QStringLiteral("slots")] = slotDefs;
    m_bridge->saveEmote(emote);
}

void EmotesPage::syncPlaybackBar()
{
    const QVariantMap sess = currentSession();
    const bool hasSession = !sess.isEmpty() && !sess.value(QStringLiteral("previewOnly")).toBool();
    const bool playing = hasSession && sess.value(QStringLiteral("playing")).toBool();
    const double pos = hasSession ? m_bridge->sessionPosition(sess) : 0.0;
    const double dur = hasSession ? sess.value(QStringLiteral("durationSeconds")).toDouble() : 0.0;

    m_ui->seekSlider->setMaximum(qMax(1, qRound(dur * 1000.0)));
    m_ui->seekSlider->setEnabled(hasSession && dur > 0.0);
    if (!m_ui->seekSlider->isSliderDown()) {
        m_ui->seekSlider->setValue(qRound(pos * 1000.0));
        m_ui->timeLabel->setText(QStringLiteral("%1 / %2").arg(formatTime(pos), formatTime(dur)));
    }
    m_ui->playButton->setText(playing ? QStringLiteral("Pause") : QStringLiteral("Play"));
    m_ui->playButton->setIcon(DesktopIcon::icon(playing ? QStringLiteral("media-playback-pause") : QStringLiteral("media-playback-start")));
    m_ui->playButton->setEnabled(hasSession || !m_selectedEmoteId.isEmpty());
    m_ui->stopButton->setEnabled(hasSession);

    const double vol = m_bridge->globalEmoteVolume();
    m_ui->muteButton->setIcon(DesktopIcon::icon(vol <= 0.001 ? QStringLiteral("audio-volume-muted") : QStringLiteral("audio-volume-high")));
    if (!m_ui->volumeSlider->isSliderDown())
        m_ui->volumeSlider->setValue(qRound(vol * 100.0));
    refreshCameraSample();
}

void EmotesPage::onSearchChanged(const QString &text)
{
    m_searchText = text.trimmed();
    syncFromBridge();
}

void EmotesPage::onEmoteSelected(int row)
{
    if (m_updatingUi || row < 0)
        return;
    const auto *item = m_ui->emoteList->item(row);
    if (!item) return;
    m_selectedEmoteId = item->data(Qt::UserRole).toString();
    m_updatingUi = true;
    m_loadedEmote = findEmote(m_selectedEmoteId);
    loadEmoteIntoEditor(m_loadedEmote);
    rebuildCharactersList();
    updateModeVisibility();
    syncPlaybackBar();
    m_updatingUi = false;
    pushPreviewIfActive();
}

void EmotesPage::onDuplicateEmote()
{
    if (m_selectedEmoteId.isEmpty()) return;
    m_bridge->duplicateEmote(m_selectedEmoteId, [this](const QString &id) {
        if (!id.isEmpty()) {
            m_selectedEmoteId = id;
            syncFromBridge();
        }
    });
}

void EmotesPage::onDeleteEmote()
{
    if (m_selectedEmoteId.isEmpty()) return;
    const QVariantMap emote = findEmote(m_selectedEmoteId);
    if (QMessageBox::question(this, QStringLiteral("Delete Emote"),
            QStringLiteral("Delete '%1'? Motion and audio files on disk will not be removed.")
                .arg(emote.value(QStringLiteral("name")).toString())) != QMessageBox::Yes) {
        return;
    }
    const QString deletingId = m_selectedEmoteId;
    m_selectedEmoteId.clear();
    m_bridge->deleteEmote(deletingId);
}

void EmotesPage::onImportManifest()
{
    const QString file = QFileDialog::getOpenFileName(
        this, QStringLiteral("Import Emote Manifest"), QString(),
        QStringLiteral("Emote Manifest (*.dcemote.json *.json)"));
    if (file.isEmpty()) return;
    QFile f(file);
    if (!f.open(QIODevice::ReadOnly)) return;
    m_bridge->importEmoteManifest(QString::fromUtf8(f.readAll()), [this](const QString &id) {
        if (!id.isEmpty()) {
            m_selectedEmoteId = id;
            syncFromBridge();
        }
    });
}

void EmotesPage::onImportFolder()
{
    const QString dir = QFileDialog::getExistingDirectory(
        this, QStringLiteral("Select Emote Folder (e.g. Umapyoi Legend/motion)"));
    if (dir.isEmpty()) return;
    m_bridge->importEmoteFolder(dir, [this](const QString &id) {
        if (!id.isEmpty()) {
            m_selectedEmoteId = id;
            syncFromBridge();
        }
    });
}

void EmotesPage::onImportMotionFile()
{
    const QString file = QFileDialog::getOpenFileName(
        this, QStringLiteral("Import Motion File"), QString(), motionFilter());
    if (file.isEmpty()) return;
    const QString name = QFileInfo(file).completeBaseName();
    m_bridge->createEmote(name, file, [this](const QString &id) {
        if (!id.isEmpty()) {
            m_selectedEmoteId = id;
            syncFromBridge();
        }
    });
}

void EmotesPage::onExportEmote()
{
    if (m_selectedEmoteId.isEmpty()) return;
    const QVariantMap emote = findEmote(m_selectedEmoteId);
    const QString defaultName = emote.value(QStringLiteral("name")).toString() + QStringLiteral(".dcemote.json");
    const QString dest = QFileDialog::getSaveFileName(
        this, QStringLiteral("Export Emote Manifest"), defaultName,
        QStringLiteral("Emote Manifest (*.dcemote.json)"));
    if (dest.isEmpty()) return;
    m_bridge->exportEmoteManifest(m_selectedEmoteId, [dest](const QString &json) {
        QFile f(dest);
        if (f.open(QIODevice::WriteOnly | QIODevice::Truncate))
            f.write(json.toUtf8());
    });
}

void EmotesPage::onRelinkAssets()
{
    if (m_selectedEmoteId.isEmpty()) return;
    const QVariantMap st = m_bridge->emoteAssetStatuses().value(m_selectedEmoteId).toMap();
    if (st.value(QStringLiteral("missingMotion")).toBool()) {
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Relink Missing Motion"), QString(), motionFilter());
        if (!file.isEmpty())
            m_bridge->relinkEmoteMotion(m_selectedEmoteId, QString(), file);
    }
    if (st.value(QStringLiteral("missingAudio")).toBool()) {
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Relink Missing Audio"), QString(),
            QStringLiteral("Audio files (*.wav *.mp3 *.ogg *.flac)"));
        if (!file.isEmpty())
            m_bridge->relinkEmoteAudio(m_selectedEmoteId, file);
    }
    for (const auto &slotVar : st.value(QStringLiteral("missingSlotMotions")).toList()) {
        const QString slotId = slotVar.toString();
        const QString file = QFileDialog::getOpenFileName(
            this, QStringLiteral("Relink Slot Motion (%1)").arg(slotId), QString(), motionFilter());
        if (!file.isEmpty())
            m_bridge->relinkEmoteMotion(m_selectedEmoteId, slotId, file);
    }
}

void EmotesPage::onPlayPauseClicked()
{
    const QVariantMap sess = currentSession();
    if (!sess.isEmpty() && !sess.value(QStringLiteral("previewOnly")).toBool()) {
        const QString sid = sess.value(QStringLiteral("sessionId")).toString();
        if (sess.value(QStringLiteral("playing")).toBool())
            m_bridge->pauseSession(sid);
        else
            m_bridge->resumeSession(sid);
        return;
    }

    if (m_selectedEmoteId.isEmpty()) return;
    QVariantMap slotAssignments;
    const QStringList targets = selectedPerformers(slotAssignments);
    if (targets.isEmpty())
        return;
    const QString placementMode = m_ui->placementCombo->currentIndex() == 1
        ? QStringLiteral("manual") : QStringLiteral("automatic");
    m_bridge->startPerformance(m_selectedEmoteId, targets, slotAssignments, placementMode);
}

QStringList EmotesPage::selectedPerformers(QVariantMap &slotAssignments) const
{
    QStringList targets;
    const bool fixed = m_ui->performerModeCombo->currentIndex() == 1;
    if (fixed) {
        for (int i = 0; i < m_ui->performersTable->rowCount(); ++i) {
            auto *labelItem = m_ui->performersTable->item(i, 0);
            auto *combo = qobject_cast<QComboBox *>(m_ui->performersTable->cellWidget(i, 1));
            if (!labelItem || !combo) continue;
            const QString cid = combo->currentData().toString();
            if (cid.isEmpty() || targets.contains(cid) || m_bridge->isCompanionSitting(cid)) continue;
            targets << cid;
            slotAssignments[cid] = labelItem->data(Qt::UserRole).toString();
        }
    } else {
        for (const auto &entry : m_bridge->companions()) {
            const QVariantMap cm = entry.toMap();
            const QString cid = cm.value(QStringLiteral("id")).toString();
            if (cm.value(QStringLiteral("enabled")).toBool()
                && m_checkedCharacterIds.contains(cid)
                && !m_bridge->isCompanionSitting(cid)) {
                targets << cid;
            }
        }
    }
    return targets;
}

void EmotesPage::syncLivePerformers()
{
    const QVariantMap session = currentSession();
    const QString id = session.value(QStringLiteral("sessionId")).toString();
    if (id.isEmpty())
        return;
    QVariantMap slotsByCharacter;
    const QStringList performers = selectedPerformers(slotsByCharacter);
    m_bridge->setSessionPerformers(id, performers, slotsByCharacter);
}

void EmotesPage::onStopClicked()
{
    const QVariantMap sess = currentSession();
    if (!sess.isEmpty())
        m_bridge->stopSession(sess.value(QStringLiteral("sessionId")).toString());
    // Reset target on Stop: restore editor preview if open & enabled, otherwise idle.
    pushPreviewIfActive();
}

void EmotesPage::onAddSlot()
{
    if (m_selectedEmoteId.isEmpty()) return;
    const int row = m_ui->performersTable->rowCount();
    m_updatingUi = true;
    m_ui->performersTable->insertRow(row);
    auto *labelItem = new QTableWidgetItem(makeGripIcon(), QStringLiteral("Pos %1").arg(row));
    labelItem->setData(Qt::UserRole, QUuid::createUuid().toString(QUuid::WithoutBraces).left(8));
    labelItem->setFlags(labelItem->flags() & ~Qt::ItemIsEditable);
    labelItem->setToolTip(QStringLiteral("Drag row to reorder"));
    m_ui->performersTable->setItem(row, 0, labelItem);
    m_ui->performersTable->setCellWidget(row, 1, makeCharacterCombo(QString()));
    m_ui->performersTable->setCellWidget(row, 2, makeMotionCombo(QString()));
    m_ui->performersTable->setItem(row, 3, new QTableWidgetItem(QStringLiteral("0")));
    m_ui->performersTable->setItem(row, 4, new QTableWidgetItem(QStringLiteral("0.00, 0.00, 0.00")));
    m_ui->performersTable->setItem(row, 5, new QTableWidgetItem(QStringLiteral("0.0")));
    m_updatingUi = false;
    saveEditorToEmote();
    pushPreviewIfActive();
}

void EmotesPage::onRemoveSlot()
{
    const int row = m_ui->performersTable->currentRow();
    if (row < 0) return;
    m_ui->performersTable->removeRow(row);
    saveEditorToEmote();
    syncLivePerformers();
    pushPreviewIfActive();
}

QVariantMap EmotesPage::findEmote(const QString &id) const
{
    for (const auto &entry : m_bridge->emotes()) {
        const QVariantMap e = entry.toMap();
        if (e.value(QStringLiteral("id")).toString() == id)
            return e;
    }
    return {};
}

QVariantMap EmotesPage::currentSession() const
{
    const QVariantList sessions = m_bridge->danceSessions();
    if (!m_selectedEmoteId.isEmpty()) {
        for (const auto &entry : sessions) {
            const QVariantMap s = entry.toMap();
            if (s.value(QStringLiteral("emoteId")).toString() == m_selectedEmoteId)
                return s;
        }
        return {};
    }
    return sessions.isEmpty() ? QVariantMap{} : sessions.first().toMap();
}

QString EmotesPage::motionFilter() const
{
    return QStringLiteral("Supported Motions (*.vrma *.dcmotion *.vmd *.anim)");
}

QString EmotesPage::formatTime(double seconds) const
{
    const int total = qMax(0, static_cast<int>(seconds));
    return QStringLiteral("%1:%2").arg(total / 60).arg(total % 60, 2, 10, QLatin1Char('0'));
}
