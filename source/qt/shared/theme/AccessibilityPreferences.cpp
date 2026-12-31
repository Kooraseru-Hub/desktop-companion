#include "AppearanceManager.h"
#include "AccessibilityStyle.h"
#include "DesktopIcon.h"
#include "ColorContrast.h"

#include <QApplication>
#include <QCheckBox>
#include <QComboBox>
#include <QFormLayout>
#include <QHBoxLayout>
#include <QPainter>
#include <QSettings>
#include <QSignalBlocker>
#include <QSlider>
#include <QSpinBox>
#include <QTabBar>
#include <QVBoxLayout>

#include <cmath>

namespace {
QColor mix(const QColor &a, const QColor &b, qreal amount)
{
    return QColor::fromRgbF(a.redF() + (b.redF() - a.redF()) * amount,
        a.greenF() + (b.greenF() - a.greenF()) * amount, a.blueF() + (b.blueF() - a.blueF()) * amount);
}

class FocusOutline final : public QWidget {
public:
    explicit FocusOutline(QWidget *parent) : QWidget(parent) {
        setAttribute(Qt::WA_TransparentForMouseEvents);
        setFocusPolicy(Qt::NoFocus);
    }
protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        const auto box = rect().adjusted(1, 1, -2, -2);
        p.setPen(QPen(Qt::black, 3));
        p.drawRect(box);
        p.setPen(QPen(Qt::white, 1));
        p.drawRect(box);
    }
};
}

bool AppearanceManager::accessibleTextEnabled() const
{
    return m_accessibility.value("accessibleText").toBool() || m_accessibility.value("contrastLevel").toInt() > 0;
}

void AppearanceManager::loadAccessibility()
{
    QSettings scoped(settingsFilePath(), QSettings::IniFormat);
    QSettings native;
    auto &settings = settingsFilePath().isEmpty() ? native : scoped;
    settings.beginGroup(QStringLiteral("accessibility"));
    for (const auto &key : settings.childKeys())
        m_accessibility.insert(key, settings.value(key));
    if (!m_accessibility.contains(QStringLiteral("contrastLevel"))
        && (settings.contains(QStringLiteral("increaseContrast")) || settings.contains(QStringLiteral("enhanced")))) {
        const bool increased = m_accessibility.take(QStringLiteral("increaseContrast")).toBool();
        const bool enhanced = m_accessibility.take(QStringLiteral("enhanced")).toBool();
        const int level = enhanced && (increased || m_accessibility.value("accessibleText").toBool()) ? 2 : increased ? 1 : 0;
        m_accessibility.insert(QStringLiteral("contrastLevel"), level);
        settings.setValue(QStringLiteral("contrastLevel"), level);
        settings.remove(QStringLiteral("increaseContrast"));
        settings.remove(QStringLiteral("enhanced"));
    }
    const auto updateOutline = [this](QWidget *, QWidget *current) {
        delete m_focusOutline.data();
        if (current && m_accessibility.value("alwaysFocus").toBool()) {
            m_focusOutline = new FocusOutline(current);
            current->installEventFilter(this);
            m_focusOutline->setGeometry(current->rect());
            m_focusOutline->show();
            m_focusOutline->raise();
        }
    };
    connect(&m_app, &QApplication::focusChanged, this, updateOutline);
    connect(this, &AppearanceManager::accessibilityChanged, this, [this, updateOutline] {
        updateOutline(nullptr, QApplication::focusWidget());
    });
    applyAccessibility();
}

void AppearanceManager::setAccessibilityValue(const QString &key, const QVariant &value)
{
    m_accessibility.insert(key, value);
    QSettings scoped(settingsFilePath(), QSettings::IniFormat);
    QSettings native;
    auto &settings = settingsFilePath().isEmpty() ? native : scoped;
    settings.setValue(QStringLiteral("accessibility/") + key, value);
    applyAccessibility();
    emit accessibilityChanged();
    emit effectsChanged();
}

void AppearanceManager::resetAccessibility()
{
    m_accessibility.clear();
    QSettings scoped(settingsFilePath(), QSettings::IniFormat);
    QSettings native;
    auto &settings = settingsFilePath().isEmpty() ? native : scoped;
    settings.remove(QStringLiteral("accessibility"));
    applyAccessibility();
    emit accessibilityChanged();
    emit effectsChanged();
}

