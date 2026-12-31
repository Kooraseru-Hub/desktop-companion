#include "WindowChrome.h"
#include "DesktopIcon.h"

#include <QApplication>
#include <QContextMenuEvent>
#include <QHBoxLayout>
#include <QLabel>
#include <QMainWindow>
#include <QMenu>
#include <QMouseEvent>
#include <QPainter>
#include <QShortcut>
#include <QStyleOptionToolButton>
#include <QToolButton>
#include <QVBoxLayout>
#include <QWindow>

namespace {
enum class CaptionSymbol { Minimize, Maximize, Restore, FullScreen, ExitFullScreen, Close };

class CaptionButton final : public QToolButton
{
public:
    CaptionButton(const QString &id, QWidget *parent) : QToolButton(parent)
    {
        setObjectName(id);
        setAutoRaise(true);
        setFocusPolicy(Qt::StrongFocus);
        setFixedSize(32, 30);
    }

    void setSymbol(CaptionSymbol symbol, const QString &label)
    {
        m_symbol = symbol;
        setAccessibleName(label);
        setToolTip(label);
        update();
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        QStyleOptionToolButton option;
        initStyleOption(&option);
        QPainter painter(this);
        const bool hot = option.state.testFlag(QStyle::State_MouseOver);
        const bool pressed = isDown();
        if (hot || pressed || hasFocus()) {
            auto fill = palette().color(QPalette::Highlight);
            fill.setAlphaF(pressed ? 0.47 : 0.25);
            auto outline = palette().color(QPalette::Highlight);
            outline.setAlphaF(hasFocus() ? 1.0 : 0.0);
            painter.setRenderHint(QPainter::Antialiasing);
            painter.setBrush(fill);
            painter.setPen(outline);
            painter.drawRoundedRect(rect().adjusted(2, 2, -2, -2), 6, 6);
        }

        painter.translate(QRectF(rect()).center());
        const qreal glyphScale = DesktopIcon::scaledSize(QSize(12, 12)).width() / 12.0;
        painter.scale(glyphScale, glyphScale);
        painter.setRenderHint(QPainter::Antialiasing);
        const auto group = !isEnabled() ? QPalette::Disabled
            : window()->isActiveWindow() ? QPalette::Active : QPalette::Inactive;
        QColor color = palette().color(group, QPalette::WindowText);
        if (group == QPalette::Inactive)
            color.setAlphaF(0.75);
        painter.setPen(QPen(color, 1.45, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        painter.setBrush(Qt::NoBrush);
        switch (m_symbol) {
        case CaptionSymbol::Minimize:
            painter.drawLine(QPointF(-4.5, 2.5), QPointF(4.5, 2.5));
            break;
        case CaptionSymbol::Maximize:
            painter.drawRoundedRect(QRectF(-4.5, -4.5, 9, 9), 0.75, 0.75);
            break;
        case CaptionSymbol::Restore:
            painter.drawPolyline(QPolygonF{{-2, -4.5}, {4.5, -4.5}, {4.5, 2}});
            painter.drawRoundedRect(QRectF(-4.5, -2, 6.5, 6.5), 0.5, 0.5);
            break;
        case CaptionSymbol::Close:
            painter.drawLine(QPointF(-4, -4), QPointF(4, 4));
            painter.drawLine(QPointF(-4, 4), QPointF(4, -4));
            break;
        case CaptionSymbol::FullScreen:
        case CaptionSymbol::ExitFullScreen: {
            const bool entering = m_symbol == CaptionSymbol::FullScreen;
            for (int x : {-1, 1}) {
                for (int y : {-1, 1}) {
                    const qreal elbow = entering ? 5.0 : 2.0;
                    const qreal end = entering ? 2.0 : 5.0;
                    painter.drawPolyline(QPolygonF{{x * elbow, y * end},
                        {x * elbow, y * elbow}, {x * end, y * elbow}});
                }
            }
            break;
        }
        }
    }

private:
    CaptionSymbol m_symbol = CaptionSymbol::Minimize;
};

class ResizeGrip final : public QWidget
{
public:
    ResizeGrip(QMainWindow *window, Qt::Edges edges, Qt::CursorShape cursor, QWidget *parent)
        : QWidget(parent), m_window(window), m_edges(edges)
    {
        setCursor(cursor);
        setFocusPolicy(Qt::NoFocus);
    }

protected:
    void mousePressEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton && m_window->windowHandle()
            && m_window->windowHandle()->startSystemResize(m_edges)) {
            event->accept();
            return;
        }
        QWidget::mousePressEvent(event);
    }

private:
    QMainWindow *m_window;
    Qt::Edges m_edges;
};
} // namespace

