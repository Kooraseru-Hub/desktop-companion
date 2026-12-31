#include "ElementPreview.h"
#include "AppearanceManager.h"
#include "ColorContrast.h"
#include "MaterialStyle.h"

#include <QApplication>
#include "SidebarNavigation.h"

#include <QCheckBox>
#include <QComboBox>
#include <QCoreApplication>
#include <QFormLayout>
#include <QGroupBox>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMenu>
#include <QPushButton>
#include <QRadioButton>
#include <QScrollArea>
#include <QSlider>
#include <QSpinBox>
#include <QSplitter>
#include <QStackedWidget>
#include <QTabBar>
#include <QTableWidget>
#include <QToolButton>

namespace {

QString tr(const char *label)
{
    return QCoreApplication::translate("ElementPreview", label);
}

QPushButton *button(QWidget *parent, const QString &label, const QString &role = {})
{
    auto *result = new QPushButton(label, parent);
    result->setProperty("dcButtonRole", role);
    return result;
}

} // namespace

QStringList ElementPreview::categories()
{
    return {QStringLiteral("Buttons"), QStringLiteral("Primary Actions"), QStringLiteral("Destructive Actions"),
            QStringLiteral("Navigation Buttons"), QStringLiteral("Tabs"), QStringLiteral("Text Inputs"),
            QStringLiteral("Selection Indicators"), QStringLiteral("Slider Thumbs"), QStringLiteral("Slider Tracks"),
            QStringLiteral("Checkboxes"), QStringLiteral("Menu Selection"), QStringLiteral("Radio Buttons"),
            QStringLiteral("Scrollbars and Splitters"), QStringLiteral("Tables and Containers"),
            QStringLiteral("Tool Buttons")};
}

