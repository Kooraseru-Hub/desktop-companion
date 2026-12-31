#pragma once

#include "RuntimeBridge.h"

#include <QCheckBox>
#include <QLabel>
#include <QProcess>
#include <QToolButton>
#include <QSocketNotifier>
#include <QVariantAnimation>
#include <QWidget>
#include <vector>

class RadialWidget : public QWidget {
    Q_OBJECT

public:
    explicit RadialWidget(RuntimeBridge *bridge,
                          const QString &targetCharacterId = QString(),
                          bool hasAnchor = false,
                          const QPoint &anchor = QPoint(),
                          bool followStdin = false,
                          QWidget *parent = nullptr);
    ~RadialWidget() override;

protected:
    void paintEvent(QPaintEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void wheelEvent(QWheelEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    void leaveEvent(QEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;

private:
    struct SectorItem {
        QString id;
        QString label;
        QString icon;
    };

    void launchVrmModel();
    void configureOverlaySurface(const QPoint &anchor, bool hasAnchor);
    void moveOverlayTo(int cx, int cy);
    void pageLeft();
    void pageRight();
    void setRadialOpen(bool open);
    void setSubmenu(const QString &submenu);
    void rebuildItems();
    QVariantMap targetCharacter() const;
    QString managementExecutable() const;
    std::vector<SectorItem> currentPageItems() const;
    int totalPages() const;
    int hitTestSector(const QPointF &pos) const;
    void triggerSector(int index);
    void updateInputMask();

    RuntimeBridge *m_bridge = nullptr;
    QString m_targetCharacterId;
    bool m_overlayMode = false;
    bool m_closeAfterRequest = false;
    QProcess m_vrmProcess;

    bool m_radialOpen = true;
    QString m_submenu = QStringLiteral("root");
    int m_currentPage = 0;
    static constexpr int kMaxPerPage = 8;

    qreal m_innerRadius = 92.0;
    qreal m_outerRadius = 212.0;
    qreal m_progress = 1.0;
    int m_hoveredSector = -1;

    QVariantAnimation m_anim;
    bool m_donutMaskEnabled = false;
    bool m_dragging = false;
    QPoint m_dragOffset;

    std::vector<SectorItem> m_allItems;

    QSocketNotifier *m_stdinNotifier = nullptr;
    QByteArray m_stdinBuffer;
    bool m_vrmLaunchAttempted = false;

    // Q / E side buttons + compact native control bar
    QToolButton *m_leftSideBtn = nullptr;
    QToolButton *m_rightSideBtn = nullptr;
    QWidget *m_hudBar = nullptr;
    QLabel *m_statusLabel = nullptr;
    QToolButton *m_prevPageBtn = nullptr;
    QLabel *m_pageLabel = nullptr;
    QToolButton *m_nextPageBtn = nullptr;
    QCheckBox *m_maskCheck = nullptr;
};
