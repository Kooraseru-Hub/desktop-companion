#include "RadialWidget.h"
#include "DesktopIcon.h"

#include <QApplication>
#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QProcessEnvironment>
#include <QPushButton>
#include <QRegion>
#include <QToolButton>
#include <QVBoxLayout>
#include <QWheelEvent>
#include <QtMath>
#include <QWindow>
#include <cmath>
#ifdef Q_OS_LINUX
#include <unistd.h>
#endif
#ifdef HAVE_LAYER_SHELL_QT
#include <LayerShellQt/Window>
#endif

RadialWidget::RadialWidget(RuntimeBridge *bridge,
                           const QString &targetCharacterId,
                           bool hasAnchor,
                           const QPoint &anchor,
                           bool followStdin,
                           QWidget *parent)
    : QWidget(parent)
    , m_bridge(bridge)
    , m_targetCharacterId(targetCharacterId)
    , m_overlayMode(!targetCharacterId.isEmpty())
{
    setWindowTitle(QStringLiteral("Desktop Companion: Radial Menu"));
    setWindowFlags(Qt::Window | Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint);
    setAttribute(Qt::WA_TranslucentBackground, true);
    setMouseTracking(true);
    setFocusPolicy(Qt::StrongFocus);
    resize(600, 540);
    if (m_overlayMode)
        configureOverlaySurface(anchor, hasAnchor);
    else if (hasAnchor)
        move(anchor.x() - width() / 2, anchor.y() - (height() - 48) / 2);

    const auto navigationButton = [](QWidget *parent, Qt::ArrowType arrow, const QString &description) {
        auto *button = new QToolButton(parent);
        button->setArrowType(arrow);
        button->setAccessibleName(description);
        button->setToolTip(description);
        button->adjustSize();
        return button;
    };
    m_leftSideBtn = navigationButton(this, Qt::LeftArrow, QStringLiteral("Previous (Q)"));
    connect(m_leftSideBtn, &QToolButton::clicked, this, &RadialWidget::pageLeft);
    m_rightSideBtn = navigationButton(this, Qt::RightArrow, QStringLiteral("Next (E)"));
    connect(m_rightSideBtn, &QToolButton::clicked, this, &RadialWidget::pageRight);

    m_hudBar = new QWidget(this);
    m_hudBar->setAutoFillBackground(true);
    auto *hudLayout = new QHBoxLayout(m_hudBar);

    m_statusLabel = new QLabel(m_bridge->runtimeStatusText(), m_hudBar);

    m_prevPageBtn = navigationButton(m_hudBar, Qt::LeftArrow, QStringLiteral("Previous page"));
    connect(m_prevPageBtn, &QToolButton::clicked, this, [this] {
        if (m_currentPage > 0) {
            --m_currentPage;
            rebuildItems();
        }
    });

    m_pageLabel = new QLabel(m_hudBar);

    m_nextPageBtn = navigationButton(m_hudBar, Qt::RightArrow, QStringLiteral("Next page"));
    connect(m_nextPageBtn, &QToolButton::clicked, this, [this] {
        if (m_currentPage + 1 < totalPages()) {
            ++m_currentPage;
            rebuildItems();
        }
    });

    m_maskCheck = new QCheckBox(QStringLiteral("Donut mask"), m_hudBar);
    connect(m_maskCheck, &QCheckBox::toggled, this, [this](bool checked) {
        m_donutMaskEnabled = checked;
        updateInputMask();
    });

    auto *toggleBtn = new QPushButton(QStringLiteral("Toggle"), m_hudBar);
    connect(toggleBtn, &QPushButton::clicked, this, [this] {
        setRadialOpen(!m_radialOpen);
    });

    auto *closeBtn = new QPushButton(QStringLiteral("Close"), m_hudBar);
    connect(closeBtn, &QPushButton::clicked, qApp, &QApplication::quit);

    hudLayout->addWidget(m_statusLabel, 1);
    hudLayout->addWidget(m_prevPageBtn);
    hudLayout->addWidget(m_pageLabel);
    hudLayout->addWidget(m_nextPageBtn);
    hudLayout->addWidget(m_maskCheck);
    hudLayout->addWidget(toggleBtn);
    hudLayout->addWidget(closeBtn);

    m_anim.setDuration(220);
    m_anim.setEasingCurve(QEasingCurve::OutBack);
    connect(&m_anim, &QVariantAnimation::valueChanged, this, [this](const QVariant &v) {
        m_progress = v.toReal();
        update();
        updateInputMask();
    });

    connect(&m_vrmProcess, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished), this,
            [this](int exitCode, QProcess::ExitStatus) {
        const QString err = QString::fromUtf8(m_vrmProcess.readAllStandardError()).trimmed();
        if (exitCode != 0) {
            m_statusLabel->setText(QStringLiteral("Renderer unavailable"));
            m_statusLabel->setToolTip(err);
        }
    });

    connect(m_bridge, &RuntimeBridge::stateChanged, this, [this] {
        if (!m_vrmLaunchAttempted && m_bridge->runtimeAvailable())
            launchVrmModel();
        rebuildItems();
    });
    connect(m_bridge, &RuntimeBridge::emoteChanged, this, &RadialWidget::rebuildItems);
    connect(m_bridge, &RuntimeBridge::busyChanged, this, [this] {
        if (!m_bridge->busy() && m_closeAfterRequest)
            qApp->quit();
    });

    if (m_overlayMode) {
        m_hudBar->setVisible(false);
        m_donutMaskEnabled = true;
    }