WindowChrome::WindowChrome(QMainWindow *window, QWidget *parent)
    : QWidget(parent)
    , m_window(window)
    , m_title(new QLabel(window->windowTitle(), this))
    , m_subtitle(new QLabel(this))
    , m_minimize(new CaptionButton(QStringLiteral("windowMinimize"), this))
    , m_maximize(new CaptionButton(QStringLiteral("windowMaximize"), this))
    , m_fullscreen(new CaptionButton(QStringLiteral("windowFullscreen"), this))
    , m_close(new CaptionButton(QStringLiteral("windowClose"), this))
{
    setObjectName(QStringLiteral("windowChrome"));
    setFixedHeight(36);
    auto *layout = new QHBoxLayout(this);
    layout->setContentsMargins(10, 2, 3, 2);
    layout->setSpacing(3);
    auto *appIcon = new QLabel(this);
    appIcon->setObjectName(QStringLiteral("windowCaptionIcon"));
    appIcon->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
    DesktopIcon::setLabelIcon(appIcon, DesktopIcon::adaptive(window->windowIcon()), QSize(18, 18));
    appIcon->setAlignment(Qt::AlignCenter);
    appIcon->setAttribute(Qt::WA_TransparentForMouseEvents);
    auto *caption = new QWidget(this);
    caption->setAttribute(Qt::WA_TransparentForMouseEvents);
    caption->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Preferred);
    auto *captionLayout = new QVBoxLayout(caption);
    captionLayout->setContentsMargins(0, 0, 0, 0);
    captionLayout->setSpacing(0);
    for (auto *label : {m_title, m_subtitle}) {
        label->setTextFormat(Qt::PlainText);
        label->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Fixed);
        captionLayout->addWidget(label);
    }
    m_title->setObjectName(QStringLiteral("windowCaptionTitle"));
    m_subtitle->setObjectName(QStringLiteral("windowCaptionSubtitle"));
    m_subtitle->hide();
    QFont font;
    font.setWeight(QFont::DemiBold);
    m_title->setFont(font);
    layout->addWidget(appIcon);
    layout->addSpacing(6);
    layout->addWidget(caption, 1);
    for (auto *button : {m_minimize, m_maximize, m_fullscreen, m_close})
        layout->addWidget(button);

    connect(window, &QWidget::windowTitleChanged, m_title, &QLabel::setText);
    connect(m_minimize, &QToolButton::clicked, window, &QWidget::showMinimized);
    connect(m_maximize, &QToolButton::clicked, this, &WindowChrome::toggleMaximize);
    connect(m_fullscreen, &QToolButton::clicked, this, &WindowChrome::toggleFullScreen);
    connect(m_close, &QToolButton::clicked, window, &QWidget::close);
    auto *fullscreenShortcut = new QShortcut(QKeySequence(Qt::Key_F11), window);
    connect(fullscreenShortcut, &QShortcut::activated, this, [this] {
        if (isVisible())
            toggleFullScreen();
    });

    m_grips = {
        new ResizeGrip(window, Qt::TopEdge, Qt::SizeVerCursor, parent),
        new ResizeGrip(window, Qt::BottomEdge, Qt::SizeVerCursor, parent),
        new ResizeGrip(window, Qt::LeftEdge, Qt::SizeHorCursor, parent),
        new ResizeGrip(window, Qt::RightEdge, Qt::SizeHorCursor, parent),
        new ResizeGrip(window, Qt::TopEdge | Qt::LeftEdge, Qt::SizeFDiagCursor, parent),
        new ResizeGrip(window, Qt::TopEdge | Qt::RightEdge, Qt::SizeBDiagCursor, parent),
        new ResizeGrip(window, Qt::BottomEdge | Qt::LeftEdge, Qt::SizeBDiagCursor, parent),
        new ResizeGrip(window, Qt::BottomEdge | Qt::RightEdge, Qt::SizeFDiagCursor, parent)
    };
    updateButtons();
    updateFrame(false);
}

void WindowChrome::setSubtitle(const QString &subtitle)
{
    m_subtitle->setText(subtitle);
    m_subtitle->setVisible(!subtitle.isEmpty());
    updateCaptionHeight();
}

void WindowChrome::updateCaptionHeight()
{
    QFont subtitleFont = QApplication::font();
    if (subtitleFont.pointSizeF() > 0)
        subtitleFont.setPointSizeF(subtitleFont.pointSizeF() * 0.86);
    else if (subtitleFont.pixelSize() > 0)
        subtitleFont.setPixelSize(qRound(subtitleFont.pixelSize() * 0.86));
    m_subtitle->setFont(subtitleFont);
    const int textHeight = m_title->sizeHint().height()
        + (m_subtitle->isHidden() ? 0 : m_subtitle->sizeHint().height());
    setFixedHeight(qMax(textHeight + 6, m_close->height() + 6));
}

