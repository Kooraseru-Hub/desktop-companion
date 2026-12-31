#include "SidebarNavigation.h"
#include "HelpPage.h"
#include "DesktopIcon.h"
#include "SplitterPersistence.h"

#include <QDesktopServices>
#include <QDebug>
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QFrame>
#include <QGridLayout>
#include <QHBoxLayout>
#include <QHash>
#include <QImage>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QRegularExpression>
#include <QResizeEvent>
#include <QScrollArea>
#include <QScrollBar>
#include <QSet>
#include <QSizePolicy>
#include <QSplitter>
#include <QStyle>
#include <QTextBlock>
#include <QTextBrowser>
#include <QTextCursor>
#include <QTextImageFormat>
#include <QStackedWidget>
#include <QTreeWidget>
#include <QUrl>
#include <QVBoxLayout>
#include <algorithm>
#include <limits>
#include <stdexcept>
#include <yaml-cpp/yaml.h>

namespace {

QString pathInside(const QString &root, const QString &path)
{
    const QString canonical = QFileInfo(path).canonicalFilePath();
    return canonical.startsWith(root + u'/') ? canonical : QString();
}

QString categoryLabel(const QString &folder)
{
    if (folder.isEmpty())
        return QString();
    QString label = folder;
    label.replace(u'-', u' ');
    label[0] = label.at(0).toUpper();
    return label;
}

DesktopIcon::Role categoryIconRole(const QString &folder)
{
    if (folder == QStringLiteral("getting-started"))
        return DesktopIcon::Role::GettingStarted;
    if (folder == QStringLiteral("characters"))
        return DesktopIcon::Role::Characters;
    if (folder == QStringLiteral("appearance-and-animation"))
        return DesktopIcon::Role::Appearance;
    if (folder == QStringLiteral("placement-and-environment"))
        return DesktopIcon::Role::Environment;
    if (folder == QStringLiteral("rig-and-physics"))
        return DesktopIcon::Role::RigAndPhysics;
    if (folder == QStringLiteral("emotes"))
        return DesktopIcon::Role::Emotes;
    if (folder == QStringLiteral("settings-and-support"))
        return DesktopIcon::Role::Settings;
    return DesktopIcon::Role::Help;
}

QString categoryDescription(const QString &folder)
{
    if (folder == QStringLiteral("getting-started"))
        return QStringLiteral("Launch the app, add your first model, and play a motion.");
    if (folder == QStringLiteral("characters"))
        return QStringLiteral("Import, configure, filter, and manage desktop characters.");
    if (folder == QStringLiteral("appearance-and-animation"))
        return QStringLiteral("Lighting, scale, cursor tracking, and animation playlists.");
    if (folder == QStringLiteral("placement-and-environment"))
        return QStringLiteral("Dragging, window attachment, roaming, and projection.");
    if (folder == QStringLiteral("rig-and-physics"))
        return QStringLiteral("Bone mapping rules, collisions, foot IK, and springs.");
    if (folder == QStringLiteral("emotes"))
        return QStringLiteral("Motions, audio pairing, formations, cameras, and exports.");
    if (folder == QStringLiteral("settings-and-support"))
        return QStringLiteral("Render mode, render scale, pausing, plugins, and diagnostics.");
    return QStringLiteral("Browse topics in this section.");
}

class HelpBrowser : public QTextBrowser
{
public:
    HelpBrowser(QString root, QWidget *parent)
        : QTextBrowser(parent), m_root(std::move(root))
    {
        setOpenLinks(false);
        setFrameShape(QFrame::NoFrame);
        setAccessibleName(QStringLiteral("Documentation"));
    }

protected:
    QVariant loadResource(int type, const QUrl &url) override
    {
        if (type != QTextDocument::ImageResource || m_root.isEmpty())
            return {};
        const QUrl resolved = document()->baseUrl().resolved(url);
        if (!resolved.isLocalFile() || !resolved.host().isEmpty())
            return {};
        const QString path = pathInside(m_root, resolved.toLocalFile());
        if (!path.isEmpty() && !QDir(m_root).relativeFilePath(path).startsWith(QStringLiteral("repository/"))) {
            QImage image(path);
            if (!image.isNull())
                return image;
        }
        return {};
    }

private:
    QString m_root;
};

QString stringField(const YAML::Node &map, const char *key)
{
    const auto field = map[key];
    return !field || field.IsNull() ? QString() : QString::fromStdString(field.as<std::string>());
}

QString requiredText(const YAML::Node &map, const char *key)
{
    const QString value = stringField(map, key).trimmed();
    if (value.isEmpty())
        throw std::runtime_error(std::string("Missing ") + key);
    return value;
}

YAML::Node sequenceField(const YAML::Node &map, const char *key)
{
    const auto field = map[key];
    if (field && !field.IsSequence())
        throw std::runtime_error(std::string("Expected a list for ") + key);
    return field;
}

QString markdownText(const QString &value)
{
    const QString punctuation = QStringLiteral("\\`*_{}[]()<>#+.!|~-");
    QString escaped;
    for (const QChar character : value) {
        if (punctuation.contains(character))
            escaped += u'\\';
        escaped += character == u'\n' ? u' ' : character;
    }
    return escaped;
}

QString inlineCode(QString value)
{
    value.replace(u'\n', u' ');
    QString delimiter = QStringLiteral("`");
    while (value.contains(delimiter))
        delimiter += u'`';
    return delimiter + u' ' + value + u' ' + delimiter;
}

void appendTags(QString &body, const YAML::Node &item)
{
    QStringList tags;
    for (const auto &tag : sequenceField(item, "tags"))
        tags << markdownText(QString::fromStdString(tag.as<std::string>()));
    if (!tags.isEmpty())
        body += QStringLiteral("\n\nTags: ") + tags.join(QStringLiteral(", "));
}

void appendSamples(QString &body, const YAML::Node &item, const YAML::Node &samples)
{
    for (const auto &reference : sequenceField(item, "code_samples")) {
        const std::string id = reference.as<std::string>();
        const YAML::Node sample = samples && samples.IsMap() ? samples[id] : YAML::Node();
        if (!sample || !sample.IsMap()) {
            body += QStringLiteral("\n\nSample: ") + markdownText(QString::fromStdString(id));
            continue;
        }
        const QString title = stringField(sample, "title");
        if (!title.isEmpty())
            body += QStringLiteral("\n\n#### ") + markdownText(title);
        const QString description = stringField(sample, "description");
        if (!description.isEmpty())
            body += QStringLiteral("\n\n") + description;
        const QString code = requiredText(sample, "code");
        const QString language = requiredText(sample, "language");
        QString fence = QStringLiteral("~~~");
        while (code.contains(fence))
            fence += u'~';
        body += QStringLiteral("\n\n") + fence + language + u'\n' + stringField(sample, "code")
            + u'\n' + fence;
    }
}

QString buildApiBody(const YAML::Node &api)
{
    if (requiredText(api, "type") != QStringLiteral("library"))
        throw std::runtime_error("Expected an API library");
    QString body = stringField(api, "description");
    const YAML::Node samples = api["sampleDefinitions"];
    if (samples && !samples.IsMap())
        throw std::runtime_error("Expected sampleDefinitions to be a map");
    appendTags(body, api);
    appendSamples(body, api, samples);
    for (const auto *kind : {"functions", "methods"}) {
        const auto items = sequenceField(api, kind);
        if (!items || !items.size())
            continue;
        body += QStringLiteral("\n\n## ") + (QString::fromLatin1(kind) == QStringLiteral("functions")
            ? QStringLiteral("Functions") : QStringLiteral("Methods"));
        for (const auto &item : items) {
            body += QStringLiteral("\n\n### ") + markdownText(requiredText(item, "name"))
                + QStringLiteral("\n\n") + requiredText(item, "summary");
            if (const QString description = stringField(item, "description"); !description.isEmpty())
                body += QStringLiteral("\n\n") + description;
            if (const QString deprecated = stringField(item, "deprecation_message"); !deprecated.isEmpty())
                body += QStringLiteral("\n\nDeprecated: ") + deprecated;

            const auto parameters = sequenceField(item, "parameters");
            if (parameters && parameters.size()) {
                body += QStringLiteral("\n\n#### Parameters\n\n");
                for (const auto &parameter : parameters) {
                    body += QStringLiteral("- ") + inlineCode(requiredText(parameter, "name"))
                        + QStringLiteral(" (") + inlineCode(requiredText(parameter, "type")) + u')';
                    if (const auto value = parameter["default"]; value)
                        body += QStringLiteral(", default ") + inlineCode(value.IsNull()
                            ? QStringLiteral("null") : QString::fromStdString(value.as<std::string>()));
                    body += QStringLiteral(": ") + markdownText(requiredText(parameter, "summary")) + u'\n';
                }
            }
            const auto returns = sequenceField(item, "returns");
            if (returns && returns.size()) {
                body += QStringLiteral("\n\n#### Returns\n\n");
                for (const auto &entry : returns)
                    body += QStringLiteral("- ") + inlineCode(requiredText(entry, "type"))
                        + QStringLiteral(": ") + markdownText(requiredText(entry, "summary")) + u'\n';
            }
            appendTags(body, item);
            appendSamples(body, item, samples);
        }
    }
    return body;
}

void addHeadingAnchors(QTextDocument *document)
{
    QSet<QString> anchors;
    static const QRegularExpression punctuation(QStringLiteral(R"([^\p{L}\p{N}\p{M}\s_-])"));
    static const QRegularExpression spaces(QStringLiteral(R"(\s)"));
    for (QTextBlock block = document->begin(); block.isValid(); block = block.next()) {
        if (block.blockFormat().headingLevel() == 0 || block.text().isEmpty())
            continue;
        const QString slug = block.text().toLower().remove(punctuation).replace(spaces, QStringLiteral("-"));
        if (slug.isEmpty())
            continue;
        QString unique = slug;
        for (int suffix = 1; anchors.contains(unique); ++suffix)
            unique = slug + u'-' + QString::number(suffix);
        anchors.insert(unique);
        QTextCursor first(block);
        first.movePosition(QTextCursor::NextCharacter, QTextCursor::KeepAnchor);
        QTextCharFormat format;
        format.setAnchor(true);
        format.setAnchorNames({unique});
        first.mergeCharFormat(format);
    }
}

QString topicRoute(QString path)
{
    if (path.endsWith(QStringLiteral(".api.yaml")))
        path.chop(9);
    else if (path.endsWith(QStringLiteral(".md")))
        path.chop(3);
    if (path.endsWith(QStringLiteral("/index")))
        path.chop(6);
    return path;
}

void clearLayout(QLayout *layout)
{
    if (!layout)
        return;
    while (QLayoutItem *item = layout->takeAt(0)) {
        if (QWidget *w = item->widget())
            w->deleteLater();
        if (QLayout *child = item->layout())
            clearLayout(child);
        delete item;
    }
}

} // namespace

