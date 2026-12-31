#include "AccessibilityStyle.h"
#include "BackdropWidget.h"
#include "ColorContrast.h"
#include "MaterialStyle.h"
#include "ModernWidgetStyle.h"

#include <QApplication>
#include <QColor>
#include <QImage>
#include <QListWidget>
#include <QPainter>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QScrollBar>
#include <QSplitter>
#include <QStyleFactory>
#include <QStyleOption>
#include <QStyleOptionSlider>
#include <QTableWidget>
#include <algorithm>
#include <cstdio>
#include <cstdlib>

namespace {

int g_failures = 0;

void check(bool cond, const char *msg)
{
    if (!cond) {
        std::fprintf(stderr, "FAIL: %s\n", msg);
        ++g_failures;
    }
}

int countAccentPixelsAlongLine(const QImage &img, const QColor &accent, bool scanRow, int fixedCoord)
{
    int count = 0;
    const int limit = scanRow ? img.width() : img.height();
    for (int i = 0; i < limit; ++i) {
        const QColor c = scanRow ? img.pixelColor(i, fixedCoord) : img.pixelColor(fixedCoord, i);
        const bool close = qAbs(c.red() - accent.red()) <= 6
            && qAbs(c.green() - accent.green()) <= 6
            && qAbs(c.blue() - accent.blue()) <= 6
            && c.alpha() > 200;
        if (close)
            ++count;
    }
    return count;
}

int countOpaquePixelsAlongLine(const QImage &img, bool scanRow, int fixedCoord)
{
    int count = 0;
    const int limit = scanRow ? img.width() : img.height();
    for (int i = 0; i < limit; ++i) {
        const QColor c = scanRow ? img.pixelColor(i, fixedCoord) : img.pixelColor(fixedCoord, i);
        if (c.alpha() > 0)
            ++count;
    }
    return count;
}

void testStyleLayerSeparation()
{
    QStyle *fusion = QStyleFactory::create(QStringLiteral("Fusion"));
    check(fusion != nullptr, "Fusion style available");
    auto *modern = new ModernWidgetStyle(fusion);
    auto *a11yOverModern = new AccessibilityStyle(modern);
    check(MaterialStyle::fromStyle(modern) == nullptr, "ModernWidgetStyle is not MaterialStyle");
    check(MaterialStyle::fromStyle(a11yOverModern) == nullptr, "AccessibilityStyle(Modern) is not MaterialStyle");

    QStyle *fusion2 = QStyleFactory::create(QStringLiteral("Fusion"));
    auto *material = new MaterialStyle(fusion2);
    auto *a11yOverMaterial = new AccessibilityStyle(material);
    check(MaterialStyle::fromStyle(material) == material, "MaterialStyle::fromStyle finds direct MaterialStyle");
    check(MaterialStyle::fromStyle(a11yOverMaterial) == material, "MaterialStyle::fromStyle unwraps AccessibilityStyle");
    check(dynamic_cast<ModernWidgetStyle *>(material) != nullptr, "MaterialStyle subclasses ModernWidgetStyle");

    qApp->setProperty("dcUiScale", 1.0);
    check(modern->pixelMetric(QStyle::PM_SplitterWidth) == 6, "ModernWidgetStyle PM_SplitterWidth == 6 at 100%");
    qApp->setProperty("dcUiScale", 1.5);
    check(a11yOverModern->pixelMetric(QStyle::PM_SplitterWidth) == 9, "AccessibilityStyle scales PM_SplitterWidth to 9 at 150%");
    qApp->setProperty("dcUiScale", 1.0);

    delete a11yOverModern;
    delete a11yOverMaterial;
}

void testSplitterPixels(bool verticalBar)
{
    auto *style = new ModernWidgetStyle(QStyleFactory::create(QStringLiteral("Fusion")));
    QPalette pal = qApp->palette();
    const QColor accent(0x3a, 0x96, 0xdd);
    pal.setColor(QPalette::Active, QPalette::Accent, accent);
    pal.setColor(QPalette::Active, QPalette::Highlight, accent);
    pal.setColor(QPalette::Active, QPalette::Mid, QColor(0x60, 0x64, 0x6c));
    pal.setColor(QPalette::Disabled, QPalette::Mid, QColor(0x45, 0x45, 0x45));

    const int w = verticalBar ? 6 : 40;
    const int h = verticalBar ? 40 : 6;
    const QStyle::State orient = verticalBar ? QStyle::State_Horizontal : QStyle::State_None;

    auto renderState = [&](QStyle::State flags) {
        QImage img(w, h, QImage::Format_ARGB32_Premultiplied);
        img.fill(Qt::transparent);
        QStyleOption opt;
        opt.rect = QRect(0, 0, w, h);
        opt.palette = pal;
        opt.state = QStyle::State_Active | orient | flags;
        QPainter p(&img);
        style->drawControl(QStyle::CE_Splitter, &opt, &p, nullptr);
        return img;
    };

    const QImage idle = renderState(QStyle::State_Enabled);
    const QImage hover = renderState(QStyle::State_Enabled | QStyle::State_MouseOver);
    const QImage drag = renderState(QStyle::State_Enabled | QStyle::State_MouseOver | QStyle::State_Sunken);
    const QImage disabled = renderState(QStyle::State_MouseOver);

    const int idleThickness = countOpaquePixelsAlongLine(idle, verticalBar, 20);
    const int hoverAccent = countAccentPixelsAlongLine(hover, accent, verticalBar, 20);
    const int dragAccent = countAccentPixelsAlongLine(drag, accent, verticalBar, 20);
    const int disabledAccent = countAccentPixelsAlongLine(disabled, accent, verticalBar, 20);
    const int disabledLine = countOpaquePixelsAlongLine(disabled, verticalBar, 20);

    check(idleThickness == 1, verticalBar ? "V-sash idle == 1px" : "H-sash idle == 1px");
    check(hoverAccent == 4, verticalBar ? "V-sash hover == 4px accent" : "H-sash hover == 4px accent");
    check(dragAccent == 4, verticalBar ? "V-sash drag == 4px accent (no click jump)" : "H-sash drag == 4px accent (no click jump)");
    check(disabledAccent == 0 && disabledLine == 1, verticalBar ? "V-sash disabled muted 1px, no accent" : "H-sash disabled muted 1px, no accent");

    // Full-length check
    const int hoverLength = countAccentPixelsAlongLine(hover, accent, !verticalBar, 3);
    check(hoverLength == 40, verticalBar ? "V-sash spans full height" : "H-sash spans full width");

    delete style;
}

void testSplitterPersistenceAndHandlePolish()
{
    auto *style = new ModernWidgetStyle(QStyleFactory::create(QStringLiteral("Fusion")));
    QSplitter splitter(Qt::Horizontal);
    auto *left = new QWidget();
    auto *right = new QWidget();
    splitter.addWidget(left);
    splitter.addWidget(right);
    splitter.resize(500, 200);
    splitter.setSizes({180, 314});
    const QByteArray saved = splitter.saveState();

    auto *handle = splitter.handle(1);
    handle->setAttribute(Qt::WA_Hover, false);
    check(!handle->testAttribute(Qt::WA_Hover), "Handle starts without WA_Hover");
    style->polish(handle);
    check(handle->testAttribute(Qt::WA_Hover), "ModernWidgetStyle::polish enables WA_Hover on handle");
    style->unpolish(handle);
    check(!handle->testAttribute(Qt::WA_Hover), "ModernWidgetStyle::unpolish restores WA_Hover on handle");

    splitter.setSizes({300, 194});
    check(splitter.restoreState(saved), "QSplitter::restoreState succeeds");
    check(qAbs(splitter.sizes().at(0) - 180) <= 2, "Restored splitter size matches saved position");

    delete style;
}

void testScrollBarHitTesting()
{
    auto *style = new ModernWidgetStyle(QStyleFactory::create(QStringLiteral("Fusion")));

    auto verifyBar = [&](Qt::Orientation orient, Qt::LayoutDirection dir) {
        QStyleOptionSlider sb;
        sb.orientation = orient;
        sb.direction = dir;
        sb.rect = (orient == Qt::Horizontal) ? QRect(0, 0, 200, 10) : QRect(0, 0, 10, 200);
        sb.minimum = 0;
        sb.maximum = 100000;
        sb.pageStep = 100;
        sb.sliderPosition = 0;

        check(style->subControlRect(QStyle::CC_ScrollBar, &sb, QStyle::SC_ScrollBarSubLine).isEmpty(), "SubLine collapsed");
        check(style->subControlRect(QStyle::CC_ScrollBar, &sb, QStyle::SC_ScrollBarAddLine).isEmpty(), "AddLine collapsed");

        const QRect thumbMin = style->subControlRect(QStyle::CC_ScrollBar, &sb, QStyle::SC_ScrollBarSlider);
        const int lenMin = (orient == Qt::Horizontal) ? thumbMin.width() : thumbMin.height();
        check(lenMin >= 24, "Minimum scrollbar thumb length >= 24px on large range");
        check(style->hitTestComplexControl(QStyle::CC_ScrollBar, &sb, thumbMin.center()) == QStyle::SC_ScrollBarSlider,
              "hitTest returns SC_ScrollBarSlider inside thumb (min)");

        if (orient == Qt::Horizontal) {
            if (dir == Qt::LeftToRight)
                check(thumbMin.left() == 0, "LTR horizontal thumb at minimum starts at left=0");
            else
                check(thumbMin.right() == 199, "RTL horizontal thumb at minimum starts at right=199");
        } else {
            check(thumbMin.top() == 0, "Vertical thumb at minimum starts at top=0");
        }

        sb.sliderPosition = sb.maximum;
        const QRect thumbMax = style->subControlRect(QStyle::CC_ScrollBar, &sb, QStyle::SC_ScrollBarSlider);
        if (orient == Qt::Horizontal) {
            if (dir == Qt::LeftToRight)
                check(thumbMax.right() == 199, "LTR horizontal thumb at maximum ends at right=199");
            else
                check(thumbMax.left() == 0, "RTL horizontal thumb at maximum ends at left=0");
        } else {
            check(thumbMax.bottom() == 199, "Vertical thumb at maximum ends at bottom=199");
        }

        const QRect subPage = style->subControlRect(QStyle::CC_ScrollBar, &sb, QStyle::SC_ScrollBarSubPage);
        check(!subPage.isEmpty(), "SubPage non-empty at maximum");
        check(style->hitTestComplexControl(QStyle::CC_ScrollBar, &sb, subPage.center()) == QStyle::SC_ScrollBarSubPage,
              "hitTest returns SC_ScrollBarSubPage in subPage track");
        check(style->hitTestComplexControl(QStyle::CC_ScrollBar, &sb, QPoint(-5, -5)) == QStyle::SC_None,
              "hitTest returns SC_None outside scrollbar rect");
    };

    verifyBar(Qt::Horizontal, Qt::LeftToRight);
    verifyBar(Qt::Horizontal, Qt::RightToLeft);
    verifyBar(Qt::Vertical, Qt::LeftToRight);

    delete style;
}

void testMaterialSelectiveViewportAndRestore()
{
    auto *style = new MaterialStyle(QStyleFactory::create(QStringLiteral("Fusion")));
    QListWidget list;
    QPlainTextEdit editor;
    QTableWidget table;

    list.show();
    editor.show();
    table.show();

    const bool listAutoFillBefore = list.viewport()->autoFillBackground();
    const bool editorAutoFillBefore = editor.viewport()->autoFillBackground();
    const int listFrameBefore = list.frameStyle();

    style->polish(&list);
    style->polish(&editor);
    style->polish(&table);

    check(!list.viewport()->autoFillBackground(), "Single-column list viewport is translucent");
    check(editor.viewport()->autoFillBackground(), "Dense text editor keeps readable backing");
    check(table.viewport()->autoFillBackground(), "Data table keeps readable backing");

    style->unpolish(&list);
    style->unpolish(&editor);
    style->unpolish(&table);

    check(list.viewport()->autoFillBackground() == listAutoFillBefore, "List autoFill restored on unpolish");
    check(editor.viewport()->autoFillBackground() == editorAutoFillBefore, "Editor autoFill restored on unpolish");
    check(list.frameStyle() == listFrameBefore, "List frameStyle restored on unpolish");

    delete style;
}

void testMaterialItemStates()
{
    MaterialStyle style(QStyleFactory::create(QStringLiteral("Fusion")));
    ResolvedBackground backing;
    backing.type = QStringLiteral("solid");
    backing.solidColor = QColor("#181818");
    style.setMaterial({}, backing, {}, 0, 1);

    const auto pixel = [&](QStyle::State state) {
        QStyleOptionViewItem item;
        item.rect = QRect(0, 0, 100, 25);
        item.state = QStyle::State_Active | QStyle::State_Enabled | state;
        item.palette.setColor(QPalette::Active, QPalette::WindowText, Qt::white);
        QImage image(item.rect.size(), QImage::Format_ARGB32_Premultiplied);
        image.fill(backing.solidColor);
        QPainter painter(&image);
        style.drawControl(QStyle::CE_ItemViewItem, &item, &painter);
        return image.pixelColor(50, 12).red();
    };
    const auto idle = pixel(QStyle::State_None);
    const auto hover = pixel(QStyle::State_MouseOver);
    const auto selected = pixel(QStyle::State_Selected);
    check(idle < hover && hover < selected, "Selection has a persistent treatment stronger than hover");
    check(selected == pixel(QStyle::State_Selected | QStyle::State_MouseOver),
          "Hover never adds a second coat to the selected row");
}

void testElementStateValues()
{
    MaterialStyle style(QStyleFactory::create(QStringLiteral("Fusion")));
    ResolvedBackground backdrop;
    backdrop.type = QStringLiteral("solid");
    backdrop.solidColor = Qt::black;
    const auto role = QStringLiteral("buttons");
    ThemeWidgetMaterial material;
    const auto add = [&](ElementState state, ElementChannel channel, QColor color) {
        const auto key = elementStateKey(role, state, channel);
        material.stateColors.insert(key, {color, key});
    };
    add(ElementState::Normal, ElementChannel::Background, Qt::black);
    add(ElementState::Normal, ElementChannel::Foreground, Qt::white);
    add(ElementState::Hovered, ElementChannel::Foreground, Qt::black);
    add(ElementState::Focused, ElementChannel::Border, Qt::green);
    style.setMaterial(material, backdrop, {}, 0, 0);

    const auto normal = style.elementAppearance(role, ElementState::Normal, qApp->palette());
    const auto hovered = style.elementAppearance(role, ElementState::Hovered, qApp->palette());
    const auto focused = style.elementAppearance(role, ElementState::Focused, qApp->palette());
    const auto disabled = style.elementAppearance(role, ElementState::Disabled, qApp->palette());
    check(normal.contrast > normal.minimum && hovered.contrast < hovered.minimum,
          "State-specific foreground changes the contrast of only that state");
    check(focused.border == QColor(Qt::green) && hovered.border.alpha() == 0,
          "Focus border is independent of hover and normal");
    check(disabled.minimum == 0, "Disabled controls have no contrast cutoff");
}

void testContrastMath()
{
    const QColor white(Qt::white);
    const QColor black(Qt::black);
    check(qAbs(ColorContrast::ratio(white, black) - 21.0) < 0.00001, "White and black have a 21:1 ratio");
    check(ColorContrast::ratio(white, white) == 1.0, "Identical colors have a 1:1 ratio");
    const QColor pass("#767676");
    const QColor fail("#777777");
    check(ColorContrast::ratio(pass, white) > 4.5 && ColorContrast::ratio(fail, white) < 4.5,
          "The sRGB text threshold distinguishes #767676 from #777777 on white");
    check(ColorContrast::displayRatio(4.4999) == QStringLiteral("4.49"),
          "A below-target ratio is not displayed rounded up to the target");

    QImage pixel(1, 1, QImage::Format_ARGB32_Premultiplied);
    pixel.fill(QColor("#181818"));
    const QColor coat(255, 255, 255, 96);
    QPainter painter(&pixel);
    painter.fillRect(pixel.rect(), coat);
    painter.end();
    const QColor calculated = ColorContrast::over(coat, QColor("#181818"));
    check(qAbs(calculated.red() - pixel.pixelColor(0, 0).red()) <= 1,
          "Source-over contrast uses the same sRGB channel composition as the actual Qt surface");
    check(ColorContrast::over(QColor(255, 255, 255, 0), black) == black,
          "A transparent color contributes no luminance to its backing");
}

void testControlColorsAndContrast()
{
    MaterialStyle style(QStyleFactory::create(QStringLiteral("Fusion")));
    ResolvedBackground background;
    background.type = QStringLiteral("solid");
    background.solidColor = Qt::black;
    ThemeWidgetMaterial material;
    material.colors[QStringLiteral("all")].insert(ControlColorSlot::Text, {Qt::white, QStringLiteral("allText")});
    material.colors[QStringLiteral("buttons")].insert(ControlColorSlot::Text, {QColor("#eeeeee"), QStringLiteral("buttonText")});
    material.colors[QStringLiteral("primary")].insert(ControlColorSlot::Fill, {Qt::black, QStringLiteral("primaryFill")});
    material.colors[QStringLiteral("primary")].insert(ControlColorSlot::Text, {Qt::yellow, QStringLiteral("primaryText")});
    material.colors[QStringLiteral("destructive")].insert(ControlColorSlot::Fill, {QColor("#eeeeee"), QStringLiteral("destructiveFill")});
    material.colors[QStringLiteral("all")].insert(ControlColorSlot::Focus, {Qt::black, QStringLiteral("focus")});
    style.setMaterial(material, background, {}, 0, 0);

    QPalette palette = qApp->palette();
    palette.setColor(QPalette::Active, QPalette::Base, Qt::black);
    palette.setColor(QPalette::Active, QPalette::WindowText, Qt::white);
    palette.setColor(QPalette::Disabled, QPalette::ButtonText, Qt::gray);
    const auto hasIssue = [&style, &palette](const QString &id, const QString &second = {}) {
        const auto issues = style.contrastIssues(palette);
        return std::any_of(issues.cbegin(), issues.cend(), [&](const auto &issue) {
            return issue.parameterIds.contains(id) && (second.isEmpty() || issue.parameterIds.contains(second));
        });
    };
    check(hasIssue(QStringLiteral("destructiveFill"), QStringLiteral("buttonText")),
          "Destructive fill uses inherited button text and reports both source properties");
    check(!hasIssue(QStringLiteral("primaryFill")), "Primary action colors resolve independently");
    const auto audit = style.contrastIssues(palette, true);
    check(std::any_of(audit.cbegin(), audit.cend(), [](const auto &reading) {
        return reading.scope == QStringLiteral("Primary Actions") && reading.ratio >= reading.minimum
            && reading.foreground.isValid() && reading.background.isValid();
    }), "The lab exposes passing contrast and the actual model inputs");
    check(hasIssue(QStringLiteral("focus")), "Focus contrast is checked independently of action colors");

    material.colors[QStringLiteral("all")][ControlColorSlot::Focus] = {Qt::green, QStringLiteral("focus")};
    material.colors.remove(QStringLiteral("destructive"));
    style.setMaterial(material, background, {}, 0, 0);
    check(!hasIssue(QStringLiteral("destructiveFill")), "Resetting an override removes its warning");
    check(!hasIssue(QStringLiteral("focus")), "Increasing focus contrast clears its warning");

    const auto drawButton = [&style, &palette](const QString &role, QStyle::State state) {
        QPushButton button;
        button.setProperty("dcButtonRole", role);
        QStyleOptionButton option;
        option.rect = QRect(0, 0, 140, 34);
        option.text = QStringLiteral("Apply");
        option.palette = palette;
        option.state = state;
        QImage image(option.rect.size(), QImage::Format_ARGB32_Premultiplied);
        image.fill(Qt::black);
        QPainter painter(&image);
        style.drawControl(QStyle::CE_PushButton, &option, &painter, &button);
        painter.end();
        return image;
    };
    const auto contains = [](const QImage &image, const QColor &color) {
        for (int row = 0; row < image.height(); ++row)
            if (countAccentPixelsAlongLine(image, color, true, row) > 0)
                return true;
        return false;
    };
    const auto active = QStyle::State_Enabled | QStyle::State_Active;
    for (auto interaction : {QStyle::State_None, QStyle::State_MouseOver, QStyle::State_Sunken}) {
        const auto image = drawButton(QStringLiteral("primary"), active | interaction);
        check(contains(image, Qt::yellow), "Primary label keeps its color through hover and press");
    }
    const auto focused = drawButton(QStringLiteral("primary"), active | QStyle::State_HasFocus | QStyle::State_KeyboardFocusChange);
    check(contains(focused, Qt::green), "Focused action renders the independent focus color");
    check(!contains(drawButton(QStringLiteral("primary"), QStyle::State_Active), Qt::yellow),
          "Disabled buttons use the disabled text palette");
    check(!contains(drawButton(QString(), active), Qt::yellow), "Ordinary buttons do not use the action color");
}

} // namespace

int main(int argc, char *argv[])
{
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QApplication app(argc, argv);

    testStyleLayerSeparation();
    testSplitterPixels(true);
    testSplitterPixels(false);
    testSplitterPersistenceAndHandlePolish();
    testScrollBarHitTesting();
    testMaterialSelectiveViewportAndRestore();
    testMaterialItemStates();
    testContrastMath();
    testElementStateValues();
    testControlColorsAndContrast();

    if (g_failures == 0) {
        std::printf("ALL STYLE/SPLITTER/SCROLLBAR TESTS PASSED\n");
        return 0;
    }
    std::fprintf(stderr, "%d test failure(s)\n", g_failures);
    return 1;
}
