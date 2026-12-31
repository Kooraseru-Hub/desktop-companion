#pragma once

#include <QMouseEvent>
#include <QSlider>
#include <QStyleOptionSlider>

class TimelineSlider : public QSlider
{
public:
    using QSlider::QSlider;

protected:
    void mousePressEvent(QMouseEvent *event) override
    {
        if (event->button() != Qt::LeftButton) {
            QSlider::mousePressEvent(event);
            return;
        }
        QStyleOptionSlider option;
        initStyleOption(&option);
        const QRect handle = style()->subControlRect(QStyle::CC_Slider, &option, QStyle::SC_SliderHandle, this);
        m_grabOffset = handle.contains(event->position().toPoint())
            ? event->position().toPoint().x() - handle.center().x() : 0;
        setSliderDown(true);
        movePlayhead(event);
    }

    void mouseMoveEvent(QMouseEvent *event) override
    {
        if (isSliderDown())
            movePlayhead(event);
    }

    void mouseReleaseEvent(QMouseEvent *event) override
    {
        if (event->button() == Qt::LeftButton && isSliderDown()) {
            movePlayhead(event);
            setSliderDown(false);
        }
    }

private:
    void movePlayhead(QMouseEvent *event)
    {
        QStyleOptionSlider option;
        initStyleOption(&option);
        const QRect groove = style()->subControlRect(QStyle::CC_Slider, &option, QStyle::SC_SliderGroove, this);
        const QRect handle = style()->subControlRect(QStyle::CC_Slider, &option, QStyle::SC_SliderHandle, this);
        const int firstCenter = groove.left() + (handle.width() - 1) / 2;
        const int span = qMax(1, groove.width() - handle.width());
        setSliderPosition(QStyle::sliderValueFromPosition(minimum(), maximum(),
            event->position().toPoint().x() - m_grabOffset - firstCenter, span, option.upsideDown));
        event->accept();
    }

    int m_grabOffset = 0;
};