HelpPage::HelpPage(const QString &directory, QWidget *parent)
    : QWidget(parent),
      m_root(QDir(directory).canonicalPath()),
      m_search(new QLineEdit(this)),
      m_tree(new DisclosureTree<QTreeWidget>(this)),
      m_noMatches(new QLabel(QStringLiteral("No matching topics."), this)),
      m_splitter(new QSplitter(Qt::Horizontal, this)),
      m_contentStack(new QStackedWidget(m_splitter)),
      m_homeScroll(new QScrollArea(m_contentStack)),
      m_homeContainer(new QWidget(m_homeScroll)),
      m_articlePage(new QWidget(m_contentStack)),
      m_breadcrumbBar(new QWidget(m_articlePage)),
      m_reader(new HelpBrowser(m_root, m_articlePage)),
      m_relatedContainer(new QWidget(m_articlePage))
{
    auto *layout = new QVBoxLayout(this);
    layout->setContentsMargins(0, 0, 0, 0);
    m_search->setPlaceholderText(QStringLiteral("Search topics..."));
    m_search->setAccessibleName(QStringLiteral("Search help topics"));
    m_search->setClearButtonEnabled(true);
    m_noMatches->setWordWrap(true);
    m_noMatches->hide();
    m_tree->setAccessibleName(QStringLiteral("Help topics"));
    m_tree->setHeaderHidden(true);
    m_tree->setExpandsOnDoubleClick(false);
    m_tree->setTextElideMode(Qt::ElideRight);

    m_homeScroll->setWidgetResizable(true);
    m_homeScroll->setFrameShape(QFrame::NoFrame);
    m_homeScroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    m_homeScroll->setWidget(m_homeContainer);

    auto *homeLayout = new QVBoxLayout(m_homeContainer);
    homeLayout->setContentsMargins(20, 18, 20, 20);
    homeLayout->setSpacing(14);

    auto *articleLayout = new QVBoxLayout(m_articlePage);
    articleLayout->setContentsMargins(16, 12, 16, 12);
    articleLayout->setSpacing(8);

    auto *breadcrumbLayout = new QHBoxLayout(m_breadcrumbBar);
    breadcrumbLayout->setContentsMargins(0, 0, 0, 0);
    breadcrumbLayout->setSpacing(4);
    articleLayout->addWidget(m_breadcrumbBar);
    articleLayout->addWidget(m_reader, 1);

    auto *relatedLayout = new QVBoxLayout(m_relatedContainer);
    relatedLayout->setContentsMargins(0, 8, 0, 0);
    relatedLayout->setSpacing(6);
    m_relatedContainer->hide();
    articleLayout->addWidget(m_relatedContainer);

    m_contentStack->addWidget(m_homeScroll);
    m_contentStack->addWidget(m_articlePage);

    int unreadable = 0;
    static const QRegularExpression frontMatter(QStringLiteral(R"(\A---[ \t]*\n([\s\S]*?)\n---[ \t]*(?:\n|$))"));
    if (!m_root.isEmpty()) {
        QDirIterator files(m_root, {QStringLiteral("*.md"), QStringLiteral("*.api.yaml")},
                           QDir::Files | QDir::NoSymLinks, QDirIterator::Subdirectories);
        while (files.hasNext()) {
            const QString path = files.next();
            const QString relative = QDir(m_root).relativeFilePath(path);
            if (relative.startsWith(QStringLiteral("repository/")))
                continue;
            try {
                QFile file(path);
                if (!file.open(QIODevice::ReadOnly))
                    throw std::runtime_error("Unable to read document");
                QString content = QString::fromUtf8(file.readAll()).replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
                if (content.startsWith(QChar::ByteOrderMark))
                    content.remove(0, 1);
                const int slash = relative.indexOf(u'/');
                Topic topic;
                topic.path = path;
                topic.category = slash >= 0 ? relative.left(slash) : QString();
                topic.order = std::numeric_limits<int>::max();
                topic.isHome = (relative == QStringLiteral("index.md"));
                if (path.endsWith(QStringLiteral(".api.yaml"))) {
                    const auto api = YAML::Load(content.toStdString());
                    topic.title = requiredText(api, "name");
                    topic.description = requiredText(api, "summary");
                    topic.body = buildApiBody(api);
                } else {
                    const auto match = frontMatter.match(content);
                    if (!match.hasMatch())
                        throw std::runtime_error("Missing YAML front matter");
                    const auto metadata = YAML::Load(match.captured(1).toStdString());
                    topic.title = requiredText(metadata, "title");
                    topic.description = stringField(metadata, "description");
                    const auto sidebar = metadata["sidebar"];
                    if (sidebar && sidebar["order"])
                        topic.order = sidebar["order"].as<int>();
                    if (const auto related = sequenceField(metadata, "related"); related) {
                        for (const auto &entry : related) {
                            const QString rel = QString::fromStdString(entry.as<std::string>()).trimmed();
                            if (!rel.isEmpty())
                                topic.related << rel;
                        }
                    }
                    topic.body = content.mid(match.capturedEnd()).trimmed();
                }
                m_topics.append(std::move(topic));
            } catch (const std::exception &error) {
                ++unreadable;
                qWarning().noquote() << relative << error.what();
            }
        }
    }
    std::sort(m_topics.begin(), m_topics.end(), [](const Topic &a, const Topic &b) {
        if (a.order != b.order)
            return a.order < b.order;
        const int byTitle = QString::localeAwareCompare(a.title, b.title);
        return byTitle != 0 ? byTitle < 0 : a.path < b.path;
    });
    if (m_topics.isEmpty()) {
        auto *empty = new QLabel(QStringLiteral("No help topics are available."), this);
        empty->setWordWrap(true);
        layout->addWidget(empty);
        m_splitter->hide();
        m_search->hide();
        m_tree->hide();
        m_contentStack->hide();
    } else {
        auto *sidebar = new QWidget(m_splitter);
        auto *sidebarLayout = new QVBoxLayout(sidebar);
        sidebarLayout->setContentsMargins(0, 0, 0, 0);
        sidebarLayout->addWidget(m_search);
        sidebarLayout->addWidget(m_tree, 1);
        sidebarLayout->addWidget(m_noMatches);
        QHash<QString, QTreeWidgetItem *> categories;
        int firstTopic = 0;
        for (int index = 0; index < m_topics.size(); ++index) {
            const auto &topic = m_topics.at(index);
            auto *item = new QTreeWidgetItem({topic.title});
            item->setData(0, Qt::UserRole, index);
            item->setToolTip(0, topic.description);
            if (topic.category.isEmpty()) {
                if (topic.isHome) {
                    item->setText(0, QStringLiteral("Guide home"));
                    m_tree->insertTopLevelItem(0, item);
                    firstTopic = index;
                } else {
                    m_tree->addTopLevelItem(item);
                }
            } else {
                auto *category = categories.value(topic.category, nullptr);
                if (!category) {
                    const QString label = categoryLabel(topic.category);
                    category = new QTreeWidgetItem(m_tree, {label});
                    category->setFlags(Qt::ItemIsEnabled);
                    category->setToolTip(0, label);
                    categories.insert(topic.category, category);
                }
                category->addChild(item);
            }
            m_topicItems.append(item);
        }
        m_splitter->addWidget(sidebar);
        m_splitter->addWidget(m_contentStack);
        m_splitter->setChildrenCollapsible(false);
        m_splitter->setStretchFactor(1, 1);
        m_splitter->setSizes({210, 470});
        SplitterPersistence::restore(m_splitter, QStringLiteral("helpSplitterHorizontal"));
        connect(m_splitter, &QSplitter::splitterMoved, this, [this] {
            const QString key = m_splitter->orientation() == Qt::Vertical
                ? QStringLiteral("helpSplitterVertical")
                : QStringLiteral("helpSplitterHorizontal");
            SplitterPersistence::save(m_splitter, key);
        });
        layout->addWidget(m_splitter, 1);

        connect(m_tree, &QTreeWidget::currentItemChanged, this, [this](QTreeWidgetItem *item) {
            if (item && item->data(0, Qt::UserRole).isValid())
                openTopic(item->data(0, Qt::UserRole).toInt());
        });
        connect(m_search, &QLineEdit::textChanged, this, &HelpPage::filterTopics);
        connect(m_search, &QLineEdit::returnPressed, this, [this] {
            if (m_search->text().trimmed().isEmpty())
                return;
            for (int index = 0; index < m_topicItems.size(); ++index) {
                if (!m_topicItems.at(index)->isHidden()) {
                    selectTopic(index);
                    m_tree->setFocus(Qt::OtherFocusReason);
                    break;
                }
            }
        });
        connect(m_reader, &QTextBrowser::anchorClicked, this, &HelpPage::followLink);
        selectTopic(firstTopic);
    }
    if (unreadable) {
        auto *warning = new QLabel(QStringLiteral("Some help documents could not be opened."), this);
        warning->setWordWrap(true);
        layout->addWidget(warning);
    }
    if (m_topics.isEmpty())
        layout->addStretch();
}