QWidget *ElementPreview::create(const QString &category, QWidget *parent)
{
    auto *panel = new QWidget(parent);
    auto *layout = new QVBoxLayout(panel);
    layout->setContentsMargins(0, 0, 0, 0);
    if (category == QStringLiteral("All Elements")) {
        auto *row = new QHBoxLayout();
        row->addWidget(button(panel, tr("Button")));
        row->addWidget(new QCheckBox(tr("Checkbox"), panel));
        auto *edit = new QLineEdit(panel);
        edit->setPlaceholderText(tr("Text input"));
        row->addWidget(edit, 1);
        layout->addLayout(row);
    } else if (category == QStringLiteral("Text Inputs")) {
        auto *form = new QFormLayout();
        form->setRowWrapPolicy(QFormLayout::WrapLongRows);
        auto *edit = new QLineEdit(panel);
        edit->setPlaceholderText(tr("Type to test the caret and selection"));
        edit->setClearButtonEnabled(true);
        form->addRow(tr("Text"), edit);
        auto *combo = new QComboBox(panel);
        combo->addItems({tr("First option"), tr("Second option")});
        form->addRow(tr("Combo box"), combo);
        auto *spin = new QSpinBox(panel);
        spin->setValue(25);
        form->addRow(tr("Spin box"), spin);
        layout->addLayout(form);
    } else if (category == QStringLiteral("Selection Indicators") || category == QStringLiteral("Navigation Buttons")) {
        auto *sidebar = new SidebarNavigation(panel);
        sidebar->setHeaderHidden(true);
        sidebar->setAccessibleName(tr("Sample sidebar"));
        sidebar->setObjectName(QStringLiteral("themeSampleSidebar"));
        auto *group = new QTreeWidgetItem(sidebar, {tr("Group")});
        auto *selected = new QTreeWidgetItem(group, {tr("Selected row")});
        new QTreeWidgetItem(group, {tr("Hover this row")});
        new QTreeWidgetItem(sidebar, {tr("Another section")});
        group->setExpanded(true);
        sidebar->setCurrentItem(selected);
        sidebar->setFixedHeight(112);
        layout->addWidget(sidebar);
        if (category == QStringLiteral("Navigation Buttons"))
            layout->addWidget(button(panel, tr("Back"), QStringLiteral("navigation")), 0, Qt::AlignLeading);
        else {
            auto *list = new QListWidget(panel);
            list->setAccessibleName(tr("Sample list"));
            list->addItems({tr("Selected list item"), tr("Another list item")});
            list->setCurrentRow(0);
            list->setFixedHeight(60);
            layout->addWidget(list);
        }
    } else if (category == QStringLiteral("Tabs")) {
        auto *tabs = new QTabBar(panel);
        tabs->addTab(tr("First tab"));
        tabs->addTab(tr("Second tab"));
        tabs->addTab(tr("Disabled"));
        tabs->setTabEnabled(2, false);
        layout->addWidget(tabs);
    } else if (category == QStringLiteral("Slider Thumbs") || category == QStringLiteral("Slider Tracks")) {
        auto *slider = new QSlider(Qt::Horizontal, panel);
        slider->setAccessibleName(tr("Sample slider"));
        slider->setValue(42);
        slider->setTickPosition(QSlider::TicksBelow);
        slider->setTickInterval(20);
        layout->addWidget(slider);
    } else if (category == QStringLiteral("Checkboxes")) {
        auto *off = new QCheckBox(tr("Unchecked"), panel);
        auto *on = new QCheckBox(tr("Checked"), panel);
        auto *mixed = new QCheckBox(tr("Mixed"), panel);
        on->setChecked(true);
        mixed->setTristate(true);
        mixed->setCheckState(Qt::PartiallyChecked);
        layout->addWidget(off);
        layout->addWidget(on);
        layout->addWidget(mixed);
    } else if (category == QStringLiteral("Radio Buttons")) {
        auto *on = new QRadioButton(tr("Selected"), panel);
        on->setChecked(true);
        layout->addWidget(on);
        layout->addWidget(new QRadioButton(tr("Another option"), panel));
    } else if (category == QStringLiteral("Menu Selection")) {
        auto *menuButton = new QToolButton(panel);
        menuButton->setText(tr("Open menu"));
        menuButton->setPopupMode(QToolButton::InstantPopup);
        auto *menu = new QMenu(menuButton);
        menu->addAction(tr("First action"));
        menu->addMenu(tr("Submenu"))->addAction(tr("Nested action"));
        menu->addAction(tr("Disabled action"))->setEnabled(false);
        menuButton->setMenu(menu);
        layout->addWidget(menuButton, 0, Qt::AlignLeading);
    } else if (category == QStringLiteral("Scrollbars and Splitters")) {
        auto *splitter = new QSplitter(Qt::Horizontal, panel);
        auto *list = new QListWidget(splitter);
        list->setAccessibleName(tr("Scrollable items"));
        for (int i = 1; i <= 16; ++i)
            list->addItem(tr("Item %1").arg(i));
        splitter->addWidget(list);
        splitter->addWidget(new QLabel(tr("Drag the divider"), splitter));
        splitter->setFixedHeight(120);
        layout->addWidget(splitter);
    } else if (category == QStringLiteral("Tables and Containers")) {
        auto *group = new QGroupBox(tr("Sample container"), panel);
        auto *content = new QVBoxLayout(group);
        auto *table = new QTableWidget(2, 2, group);
        table->setAccessibleName(tr("Sample table"));
        table->setHorizontalHeaderLabels({tr("Element"), tr("Value")});
        table->setItem(0, 0, new QTableWidgetItem(tr("Selected cell")));
        table->setItem(0, 1, new QTableWidgetItem(tr("Editable")));
        table->setItem(1, 0, new QTableWidgetItem(tr("Second row")));
        table->setCurrentCell(0, 0);
        table->setFixedHeight(120);
        content->addWidget(table);
        layout->addWidget(group);
    } else if (category == QStringLiteral("Tool Buttons")) {
        auto *row = new QHBoxLayout();
        auto *tool = new QToolButton(panel);
        tool->setText(tr("Toggle"));
        tool->setCheckable(true);
        tool->setChecked(true);
        auto *flat = new QToolButton(panel);
        flat->setText(tr("Auto raise"));
        flat->setAutoRaise(true);
        row->addWidget(tool);
        row->addWidget(flat);
        row->addStretch();
        layout->addLayout(row);
    } else {
        const bool primary = category == QStringLiteral("Primary Actions");
        const bool destructive = category == QStringLiteral("Destructive Actions");
        const auto role = primary ? QStringLiteral("primary") : destructive ? QStringLiteral("destructive") : QString();
        auto *row = new QHBoxLayout();
        auto *action = button(panel, primary ? tr("Apply") : destructive ? tr("Delete") : tr("Button"), role);
        auto *checked = button(panel, tr("Toggle"), role);
        checked->setCheckable(true);
        checked->setChecked(true);
        row->addWidget(action);
        row->addWidget(checked);
        row->addStretch();
        layout->addLayout(row);
    }
    return panel;
}