#ifdef Q_OS_LINUX
    if (followStdin) {
        m_stdinNotifier = new QSocketNotifier(STDIN_FILENO, QSocketNotifier::Read, this);
        connect(m_stdinNotifier, &QSocketNotifier::activated, this, [this] {
            char buf[256];
            const ssize_t n = ::read(STDIN_FILENO, buf, sizeof(buf));
            if (n <= 0) {
                m_stdinNotifier->setEnabled(false);
                if (m_overlayMode)
                    qApp->quit();
                return;
            }
            m_stdinBuffer.append(buf, static_cast<int>(n));
            int nl = -1;
            QByteArray lastLine;
            while ((nl = m_stdinBuffer.indexOf('\n')) >= 0) {
                lastLine = m_stdinBuffer.left(nl).trimmed();
                m_stdinBuffer.remove(0, nl + 1);
            }
            if (!lastLine.isEmpty()) {
                const QList<QByteArray> parts = lastLine.split(' ');
                if (parts.size() == 2) {
                    bool okX = false, okY = false;
                    const int cx = parts[0].toInt(&okX);
                    const int cy = parts[1].toInt(&okY);
                    if (okX && okY)
                        moveOverlayTo(cx, cy);
                }
            }
        });
    }
#else
    Q_UNUSED(followStdin);
#endif

    rebuildItems();
    if (!m_overlayMode && m_bridge->runtimeAvailable())
        launchVrmModel();
}

RadialWidget::~RadialWidget()
{
    if (m_vrmProcess.state() != QProcess::NotRunning) {
        m_vrmProcess.terminate();
        if (!m_vrmProcess.waitForFinished(1500))
            m_vrmProcess.kill();
    }
}

void RadialWidget::configureOverlaySurface(const QPoint &anchor, bool hasAnchor)
{
#ifdef HAVE_LAYER_SHELL_QT
    if (QGuiApplication::platformName().contains(QStringLiteral("wayland"))) {
        winId();
        if (QWindow *win = windowHandle()) {
            if (auto *ls = LayerShellQt::Window::get(win)) {
                ls->setLayer(LayerShellQt::Window::LayerOverlay);
                ls->setAnchors(LayerShellQt::Window::Anchors(
                    LayerShellQt::Window::AnchorTop | LayerShellQt::Window::AnchorLeft));
                ls->setExclusiveZone(-1);
                ls->setKeyboardInteractivity(LayerShellQt::Window::KeyboardInteractivityOnDemand);
                ls->setScope(QStringLiteral("desktop-companion-radial"));
            }
        }
    }
#endif
    if (hasAnchor)
        moveOverlayTo(anchor.x(), anchor.y());
}