void HelpPage::refreshIcons()
{
    if (m_current >= 0 && m_current < m_topics.size() && m_topics.at(m_current).isHome)
        populateHomeView(m_topics.at(m_current));
}

void HelpPage::resizeEvent(QResizeEvent *event)
{
    const auto orientation = event->size().width() < 520 ? Qt::Vertical : Qt::Horizontal;
    if (m_splitter->orientation() != orientation) {
        const QString prevKey = m_splitter->orientation() == Qt::Vertical
            ? QStringLiteral("helpSplitterVertical")
            : QStringLiteral("helpSplitterHorizontal");
        SplitterPersistence::save(m_splitter, prevKey);
        m_splitter->setOrientation(orientation);
        m_splitter->setSizes({orientation == Qt::Vertical ? 148 : 210, 420});
        const QString nextKey = orientation == Qt::Vertical
            ? QStringLiteral("helpSplitterVertical")
            : QStringLiteral("helpSplitterHorizontal");
        SplitterPersistence::restore(m_splitter, nextKey);
    }
    refreshReaderImageScaling();
    QWidget::resizeEvent(event);
}

void HelpPage::filterTopics(const QString &query)
{
    const QStringList terms = query.simplified().split(u' ', Qt::SkipEmptyParts);
    const bool filtering = !terms.isEmpty();
    bool found = false;
    for (int index = 0; index < m_topics.size(); ++index) {
        const auto &topic = m_topics.at(index);
        const QString prompt = topic.title + u' ' + topic.description;
        const bool matches = std::all_of(terms.cbegin(), terms.cend(), [&prompt](const QString &word) {
            return prompt.contains(word, Qt::CaseInsensitive);
        });
        m_topicItems.at(index)->setHidden(!matches);
        found |= matches;
    }
    m_noMatches->setVisible(!found);
    for (int index = 0; index < m_tree->topLevelItemCount(); ++index) {
        auto *category = m_tree->topLevelItem(index);
        if (category->childCount() == 0)
            continue;
        bool visible = false;
        for (int child = 0; child < category->childCount(); ++child)
            visible |= !category->child(child)->isHidden();
        category->setHidden(!visible);
        if (filtering && !m_filtering)
            category->setData(0, Qt::UserRole + 1, category->isExpanded());
        if (filtering && visible)
            category->setExpanded(true);
        if (!filtering && m_filtering) {
            const auto *selected = m_tree->currentItem();
            category->setExpanded(category->data(0, Qt::UserRole + 1).toBool()
                                  || (selected && selected->parent() == category));
        }
    }
    m_filtering = filtering;
}

