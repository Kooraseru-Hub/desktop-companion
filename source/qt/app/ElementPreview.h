#pragma once

#include <QStringList>

class QWidget;
class AppearanceManager;

namespace ElementPreview {
QStringList categories();
QWidget *create(const QString &category, QWidget *parent);
QWidget *createLab(AppearanceManager *appearance, QWidget *parent);
}