void RadialWidget::moveOverlayTo(int cx, int cy)
{
    const int left = cx - width() / 2;
    const int top = cy - (height() - 48) / 2;

#ifdef HAVE_LAYER_SHELL_QT
    if (m_overlayMode && QGuiApplication::platformName().contains(QStringLiteral("wayland"))) {
        if (QWindow *win = windowHandle()) {
            if (auto *ls = LayerShellQt::Window::get(win)) {
                ls->setMargins(QMargins(left, top, 0, 0));
                win->requestUpdate();
                return;
            }
        }
    }
#endif
    move(left, top);
}

void RadialWidget::launchVrmModel()
{
    if (qEnvironmentVariableIsSet("QT_QPA_PLATFORM") && qgetenv("QT_QPA_PLATFORM") == "offscreen")
        return;

    m_vrmLaunchAttempted = true;
    QString runtime = QProcessEnvironment::systemEnvironment().value(QStringLiteral("DESKTOP_COMPANION_RUNTIME"));
    const QDir appDir(QCoreApplication::applicationDirPath());
    if (runtime.isEmpty())
        runtime = QDir::cleanPath(appDir.filePath(QStringLiteral("../../cargo/release/desktop-companion")));

    if (!QFileInfo::exists(runtime)) {
        m_statusLabel->setText(QStringLiteral("Runtime not found"));
        return;
    }

    // Prefer the user's configured companion via --managed-renderer <id>
    QString targetId;
    QString targetName;
    for (const auto &entry : m_bridge->companions()) {
        const QVariantMap c = entry.toMap();
        const QString model = c.value(QStringLiteral("model")).toString();
        if (QFileInfo::exists(model)) {
            if (c.value(QStringLiteral("enabled")).toBool() || targetId.isEmpty()) {
                targetId = c.value(QStringLiteral("id")).toString();
                targetName = c.value(QStringLiteral("name")).toString();
                if (c.value(QStringLiteral("enabled")).toBool())
                    break;
            }
        }
    }

    if (!targetId.isEmpty()) {
        m_vrmProcess.start(runtime, {QStringLiteral("--managed-renderer"), targetId});
        if (m_vrmProcess.waitForStarted(1000))
            m_statusLabel->setText(QStringLiteral("%1 (live)").arg(targetName));
        return;
    }

    const QString fallbackModel = QDir::cleanPath(appDir.filePath(QStringLiteral("../../../../content/workshop/characters/demo.vrm")));
    if (QFileInfo::exists(fallbackModel)) {
        m_vrmProcess.start(runtime, {QStringLiteral("--model"), fallbackModel});
        if (m_vrmProcess.waitForStarted(1000))
            m_statusLabel->setText(QStringLiteral("demo.vrm (live)"));
    }
}

void RadialWidget::pageLeft()
{
    const int pages = totalPages();
    if (pages > 1) {
        m_currentPage = (m_currentPage - 1 + pages) % pages;
        rebuildItems();
        return;
    }
    if (!m_bridge->runtimeAvailable()) {
        setSubmenu(QStringLiteral("root"));
        return;
    }
    if (m_submenu == QStringLiteral("emotes"))
        setSubmenu(QStringLiteral("root"));
    else if (m_submenu == QStringLiteral("actions"))
        setSubmenu(QStringLiteral("emotes"));
    else
        setSubmenu(QStringLiteral("actions"));
}

void RadialWidget::pageRight()
{
    const int pages = totalPages();
    if (pages > 1) {
        m_currentPage = (m_currentPage + 1) % pages;
        rebuildItems();
        return;
    }
    if (!m_bridge->runtimeAvailable()) {
        setSubmenu(QStringLiteral("root"));
        return;
    }
    if (m_submenu == QStringLiteral("root"))
        setSubmenu(QStringLiteral("emotes"));
    else if (m_submenu == QStringLiteral("emotes"))
        setSubmenu(QStringLiteral("actions"));
    else
        setSubmenu(QStringLiteral("root"));
}

void RadialWidget::setRadialOpen(bool open)
{
    m_radialOpen = open;
    m_leftSideBtn->setVisible(open);
    m_rightSideBtn->setVisible(open);
    m_anim.stop();
    m_anim.setEasingCurve(open ? QEasingCurve::OutBack : QEasingCurve::InCubic);
    m_anim.setStartValue(m_progress);
    m_anim.setEndValue(open ? 1.0 : 0.0);
    m_anim.start();
}