void HelpPage::selectTopic(int index)
{
    auto *item = m_topicItems.at(index);
    if (item->isHidden())
        m_search->clear();
    if (auto *parent = item->parent())
        parent->setExpanded(true);
    if (m_tree->currentItem() != item)
        m_tree->setCurrentItem(item);
    m_tree->scrollToItem(item);
}

void HelpPage::populateHomeView(const Topic &homeTopic)
{
    auto *layout = qobject_cast<QVBoxLayout *>(m_homeContainer->layout());
    clearLayout(layout);

    auto *title = new QLabel(homeTopic.title, m_homeContainer);
    QFont titleFont = title->font();
    titleFont.setPointSize(titleFont.pointSize() + 8);
    titleFont.setWeight(QFont::DemiBold);
    title->setFont(titleFont);
    title->setWordWrap(true);
    layout->addWidget(title);

    if (!homeTopic.description.isEmpty()) {
        auto *desc = new QLabel(homeTopic.description, m_homeContainer);
        desc->setWordWrap(true);
        layout->addWidget(desc);
    }

    if (!homeTopic.body.isEmpty()) {
        auto *intro = new QLabel(homeTopic.body, m_homeContainer);
        intro->setWordWrap(true);
        intro->setTextFormat(Qt::PlainText);
        QFont introFont = intro->font();
        intro->setFont(introFont);
        intro->setForegroundRole(QPalette::PlaceholderText);
        layout->addWidget(intro);
    }

    // Group topics by category while preserving order.
    QStringList categoryOrder;
    QHash<QString, int> categoryCounts;
    QHash<QString, int> categoryFirstTopic;
    QHash<QString, int> categoryIndexTopic;
    for (int i = 0; i < m_topics.size(); ++i) {
        const auto &t = m_topics.at(i);
        if (t.category.isEmpty())
            continue;
        if (!categoryOrder.contains(t.category)) {
            categoryOrder << t.category;
            categoryFirstTopic.insert(t.category, i);
        }
        categoryCounts[t.category] += 1;
        if (t.path.endsWith(QStringLiteral("/index.md")))
            categoryIndexTopic.insert(t.category, i);
    }

    const auto targetForCategory = [&](const QString &cat) {
        return categoryIndexTopic.contains(cat) ? categoryIndexTopic.value(cat)
                                                : categoryFirstTopic.value(cat, -1);
    };

    // Featured Getting Started native Qt hero button.
    const int gettingStartedIdx = targetForCategory(QStringLiteral("getting-started"));
    if (gettingStartedIdx >= 0) {
        auto *hero = new QPushButton(m_homeContainer);
        hero->setObjectName(QStringLiteral("helpHomeGettingStarted"));
        hero->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Fixed);
        hero->setMinimumHeight(fontMetrics().lineSpacing() * 3 + 22);
        hero->setAccessibleName(QStringLiteral("Getting started"));
        hero->setAccessibleDescription(QStringLiteral("Open the getting started guide"));
        auto *heroLayout = new QHBoxLayout(hero);
        heroLayout->setContentsMargins(16, 12, 16, 12);
        heroLayout->setSpacing(12);

        auto *icon = new QLabel(hero);
        DesktopIcon::setLabelIcon(icon, DesktopIcon::icon(QStringLiteral("go-next")), QSize(24, 24));
        heroLayout->addWidget(icon);

        auto *textCol = new QVBoxLayout();
        textCol->setSpacing(2);
        auto *heroTitle = new QLabel(QStringLiteral("Getting started"), hero);
        QFont hFont = heroTitle->font();
        hFont.setPointSize(hFont.pointSize() + 2);
        hFont.setWeight(QFont::DemiBold);
        heroTitle->setFont(hFont);
        auto *heroDesc = new QLabel(QStringLiteral("Launch Desktop Companion, add your first character, and play a motion."), hero);
        heroDesc->setWordWrap(true);
        textCol->addWidget(heroTitle);
        textCol->addWidget(heroDesc);
        heroLayout->addLayout(textCol, 1);

        auto *chevron = new QLabel(hero);
        DesktopIcon::setLabelIcon(chevron, DesktopIcon::icon(QStringLiteral("go-next")), QSize(16, 16));
        heroLayout->addWidget(chevron);
        for (auto *w : {icon, heroTitle, heroDesc, chevron})
            w->setAttribute(Qt::WA_TransparentForMouseEvents);

        connect(hero, &QPushButton::clicked, this, [this, gettingStartedIdx] {
            selectTopic(gettingStartedIdx);
        });
        layout->addWidget(hero);
    }

    auto *sectionHeading = new QLabel(QStringLiteral("Browse by topic"), m_homeContainer);
    QFont secFont = sectionHeading->font();
    secFont.setPointSize(secFont.pointSize() + 1);
    secFont.setWeight(QFont::DemiBold);
    sectionHeading->setFont(secFont);
    layout->addWidget(sectionHeading);

    auto *grid = new QGridLayout();
    grid->setHorizontalSpacing(10);
    grid->setVerticalSpacing(10);
    int cell = 0;
    for (const QString &cat : categoryOrder) {
        if (cat == QStringLiteral("getting-started"))
            continue;
        const int targetIdx = targetForCategory(cat);
        if (targetIdx < 0)
            continue;
        auto *card = new QPushButton(m_homeContainer);
        card->setObjectName(QStringLiteral("helpCategory_%1").arg(cat));
        card->setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Minimum);
        card->setMinimumHeight(fontMetrics().lineSpacing() * 3 + 20);
        const QString label = categoryLabel(cat);
        const QString descText = categoryDescription(cat);
        const int count = categoryCounts.value(cat);
        card->setAccessibleName(label);
        card->setAccessibleDescription(descText);

        auto *cardLayout = new QVBoxLayout(card);
        cardLayout->setContentsMargins(12, 10, 12, 10);
        cardLayout->setSpacing(4);

        auto *topRow = new QHBoxLayout();
        topRow->setSpacing(8);
        auto *catIcon = new QLabel(card);
        DesktopIcon::setLabelIcon(catIcon, DesktopIcon::icon(categoryIconRole(cat)), QSize(22, 22));
        auto *catTitle = new QLabel(label, card);
        QFont cFont = catTitle->font();
        cFont.setWeight(QFont::DemiBold);
        catTitle->setFont(cFont);
        auto *countLabel = new QLabel(QString::number(count), card);
        countLabel->setForegroundRole(QPalette::PlaceholderText);
        topRow->addWidget(catIcon);
        topRow->addWidget(catTitle, 1);
        topRow->addWidget(countLabel);
        cardLayout->addLayout(topRow);

        auto *catDesc = new QLabel(descText, card);
        catDesc->setWordWrap(true);
        cardLayout->addWidget(catDesc);

        for (auto *w : {catIcon, catTitle, countLabel, catDesc})
            w->setAttribute(Qt::WA_TransparentForMouseEvents);

        connect(card, &QPushButton::clicked, this, [this, targetIdx] {
            selectTopic(targetIdx);
        });
        grid->addWidget(card, cell / 2, cell % 2);
        ++cell;
    }
    grid->setColumnStretch(0, 1);
    grid->setColumnStretch(1, 1);
    layout->addLayout(grid);
    layout->addStretch(1);
}