void AppearanceManager::applyAccessibility()
{
    m_app.setProperty("dcAlwaysFocus", m_accessibility.value("alwaysFocus").toBool());
    const auto entry = findAppTheme(m_active.appThemeId);
    const auto uiScale = qBound(75, m_accessibility.value("uiScale", 100).toInt(), 200);
    const auto textScale = qBound(100, m_accessibility.value("textScale", 100).toInt(), 200);
    const bool scaleChanged = m_app.property("dcUiScale").toReal() != uiScale / 100.0;
    m_app.setProperty("dcUiScale", uiScale / 100.0);
    const qreal glyphs = textScale > 100 ? qMax(uiScale, textScale) / 100.0 : uiScale / 100.0;
    const int deficiency = m_accessibility.value("colorVision", 0).toInt();
    const int correction = qBound(0, m_accessibility.value("correction", 100).toInt(), 100);
    const bool glyphScaleChanged = m_app.property("dcIconScale").toReal() != glyphs;
    const bool iconChanged = glyphScaleChanged
        || m_app.property("dcIconDeficiency").toInt() != deficiency
        || m_app.property("dcIconCorrection").toInt() != correction;
    m_app.setProperty("dcIconScale", glyphs);
    m_app.setProperty("dcIconDeficiency", deficiency);
    m_app.setProperty("dcIconCorrection", correction);
    const bool differentiate = m_accessibility.value("differentiate").toBool();
    const bool differentiateChanged = m_app.property("dcDifferentiate").toBool() != differentiate;
    m_app.setProperty("dcDifferentiate", differentiate);
    if (scaleChanged || differentiateChanged || glyphScaleChanged) {
        const auto stylesheet = m_app.styleSheet();
        setBaseStyle(m_styleKey, entry.widgetStyle, entry.widgetMaterial);
        if (m_app.styleSheet() != stylesheet)
            m_app.setStyleSheet(stylesheet);
        for (auto *widget : QApplication::allWidgets()) {
            if (auto *layout = widget->layout()) {
                const auto property = layout->property("dcBaseMargins");
                if (property.isValid()) {
                    const auto margins = property.value<QMargins>();
                    const auto factor = uiScale / 100.0;
                    layout->setContentsMargins(qRound(margins.left() * factor), qRound(margins.top() * factor),
                                               qRound(margins.right() * factor), qRound(margins.bottom() * factor));
                }
                layout->invalidate();
            }
            if (qobject_cast<QTabBar *>(widget)) {
                QEvent relayout(QEvent::StyleChange);
                QApplication::sendEvent(widget, &relayout);
            }
            widget->updateGeometry();
        }
    }

    auto font = m_baseFont;
    if (font.pointSizeF() > 0)
        font.setPointSizeF(font.pointSizeF() * textScale / 100.0);
    else if (font.pixelSize() > 0)
        font.setPixelSize(qRound(font.pixelSize() * textScale / 100.0));
    if (m_app.font() != font)
        m_app.setFont(font);

    const bool reducedMotion = m_accessibility.value("reduceMotion").toBool();
    for (auto effect : {Qt::UI_AnimateMenu, Qt::UI_FadeMenu, Qt::UI_AnimateCombo, Qt::UI_AnimateTooltip, Qt::UI_FadeTooltip}) {
        const auto key = QByteArray("dcNativeEffect") + QByteArray::number(effect);
        if (!m_app.property(key).isValid())
            m_app.setProperty(key, m_app.isEffectEnabled(effect));
        m_app.setEffectEnabled(effect, !reducedMotion && m_app.property(key).toBool());
    }

    auto palette = m_basePalette;
    const auto strength = correction / 100.0;
    const bool glass = !entry.background.compositorMaterial.isEmpty();
    const QColor preferred = materialForeground();
    const bool accessible = accessibleTextEnabled();
    if (glass || deficiency || accessible) {
        const qreal target = m_accessibility.value("contrastLevel").toInt() == 2 ? 7.0 : 4.5;
        constexpr QPalette::ColorRole grounds[]{QPalette::Window, QPalette::Base, QPalette::Button,
            QPalette::ToolTipBase, QPalette::Highlight};
        constexpr QPalette::ColorRole texts[]{QPalette::WindowText, QPalette::Text, QPalette::ButtonText,
            QPalette::ToolTipText, QPalette::HighlightedText};
        for (auto group : {QPalette::Active, QPalette::Inactive, QPalette::Disabled}) {
            for (int i = 0; i < 5; ++i) {
                auto background = DesktopIcon::correctedColor(palette.color(group, grounds[i]), deficiency, strength);
                auto text = palette.color(group, texts[i]);
                if (glass) {
                    const auto gray = qGray(background.rgb());
                    background = QColor(gray, gray, gray);
                    if (i != 4)
                        text = preferred;
                }
                if (accessible || (glass && i != 4)) {
                    const auto targetRatio = accessible ? target : 4.5;
                    if ((!glass || i == 4) && ColorContrast::ratio(text, background) < targetRatio)
                        text = ColorContrast::luminance(background) > 0.179 ? QColor(Qt::black) : QColor(Qt::white);
                    if (ColorContrast::ratio(text, background) < targetRatio) {
                        const auto opponent = ColorContrast::luminance(text) > 0.5 ? QColor(Qt::black) : QColor(Qt::white);
                        for (int step = 1; step <= 20 && ColorContrast::ratio(text, background) < targetRatio; ++step)
                            background = mix(palette.color(group, grounds[i]), opponent, step / 20.0);
                    }
                }
                palette.setColor(group, grounds[i], background);
                palette.setColor(group, texts[i], text);
            }
            if (accessible)
                palette.setColor(group, QPalette::PlaceholderText, palette.color(group, QPalette::Text));
            palette.setColor(group, QPalette::Accent, glass
                ? palette.color(group, QPalette::Highlight)
                : DesktopIcon::correctedColor(m_basePalette.color(group, QPalette::Accent), deficiency, strength));
        }
        if (m_app.palette() != palette)
            m_app.setPalette(palette);
        m_paletteModified = true;
    } else if (m_paletteModified) {
        if (m_active.appThemeId == QStringLiteral("system"))
            m_app.setPalette(QPalette());
        else
            m_app.setPalette(m_basePalette);
        m_paletteModified = false;
    }
    if (iconChanged)
        DesktopIcon::refreshAccessibilityIcons();
    applyWidgetMaterial();
}

