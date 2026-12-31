#pragma once

#include "DesktopIcon.h"

#include <QCoreApplication>
#include <QToolButton>
#include <QWhatsThis>

class PropertyWarning final : public QToolButton
{
public:
    explicit PropertyWarning(QWidget *parent) : QToolButton(parent)
    {
        setAutoRaise(true);
        setFocusPolicy(Qt::StrongFocus);
        setIcon(DesktopIcon::icon(QStringLiteral("dialog-warning")));
        DesktopIcon::setButtonSize(this, QSize(16, 16));
        hide();
        connect(this, &QToolButton::clicked, this, [this] {
            auto text = accessibleDescription().toHtmlEscaped();
            text.replace(u'\n', QStringLiteral("<br>"));
            QWhatsThis::showText(mapToGlobal(rect().bottomLeft()), text, this);
        });
    }

    void setWarning(const QString &label, const QString &summary, const QString &details)
    {
        setToolTip(summary);
        setAccessibleName(QCoreApplication::translate("PropertyWarning", "Warning for %1").arg(label));
        setAccessibleDescription(details);
        setVisible(!details.isEmpty());
    }
};