void HelpPage::populateTopicHeaderAndRelated(const Topic &topic)
{
    auto *crumbLayout = qobject_cast<QHBoxLayout *>(m_breadcrumbBar->layout());
    clearLayout(crumbLayout);

    int homeIdx = -1;
    int catIndexIdx = -1;
    for (int i = 0; i < m_topics.size(); ++i) {
        if (m_topics.at(i).isHome)
            homeIdx = i;
        if (!topic.category.isEmpty() && m_topics.at(i).category == topic.category
            && m_topics.at(i).path.endsWith(QStringLiteral("/index.md")))
            catIndexIdx = i;
    }

    if (homeIdx >= 0) {
        auto *homeBtn = new QPushButton(QStringLiteral("Guide home"), m_breadcrumbBar);
        homeBtn->setFlat(true);
        connect(homeBtn, &QPushButton::clicked, this, [this, homeIdx] { selectTopic(homeIdx); });
        crumbLayout->addWidget(homeBtn);
    }
    if (!topic.category.isEmpty()) {
        auto *sep = new QLabel(QStringLiteral("/"), m_breadcrumbBar);
        crumbLayout->addWidget(sep);
        const QString catName = categoryLabel(topic.category);
        if (catIndexIdx >= 0 && m_topics.at(catIndexIdx).path != topic.path) {
            auto *catBtn = new QPushButton(catName, m_breadcrumbBar);
            catBtn->setFlat(true);
            connect(catBtn, &QPushButton::clicked, this, [this, catIndexIdx] { selectTopic(catIndexIdx); });
            crumbLayout->addWidget(catBtn);
        } else {
            crumbLayout->addWidget(new QLabel(catName, m_breadcrumbBar));
        }
    }
    auto *sep2 = new QLabel(QStringLiteral("/"), m_breadcrumbBar);
    crumbLayout->addWidget(sep2);
    auto *currentLabel = new QLabel(topic.title, m_breadcrumbBar);
    QFont curFont = currentLabel->font();
    curFont.setWeight(QFont::DemiBold);
    currentLabel->setFont(curFont);
    crumbLayout->addWidget(currentLabel);
    crumbLayout->addStretch(1);

    // Automatic Related articles section from YAML frontmatter.
    auto *relatedLayout = qobject_cast<QVBoxLayout *>(m_relatedContainer->layout());
    clearLayout(relatedLayout);

    QVector<int> resolvedIndices;
    for (const QString &rel : topic.related) {
        const int idx = resolveTopicIndex(QUrl(rel), topic.path);
        if (idx >= 0 && !resolvedIndices.contains(idx))
            resolvedIndices.append(idx);
    }

    if (resolvedIndices.isEmpty()) {
        m_relatedContainer->hide();
        return;
    }

    auto *divider = new QFrame(m_relatedContainer);
    divider->setFrameShape(QFrame::HLine);
    divider->setFrameShadow(QFrame::Sunken);
    relatedLayout->addWidget(divider);

    auto *heading = new QLabel(QStringLiteral("Related articles"), m_relatedContainer);
    QFont hFont = heading->font();
    hFont.setWeight(QFont::DemiBold);
    heading->setFont(hFont);
    relatedLayout->addWidget(heading);

    auto *row = new QHBoxLayout();
    row->setSpacing(8);
    for (int idx : resolvedIndices) {
        const auto &target = m_topics.at(idx);
        auto *btn = new QPushButton(target.title, m_relatedContainer);
        btn->setToolTip(target.description);
        btn->setSizePolicy(QSizePolicy::Preferred, QSizePolicy::Fixed);
        connect(btn, &QPushButton::clicked, this, [this, idx] { selectTopic(idx); });
        row->addWidget(btn);
    }
    row->addStretch(1);
    relatedLayout->addLayout(row);
    m_relatedContainer->show();
}

