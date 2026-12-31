#include "ElementStateEditor.h"

#include "AppearanceManager.h"
#include "ColorContrast.h"
#include "CollapsibleGroupBox.h"
#include "DesktopIcon.h"
#include "PropertyWarning.h"

#include <QApplication>
#include <QColorDialog>
#include <QFormLayout>
#include <QLineEdit>
#include <QPainter>
#include <QPushButton>
#include <QRegularExpressionValidator>

namespace {
QString stateName(ElementState state)
{
    switch (state) {
    case ElementState::Normal: return QObject::tr("Normal");
    case ElementState::Hovered: return QObject::tr("Hovered");
    case ElementState::Pressed: return QObject::tr("Pressed");
    case ElementState::Focused: return QObject::tr("Focused");
    case ElementState::Selected: return QObject::tr("Selected");
    case ElementState::Disabled: return QObject::tr("Disabled");
    case ElementState::Inactive: return QObject::tr("Inactive");
    }
    return {};
}

QString channelName(ElementChannel channel)
{
    switch (channel) {
    case ElementChannel::Background: return QObject::tr("Background");
    case ElementChannel::Foreground: return QObject::tr("Foreground");
    case ElementChannel::Border: return QObject::tr("Border");
    }
    return {};
}

class StateSample final : public QWidget
{
public:
    StateSample(QString role, ElementState state, const QString &label, QWidget *parent)
        : QWidget(parent), m_role(std::move(role)), m_state(state)
    {
        setAttribute(Qt::WA_TransparentForMouseEvents);
        setAccessibleName(label);
        const bool indicator = m_role == QStringLiteral("toggles") || m_role == QStringLiteral("radio")
            || m_role == QStringLiteral("sliderThumbs");
        const bool track = m_role == QStringLiteral("sliderTracks");
        setFixedSize(indicator ? QSize(24, 24) : track ? QSize(95, 12) : QSize(96, 27));
    }

protected:
    void paintEvent(QPaintEvent *) override
    {
        if (const auto *style = MaterialStyle::fromStyle(this->style())) {
            QPainter painter(this);
            style->drawElementSample(&painter, m_role, m_state, this);
        }
    }

private:
    QString m_role;
    ElementState m_state;
};
} // namespace

ElementStateEditor::ElementStateEditor(AppearanceManager *appearance, QString role, QString sampleLabel,
                                       QHash<ElementChannel, QString> normalColors, Edit edit, QWidget *parent)
    : QWidget(parent), m_appearance(appearance), m_role(std::move(role)), m_label(std::move(sampleLabel)),
      m_normalColors(std::move(normalColors)), m_edit(std::move(edit))
{
    setObjectName(QStringLiteral("elementStates_") + m_role);
    auto *layout = new QVBoxLayout(this);
    layout->setContentsMargins(0, 0, 0, 0);
    for (const auto state : elementStates) {
        if (state == ElementState::Selected && (m_role == QStringLiteral("inputs")
            || m_role == QStringLiteral("sliderTracks") || m_role == QStringLiteral("sliderThumbs")))
            continue;
        auto *box = new CollapsibleGroupBox(this);
        box->setObjectName(elementStateKey(m_role, state, ElementChannel::Background) + QStringLiteral("_group"));
        box->setTitle(stateName(state));
        box->setAlignment(Qt::AlignHCenter);
        box->setCollapsible(true);
        box->setExpanded(state == ElementState::Normal);

        auto *header = new QWidget(box);
        auto *headerLayout = new QHBoxLayout(header);
        headerLayout->setContentsMargins(0, 0, 0, 0);
        auto *warning = new PropertyWarning(header);
        warning->setObjectName(elementStateKey(m_role, state, ElementChannel::Background)
            + QStringLiteral("_contrastWarning"));
        auto *sample = new StateSample(m_role, state, m_label, header);
        headerLayout->addWidget(warning);
        headerLayout->addWidget(sample);
        box->setHeaderWidget(header);

        auto *body = new QWidget(box);
        box->setContentWidget(body);
        layout->addWidget(box);
        const int index = m_cards.size();
        m_cards.append(StateCard{state, sample, body, {}, warning});
        connect(box, &CollapsibleGroupBox::expandedChanged, this, [this, index](bool expanded) {
            auto &card = m_cards[index];
            if (expanded && !card.body->layout())
                buildFields(card);
            refresh();
        });
        if (box->isExpanded())
            buildFields(m_cards[index]);
    }
    connect(appearance, &AppearanceManager::effectsChanged, this, [this] {
        if (isVisible())
            refresh();
    });
}

void ElementStateEditor::showEvent(QShowEvent *event)
{
    QWidget::showEvent(event);
    refresh();
}

bool ElementStateEditor::hasOverride(const QVariantMap &overrides, ElementState state, ElementChannel channel) const
{
    return overrides.contains(elementStateKey(m_role, state, channel))
        || (state == ElementState::Normal && overrides.contains(m_normalColors.value(channel)));
}

QVariantMap ElementStateEditor::resetValues(ElementState state, ElementChannel channel) const
{
    QVariantMap values;
    values.insert(elementStateKey(m_role, state, channel), {});
    if (state == ElementState::Normal) {
        const auto previousKey = m_normalColors.value(channel);
        if (!previousKey.isEmpty())
            values.insert(previousKey, {});
    }
    return values;
}