void RadialWidget::setSubmenu(const QString &submenu)
{
    m_submenu = submenu;
    m_currentPage = 0;
    m_hoveredSector = -1;
    setToolTip({});
    rebuildItems();
}

QVariantMap RadialWidget::targetCharacter() const
{
    for (const QVariant &entry : m_bridge->companions()) {
        const QVariantMap character = entry.toMap();
        if (m_targetCharacterId.isEmpty() || character.value(QStringLiteral("id")).toString() == m_targetCharacterId)
            return character;
    }
    return {};
}

QString RadialWidget::managementExecutable() const
{
    const QDir directory(QCoreApplication::applicationDirPath());
#ifdef Q_OS_WIN
    const QString suffix = QStringLiteral(".exe");
#else
    const QString suffix;
#endif
    for (const QString &relative : {QStringLiteral("desktop-companion-management"), QStringLiteral("../app/desktop-companion-management")}) {
        const QFileInfo candidate(directory.filePath(relative + suffix));
        if (candidate.isFile() && candidate.isExecutable())
            return candidate.absoluteFilePath();
    }
    return {};
}

void RadialWidget::rebuildItems()
{
    m_allItems.clear();
    const QVariantMap character = targetCharacter();
    const bool connected = m_bridge->runtimeAvailable();
    const bool hasTarget = connected && !character.isEmpty();
    const bool active = hasTarget && character.value(QStringLiteral("enabled")).toBool();
    if (m_submenu == QStringLiteral("emotes")) {
        m_allItems.push_back({QStringLiteral("back"), QStringLiteral("Back"), QStringLiteral("go-previous")});
        if (active) {
            for (const QVariant &entry : m_bridge->emotes()) {
                const QVariantMap emote = entry.toMap();
                m_allItems.push_back({
                    QStringLiteral("emote:") + emote.value(QStringLiteral("id")).toString(),
                    emote.value(QStringLiteral("name")).toString(),
                    QStringLiteral("audio-x-generic"),
                });
            }
        }
    } else if (m_submenu == QStringLiteral("actions")) {
        m_allItems.push_back({QStringLiteral("back"), QStringLiteral("Back"), QStringLiteral("go-previous")});
        if (hasTarget) {
            const auto settings = character.value(QStringLiteral("settings")).toMap();
            m_allItems.push_back({QStringLiteral("lookCursor"),
                settings.value(QStringLiteral("followCursor")).toBool() ? QStringLiteral("Stop gaze") : QStringLiteral("Gaze"),
                QStringLiteral("video-display")});
            if (active)
                m_allItems.push_back({QStringLiteral("resetPosition"), QStringLiteral("Reset Pos"), QStringLiteral("edit-undo")});
            if (settings.value(QStringLiteral("behaviorProfile")).toString() != QStringLiteral("stationary"))
                m_allItems.push_back({QStringLiteral("wander"),
                    settings.value(QStringLiteral("behavior")).toString() == QStringLiteral("roam")
                        ? QStringLiteral("Stop wandering") : QStringLiteral("Wander"), QStringLiteral("system-users")});
        }
    } else {
        if (active && !m_bridge->emotes().isEmpty())
            m_allItems.push_back({QStringLiteral("submenu:emotes"), QStringLiteral("Emotes"), QStringLiteral("audio-x-generic")});
        if (hasTarget)
            m_allItems.push_back({QStringLiteral("submenu:actions"), QStringLiteral("Actions"), QStringLiteral("media-playback-start")});
        if (connected)
            m_allItems.push_back({QStringLiteral("environment"), QStringLiteral("Space"), QStringLiteral("video-display")});
        if (!managementExecutable().isEmpty())
            m_allItems.push_back({QStringLiteral("configure"), QStringLiteral("Config"), QStringLiteral("configure")});
        if (active)
            m_allItems.push_back({QStringLiteral("resetPosition"), QStringLiteral("Reset"), QStringLiteral("edit-undo")});
        m_allItems.push_back({QStringLiteral("close"), QStringLiteral("Close"), QStringLiteral("media-playback-stop")});
    }
    m_currentPage = qMin(m_currentPage, totalPages() - 1);
    if (m_hoveredSector >= static_cast<int>(currentPageItems().size()))
        m_hoveredSector = -1;

    const int pages = totalPages();
    const bool paged = pages > 1;
    m_prevPageBtn->setVisible(paged);
    m_pageLabel->setVisible(paged);
    m_nextPageBtn->setVisible(paged);
    if (paged) {
        m_pageLabel->setText(QStringLiteral("Set %1 of %2").arg(m_currentPage + 1).arg(pages));
        m_prevPageBtn->setEnabled(m_currentPage > 0);
        m_nextPageBtn->setEnabled(m_currentPage + 1 < pages);
    }

    update();
}