void HelpPage::refreshReaderImageScaling()
{
    if (!m_reader || !m_reader->document())
        return;
    const qreal maxWidth = qMax<qreal>(120.0, m_reader->viewport()->width() - 28.0);
    QTextDocument *doc = m_reader->document();
    for (QTextBlock block = doc->begin(); block.isValid(); block = block.next()) {
        for (auto it = block.begin(); !it.atEnd(); ++it) {
            const QTextFragment fragment = it.fragment();
            if (!fragment.isValid())
                continue;
            const QTextCharFormat fmt = fragment.charFormat();
            if (!fmt.isImageFormat())
                continue;
            QTextImageFormat imgFmt = fmt.toImageFormat();
            const QVariant resource = doc->resource(QTextDocument::ImageResource, QUrl(imgFmt.name()));
            const QImage image = resource.value<QImage>();
            if (image.isNull())
                continue;
            if (image.width() > maxWidth) {
                const qreal scaledHeight = image.height() * (maxWidth / image.width());
                imgFmt.setWidth(maxWidth);
                imgFmt.setHeight(scaledHeight);
                QTextCursor cursor(doc);
                cursor.setPosition(fragment.position());
                cursor.setPosition(fragment.position() + fragment.length(), QTextCursor::KeepAnchor);
                cursor.setCharFormat(imgFmt);
            }
        }
    }
}