void ElementStateEditor::buildFields(StateCard &card)
{
    auto *columns = new QHBoxLayout(card.body);
    columns->setContentsMargins(3, 2, 3, 2);
    auto *form = new QFormLayout;
    columns->addLayout(form, 1);
    form->setRowWrapPolicy(QFormLayout::WrapLongRows);
    form->setFieldGrowthPolicy(QFormLayout::AllNonFixedFieldsGrow);
    form->setLabelAlignment(Qt::AlignLeft | Qt::AlignVCenter);
    for (const auto channel : elementChannels) {
        if (channel == ElementChannel::Foreground && (m_role == QStringLiteral("sliderTracks")
            || m_role == QStringLiteral("sliderThumbs")))
            continue;
        const auto key = elementStateKey(m_role, card.state, channel);
        auto *field = new QWidget(card.body);
        auto *row = new QHBoxLayout(field);
        row->setContentsMargins(0, 0, 0, 0);
        row->addStretch();
        const auto accessibleLabel = tr("%1 %2").arg(stateName(card.state), channelName(channel));
        auto *swatch = new QPushButton(field);
        swatch->setAccessibleName(accessibleLabel);
        swatch->setFixedSize(28, 28);
        auto *input = new QLineEdit(field);
        input->setObjectName(key);
        input->setAccessibleName(accessibleLabel);
        input->setFixedWidth(input->fontMetrics().horizontalAdvance(QStringLiteral("#00000000")) + 22);
        input->setValidator(new QRegularExpressionValidator(
            QRegularExpression(QStringLiteral("#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})")), input));
        row->addWidget(swatch);
        row->addWidget(input);
        form->addRow(channelName(channel), field);
        card.colors.append({channel, swatch, input});
        const auto apply = [this, key](const QColor &color) {
            if (color.isValid())
                m_edit({{key, color.name(QColor::HexArgb)}});
            refresh();
        };
        connect(input, &QLineEdit::editingFinished, this, [input, apply] {
            if (input->isModified()) {
                input->setModified(false);
                apply(QColor(input->text()));
            }
        });
        connect(swatch, &QPushButton::clicked, this, [this, input, apply] {
            const auto previous = QColor(input->text());
            const auto color = QColorDialog::getColor(previous, this, tr("Choose Color"), QColorDialog::ShowAlphaChannel);
            if (color.isValid())
                apply(color);
        });
    }

    auto *actions = new QVBoxLayout;
    columns->addLayout(actions);
    actions->addStretch();
    card.reset = new QPushButton(DesktopIcon::icon(QStringLiteral("edit-undo")), tr("Reset"), card.body);
    DesktopIcon::setButtonSize(card.reset, QSize(16, 16));
    card.reset->setAccessibleName(tr("Reset %1 state").arg(stateName(card.state)));
    card.reset->setToolTip(card.reset->accessibleName());
    actions->addWidget(card.reset);
    connect(card.reset, &QPushButton::clicked, this, [this, state = card.state] {
        QVariantMap values;
        for (const auto channel : elementChannels) {
            const auto changes = resetValues(state, channel);
            for (auto it = changes.cbegin(); it != changes.cend(); ++it)
                values.insert(it.key(), {});
        }
        m_edit(values);
        refresh();
    });
}

void ElementStateEditor::refresh()
{
    const auto *material = MaterialStyle::fromStyle(QApplication::style());
    if (!material)
        return;
    const auto selection = m_appearance->activeSelection();
    const auto overrides = selection.overridesForTheme(selection.appThemeId);
    for (auto &card : m_cards) {
        card.sample->update();
        const auto appearance = material->elementAppearance(m_role, card.state, palette());
        const bool failed = appearance.minimum > 0 && appearance.contrast < appearance.minimum;
        QString details;
        if (failed) {
            details = tr("Contrast ratio: %1:1\nRecommended minimum: %2:1")
                .arg(ColorContrast::displayRatio(appearance.contrast), QString::number(appearance.minimum));
            if (appearance.estimated)
                details += tr("\nEstimated against the glass backing.");
        }
        card.warning->setWarning(tr("Contrast"),
            failed ? tr("Insufficient contrast\n%1").arg(details) : QString(), details);
        if (!card.reset || card.body->isHidden())
            continue;
        bool dirty = false;
        for (const auto &row : card.colors) {
            QColor color;
            switch (row.channel) {
            case ElementChannel::Background: color = appearance.background; break;
            case ElementChannel::Foreground: color = appearance.foreground; break;
            case ElementChannel::Border: color = appearance.border; break;
            }
            const auto hex = color.name(color.alpha() == 255 ? QColor::HexRgb : QColor::HexArgb).toUpper();
            if (!row.text->isModified())
                row.text->setText(hex);
            QPixmap pixmap(13, 13);
            pixmap.fill(color);
            row.swatch->setIcon(QIcon(pixmap));
            const bool foregroundManaged = row.channel == ElementChannel::Foreground && m_appearance->accessibleTextEnabled();
            const bool focusManaged = row.channel == ElementChannel::Border && card.state == ElementState::Focused
                && qApp->property("dcAlwaysFocus").toBool();
            const bool editable = !foregroundManaged && !focusManaged;
            row.swatch->setEnabled(editable);
            row.text->setEnabled(editable);
            dirty |= hasOverride(overrides, card.state, row.channel);
        }
        card.reset->setEnabled(dirty);
    }
}
