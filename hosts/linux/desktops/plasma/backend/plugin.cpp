#include <QAction>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusServiceWatcher>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QMenu>
#include <QProcess>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQmlExtensionPlugin>
#include <QStandardPaths>
#include <QTimer>
#include <QUuid>
#include <QUrl>
#include <climits>
#include <functional>
#include <utility>

namespace {
const QString service = QStringLiteral("io.kooraseru.DesktopCompanion");
const QString path = QStringLiteral("/io/kooraseru/DesktopCompanion");
const QString interface = QStringLiteral("io.kooraseru.DesktopCompanion.Management1");
const QString applet = QStringLiteral("io.kooraseru.DesktopCompanion.Plasma");
}

class ManagementController : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available NOTIFY changed)
    Q_PROPERTY(bool busy READ busy NOTIFY changed)
    Q_PROPERTY(QString error READ error NOTIFY changed)
    Q_PROPERTY(QList<QAction *> companionActions READ companionActions NOTIFY companionActionsChanged)

public:
    explicit ManagementController(QObject *parent = nullptr)
        : QObject(parent)
        , m_connectionName(QUuid::createUuid().toString())
        , m_bus(QDBusConnection::connectToBus(QDBusConnection::SessionBus, m_connectionName))
        , m_watcher(service, m_bus, QDBusServiceWatcher::WatchForOwnerChange, this)
    {
        connect(&m_watcher, &QDBusServiceWatcher::serviceOwnerChanged, this,
                [this](const QString &, const QString &, const QString &owner) { setOwner(owner); });
        m_bus.connect(service, path, interface, QStringLiteral("RosterChanged"), this, SLOT(refresh()));
        auto lookup = QDBusMessage::createMethodCall("org.freedesktop.DBus", "/org/freedesktop/DBus",
                                                    "org.freedesktop.DBus", "GetNameOwner");
        lookup << service;
        request(lookup, [this](const QDBusMessage &reply) {
            if (m_generation == 0 && reply.type() == QDBusMessage::ReplyMessage)
                setOwner(reply.arguments().value(0).toString());
        });
        if (auto *bus = m_bus.interface())
            bus->registerService(applet, QDBusConnectionInterface::QueueService);
        m_startTimeout.setSingleShot(true);
        connect(&m_startTimeout, &QTimer::timeout, this, [this] {
            m_busy = false;
            m_error = tr("Desktop Companion did not start. Check the installation.");
            Q_EMIT changed();
        });
    }

    ~ManagementController() override
    {
        m_bus.unregisterService(applet);
        QDBusConnection::disconnectFromBus(m_connectionName);
    }

    bool available() const { return !m_owner.isEmpty(); }
    bool busy() const { return m_busy; }
    QString error() const { return m_error; }
    QList<QAction *> companionActions() const { return m_actions; }

    Q_INVOKABLE QObject *createPopup(const QUrl &entry, QObject *root)
    {
        QFile manifest(entry.toLocalFile());
        if (!manifest.open(QIODevice::ReadOnly))
            return nullptr;
        const QString filename = QString::fromUtf8(manifest.readLine()).trimmed();
        if (filename != QFileInfo(filename).fileName() || !filename.endsWith(".qml"))
            return nullptr;
        const QUrl sourceUrl = entry.resolved(QUrl(filename));
        QFile source(sourceUrl.toLocalFile());
        auto *context = qmlContext(this);
        if (!context || !source.open(QIODevice::ReadOnly))
            return nullptr;

        // Plasma's QML engine can retain the old package directory listing.
        QQmlComponent component(context->engine());
        component.setData(source.readAll(), sourceUrl);
        auto *popup = component.createWithInitialProperties(
            {{QStringLiteral("root"), QVariant::fromValue(root)},
             {QStringLiteral("controller"), QVariant::fromValue(this)}}, context);
        if (popup)
            popup->setParent(this);
        else
            qWarning() << "Could not create the companion popup:" << component.errorString();
        return popup;
    }

    Q_INVOKABLE void setEnabled(const QString &id, bool enabled)
    {
        send("SetEnabled", {id, enabled}, true);
    }

    Q_INVOKABLE void setFollowCursor(const QString &id, bool follow)
    {
        send("SetFollowCursor", {id, follow}, true);
    }

    Q_INVOKABLE void resetPosition(const QString &id)
    {
        send("ResetPosition", {id}, true);
    }

    Q_INVOKABLE void openEditor(const QString &destination, const QString &id = {})
    {
        send("OpenEditor", {destination, id}, false);
    }

    Q_INVOKABLE void quit() { send("Quit", {}, false); }

    Q_INVOKABLE void start()
    {
        if (available() || m_busy)
            return;
#ifdef COMPANION_WORKBENCH_LAUNCHER
        const QString executable = QStringLiteral(COMPANION_WORKBENCH_LAUNCHER);
        const QString failure = tr("Could not launch the workspace app. Run Desktop: Build in VS Code.");
#else
        const QString data = qEnvironmentVariable("DESKTOP_COMPANION_DATA",
            QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/desktop-companion");
        const QString executable = QDir(data).filePath("installation/bin/desktop-companion-management");
        const QString failure = tr("Could not start Desktop Companion. Check the installation.");
#endif
        if (!QFileInfo(executable).isExecutable() || !QProcess::startDetached(executable, {})) {
            m_error = failure;
            Q_EMIT changed();
            return;
        }
        m_error.clear();
        m_busy = true;
        m_startTimeout.start(15000);
        Q_EMIT changed();
    }

public slots:
    void refresh()
    {
        if (!available())
            return;
        if (m_busy) {
            m_refreshPending = true;
            return;
        }
        send("ListCompanions", {}, true);
    }

signals:
    void changed();
    void companionActionsChanged();

private:
    void setOwner(const QString &owner)
    {
        if (m_owner == owner)
            return;
        m_startTimeout.stop();
        m_owner = owner;
        ++m_generation;
        m_busy = false;
        m_refreshPending = false;
        m_error.clear();
        replaceRoster({});
        Q_EMIT changed();
        refresh();
    }

    void replaceRoster(const QVariantList &companions)
    {
        if (companions == m_roster)
            return;
        for (auto *action : std::exchange(m_actions, {}))
            action->deleteLater();
        m_roster = companions;
        for (const auto &entry : companions) {
            const auto companion = entry.toMap();
            const QString id = companion.value("id").toString();
            const bool enabled = companion.value("enabled").toBool();
            const bool follow = companion.value("followCursor").toBool();
            auto *menu = new QMenu;
            auto *item = new QAction(companion.value("name").toString().replace("&", "&&"), this);
            connect(item, &QObject::destroyed, menu, &QObject::deleteLater);
            item->setMenu(menu);
            auto *enable = menu->addAction(tr("Enabled"));
            enable->setCheckable(true);
            enable->setChecked(enabled);
            connect(enable, &QAction::triggered, this, [this, id, enabled, enable] {
                enable->setChecked(enabled);
                setEnabled(id, !enabled);
            });
            auto *cursor = menu->addAction(tr("Look toward cursor"));
            cursor->setCheckable(true);
            cursor->setChecked(follow);
            connect(cursor, &QAction::triggered, this, [this, id, follow, cursor] {
                cursor->setChecked(follow);
                setFollowCursor(id, !follow);
            });
            auto *reset = menu->addAction(tr("Reset position"));
            reset->setEnabled(enabled);
            connect(reset, &QAction::triggered, this, [this, id] { resetPosition(id); });
            m_actions.append(item);
        }
        Q_EMIT companionActionsChanged();
    }

    void request(const QDBusMessage &message, std::function<void(const QDBusMessage &)> complete, int timeout = -1)
    {
        auto *watcher = new QDBusPendingCallWatcher(m_bus.asyncCall(message, timeout), this);
        connect(watcher, &QDBusPendingCallWatcher::finished, this,
                [watcher, complete = std::move(complete)] {
                    complete(watcher->reply());
                    watcher->deleteLater();
                });
    }

    void send(const QString &method, const QVariantList &args, bool returnsRoster)
    {
        if (!available() || m_busy)
            return;
        auto message = QDBusMessage::createMethodCall(m_owner, path, interface, method);
        message.setArguments(args);
        m_busy = true;
        if (method != "ListCompanions")
            m_error.clear();
        Q_EMIT changed();
        request(message, [this, generation = m_generation, method, returnsRoster](const QDBusMessage &reply) {
            if (generation != m_generation)
                return;
            m_busy = false;
            if (reply.type() == QDBusMessage::ErrorMessage) {
                m_error = reply.errorMessage();
                if (method != "ListCompanions")
                    m_refreshPending = true;
            } else if (returnsRoster) {
                const auto document = QJsonDocument::fromJson(reply.arguments().value(0).toString().toUtf8());
                if (document.isArray())
                    replaceRoster(document.array().toVariantList());
                else
                    m_error = tr("Desktop Companion returned an invalid list.");
            }
            Q_EMIT changed();
            if (std::exchange(m_refreshPending, false))
                refresh();
        });
    }

    QString m_connectionName;
    QDBusConnection m_bus;
    QDBusServiceWatcher m_watcher;
    QTimer m_startTimeout;
    QList<QAction *> m_actions;
    QVariantList m_roster;
    QString m_owner;
    QString m_error;
    unsigned m_generation = 0;
    bool m_busy = false;
    bool m_refreshPending = false;
};

class CompanionPlugin final : public QQmlExtensionPlugin {
    Q_OBJECT
    Q_PLUGIN_METADATA(IID QQmlExtensionInterface_iid)

public:
    void registerTypes(const char *uri) override
    {
        qmlRegisterType<ManagementController>(uri, 1, 0, "ManagementController");
    }
};

#include "plugin.moc"
