#include "CollapsibleGroupBox.h"

#include <QAccessibleWidget>
#include <QKeyEvent>
#include <QPainter>
#include <QStyleOption>
#include <QVBoxLayout>

namespace {

class AccessibleGroup final : public QAccessibleWidget
{
public:
    explicit AccessibleGroup(CollapsibleGroupBox *group) : QAccessibleWidget(group, QAccessible::Grouping) {}

    QAccessible::State state() const override
    {
        auto result = QAccessibleWidget::state();
        const auto *box = group();
        result.expandable = box->isCollapsible();
        result.expanded = result.expandable && box->isExpanded();
        result.collapsed = result.expandable && !box->isExpanded();
        return result;
    }

    QString text(QAccessible::Text type) const override
    {
        if (type == QAccessible::Name && group()->accessibleName().isEmpty())
            return group()->title();
        return QAccessibleWidget::text(type);
    }

    QStringList actionNames() const override
    {
        auto actions = QAccessibleWidget::actionNames();
        if (group()->isCollapsible() && group()->isEnabled())
            actions.append(QAccessibleActionInterface::toggleAction());
        return actions;
    }

    void doAction(const QString &action) override
    {
        auto *box = group();
        if (action == QAccessibleActionInterface::toggleAction() && box->isCollapsible() && box->isEnabled())
            box->setExpanded(!box->isExpanded());
        else
            QAccessibleWidget::doAction(action);
    }

private:
    CollapsibleGroupBox *group() const { return static_cast<CollapsibleGroupBox *>(widget()); }
};

QAccessibleInterface *accessibleGroup(const QString &, QObject *object)
{
    if (auto *group = qobject_cast<CollapsibleGroupBox *>(object))
        return new AccessibleGroup(group);
    return nullptr;
}

} // namespace

CollapsibleGroupBox::CollapsibleGroupBox(QWidget *parent)
    : QGroupBox(parent), m_layout(new QVBoxLayout(this))
{
    static const bool accessible = [] {
        QAccessible::installFactory(accessibleGroup);
        return true;
    }();
    Q_UNUSED(accessible);
}

void CollapsibleGroupBox::setCollapsible(bool collapsible)
{
    if (m_collapsible == collapsible)
        return;
    const bool wasExpanded = isExpanded();
    m_collapsible = collapsible;
    setFocusPolicy(collapsible ? Qt::StrongFocus : Qt::NoFocus);
    updateExpansion(wasExpanded);
}

void CollapsibleGroupBox::setExpanded(bool expanded)
{
    if (m_expanded == expanded)
        return;
    const bool wasExpanded = isExpanded();
    m_expanded = expanded;
    updateExpansion(wasExpanded);
}

void CollapsibleGroupBox::setContentWidget(QWidget *widget)
{
    if (m_content == widget)
        return;
    if (m_content) {
        m_layout->removeWidget(m_content);
        m_content->hide();
        m_content->deleteLater();
    }
    m_content = widget;
    if (m_content) {
        m_layout->addWidget(m_content);
        m_content->setVisible(isExpanded());
    }
}

void CollapsibleGroupBox::setHeaderWidget(QWidget *widget)
{
    if (m_header == widget)
        return;
    if (m_header) {
        m_header->removeEventFilter(this);
        m_header->hide();
        m_header->deleteLater();
    }
    m_header = widget;
    if (m_header) {
        m_header->setParent(this);
        m_header->installEventFilter(this);
        m_header->show();
        m_header->raise();
    }
    placeHeader();
    updateGeometry();
}

QSize CollapsibleGroupBox::minimumSizeHint() const
{
    auto size = QGroupBox::minimumSizeHint();
    if (!m_header)
        return size;
    const auto accessory = m_header->sizeHint().expandedTo(m_header->minimumSize());
    const int margin = style()->pixelMetric(QStyle::PM_LayoutRightMargin, nullptr, this)
        + m_layout->spacing();
    const int wing = accessory.width() + margin + contentsMargins().right();
    const int titleSpan = fontMetrics().horizontalAdvance(title());
    const int headerWidth = alignment().testFlag(Qt::AlignHCenter) ? titleSpan + 2 * wing : titleSpan + wing;
    size.setWidth(qMax(size.width(), headerWidth));
    size.setHeight(qMax(size.height(), accessory.height() + contentsMargins().bottom()));
    return size;
}

bool CollapsibleGroupBox::event(QEvent *event)
{
    const bool handled = QGroupBox::event(event);
    switch (event->type()) {
    case QEvent::LayoutRequest:
    case QEvent::StyleChange:
    case QEvent::FontChange:
    case QEvent::LayoutDirectionChange:
        placeHeader();
        break;
    default:
        break;
    }
    return handled;
}

bool CollapsibleGroupBox::eventFilter(QObject *watched, QEvent *event)
{
    if (watched == m_header && event->type() == QEvent::LayoutRequest) {
        placeHeader();
        updateGeometry();
    }
    return QGroupBox::eventFilter(watched, event);
}

