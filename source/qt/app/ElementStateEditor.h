#pragma once

#include "MaterialStyle.h"

#include <QWidget>
#include <functional>

class AppearanceManager;
class QLineEdit;
class QPushButton;
class QVBoxLayout;
class PropertyWarning;

class ElementStateEditor final : public QWidget
{
public:
    using Edit = std::function<bool(const QVariantMap &)>;
    ElementStateEditor(AppearanceManager *appearance, QString role, QString sampleLabel,
                       QHash<ElementChannel, QString> normalColors, Edit edit, QWidget *parent);

protected:
    void showEvent(QShowEvent *event) override;

private:
    struct ColorRow {
        ElementChannel channel;
        QPushButton *swatch;
        QLineEdit *text;
    };
    struct StateCard {
        ElementState state;
        QWidget *sample;
        QWidget *body;
        QList<ColorRow> colors;
        PropertyWarning *warning = nullptr;
        QPushButton *reset = nullptr;
    };

    void buildFields(StateCard &card);
    void refresh();
    bool hasOverride(const QVariantMap &overrides, ElementState state, ElementChannel channel) const;
    QVariantMap resetValues(ElementState state, ElementChannel channel) const;

    AppearanceManager *m_appearance;
    QString m_role;
    QString m_label;
    QHash<ElementChannel, QString> m_normalColors;
    Edit m_edit;
    QList<StateCard> m_cards;
};
