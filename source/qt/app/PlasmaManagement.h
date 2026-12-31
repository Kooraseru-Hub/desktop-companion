#pragma once

#include <QDBusContext>
#include <QObject>
#include <QVariantMap>

class MainWindow;
class RuntimeBridge;

class PlasmaManagement : public QObject, protected QDBusContext {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "io.kooraseru.DesktopCompanion.Management1")

public:
    PlasmaManagement(RuntimeBridge &bridge, MainWindow &window, bool enabled);
    static bool activateExisting();
    static bool trayAvailable();

public slots:
    QString ListCompanions();
    QString SetEnabled(const QString &id, bool enabled);
    QString SetFollowCursor(const QString &id, bool follow);
    QString ResetPosition(const QString &id);
    void OpenEditor(const QString &destination, const QString &id);
    void Quit();

signals:
    void RosterChanged();

private:
    QString requestRoster(QVariantMap request);

    RuntimeBridge &m_bridge;
    MainWindow &m_window;
    QString m_roster;
};
