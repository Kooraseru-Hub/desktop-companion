#pragma once

#include <QWidget>

#include <array>

class QLabel;
class QMainWindow;
class QToolButton;

class WindowChrome final : public QWidget
{
public:
    explicit WindowChrome(QMainWindow *window, QWidget *parent);
    void updateFrame(bool enabled);
    void updateButtons();
    void setSubtitle(const QString &subtitle);

protected:
    void mousePressEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseDoubleClickEvent(QMouseEvent *event) override;
    void contextMenuEvent(QContextMenuEvent *event) override;

private:
    void updateCaptionHeight();
    void toggleMaximize();
    void toggleFullScreen();

    QMainWindow *m_window;
    QLabel *m_title;
    QLabel *m_subtitle;
    QToolButton *m_minimize;
    QToolButton *m_maximize;
    QToolButton *m_fullscreen;
    QToolButton *m_close;
    std::array<QWidget *, 8> m_grips{};
    bool m_restoreMaximized = false;
    bool m_pendingMove = false;
    QPointF m_pressPosition;
};
