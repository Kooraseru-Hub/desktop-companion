#include "PaletteBuilder.h"

namespace {

QColor blend(const QColor &a, const QColor &b, qreal t)
{
    return QColor::fromRgbF(
        a.redF() * (1.0 - t) + b.redF() * t,
        a.greenF() * (1.0 - t) + b.greenF() * t,
        a.blueF() * (1.0 - t) + b.blueF() * t,
        1.0);
}

} // namespace

QPalette PaletteBuilder::build(const PaletteTokens &t)
{
    QPalette pal;

    const QColor windowText = t.windowText.isValid() ? t.windowText : t.text;
    const QColor button = t.button.isValid() ? t.button : t.surface;
    const QColor buttonText = t.buttonText.isValid() ? t.buttonText : windowText;
    const QColor altBase = t.alternateBase.isValid() ? t.alternateBase : blend(t.base, t.surface, 0.5);
    const QColor subtext = t.subtext.isValid() ? t.subtext : blend(t.text, t.window, 0.35);
    const QColor disabledText = t.disabledText.isValid() ? t.disabledText : blend(t.text, t.window, 0.52);
    const QColor border = t.border.isValid() ? t.border : blend(t.window, t.text, 0.18);
    const QColor lightBevel = t.isDark ? blend(button, QColor(Qt::white), 0.12) : blend(button, QColor(Qt::white), 0.45);
    const QColor midBevel = blend(button, border, 0.5);
    const QColor darkBevel = t.isDark ? blend(button, QColor(Qt::black), 0.35) : blend(button, QColor(Qt::black), 0.22);
    const QColor shadow = t.isDark ? blend(t.window, QColor(Qt::black), 0.55) : blend(t.window, QColor(Qt::black), 0.32);
    const QColor link = t.link.isValid() ? t.link : t.accent;
    const QColor linkVisited = t.linkVisited.isValid() ? t.linkVisited : blend(link, windowText, 0.25);
    const QColor toolTipBase = t.toolTipBase.isValid() ? t.toolTipBase : t.surface;
    const QColor toolTipText = t.toolTipText.isValid() ? t.toolTipText : t.text;
    const QColor hiText = t.highlightedText.isValid()
        ? t.highlightedText
        : (t.accent.lightnessF() > 0.58 ? QColor(Qt::black) : QColor(Qt::white));

    const auto setGroup = [&](QPalette::ColorGroup group, const QColor &fg, const QColor &hi, const QColor &hiFg) {
        pal.setColor(group, QPalette::Window, t.window);
        pal.setColor(group, QPalette::WindowText, fg);
        pal.setColor(group, QPalette::Base, t.base);
        pal.setColor(group, QPalette::AlternateBase, altBase);
        pal.setColor(group, QPalette::Text, fg);
        pal.setColor(group, QPalette::BrightText, t.isDark ? QColor(Qt::white) : QColor(Qt::black));
        pal.setColor(group, QPalette::Button, button);
        pal.setColor(group, QPalette::ButtonText, group == QPalette::Disabled ? disabledText : buttonText);
        pal.setColor(group, QPalette::Light, lightBevel);
        pal.setColor(group, QPalette::Midlight, blend(button, lightBevel, 0.5));
        pal.setColor(group, QPalette::Mid, midBevel);
        pal.setColor(group, QPalette::Dark, darkBevel);
        pal.setColor(group, QPalette::Shadow, shadow);
        pal.setColor(group, QPalette::Highlight, hi);
        pal.setColor(group, QPalette::HighlightedText, hiFg);
        pal.setColor(group, QPalette::Accent, t.accent);
        pal.setColor(group, QPalette::Link, link);
        pal.setColor(group, QPalette::LinkVisited, linkVisited);
        pal.setColor(group, QPalette::ToolTipBase, toolTipBase);
        pal.setColor(group, QPalette::ToolTipText, toolTipText);
        pal.setColor(group, QPalette::PlaceholderText, group == QPalette::Disabled ? disabledText : subtext);
    };

    setGroup(QPalette::Active, windowText, t.accent, hiText);
    setGroup(QPalette::Inactive, windowText, blend(t.accent, t.window, 0.35), hiText);
    setGroup(QPalette::Disabled, disabledText, blend(t.window, t.text, 0.14), disabledText);

    return pal;
}