QColor AppearanceManager::materialForeground() const
{
    const auto entry = findAppTheme(m_active.appThemeId);
    const auto value = effectiveParamValue(entry, entry.foregroundModeParam).toString();
    const auto automatic = ColorContrast::luminance(m_basePalette.color(QPalette::Window)) > 0.179
        ? QColor(Qt::black) : QColor(Qt::white);
    if (accessibleTextEnabled())
        return automatic;
    if (value == QStringLiteral("light"))
        return Qt::white;
    if (value == QStringLiteral("dark"))
        return Qt::black;
    if (value == QStringLiteral("custom")) {
        const QColor chosen(effectiveParamValue(entry, entry.foregroundColorParam).toString());
        if (chosen.isValid())
            return chosen;
    }
    return automatic;
}

void AppearanceManager::buildAccessibilityControls(QVBoxLayout *layout)
{
    auto *form = new QFormLayout();
    form->setRowWrapPolicy(QFormLayout::WrapLongRows);
    layout->addLayout(form);
    auto *page = layout->parentWidget();
    const auto enabled = [this](const QString &key) { return m_accessibility.value(key).toBool(); };

    const auto toggle = [this, form, page](const QString &key, const QString &name, const QString &description) {
        auto *check = new QCheckBox(name, page);
        check->setObjectName(QStringLiteral("accessibility_") + key);
        check->setToolTip(description);
        check->setAccessibleDescription(description);
        const auto load = [this, check, key] {
            QSignalBlocker block(check);
            check->setChecked(m_accessibility.value(key).toBool());
        };
        load();
        connect(this, &AppearanceManager::accessibilityChanged, check, load);
        connect(check, &QCheckBox::toggled, this, [this, key](bool value) { setAccessibilityValue(key, value); });
        form->addRow(check);
        return check;
    };
    const auto choices = [this, form, page](const QString &key, const QString &name, const QStringList &items) {
        auto *combo = new QComboBox(page);
        combo->setObjectName(QStringLiteral("accessibility_") + key);
        combo->setAccessibleName(name);
        combo->addItems(items);
        const auto load = [this, combo, key] {
            QSignalBlocker block(combo);
            combo->setCurrentIndex(qBound(0, m_accessibility.value(key, 0).toInt(), combo->count() - 1));
        };
        load();
        connect(this, &AppearanceManager::accessibilityChanged, combo, load);
        connect(combo, &QComboBox::activated, this, [this, key](int value) { setAccessibilityValue(key, value); });
        form->addRow(name + u':', combo);
        return combo;
    };
    const auto scale = [this, form, page](const QString &key, const QString &name, int low, int high) {
        auto *row = new QWidget(page);
        auto *fields = new QHBoxLayout(row);
        fields->setContentsMargins(0, 0, 0, 0);
        auto *slider = new QSlider(Qt::Horizontal, row);
        slider->setRange(low, high);
        slider->setTickPosition(QSlider::TicksBelow);
        slider->setTickInterval(25);
        slider->setAccessibleName(name);
        auto *spin = new QSpinBox(row);
        spin->setObjectName(QStringLiteral("accessibility_") + key);
        spin->setRange(low, high);
        spin->setSuffix(QStringLiteral("%"));
        spin->setKeyboardTracking(false);
        spin->setAccessibleName(name);
        const auto load = [this, slider, spin, key] {
            const QSignalBlocker a(slider), b(spin);
            const int value = m_accessibility.value(key, 100).toInt();
            slider->setValue(value);
            spin->setValue(value);
        };
        load();
        connect(this, &AppearanceManager::accessibilityChanged, row, load);
        connect(slider, &QSlider::valueChanged, spin, &QSpinBox::setValue);
        connect(spin, &QSpinBox::valueChanged, this, [this, key](int value) { setAccessibilityValue(key, value); });
        fields->addWidget(slider, 1);
        fields->addWidget(spin);
        form->addRow(name + u':', row);
        return row;
    };

    scale(QStringLiteral("uiScale"), tr("UI Scale"), 75, 200);
    scale(QStringLiteral("textScale"), tr("Text Scale"), 100, 200);
    choices(QStringLiteral("accessibleText"), tr("Text Color Mode"), {tr("Theme Default"), tr("Accessible")});
    auto *level = choices(QStringLiteral("contrastLevel"), tr("Contrast"),
        {tr("Theme Default"), tr("Standard (4.5:1)"), tr("Enhanced (7:1)")});
    level->setToolTip(tr("Standard and Enhanced apply application-wide contrast and can increase backing opacity for readable text."));
    level->setAccessibleDescription(level->toolTip());
    toggle(QStringLiteral("differentiate"), tr("Differentiate Without Color"), tr("Adds a shape indicator to selected material rows."));
    toggle(QStringLiteral("alwaysFocus"), tr("Always Show Focus Indicators"), tr("Outlines the focused control after both pointer and keyboard input."));
    choices(QStringLiteral("colorVision"), tr("Color Vision Deficiency"),
        {tr("None"), tr("Protanopia"), tr("Deuteranopia"), tr("Tritanopia"), tr("Achromatopsia")});
    auto *correction = scale(QStringLiteral("correction"), tr("Correction Strength"), 0, 100);
    toggle(QStringLiteral("reduceMotion"), tr("Reduce Motion"), tr("Disables optional interface transitions without changing character animation."));
    toggle(QStringLiteral("reduceTransparency"), tr("Reduce Transparency"), tr("Adds a neutral coat behind interface content."));
    auto *transparency = scale(QStringLiteral("transparency"), tr("Transparency Reduction"), 0, 100);
    const auto dependencies = [this, correction, transparency, enabled] {
        correction->setEnabled(m_accessibility.value("colorVision").toInt() != 0);
        transparency->setEnabled(enabled(QStringLiteral("reduceTransparency")));
    };
    connect(this, &AppearanceManager::accessibilityChanged, page, dependencies);
    dependencies();
    layout->addStretch();
}