void WindowChrome::updateFrame(bool enabled)
{
    setVisible(enabled);
    const auto captionSize = DesktopIcon::scaledSize(QSize(32, 30));
    const int maximumWidth = qMax(26, width() / 7);
    const QSize bounded(qMin(maximumWidth, captionSize.width()), captionSize.height());
    for (auto *button : {m_minimize, m_maximize, m_fullscreen, m_close})
        if (button->size() != bounded)
            button->setFixedSize(bounded);
    updateCaptionHeight();
    const bool resizable = enabled && !m_window->isMaximized() && !m_window->isFullScreen();
    const auto area = parentWidget()->size();
    constexpr int edge = 5;
    constexpr int corner = 12;
    const std::array<QRect, 8> zones{
        QRect(corner, 0, area.width() - 2 * corner, edge),
        QRect(corner, area.height() - edge, area.width() - 2 * corner, edge),
        QRect(0, corner, edge, area.height() - 2 * corner),
        QRect(area.width() - edge, corner, edge, area.height() - 2 * corner),
        QRect(0, 0, corner, corner),
        QRect(area.width() - corner, 0, corner, corner),
        QRect(0, area.height() - corner, corner, corner),
        QRect(area.width() - corner, area.height() - corner, corner, corner)};
    for (size_t i = 0; i < m_grips.size(); ++i) {
        auto *grip = m_grips.at(i);
        grip->setVisible(resizable);
        if (resizable) {
            grip->setGeometry(zones.at(i));
            grip->raise();
        }
    }
}

void WindowChrome::updateButtons()
{
    const bool maximized = m_window->isMaximized();
    const bool fullscreen = m_window->isFullScreen();
    static_cast<CaptionButton *>(m_minimize)->setSymbol(CaptionSymbol::Minimize, tr("Minimize"));
    static_cast<CaptionButton *>(m_maximize)->setSymbol(
        maximized ? CaptionSymbol::Restore : CaptionSymbol::Maximize, maximized ? tr("Restore") : tr("Maximize"));
    static_cast<CaptionButton *>(m_fullscreen)->setSymbol(
        fullscreen ? CaptionSymbol::ExitFullScreen : CaptionSymbol::FullScreen,
        fullscreen ? tr("Exit Full Screen") : tr("Enter Full Screen"));
    static_cast<CaptionButton *>(m_close)->setSymbol(CaptionSymbol::Close, tr("Close"));
    m_maximize->setEnabled(!fullscreen);
}

void WindowChrome::toggleMaximize()
{
    if (m_window->isFullScreen())
        return;
    if (m_window->isMaximized())
        m_window->showNormal();
    else
        m_window->showMaximized();
}

void WindowChrome::toggleFullScreen()
{
    if (m_window->isFullScreen()) {
        if (m_restoreMaximized)
            m_window->showMaximized();
        else
            m_window->showNormal();
        return;
    }
    m_restoreMaximized = m_window->isMaximized();
    m_window->showFullScreen();
}

void WindowChrome::mousePressEvent(QMouseEvent *event)
{
    if (event->button() == Qt::LeftButton && !m_window->isFullScreen()) {
        m_pendingMove = true;
        m_pressPosition = event->globalPosition();
        event->accept();
        return;
    }
    QWidget::mousePressEvent(event);
}

void WindowChrome::mouseMoveEvent(QMouseEvent *event)
{
    if (m_pendingMove && event->buttons().testFlag(Qt::LeftButton)) {
        if ((event->globalPosition() - m_pressPosition).manhattanLength() >= QApplication::startDragDistance()) {
            m_pendingMove = false;
            if (auto *handle = m_window->windowHandle())
                handle->startSystemMove();
        }
        event->accept();
        return;
    }
    QWidget::mouseMoveEvent(event);
}

void WindowChrome::mouseReleaseEvent(QMouseEvent *event)
{
    if (event->button() == Qt::LeftButton)
        m_pendingMove = false;
    QWidget::mouseReleaseEvent(event);
}

void WindowChrome::mouseDoubleClickEvent(QMouseEvent *event)
{
    if (event->button() == Qt::LeftButton && !m_window->isFullScreen()) {
        m_pendingMove = false;
        toggleMaximize();
        event->accept();
        return;
    }
    QWidget::mouseDoubleClickEvent(event);
}

void WindowChrome::contextMenuEvent(QContextMenuEvent *event)
{
    auto *menu = new QMenu(m_window);
    menu->setObjectName(QStringLiteral("windowChromeMenu"));
    connect(menu, &QMenu::aboutToHide, menu, &QObject::deleteLater);
    auto *sizeMode = menu->addAction(m_maximize->accessibleName(), this, &WindowChrome::toggleMaximize);
    sizeMode->setEnabled(m_maximize->isEnabled());
    menu->addAction(m_fullscreen->accessibleName(), this, &WindowChrome::toggleFullScreen);
    menu->addAction(m_minimize->accessibleName(), m_window, &QWidget::showMinimized);
    menu->addSeparator();
    menu->addAction(m_close->accessibleName(), m_window, &QWidget::close);
    menu->popup(event->globalPos());
    event->accept();
}
