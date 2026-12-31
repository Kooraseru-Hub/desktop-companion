#pragma once

#include <QGroupBox>
#include <QPointer>

class QVBoxLayout;

class CollapsibleGroupBox final : public QGroupBox
{
    Q_OBJECT
    Q_PROPERTY(bool collapsible READ isCollapsible WRITE setCollapsible)
    Q_PROPERTY(bool expanded READ isExpanded WRITE setExpanded NOTIFY expandedChanged)

public:
    explicit CollapsibleGroupBox(QWidget *parent = nullptr);

    bool isCollapsible() const { return m_collapsible; }
    bool isExpanded() const { return !m_collapsible || m_expanded; }
    void setCollapsible(bool collapsible);
    void setExpanded(bool expanded);

    // The group owns the supplied widgets. Replacing one deletes the previous widget.
    void setHeaderWidget(QWidget *widget);
    void setContentWidget(QWidget *widget);
    QSize minimumSizeHint() const override;

signals:
    void expandedChanged(bool expanded);

protected:
    bool event(QEvent *event) override;
    bool eventFilter(QObject *watched, QEvent *event) override;
    void paintEvent(QPaintEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;

private:
    QRect titleRect() const;
    QRect disclosureRect() const;
    bool hitsTitle(QPoint position) const;
    void placeHeader();
    void updateExpansion(bool wasExpanded);

    QVBoxLayout *m_layout;
    QPointer<QWidget> m_header;
    QPointer<QWidget> m_content;
    bool m_collapsible = false;
    bool m_expanded = true;
    bool m_titlePressed = false;
};