void HelpPage::openTopic(int index)
{
    if (index < 0 || index >= m_topics.size())
        return;
    m_current = index;
    const auto &topic = m_topics.at(index);
    if (topic.isHome) {
        populateHomeView(topic);
        m_contentStack->setCurrentWidget(m_homeScroll);
        m_homeScroll->verticalScrollBar()->setValue(0);
        return;
    }

    populateTopicHeaderAndRelated(topic);
    auto *document = m_reader->document();
    document->setBaseUrl(QUrl::fromLocalFile(topic.path));
    QString markdown = QStringLiteral("# ") + markdownText(topic.title) + QStringLiteral("\n\n");
    if (!topic.description.isEmpty())
        markdown += markdownText(topic.description) + QStringLiteral("\n\n");
    markdown += topic.body;
    document->setMarkdown(markdown, QTextDocument::MarkdownFeatures(QTextDocument::MarkdownDialectGitHub) | QTextDocument::MarkdownNoHTML);
    addHeadingAnchors(document);
    refreshReaderImageScaling();
    m_reader->moveCursor(QTextCursor::Start);
    m_reader->ensureCursorVisible();
    m_contentStack->setCurrentWidget(m_articlePage);
}

int HelpPage::resolveTopicIndex(const QUrl &link, const QString &sourcePath) const
{
    const QString file = link.path();
    QStringList candidates;
    if (link.isLocalFile()) {
        candidates << link.toLocalFile();
    } else if (file.startsWith(u'/')) {
        candidates << m_root + file;
    } else {
        candidates << QDir(topicRoute(sourcePath)).filePath(file);
        candidates << QFileInfo(sourcePath).dir().filePath(file);
    }
    for (const QString &candidate : candidates) {
        const QString path = QDir::cleanPath(candidate);
        if (path != m_root && !path.startsWith(m_root + u'/'))
            continue;
        const QString canonical = pathInside(m_root, path);
        for (int i = 0; i < m_topics.size(); ++i) {
            const QString &topic = m_topics.at(i).path;
            if (topic == canonical || topicRoute(topic) == path)
                return i;
        }
    }
    return -1;
}

void HelpPage::followLink(const QUrl &link)
{
    if (!link.isValid())
        return;
    if (link.scheme() == QStringLiteral("http") || link.scheme() == QStringLiteral("https")) {
        QDesktopServices::openUrl(link);
        return;
    }
    if ((!link.scheme().isEmpty() && !link.isLocalFile()) || !link.host().isEmpty())
        return;
    if (m_current < 0)
        return;
    const QString file = link.path();
    const QString fragment = link.fragment(QUrl::FullyDecoded);
    if (file.isEmpty()) {
        m_reader->scrollToAnchor(fragment);
        return;
    }
    const int target = resolveTopicIndex(link, m_topics.at(m_current).path);
    if (target >= 0) {
        selectTopic(target);
        if (!fragment.isEmpty())
            m_reader->scrollToAnchor(fragment);
    }
}
