#pragma once

#include <QColor>
#include <QPalette>

struct PaletteTokens {
    bool isDark = true;
    QColor window;
    QColor windowText;
    QColor base;
    QColor alternateBase;
    QColor surface;
    QColor text;
    QColor subtext;
    QColor button;
    QColor buttonText;
    QColor accent;
    QColor highlightedText;
    QColor link;
    QColor linkVisited;
    QColor toolTipBase;
    QColor toolTipText;
    QColor border;
    QColor disabledText;
};

namespace PaletteBuilder {

QPalette build(const PaletteTokens &tokens);

} // namespace PaletteBuilder
