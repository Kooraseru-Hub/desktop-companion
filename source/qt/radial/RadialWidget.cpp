#include "RadialWidget.h"
#include "LucideIcon.h"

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
#include <QRegion>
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

    // Q / E left & right side buttons flanking the radial ring
    m_leftSideBtn = new QPushButton(QStringLiteral("Q"), this);
    m_leftSideBtn->setFixedSize(34, 34);
    m_leftSideBtn->setToolTip(QStringLiteral("Previous (Q)"));
    connect(m_leftSideBtn, &QPushButton::clicked, this, &RadialWidget::pageLeft);

    m_rightSideBtn = new QPushButton(QStringLiteral("E"), this);
    m_rightSideBtn->setFixedSize(34, 34);
    m_rightSideBtn->setToolTip(QStringLiteral("Next (E)"));
    connect(m_rightSideBtn, &QPushButton::clicked, this, &RadialWidget::pageRight);

    // Compact native Qt control bar below the ring
    m_hudBar = new QWidget(this);
    m_hudBar->setAutoFillBackground(true);
    auto *hudLayout = new QHBoxLayout(m_hudBar);
    hudLayout->setContentsMargins(10, 6, 10, 6);
    hudLayout->setSpacing(8);

    m_statusLabel = new QLabel(QStringLiteral("demo.vrm"), m_hudBar);

    m_prevPageBtn = new QPushButton(QStringLiteral("<"), m_hudBar);
    m_prevPageBtn->setFixedSize(26, 26);
    connect(m_prevPageBtn, &QPushButton::clicked, this, [this] {
        if (m_currentPage > 0) {
            --m_currentPage;
            rebuildItems();
        }
    });

    m_pageLabel = new QLabel(m_hudBar);

    m_nextPageBtn = new QPushButton(QStringLiteral(">"), m_hudBar);
    m_nextPageBtn->setFixedSize(26, 26);
    connect(m_nextPageBtn, &QPushButton::clicked, this, [this] {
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
        if (exitCode != 0 && !err.isEmpty())
            m_statusLabel->setText(err.section(QLatin1Char('\n'), -1));
    });

    connect(m_bridge, &RuntimeBridge::stateChanged, this, [this] {
        if (!m_vrmLaunchAttempted && m_bridge->runtimeAvailable())
            launchVrmModel();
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

    const QString fallbackModel = QDir::cleanPath(appDir.filePath(QStringLiteral("../../../../assets/workshop/characters/demo.vrm")));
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
    rebuildItems();
}

void RadialWidget::rebuildItems()
{
    m_allItems.clear();
    if (m_submenu == QStringLiteral("emotes")) {
        m_allItems.push_back({QStringLiteral("back"), QStringLiteral("Back"), QStringLiteral("arrow-left")});
        for (const auto &entry : m_bridge->availableEmotes()) {
            const QVariantMap em = entry.toMap();
            m_allItems.push_back({
                QStringLiteral("emote:") + em.value(QStringLiteral("id")).toString(),
                em.value(QStringLiteral("label")).toString(),
                QStringLiteral("music"),
            });
        }
        if (m_allItems.size() <= static_cast<size_t>(kMaxPerPage)) {
            m_allItems.push_back({QStringLiteral("emote:bow.vrma"), QStringLiteral("Bow"), QStringLiteral("play")});
            m_allItems.push_back({QStringLiteral("emote:idle_alt.vrma"), QStringLiteral("Idle Alt"), QStringLiteral("play")});
            m_allItems.push_back({QStringLiteral("emote:dance.vrma"), QStringLiteral("Dance"), QStringLiteral("music")});
        }
    } else if (m_submenu == QStringLiteral("actions")) {
        m_allItems = {
            {QStringLiteral("back"), QStringLiteral("Back"), QStringLiteral("arrow-left")},
            {QStringLiteral("wave"), QStringLiteral("Wave"), QStringLiteral("play")},
            {QStringLiteral("resetPosition"), QStringLiteral("Reset Pos"), QStringLiteral("rotate-ccw")},
            {QStringLiteral("lookCursor"), QStringLiteral("Gaze"), QStringLiteral("monitor")},
            {QStringLiteral("wander"), QStringLiteral("Wander"), QStringLiteral("users")},
        };
    } else {
        m_allItems = {
            {QStringLiteral("submenu:emotes"), QStringLiteral("Emotes"), QStringLiteral("music")},
            {QStringLiteral("submenu:actions"), QStringLiteral("Actions"), QStringLiteral("play")},
            {QStringLiteral("environment"), QStringLiteral("Space"), QStringLiteral("monitor")},
            {QStringLiteral("configure"), QStringLiteral("Config"), QStringLiteral("settings")},
            {QStringLiteral("resetPosition"), QStringLiteral("Reset"), QStringLiteral("rotate-ccw")},
            {QStringLiteral("close"), QStringLiteral("Close"), QStringLiteral("square")},
        };
    }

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

    QString charId = m_targetCharacterId;
    if (charId.isEmpty() && !m_bridge->companions().isEmpty())
        charId = m_bridge->companions().first().toMap().value(QStringLiteral("id")).toString();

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
    if (item.id.startsWith(QStringLiteral("emote:"))) {
        const QString clip = item.id.mid(6);
        if (!charId.isEmpty())
            m_bridge->assignEmoteClip(charId, clip);
        m_bridge->emoteControl(QStringLiteral("play"));
        m_statusLabel->setText(QStringLiteral("Emote: %1").arg(item.label));
    } else {
        if (!charId.isEmpty())
            m_bridge->triggerCharacterAction(charId, item.id);
        m_statusLabel->setText(QStringLiteral("Action: %1").arg(item.label));
    }

    if (m_overlayMode)
        qApp->quit();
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
        const QPixmap iconPm = LucideIcon::icon(items[static_cast<size_t>(i)].icon, fg, 18).pixmap(18, 18);
        p.drawPixmap(QPointF(pt.x() - 9.0, pt.y() - 18.0), iconPm);

        p.setPen(fg);
        QFont f = font();
        f.setPointSize(9);
        f.setWeight(QFont::Medium);
        p.setFont(f);
        p.drawText(QRectF(pt.x() - 44.0, pt.y() + 3.0, 88.0, 26.0),
                   Qt::AlignHCenter | Qt::AlignTop | Qt::TextWordWrap,
                   items[static_cast<size_t>(i)].label);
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
    m_hudBar->setGeometry((width() - hudW) / 2, height() - 44, hudW, 38);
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
