#pragma once

#include <QString>
#include <QStringList>
#include <QVector>
#include <QWidget>

class QLabel;
class QLineEdit;
class QScrollArea;
class QSplitter;
class QStackedWidget;
class QTextBrowser;
class QTreeWidget;
class QTreeWidgetItem;
class QUrl;
class QVBoxLayout;

class HelpPage : public QWidget
{
public:
    explicit HelpPage(const QString &directory, QWidget *parent = nullptr);
    void refreshIcons();

protected:
    void resizeEvent(QResizeEvent *event) override;

private:
    struct Topic {
        QString path;
        QString category;
        QString title;
        QString description;
        QString body;
        QStringList related;
        int order = 0;
        bool isHome = false;
    };

    void selectTopic(int index);
    void openTopic(int index);
    void filterTopics(const QString &query);
    void followLink(const QUrl &link);
    int resolveTopicIndex(const QUrl &link, const QString &sourcePath) const;
    void populateHomeView(const Topic &homeTopic);
    void populateTopicHeaderAndRelated(const Topic &topic);
    void refreshReaderImageScaling();

    QString m_root;
    QVector<Topic> m_topics;
    QVector<QTreeWidgetItem *> m_topicItems;
    QLineEdit *m_search = nullptr;
    QTreeWidget *m_tree = nullptr;
    QLabel *m_noMatches = nullptr;
    int m_current = -1;
    bool m_filtering = false;
    QSplitter *m_splitter = nullptr;
    QStackedWidget *m_contentStack = nullptr;
    QScrollArea *m_homeScroll = nullptr;
    QWidget *m_homeContainer = nullptr;
    QWidget *m_articlePage = nullptr;
    QWidget *m_breadcrumbBar = nullptr;
    QTextBrowser *m_reader = nullptr;
    QWidget *m_relatedContainer = nullptr;
};