QWidget *ElementPreview::createLab(AppearanceManager *appearance, QWidget *parent)
{
    auto *page = new QWidget(parent);
    page->setObjectName(QStringLiteral("themeLab"));
    auto *layout = new QVBoxLayout(page);
    auto *bar = new QHBoxLayout();
    auto *category = new QComboBox(page);
    category->setObjectName(QStringLiteral("themeLabElement"));
    category->setAccessibleName(tr("Element"));
    category->addItems(categories());
    auto *disabled = new QCheckBox(tr("Disabled"), page);
    disabled->setObjectName(QStringLiteral("themeLabDisabled"));
    bar->addWidget(category, 1);
    bar->addWidget(disabled);
    layout->addLayout(bar);
    auto *host = new QWidget(page);
    host->setObjectName(QStringLiteral("themeLabSample"));
    auto *sample = new QVBoxLayout(host);
    sample->setContentsMargins(0, 0, 0, 0);
    layout->addWidget(host);
    auto *results = new QLabel(page);
    results->setObjectName(QStringLiteral("themeLabContrast"));
    results->setTextFormat(Qt::PlainText);
    results->setWordWrap(true);
    results->setTextInteractionFlags(Qt::TextSelectableByMouse | Qt::TextSelectableByKeyboard);
    auto *scroll = new QScrollArea(page);
    scroll->setFrameShape(QFrame::NoFrame);
    scroll->setWidgetResizable(true);
    scroll->setWidget(results);
    layout->addWidget(scroll, 1);
    const auto updateContrast = [results, category] {
        const auto *material = MaterialStyle::fromStyle(QApplication::style());
        if (!material) {
            results->setText(tr("Color measurements are available for material themes."));
            return;
        }
        QStringList rows;
        bool estimated = false;
        auto scope = category->currentText();
        if (scope == QStringLiteral("Tool Buttons"))
            scope = QStringLiteral("Buttons");
        else if (scope == QStringLiteral("Tables and Containers"))
            scope = QStringLiteral("Selection Indicators");
        for (const auto &reading : material->contrastIssues(QApplication::palette(), true)) {
            if (reading.scope != scope)
                continue;
            rows.append(tr("%1: %2 against %3\n%4:1 (target %5:1)%6").arg(reading.pair,
                reading.foreground.name(), reading.background.name(), ColorContrast::displayRatio(reading.ratio),
                QString::number(reading.minimum), reading.ratio < reading.minimum ? tr(" (low contrast)") : QString()));
            estimated |= reading.estimated;
        }
        if (estimated)
            rows.append(tr("Estimated against the app backing. Glass optics and the desktop behind it can change the result."));
        results->setText(rows.join(QStringLiteral("\n\n")));
    };
    QObject::connect(category, &QComboBox::currentTextChanged, results, updateContrast);
    QObject::connect(appearance, &AppearanceManager::effectsChanged, results, updateContrast);
    QObject::connect(appearance, &AppearanceManager::appearanceChanged, results, updateContrast);
    const auto rebuild = [host, sample, category] {
        if (auto *old = sample->takeAt(0)) {
            delete old->widget();
            delete old;
        }
        sample->addWidget(create(category->currentText(), host));
    };
    QObject::connect(category, &QComboBox::currentTextChanged, host, rebuild);
    QObject::connect(disabled, &QCheckBox::toggled, host, [host](bool on) { host->setEnabled(!on); });
    rebuild();
    updateContrast();
    return page;
}
