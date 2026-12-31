#pragma once

#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QStyledItemDelegate>
#include <QTreeWidget>

template<class Tree>
class DisclosureTree : public Tree
{
public:
    using Tree::Tree;

protected:
    void drawBranches(QPainter *painter, const QRect &area, const QModelIndex &index) const override
    {
        if (!this->model()->hasChildren(index))
            return;
        const bool rtl = this->layoutDirection() == Qt::RightToLeft;
        const QPointF center(rtl ? area.left() + this->indentation() / 2.0
                                 : area.right() - this->indentation() / 2.0, area.center().y());
        QPainterPath arrow;
        if (this->isExpanded(index)) {
            arrow.moveTo(center + QPointF(-4, -2));
            arrow.lineTo(center + QPointF(0, 2));
            arrow.lineTo(center + QPointF(4, -2));
        } else {
            const qreal direction = rtl ? -1.0 : 1.0;
            arrow.moveTo(center + QPointF(-2 * direction, -4));
            arrow.lineTo(center + QPointF(2 * direction, 0));
            arrow.lineTo(center + QPointF(-2 * direction, 4));
        }
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing);
        painter->setPen(QPen(this->palette().color(QPalette::WindowText), 1.25, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        painter->drawPath(arrow);
        painter->restore();
    }

    void mousePressEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton) {
            const auto index = this->indexAt(event->position().toPoint());
            if (index.isValid() && !(index.flags() & Qt::ItemIsSelectable) && this->model()->hasChildren(index)) {
                this->setCurrentIndex(index);
                this->setExpanded(index, !this->isExpanded(index));
                m_groupPressed = true;
                event->accept();
                return;
            }
        }
        Tree::mousePressEvent(event);
    }

    void mouseReleaseEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton && m_groupPressed) {
            m_groupPressed = false;
            event->accept();
            return;
        }
        Tree::mouseReleaseEvent(event);
    }

    void keyPressEvent(QKeyEvent *event) override
    {
        const auto index = this->currentIndex();
        if ((event->key() == Qt::Key_Return || event->key() == Qt::Key_Enter || event->key() == Qt::Key_Space)
            && index.isValid() && !(index.flags() & Qt::ItemIsSelectable) && this->model()->hasChildren(index)) {
            this->setExpanded(index, !this->isExpanded(index));
            event->accept();
            return;
        }
        Tree::keyPressEvent(event);
    }

private:
    bool m_groupPressed = false;
};

class SidebarItemDelegate final : public QStyledItemDelegate
{
public:
    using QStyledItemDelegate::QStyledItemDelegate;

    void paint(QPainter *painter, const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        QStyleOptionViewItem item(option);
        initStyleOption(&item, index);
        // The material renderer repaints this viewport when the surface tile arrives.
        item.styleObject = option.styleObject;
        item.widget->style()->drawControl(QStyle::CE_ItemViewItem, &item, painter, item.widget);
    }
};

class SidebarNavigation final : public DisclosureTree<QTreeWidget>
{
public:
    explicit SidebarNavigation(QWidget *parent) : DisclosureTree<QTreeWidget>(parent)
    {
        setDragDropMode(QAbstractItemView::NoDragDrop);
        setMouseTracking(true);
        setItemDelegate(new SidebarItemDelegate(this));
    }

protected:
    void drawRow(QPainter *painter, const QStyleOptionViewItem &option, const QModelIndex &index) const override
    {
        const auto body = visualRect(index).intersected(option.rect);
        if (body.isEmpty())
            return;

        QStyleOptionViewItem row(option);
        row.rect = body;
        row.widget = this;
        row.styleObject = viewport();
        row.state.setFlag(QStyle::State_Selected, selectionModel()->isSelected(index));
        row.state.setFlag(QStyle::State_MouseOver, m_hovered == index);
        const bool focused = hasFocus() && currentIndex() == index;
        row.state.setFlag(QStyle::State_HasFocus, focused);
        row.state.setFlag(QStyle::State_KeyboardFocusChange,
                          focused && window()->testAttribute(Qt::WA_KeyboardFocusChange));
        painter->save();
        painter->setClipRect(body, Qt::IntersectClip);
        itemDelegateForIndex(index)->paint(painter, row, index);
        painter->restore();

        QRect gutter = option.rect;
        if (layoutDirection() == Qt::RightToLeft)
            gutter.setLeft(body.right() + 1);
        else
            gutter.setRight(body.left() - 1);
        if (!gutter.isEmpty())
            drawBranches(painter, gutter, index);
    }

    void mousePressEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton) {
            updateHover({});
            const auto index = indexAt(event->position().toPoint());
            const auto body = visualRect(index);
            if (index.isValid() && !body.contains(event->position().toPoint())) {
                const int x = event->position().toPoint().x();
                const int offset = layoutDirection() == Qt::RightToLeft ? x - body.right() : body.left() - x;
                if (offset > 0 && offset <= indentation() && model()->hasChildren(index))
                    setExpanded(index, !isExpanded(index));
                m_gutterPress = true;
                event->accept();
                return;
            }
        }
        DisclosureTree<QTreeWidget>::mousePressEvent(event);
    }

    void mouseReleaseEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton && m_gutterPress) {
            m_gutterPress = false;
            event->accept();
            return;
        }
        DisclosureTree<QTreeWidget>::mouseReleaseEvent(event);
    }

    void mouseMoveEvent(QMouseEvent *event) override
    {
        if (event->buttons().testFlag(Qt::LeftButton)) {
            updateHover({});
            event->accept();
            return;
        }
        const auto position = event->position().toPoint();
        const auto index = indexAt(position);
        updateHover(visualRect(index).contains(position) ? index : QModelIndex());
        QTreeWidget::mouseMoveEvent(event);
    }

    void leaveEvent(QEvent *event) override
    {
        updateHover({});
        QTreeWidget::leaveEvent(event);
    }

private:
    void updateHover(const QModelIndex &index)
    {
        if (m_hovered == index)
            return;
        viewport()->update(visualRect(m_hovered));
        m_hovered = index;
        viewport()->update(visualRect(m_hovered));
    }

    QPersistentModelIndex m_hovered;
    bool m_gutterPress = false;
};