int RadialWidget::totalPages() const
{
    return qMax(1, static_cast<int>(std::ceil(static_cast<double>(m_allItems.size()) / kMaxPerPage)));
}

std::vector<RadialWidget::SectorItem> RadialWidget::currentPageItems() const
{
    const size_t start = static_cast<size_t>(m_currentPage) * kMaxPerPage;
    if (start >= m_allItems.size())
        return {};
    const size_t end = qMin(m_allItems.size(), start + kMaxPerPage);
    return std::vector<SectorItem>(m_allItems.begin() + start, m_allItems.begin() + end);
}

int RadialWidget::hitTestSector(const QPointF &pos) const
{
    if (!m_radialOpen || m_progress < 0.2)
        return -1;

    const QPointF center(width() / 2.0, (height() - 48) / 2.0);
    const qreal dx = pos.x() - center.x();
    const qreal dy = pos.y() - center.y();
    const qreal dist = std::hypot(dx, dy);

    const qreal rIn = m_innerRadius * m_progress;
    const qreal rOut = m_outerRadius * m_progress;
    if (dist < rIn || dist > rOut)
        return -1;

    const auto items = currentPageItems();
    if (items.empty())
        return -1;

    const qreal sweep = 360.0 / static_cast<qreal>(items.size());
    const qreal deg = qRadiansToDegrees(std::atan2(dy, dx));
    const qreal start0 = -90.0 - sweep / 2.0;
    const qreal rel = std::fmod(std::fmod(deg - start0, 360.0) + 360.0, 360.0);
    return qMin(static_cast<int>(items.size()) - 1, static_cast<int>(rel / sweep));
}

void RadialWidget::triggerSector(int index)
{
    const auto items = currentPageItems();
    if (index < 0 || index >= static_cast<int>(items.size()))
        return;

    const SectorItem &item = items[static_cast<size_t>(index)];
    if (item.id == QStringLiteral("back")) {
        setSubmenu(QStringLiteral("root"));
        return;
    }
    if (item.id == QStringLiteral("submenu:emotes")) {
        setSubmenu(QStringLiteral("emotes"));
        return;
    }
    if (item.id == QStringLiteral("submenu:actions")) {
        setSubmenu(QStringLiteral("actions"));
        return;
    }
    if (item.id == QStringLiteral("close")) {
        if (m_overlayMode)
            qApp->quit();
        else
            setRadialOpen(false);
        return;
    }
    if (item.id == QStringLiteral("configure")) {
        const QString executable = managementExecutable();
        if (executable.isEmpty() || !QProcess::startDetached(executable, {})) {
            m_statusLabel->setText(QStringLiteral("Could not open Desktop Companion."));
            return;
        }
        if (m_overlayMode)
            qApp->quit();
        return;
    }

    if (!m_bridge->runtimeAvailable() || m_bridge->busy())
        return;
    const QVariantMap character = targetCharacter();
    const QString id = character.value(QStringLiteral("id")).toString();
    const QVariantMap settings = character.value(QStringLiteral("settings")).toMap();
    if (item.id == QStringLiteral("environment")) {
        if (!m_bridge->pickWanderArea())
            return;
    } else if (id.isEmpty()) {
        return;
    } else if (item.id.startsWith(QStringLiteral("emote:"))) {
        m_bridge->startPerformance(item.id.mid(6), {id}, {});
    } else if (item.id == QStringLiteral("resetPosition")) {
        m_bridge->resetCharacterPosition(id);
    } else if (item.id == QStringLiteral("lookCursor")) {
        m_bridge->updateCharacterSettings(id, {{QStringLiteral("followCursor"),
                                                !settings.value(QStringLiteral("followCursor")).toBool()}});
    } else if (item.id == QStringLiteral("wander")) {
        const bool roaming = settings.value(QStringLiteral("behavior")).toString() == QStringLiteral("roam");
        m_bridge->updateCharacterSettings(id, {{QStringLiteral("behavior"),
                                                roaming ? QStringLiteral("idle") : QStringLiteral("roam")}});
    }
    if (m_overlayMode) {
        m_closeAfterRequest = m_bridge->busy();
        if (m_closeAfterRequest)
            hide();
        else
            qApp->quit();
    }
}

