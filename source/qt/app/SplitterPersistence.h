#pragma once

#include <QByteArray>
#include <QSettings>
#include <QSplitter>
#include <QString>
#include <QTimer>

namespace SplitterPersistence {

inline QString settingsKeyFor(const QString &name)
{
    return QStringLiteral("ui/splitters/") + name;
}

inline void restore(QSplitter *splitter, const QString &name)
{
    if (!splitter || name.isEmpty())
        return;
    QSettings prefs;
    const QByteArray state = prefs.value(settingsKeyFor(name)).toByteArray();
    if (!state.isEmpty())
        splitter->restoreState(state);
}

inline void save(QSplitter *splitter, const QString &name)
{
    if (!splitter || name.isEmpty())
        return;
    QSettings prefs;
    prefs.setValue(settingsKeyFor(name), splitter->saveState());
}

inline void bind(QSplitter *splitter, const QString &name)
{
    if (!splitter || name.isEmpty())
        return;
    restore(splitter, name);
    auto *debounce = new QTimer(splitter);
    debounce->setSingleShot(true);
    debounce->setInterval(180);
    QObject::connect(debounce, &QTimer::timeout, splitter, [splitter, name] {
        save(splitter, name);
    });
    QObject::connect(splitter, &QSplitter::splitterMoved, splitter, [debounce] {
        debounce->start();
    });
}

} // namespace SplitterPersistence
