#include "AppearancePage.h"
#include "AppearanceProbe.h"

#include "AppearanceManager.h"
#include "MaterialStyle.h"
#include "WindowEffects.h"

#include <QAbstractButton>
#include <QApplication>
#include <QCryptographicHash>
#include <QLabel>
#include <QLineEdit>
#include <QImage>
#include <QCheckBox>
#include <QComboBox>
#include <QContextMenuEvent>
#include <QDir>
#include <QDoubleSpinBox>
#include <QGuiApplication>
#include <QHoverEvent>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPalette>
#include <QSaveFile>
#include <QScrollArea>
#include <QScrollBar>
#include <QSpinBox>
#include <QSplitter>
#include <QStyle>
#include <QTabWidget>
#include <QTimer>
#include <QToolTip>
#include <QTreeView>
#include <QTreeWidget>
#include <QTreeWidgetItemIterator>
#include <QWindow>

#include <algorithm>

namespace {
QModelIndex themeIndex(const QAbstractItemModel &model, const QModelIndex &parent, const QString &id)
{
    for (int i = 0; i < model.rowCount(parent); ++i) {
        const auto index = model.index(i, 0, parent);
        if (index.data(Qt::UserRole + 1).toString() == id)
            return index;
        const auto child = themeIndex(model, index, id);
        if (child.isValid())
            return child;
    }
    return {};
}

QAbstractButton *findButton(QWidget &window, const QString &name)
{
    for (auto *button : window.findChildren<QAbstractButton *>()) {
        if (button->isVisible() && (button->objectName() == name || button->accessibleName() == name
            || QString(button->text()).remove(u'&') == name))
            return button;
    }
    return nullptr;
}

bool selectSettingsSection(QWidget &window, const QString &section, const QString &group = {})
{
    auto *navigation = window.findChild<QTreeWidget *>(QStringLiteral("settingsNavigation"));
    if (!navigation || !navigation->isVisible())
        return false;
    for (QTreeWidgetItemIterator it(navigation); *it; ++it) {
        auto *item = *it;
        if (item->isHidden() || (item->data(0, Qt::UserRole + 1).toString() != section && item->text(0) != section)
            || (!group.isEmpty() && item->data(0, Qt::UserRole + 2).toString() != group))
            continue;
        for (auto *parent = item->parent(); parent; parent = parent->parent())
            parent->setExpanded(true);
        navigation->setCurrentItem(item);
        navigation->setFocus(Qt::TabFocusReason);
        return navigation->currentItem() == item;
    }
    return false;
}

QJsonObject state(QWidget &window, AppearanceManager &appearance)
{
    QJsonArray buttons;
    for (auto *button : window.findChildren<QAbstractButton *>()) {
        if (button->isVisible())
            buttons.append(QJsonObject{{"id", button->objectName()}, {"text", button->text()},
                {"name", button->accessibleName()}, {"enabled", button->isEnabled()},
                {"width", button->width()}, {"height", button->height()}});
    }
    const auto selection = appearance.activeSelection();
    const auto material = appearance.resolvedBackground();
    const auto *handle = window.windowHandle();
    const auto *style = MaterialStyle::fromStyle(QApplication::style());
    const auto *popup = QApplication::activePopupWidget();
    const auto *options = window.findChild<QWidget *>(QStringLiteral("themeOptionsScroll"));
    const auto *appearancePage = window.findChild<AppearancePage *>();
    const auto *navigation = window.findChild<QTreeWidget *>(QStringLiteral("settingsNavigation"));
    const auto *section = navigation && navigation->isVisible() ? navigation->currentItem() : nullptr;
    QJsonObject warnings;
    for (auto *button : window.findChildren<QAbstractButton *>()) {
        if (!button->isVisible())
            continue;
        const auto name = button->objectName();
        if (name.startsWith(QStringLiteral("themeWarning_")))
            warnings.insert(name.mid(13), button->accessibleDescription());
        else if (name.startsWith(QStringLiteral("element_")) && name.endsWith(QStringLiteral("_ratio_warning")))
            warnings.insert(name, button->accessibleDescription());
    }
    QJsonObject captionIcon;
    if (const auto *label = window.findChild<QLabel *>(QStringLiteral("windowCaptionIcon")); label && label->isVisible()) {
        const auto pixmap = label->pixmap();
        const auto pixels = pixmap.toImage().convertToFormat(QImage::Format_RGBA8888);
        const auto bytes = QByteArrayView(reinterpret_cast<const char *>(pixels.constBits()), pixels.sizeInBytes());
        captionIcon = {{"width", pixmap.deviceIndependentSize().width()},
            {"digest", QString::fromLatin1(QCryptographicHash::hash(bytes, QCryptographicHash::Sha256).toHex())}};
    }
    QJsonArray labElements;
    const auto *lab = window.findChild<QComboBox *>(QStringLiteral("themeLabElement"));
    const auto *labResults = window.findChild<QLabel *>(QStringLiteral("themeLabContrast"));
    const auto *labSample = window.findChild<QWidget *>(QStringLiteral("themeLabSample"));
    if (lab && lab->isVisible())
        for (int i = 0; i < lab->count(); ++i)
            labElements.append(lab->itemText(i));
    const auto *settingsSplitter = window.findChild<QSplitter *>(QStringLiteral("settingsSplitter"));
    QJsonArray settingsWidths;
    if (settingsSplitter && settingsSplitter->isVisible())
        for (int width : settingsSplitter->sizes())
            settingsWidths.append(width);
    const auto caption = [&window](const QString &name) {
        const auto *label = window.findChild<QLabel *>(name);
        return label && label->isVisible() ? label->text() : QString();
    };
    return {{"captionIcon", captionIcon}, {"platform", QGuiApplication::platformName()},
        {"pid", QCoreApplication::applicationPid()}, {"exe", QCoreApplication::applicationFilePath()},
        {"title", window.windowTitle()}, {"captionTitle", caption(QStringLiteral("windowCaptionTitle"))},
        {"captionSubtitle", caption(QStringLiteral("windowCaptionSubtitle"))}, {"theme", selection.appThemeId},
        {"iconTheme", selection.iconThemeId}, {"desktopIconTheme", QIcon::themeName()},
        {"pending", appearance.hasPendingChanges()}, {"savedTheme", appearance.savedSelection().appThemeId},
        {"params", QJsonObject::fromVariantMap(selection.overridesForTheme(selection.appThemeId))},
        {"style", QApplication::style()->objectName()}, {"dpr", window.devicePixelRatioF()},
        {"opticalTiles", style ? style->gpuTiles() : 0},
        {"opticalWorkerPid", style ? style->opticalWorkerPid() : 0},
        {"opticalWorkerAvailable", style && style->opticalWorkerAvailable()},
        {"guiGpuId", appearance.guiGpuId()},
        {"guiGpuStatus", QJsonObject::fromVariantMap(appearance.guiGpuStatus())},
        {"popup", popup ? popup->objectName() : QString()},
        {"customizingTheme", options && options->isVisible()},
        {"activeOptionTab", options && options->isVisible() && appearancePage
            ? appearancePage->property("activeOptionGroup").toString() : QString()},
        {"settingsSection", section ? section->data(0, Qt::UserRole + 1).toString() : QString()},
        {"labElements", labElements}, {"labElement", lab && lab->isVisible() ? lab->currentText() : QString()},
        {"labContrast", labResults && labResults->isVisible() ? labResults->text() : QString()},
        {"labSampleEnabled", labSample && labSample->isVisible() && labSample->isEnabled()},
        {"warnings", warnings}, {"settingsWidths", settingsWidths},
        {"windowColor", QApplication::palette().color(QPalette::Window).name()},
        {"opacity", material.opacity}, {"blurRequested", appearance.resolvedBlurBehind()},
        {"blurAvailable", WindowEffects::isBlurBehindSupported()}, {"alpha", handle ? handle->format().alphaBufferSize() : -2},
        {"frameless", window.windowFlags().testFlag(Qt::FramelessWindowHint)},
        {"translucent", window.testAttribute(Qt::WA_TranslucentBackground)},
        {"opaquePaint", window.testAttribute(Qt::WA_OpaquePaintEvent)},
        {"fullscreen", window.isFullScreen()}, {"maximized", window.isMaximized()},
        {"minimized", window.isMinimized()}, {"width", window.width()}, {"height", window.height()},
        {"focus", window.focusWidget() ? window.focusWidget()->objectName() : QString()},
        {"modal", QApplication::activeModalWidget() ? QApplication::activeModalWidget()->windowTitle() : QString()},
        {"buttons", buttons}};
}

bool runCommand(QWidget &window, AppearanceManager &appearance, const QJsonObject &request, QString &error)
{
    const auto command = request.value("op").toString();
    const auto name = request.value("name").toString();
    const auto value = request.value("value");
    if (command == "state")
        return true;
    if (command == "lab-element") {
        auto *selector = window.findChild<QComboBox *>(QStringLiteral("themeLabElement"));
        if (!selector || !selector->isVisible())
            return false;
        const int index = selector->findText(name);
        if (index < 0)
            return false;
        selector->setCurrentIndex(index);
        return true;
    }
    if (command == "element-color") {
        auto *field = window.findChild<QLineEdit *>(name);
        if (!field || !field->isVisible() || !field->isEnabled())
            return false;
        field->setText(value.toString());
        if (!field->hasAcceptableInput())
            return false;
        field->setModified(true);
        Q_EMIT field->editingFinished();
        return true;
    }
    if (command == "sidebar-pointer" || command == "tree-expanded") {
        auto *tree = window.findChild<QTreeView *>(name);
        if (!tree || !tree->isVisible())
            return false;
        const auto items = tree->model()->match(tree->model()->index(0, 0), Qt::DisplayRole, value.toString(), 1,
                                               Qt::MatchExactly | Qt::MatchRecursive);
        if (items.isEmpty())
            return false;
        const auto index = items.first();
        if (command == "tree-expanded")
            return tree->isExpanded(index);
        tree->scrollTo(index);
        const auto rect = tree->visualRect(index);
        if (rect.isEmpty())
            return false;
        const auto region = request.value("region").toString();
        QPoint point = rect.center();
        if (region == QStringLiteral("gutter"))
            point.setX(tree->layoutDirection() == Qt::RightToLeft
                ? rect.right() + tree->indentation() / 2 : rect.left() - tree->indentation() / 2);
        else if (region == QStringLiteral("edge"))
            point.setX(tree->layoutDirection() == Qt::RightToLeft ? rect.left() + 2 : rect.right() - 2);
        auto *viewport = tree->viewport();
        const auto send = [viewport](QEvent::Type type, const QPoint &at, Qt::MouseButton button, Qt::MouseButtons held) {
            QMouseEvent event(type, at, viewport->mapToGlobal(at), button, held, Qt::NoModifier);
            QCoreApplication::sendEvent(viewport, &event);
        };
        if (request.value("gesture").toString() == QStringLiteral("hover")) {
            send(QEvent::MouseMove, point, Qt::NoButton, Qt::NoButton);
        } else {
            send(QEvent::MouseButtonPress, point, Qt::LeftButton, Qt::LeftButton);
            const int delta = request.value("delta").toInt();
            point.ry() += delta;
            if (delta)
                send(QEvent::MouseMove, point, Qt::NoButton, Qt::LeftButton);
            send(QEvent::MouseButtonRelease, point, Qt::LeftButton, Qt::NoButton);
        }
        return true;
    }
    if (command == "settings-section") {
        if (name == QStringLiteral("customize") || name == QStringLiteral("lab") || name == QStringLiteral("application")) {
            auto *page = window.findChild<AppearancePage *>();
            return page && selectSettingsSection(window, QStringLiteral("application"))
                && page->showSection(name, value.toString());
        }
        return selectSettingsSection(window, name, value.toString());
    }
    if (command == "tab") {
        if (name == QStringLiteral("settingsTabs")) {
            const auto section = value.toString();
            return selectSettingsSection(window, section == QStringLiteral("Appearance") ? QStringLiteral("application") : section);
        }
        if (name == QStringLiteral("themeOptionsTabs")) {
            auto *page = window.findChild<AppearancePage *>();
            return page && selectSettingsSection(window, QStringLiteral("application"))
                && page->showSection(QStringLiteral("customize"), value.toString());
        }
        if (name == QStringLiteral("appearanceTabs"))
            return selectSettingsSection(window, value.toString() == QStringLiteral("Icon Theme") ? QStringLiteral("icons") : QStringLiteral("application"));
        auto *tabs = window.findChild<QTabWidget *>(name);
        if (!tabs)
            return false;
        const int index = tabs->indexOf(tabs->findChild<QWidget *>(value.toString()));
        if (index >= 0) {
            tabs->setCurrentIndex(index);
            return true;
        }
        for (int i = 0; i < tabs->count(); ++i) {
            if (tabs->tabText(i) == value.toString()) {
                tabs->setCurrentIndex(i);
                return true;
            }
        }
        return false;
    }
    if (command == "accessibility") {
        auto *field = window.findChild<QWidget *>(QStringLiteral("accessibility_") + name);
        if (!field || !field->isVisible() || !field->isEnabled())
            return false;
        if (auto *check = qobject_cast<QCheckBox *>(field)) {
            check->setChecked(value.toBool());
        } else if (auto *spin = qobject_cast<QSpinBox *>(field)) {
            spin->setValue(value.toInt());
        } else if (auto *combo = qobject_cast<QComboBox *>(field)) {
            if (value.toInt() < 0 || value.toInt() >= combo->count())
                return false;
            combo->setCurrentIndex(value.toInt());
            Q_EMIT combo->activated(value.toInt());
        } else {
            return false;
        }
        return true;
    }
    if (command == "open-combo") {
        auto *field = window.findChild<QComboBox *>(name);
        if (!field || !field->isVisible())
            return false;
        field->showPopup();
        return true;
    }
    if (command == "scope") {
        auto *selector = window.findChild<QComboBox *>(QStringLiteral("themeMaterialScope"));
        const int index = selector ? selector->findText(value.toString()) : -1;
        if (index < 0 || !selector->isVisible())
            return false;
        selector->setCurrentIndex(index);
        return true;
    }
    if (command == "select") {
        const bool icons = request.value("icons").toBool();
        auto *tree = window.findChild<QTreeView *>(icons ? "iconThemes" : "applicationThemes");
        if (!tree)
            return false;
        const auto index = themeIndex(*tree->model(), {}, name);
        if (!index.isValid())
            return false;
        if (!selectSettingsSection(window, icons ? QStringLiteral("icons") : QStringLiteral("application")))
            return false;
        for (auto parent = index.parent(); parent.isValid(); parent = parent.parent())
            tree->setExpanded(parent, true);
        tree->setCurrentIndex(index);
        tree->scrollTo(index);
        tree->setFocus();
        return true;
    }
    if (command == "click" || command == "focus" || command == "tooltip"
        || command == "press" || command == "hover" || command == "clear-hover") {
        auto *button = findButton(window, name);
        if (!button)
            return false;
        if (command == "focus") {
            button->setFocus(Qt::TabFocusReason);
        } else if (command == "tooltip") {
            QToolTip::showText(button->mapToGlobal(button->rect().center()), button->toolTip(), button);
        } else if (command == "press" || command == "hover" || command == "clear-hover") {
            button->setAttribute(Qt::WA_UnderMouse, command != "clear-hover");
            button->setDown(command == "press");
            button->update();
        } else if (button->isEnabled()) {
            QTimer::singleShot(0, button, &QAbstractButton::click);
        } else {
            return false;
        }
        return true;
    }
    if (command == "dialog") {
        auto *box = qobject_cast<QMessageBox *>(QApplication::activeModalWidget());
        if (!box)
            return false;
        auto *button = box->button(static_cast<QMessageBox::StandardButton>(value.toInt()));
        if (!button)
            return false;
        QTimer::singleShot(0, button, &QAbstractButton::click);
        return true;
    }
    if (command == "theme-slider-focus") {
        auto *slider = window.findChild<QWidget *>(QStringLiteral("themeSlider_") + name);
        if (!slider || !slider->isVisible())
            return false;
        slider->setFocus(Qt::TabFocusReason);
        return true;
    }
    if (command == "caption-menu") {
        auto *caption = window.findChild<QWidget *>(QStringLiteral("windowChrome"));
        if (!caption || !caption->isVisible())
            return false;
        const QPoint anchor(caption->width() / 3, caption->height() / 2);
        QContextMenuEvent event(QContextMenuEvent::Keyboard, anchor, caption->mapToGlobal(anchor));
        QCoreApplication::sendEvent(caption, &event);
        return event.isAccepted();
    }
    if (command == "popup-close") {
        auto *popup = QApplication::activePopupWidget();
        if (popup && popup->objectName() == QStringLiteral("windowChromeMenu"))
            popup->close();
        return true;
    }
    if (command == "color-option") {
        auto *page = window.findChild<AppearancePage *>();
        return page && page->setColorOption(name, value.isNull() ? QVariant() : value.toVariant());
    }
    if (command == "option") {
        const auto id = QStringLiteral("themeOption_") + name;
        if (auto *combo = window.findChild<QComboBox *>(id)) {
            const int index = combo->findData(value.toString());
            if (index < 0)
                return false;
            combo->setCurrentIndex(index);
            Q_EMIT combo->activated(index);
            return true;
        }
        if (auto *spin = window.findChild<QSpinBox *>(id)) {
            spin->setValue(value.toInt());
            return true;
        }
        if (auto *spin = window.findChild<QDoubleSpinBox *>(id)) {
            spin->setValue(value.toDouble());
            return true;
        }
        if (auto *checkbox = window.findChild<QCheckBox *>(id); checkbox && checkbox->isEnabled()) {
            checkbox->setChecked(value.toBool());
            return true;
        }
        const auto selection = appearance.activeSelection();
        const auto theme = appearance.findAppTheme(selection.appThemeId);
        for (const auto &parameter : theme.parameters) {
            if (parameter.id != name || parameter.visible)
                continue;
            if (parameter.type == QStringLiteral("enum")) {
                const auto requested = value.toString();
                const bool valid = std::any_of(parameter.options.cbegin(), parameter.options.cend(),
                    [&requested](const ThemeParamOption &option) { return option.value == requested; });
                if (!valid)
                    return false;
                auto preview = selection;
                preview.paramOverrides[theme.id].insert(name, requested);
                return appearance.preview(preview, &error);
            }
        }
        return false;
    }
    if (command == "preview") {
        auto selection = appearance.activeSelection();
        if (!name.isEmpty())
            selection.appThemeId = name;
        selection.paramOverrides[selection.appThemeId] = request.value("params").toObject().toVariantMap();
        return appearance.preview(selection, &error);
    }
    if (command == "resize") {
        window.resize(request.value("w").toInt(), request.value("h").toInt());
        return true;
    }
    if (command == "scroll") {
        auto *area = window.findChild<QAbstractScrollArea *>(name);
        if (!area)
            return false;
        auto *bar = area->verticalScrollBar();
        bar->setValue(value.toBool() ? bar->maximum() : bar->minimum());
        return true;
    }
    if (command == "restore") {
        window.showNormal();
        return true;
    }
    if (command == "splitter") {
        auto *splitter = window.findChild<QSplitter *>(name);
        if (!splitter || splitter->count() < 2)
            return false;
        auto *handle = splitter->handle(1);
        if (!handle)
            return false;
        const QString mode = value.toString();
        if (mode == "hover") {
            handle->setAttribute(Qt::WA_UnderMouse, true);
            handle->update();
        } else if (mode == "press" || mode == "drag") {
            handle->setAttribute(Qt::WA_UnderMouse, true);
            const QPoint center = handle->rect().center();
            QMouseEvent press(QEvent::MouseButtonPress, center, handle->mapToGlobal(center),
                              Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
            QCoreApplication::sendEvent(handle, &press);
            const int delta = request.value("delta").toInt();
            if (mode == QStringLiteral("drag") && delta != 0) {
                const QPoint offset = splitter->orientation() == Qt::Horizontal ? QPoint(delta, 0) : QPoint(0, delta);
                const QPoint global = handle->mapToGlobal(center) + offset;
                QMouseEvent move(QEvent::MouseMove, handle->mapFromGlobal(global), global,
                                 Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
                QCoreApplication::sendEvent(handle, &move);
                QMouseEvent release(QEvent::MouseButtonRelease, handle->mapFromGlobal(global), global,
                                    Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
                QCoreApplication::sendEvent(handle, &release);
            }
            handle->update();
        } else if (mode == "release" || mode == "idle") {
            const QPoint center = handle->rect().center();
            QMouseEvent release(QEvent::MouseButtonRelease, center, handle->mapToGlobal(center),
                                Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
            QCoreApplication::sendEvent(handle, &release);
            handle->setAttribute(Qt::WA_UnderMouse, false);
            handle->update();
        }
        return true;
    }
    if (command == "key") {
        QWidget *target = window.focusWidget() ? window.focusWidget() : &window;
        const auto key = QKeySequence::fromString(name)[0].key();
        QKeyEvent press(QEvent::KeyPress, key, Qt::NoModifier);
        QKeyEvent release(QEvent::KeyRelease, key, Qt::NoModifier);
        QCoreApplication::sendEvent(target, &press);
        QCoreApplication::sendEvent(target, &release);
        return true;
    }
    error = QStringLiteral("Unknown probe command");
    return false;
}
} // namespace

void startAppearanceProbe(QWidget &window, AppearanceManager &appearance, const QString &directory)
{
    const QDir dir(directory);
    auto *timer = new QTimer(&window);
    QObject::connect(timer, &QTimer::timeout, &window, [&window, &appearance, dir] {
        QFile command(dir.filePath(QStringLiteral("request.json")));
        if (!command.open(QIODevice::ReadOnly))
            return;
        const auto request = QJsonDocument::fromJson(command.readAll()).object();
        command.remove();
        QString error;
        const auto ok = request.value("op").toString() == QStringLiteral("capture")
            ? window.grab().save(dir.filePath(QStringLiteral("capture.png")))
            : runCommand(window, appearance, request, error);
        auto result = state(window, appearance);
        result.insert("ok", ok);
        result.insert("error", error);
        QSaveFile output(dir.filePath(QStringLiteral("result.json")));
        if (output.open(QIODevice::WriteOnly)) {
            output.write(QJsonDocument(result).toJson());
            output.commit();
        }
    });
    timer->start(65);
}