void RadialWidget::paintEvent(QPaintEvent *event)
{
    Q_UNUSED(event);
    if (m_progress <= 0.01)
        return;

    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);

    const auto items = currentPageItems();
    const int total = static_cast<int>(items.size());
    if (total <= 0)
        return;

    const QPointF center(width() / 2.0, (height() - 48) / 2.0);
    const qreal rIn = m_innerRadius * m_progress;
    const qreal rOut = m_outerRadius * m_progress;
    const qreal sweepDeg = 360.0 / static_cast<qreal>(total);

    const QPalette pal = palette();
    QColor baseFill = pal.window().color().darker(145);
    baseFill.setAlpha(235);
    QColor hoverFill = pal.highlight().color();
    hoverFill.setAlpha(230);
    QColor borderCol = pal.mid().color();
    borderCol.setAlpha(200);
    const QColor normalText = pal.windowText().color();
    const QColor hoverText = pal.highlightedText().color();

    const QRectF outerRect(center.x() - rOut, center.y() - rOut, rOut * 2.0, rOut * 2.0);
    const QRectF innerRect(center.x() - rIn, center.y() - rIn, rIn * 2.0, rIn * 2.0);

    for (int i = 0; i < total; ++i) {
        const qreal startDeg = -90.0 - sweepDeg / 2.0 + i * sweepDeg;
        const qreal qtStart = -startDeg; // QPainter angles are counter-clockwise
        const qreal qtSweep = -sweepDeg;

        QPainterPath path;
        const qreal startRad = qDegreesToRadians(startDeg);
        path.moveTo(center.x() + std::cos(startRad) * rOut, center.y() + std::sin(startRad) * rOut);
        path.arcTo(outerRect, qtStart, qtSweep);
        path.arcTo(innerRect, qtStart + qtSweep, -qtSweep);
        path.closeSubpath();

        const bool hovered = (i == m_hoveredSector);
        p.setPen(QPen(hovered ? pal.highlight().color() : borderCol, 1.5));
        p.setBrush(hovered ? hoverFill : baseFill);
        p.drawPath(path);

        // Icon + label at midpoint of sector (matching text color!)
        const qreal midRad = qDegreesToRadians(startDeg + sweepDeg / 2.0);
        const qreal midR = (rIn + rOut) / 2.0;
        const QPointF pt(center.x() + std::cos(midRad) * midR, center.y() + std::sin(midRad) * midR);

        const QColor fg = hovered ? hoverText : normalText;
        const QPixmap iconPm = DesktopIcon::icon(items[static_cast<size_t>(i)].icon).pixmap(18, 18);
        p.drawPixmap(QPointF(pt.x() - 9.0, pt.y() - 18.0), iconPm);

        p.setPen(fg);
        const QFontMetrics metrics(p.font());
        const qreal labelWidth = qMax(1.0, rOut - rIn - 10.0);
        const QString label = metrics.elidedText(items[static_cast<size_t>(i)].label, Qt::ElideRight, qFloor(labelWidth));
        p.drawText(QRectF(pt.x() - labelWidth / 2.0, pt.y() + 3.0, labelWidth, metrics.lineSpacing()),
                   Qt::AlignHCenter | Qt::AlignVCenter, label);
    }
}