QRect CollapsibleGroupBox::titleRect() const
{
    QStyleOptionGroupBox option;
    initStyleOption(&option);
    return style()->subControlRect(QStyle::CC_GroupBox, &option, QStyle::SC_GroupBoxLabel, this);
}

QRect CollapsibleGroupBox::disclosureRect() const
{
    const QRect title = titleRect();
    if (title.isEmpty())
        return {};
    const int size = style()->pixelMetric(QStyle::PM_IndicatorWidth, nullptr, this);
    const int gap = qMax(0, style()->pixelMetric(QStyle::PM_LayoutHorizontalSpacing, nullptr, this)) / 2;
    const int left = title.left() - size - gap;
    const int right = title.right() + gap + 1;
    const bool before = isRightToLeft() ? right + size <= width() : left >= 0;
    const int x = before != isRightToLeft() ? left : right;
    return QRect(x, title.top(), size, title.height());
}

bool CollapsibleGroupBox::hitsTitle(QPoint position) const
{
    return titleRect().united(disclosureRect()).contains(position);
}

void CollapsibleGroupBox::paintEvent(QPaintEvent *event)
{
    QGroupBox::paintEvent(event);
    if (!m_collapsible)
        return;
    QStyleOption arrow;
    arrow.initFrom(this);
    arrow.rect = disclosureRect();
    const auto indicator = isExpanded() ? QStyle::PE_IndicatorArrowDown
        : (isRightToLeft() ? QStyle::PE_IndicatorArrowLeft : QStyle::PE_IndicatorArrowRight);
    QPainter painter(this);
    style()->drawPrimitive(indicator, &arrow, &painter, this);
}

void CollapsibleGroupBox::resizeEvent(QResizeEvent *event)
{
    QGroupBox::resizeEvent(event);
    placeHeader();
}

void CollapsibleGroupBox::placeHeader()
{
    int extra = 0;
    if (m_header) {
        const auto size = m_header->sizeHint().expandedTo(m_header->minimumSizeHint()).expandedTo(m_header->minimumSize());
        const auto inner = contentsRect().marginsRemoved(m_layout->contentsMargins());
        const int x = isRightToLeft() ? inner.left() : inner.right() - size.width() + 1;
        const int y = qMax(0, titleRect().center().y() - size.height() / 2);
        m_header->setGeometry(QRect(QPoint(x, y), size));
        const int top = qMax(0, style()->pixelMetric(QStyle::PM_LayoutTopMargin, nullptr, this));
        extra = qMax(0, y + size.height() - contentsRect().top() - top);
    }
    // Keep the native layout margins while there is content. A collapsed layout
    // only reserves the native title and enough space for any trailing widget.
    const int top = isExpanded() ? (extra == 0 ? -1
        : style()->pixelMetric(QStyle::PM_LayoutTopMargin, nullptr, this) + extra) : 0;
    m_layout->setContentsMargins(-1, top, -1, isExpanded() ? -1 : 0);
}

void CollapsibleGroupBox::updateExpansion(bool wasExpanded)
{
    const bool expanded = isExpanded();
    if (m_content) {
        auto *focused = focusWidget();
        if (!expanded && focused && (focused == m_content || m_content->isAncestorOf(focused)))
            setFocus(Qt::OtherFocusReason);
        m_content->setVisible(expanded);
    }
    placeHeader();
    updateGeometry();
    update();
    if (wasExpanded != expanded) {
        QAccessible::State changed;
        changed.expanded = true;
        changed.collapsed = true;
        QAccessibleStateChangeEvent event(this, changed);
        QAccessible::updateAccessibility(&event);
        emit expandedChanged(expanded);
    }
}

void CollapsibleGroupBox::mousePressEvent(QMouseEvent *event)
{
    if (m_collapsible && event->button() == Qt::LeftButton && hitsTitle(event->position().toPoint())) {
        m_titlePressed = true;
        event->accept();
        return;
    }
    QGroupBox::mousePressEvent(event);
}

void CollapsibleGroupBox::mouseReleaseEvent(QMouseEvent *event)
{
    if (event->button() == Qt::LeftButton && m_titlePressed) {
        m_titlePressed = false;
        if (m_collapsible && hitsTitle(event->position().toPoint()))
            setExpanded(!isExpanded());
        event->accept();
        return;
    }
    QGroupBox::mouseReleaseEvent(event);
}

void CollapsibleGroupBox::keyPressEvent(QKeyEvent *event)
{
    if (m_collapsible && hasFocus() && (event->key() == Qt::Key_Space || event->key() == Qt::Key_Return
                          || event->key() == Qt::Key_Enter)) {
        if (!event->isAutoRepeat())
            setExpanded(!isExpanded());
        event->accept();
        return;
    }
    QGroupBox::keyPressEvent(event);
}
