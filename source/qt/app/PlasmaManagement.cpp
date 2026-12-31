#include "PlasmaManagement.h"
#include "MainWindow.h"
#include "RuntimeBridge.h"

#include <QApplication>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QJsonDocument>
#include <algorithm>
#include <utility>

namespace {
const QString service = QStringLiteral("io.kooraseru.DesktopCompanion");
const QString path = QStringLiteral("/io/kooraseru/DesktopCompanion");
const QString interface = QStringLiteral("io.kooraseru.DesktopCompanion.Management1");

QString rosterJson(const QVariantList &companions)
{
    QVariantList roster;
    for (const QVariant &entry : companions) {
        const auto companion = entry.toMap();
        roster.append(QVariantMap{
            {QStringLiteral("id"), companion.value(QStringLiteral("id"))},
            {QStringLiteral("name"), companion.value(QStringLiteral("name"))},
            {QStringLiteral("enabled"), companion.value(QStringLiteral("enabled"))},
            {QStringLiteral("followCursor"), companion.value(QStringLiteral("settings")).toMap()
                                                .value(QStringLiteral("followCursor"), false)},
        });
    }
    return QString::fromUtf8(QJsonDocument::fromVariant(roster).toJson(QJsonDocument::Compact));
}
}

bool PlasmaManagement::trayAvailable()
{
    auto *bus = QDBusConnection::sessionBus().interface();
    return bus && bus->isServiceRegistered(QStringLiteral("io.kooraseru.DesktopCompanion.Plasma")).value();
}

bool PlasmaManagement::activateExisting()
{
    auto bus = QDBusConnection::sessionBus();
    if (!bus.interface() || !bus.interface()->isServiceRegistered(service).value())
        return false;
    auto request = QDBusMessage::createMethodCall(service, path, interface, QStringLiteral("OpenEditor"));
    request << QStringLiteral("home") << QString();
    return bus.call(request, QDBus::Block, 2000).type() == QDBusMessage::ReplyMessage;
}

PlasmaManagement::PlasmaManagement(RuntimeBridge &bridge, MainWindow &window, bool enabled)
    : m_bridge(bridge), m_window(window)
{
    if (!enabled)
        return;
    auto bus = QDBusConnection::sessionBus();
    if (!bus.registerObject(path, this, QDBusConnection::ExportAllSlots | QDBusConnection::ExportAllSignals))
        return;
    if (!bus.registerService(service)) {
        bus.unregisterObject(path);
        return;
    }
    connect(&bridge, &RuntimeBridge::stateChanged, this, [this] {
        QString roster = rosterJson(m_bridge.companions());
        if (roster != m_roster) {
            m_roster = std::move(roster);
            emit RosterChanged();
        }
    });
}

QString PlasmaManagement::requestRoster(QVariantMap request)
{
    const auto bus = connection();
    const auto call = message();
    setDelayedReply(true);
    m_bridge.sendRuntimeRequest(request, [this, bus, call](const QVariantMap &snapshot) {
        m_bridge.applySnapshot(snapshot);
        bus.send(call.createReply(rosterJson(m_bridge.companions())));
    }, [bus, call](const QString &error) {
        bus.send(call.createErrorReply(QDBusError::Failed, error));
    });
    return {};
}

QString PlasmaManagement::ListCompanions()
{
    return requestRoster({{QStringLiteral("action"), QStringLiteral("snapshot")}});
}

QString PlasmaManagement::SetEnabled(const QString &id, bool enabled)
{
    return requestRoster({{QStringLiteral("action"), QStringLiteral("update")},
                          {QStringLiteral("id"), id}, {QStringLiteral("enabled"), enabled}});
}

QString PlasmaManagement::SetFollowCursor(const QString &id, bool follow)
{
    return requestRoster({{QStringLiteral("action"), QStringLiteral("setFollowCursor")},
                          {QStringLiteral("id"), id}, {QStringLiteral("follow"), follow}});
}

QString PlasmaManagement::ResetPosition(const QString &id)
{
    return requestRoster({{QStringLiteral("action"), QStringLiteral("resetPosition")},
                          {QStringLiteral("id"), id}});
}

void PlasmaManagement::OpenEditor(const QString &destination, const QString &id)
{
    if (destination == QStringLiteral("home")) {
        m_window.navigateTo(MainWindow::Page_Home);
    } else if (destination == QStringLiteral("setup")) {
        m_window.navigateTo(MainWindow::Page_Characters);
        QTimer::singleShot(0, m_window.m_rosterAdd, &QPushButton::click);
    } else if (destination == QStringLiteral("character")) {
        const auto companions = m_bridge.companions();
        const bool exists = std::any_of(companions.cbegin(), companions.cend(), [&id](const QVariant &entry) {
            return entry.toMap().value(QStringLiteral("id")).toString() == id;
        });
        if (!exists) {
            sendErrorReply(QDBusError::Failed, QStringLiteral("Companion no longer exists."));
            return;
        }
        m_window.openCharacterDetail(id);
    } else {
        sendErrorReply(QDBusError::InvalidArgs, QStringLiteral("Unknown editor destination."));
        return;
    }
    m_window.showNormal();
    m_window.raise();
    m_window.activateWindow();
}

void PlasmaManagement::Quit()
{
    m_window.m_quitting = true;
    m_bridge.shutdownRuntime();
    QCoreApplication::quit();
}