void RadialWidget::mouseMoveEvent(QMouseEvent *event)
{
    if (m_dragging) {
        move(event->globalPosition().toPoint() - m_dragOffset);
        return;
    }
    const int hit = hitTestSector(event->position());
    if (hit != m_hoveredSector) {
        m_hoveredSector = hit;
        const auto items = currentPageItems();
        setToolTip(hit >= 0 && hit < static_cast<int>(items.size()) ? items[static_cast<size_t>(hit)].label : QString());
        setCursor(hit >= 0 ? Qt::PointingHandCursor : Qt::ArrowCursor);
        update();
    }
}

void RadialWidget::mousePressEvent(QMouseEvent *event)
{
    if (event->button() == Qt::RightButton) {
        if (m_submenu != QStringLiteral("root"))
            setSubmenu(QStringLiteral("root"));
        else if (m_overlayMode)
            qApp->quit();
        else
            setRadialOpen(!m_radialOpen);
        return;
    }

    if (event->button() == Qt::LeftButton) {
        const int hit = hitTestSector(event->position());
        if (hit >= 0) {
            triggerSector(hit);
        } else {
            m_dragging = true;
            m_dragOffset = event->globalPosition().toPoint() - frameGeometry().topLeft();
        }
    }
}

void RadialWidget::mouseReleaseEvent(QMouseEvent *event)
{
    if (event->button() == Qt::LeftButton)
        m_dragging = false;
}

void RadialWidget::wheelEvent(QWheelEvent *event)
{
    const int pages = totalPages();
    if (pages <= 1)
        return;
    if (event->angleDelta().y() < 0)
        m_currentPage = (m_currentPage + 1) % pages;
    else if (event->angleDelta().y() > 0)
        m_currentPage = (m_currentPage - 1 + pages) % pages;
    rebuildItems();
}

void RadialWidget::keyPressEvent(QKeyEvent *event)
{
    if (event->key() == Qt::Key_Q) {
        pageLeft();
        return;
    }
    if (event->key() == Qt::Key_E) {
        pageRight();
        return;
    }
    if (event->key() == Qt::Key_Escape) {
        if (m_submenu != QStringLiteral("root"))
            setSubmenu(QStringLiteral("root"));
        else if (m_overlayMode)
            qApp->quit();
        else
            setRadialOpen(false);
        return;
    }
    QWidget::keyPressEvent(event);
}

void RadialWidget::leaveEvent(QEvent *event)
{
    Q_UNUSED(event);
    if (m_hoveredSector != -1) {
        m_hoveredSector = -1;
        update();
    }
}

void RadialWidget::resizeEvent(QResizeEvent *event)
{
    Q_UNUSED(event);
    const int cx = width() / 2;
    const int cy = (height() - 48) / 2;
    const int sideOffset = qRound(m_outerRadius) + 14;
    m_leftSideBtn->move(cx - sideOffset - m_leftSideBtn->width(), cy - m_leftSideBtn->height() / 2);
    m_rightSideBtn->move(cx + sideOffset, cy - m_rightSideBtn->height() / 2);

    const int hudW = qMin(width() - 24, 520);
    const int hudHeight = m_hudBar->sizeHint().height();
    m_hudBar->setGeometry((width() - hudW) / 2, height() - hudHeight, hudW, hudHeight);
    updateInputMask();
}

void RadialWidget::updateInputMask()
{
    if (!m_donutMaskEnabled) {
        clearMask();
        return;
    }

    QRegion mask;
    if (m_radialOpen && m_progress > 0.2) {
        const QPoint center(width() / 2, (height() - 48) / 2);
        const int rOut = qRound(m_outerRadius * m_progress) + 2;
        const int rIn = qRound(m_innerRadius * m_progress) - 2;
        const QRegion outer(center.x() - rOut, center.y() - rOut, rOut * 2, rOut * 2, QRegion::Ellipse);
        const QRegion inner(center.x() - rIn, center.y() - rIn, rIn * 2, rIn * 2, QRegion::Ellipse);
        mask = mask.united(outer.subtracted(inner));
        mask = mask.united(m_leftSideBtn->geometry());
        mask = mask.united(m_rightSideBtn->geometry());
    }
    mask = mask.united(m_hudBar->geometry());
    setMask(mask);
}
