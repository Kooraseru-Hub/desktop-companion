#pragma once

#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QStandardPaths>

inline void initializeCompanionData()
{
    if (!qEnvironmentVariableIsEmpty("DESKTOP_COMPANION_DATA"))
        return;
    const QDir bin(QCoreApplication::applicationDirPath());
    QFile manifest(bin.absoluteFilePath(QStringLiteral("../install-manifest.json")));
    QString directory;
    if (manifest.open(QIODevice::ReadOnly))
        directory = QJsonDocument::fromJson(manifest.readAll()).object().value(QStringLiteral("storagePath")).toString();
    if (!QDir::isAbsolutePath(directory))
        directory = QDir(QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation))
            .filePath(QStringLiteral("desktop-companion"));
    qputenv("DESKTOP_COMPANION_DATA", QDir::cleanPath(directory).toUtf8());
}
