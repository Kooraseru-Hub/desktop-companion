#include "RigRulesPage.h"
#include "DesktopIcon.h"
#include "SplitterPersistence.h"
#include "ui_RigRulesPage.h"

#include <QComboBox>
#include <QDialog>
#include <QDialogButtonBox>
#include <QFontDatabase>
#include <QHeaderView>
#include <QLabel>
#include <QMenu>
#include <QPlainTextEdit>
#include <QRegularExpression>
#include <QSignalBlocker>
#include <QSpinBox>
#include <QStyledItemDelegate>
#include <QStyle>
#include <QTableWidgetItem>
#include <QToolButton>
#include <QUuid>
#include <QVBoxLayout>
#include <QWhatsThis>

namespace {

constexpr int kRuleIndexRole = Qt::UserRole + 1;

QString actionLabel(const QString &action)
{
    if (action == QStringLiteral("follow")) return QStringLiteral("Follow");
    if (action == QStringLiteral("mapTo")) return QStringLiteral("Map To");
    if (action == QStringLiteral("excludeAssignment")) return QStringLiteral("Exclude Assignment");
    return QStringLiteral("Assign Group");
}

QString actionFromLabel(const QString &label)
{
    if (label == QStringLiteral("Follow")) return QStringLiteral("follow");
    if (label == QStringLiteral("Map To")) return QStringLiteral("mapTo");
    if (label == QStringLiteral("Exclude Assignment")) return QStringLiteral("excludeAssignment");
    return QStringLiteral("assignGroup");
}

QString policyFromIndex(int index)
{
    switch (index) {
    case 1: return QStringLiteral("control");
    case 2: return QStringLiteral("deform");
    case 3: return QStringLiteral("custom");
    default: return QStringLiteral("auto");
    }
}

int indexFromPolicy(const QString &policy)
{
    if (policy == QStringLiteral("control")) return 1;
    if (policy == QStringLiteral("deform")) return 2;
    if (policy == QStringLiteral("custom")) return 3;
    return 0;
}

QVariantMap makeRule(const QString &pattern, const QString &action, const QString &target, int priority, bool enabled = true)
{
    return QVariantMap{
        {QStringLiteral("id"), QUuid::createUuid().toString(QUuid::WithoutBraces)},
        {QStringLiteral("enabled"), enabled},
        {QStringLiteral("pattern"), pattern},
        {QStringLiteral("action"), action},
        {QStringLiteral("target"), target},
        {QStringLiteral("priority"), priority},
    };
}

QVariantList builtInRulesFor(const QString &policy)
{
    if (policy == QStringLiteral("control")) {
        return {
            makeRule(QStringLiteral("exact:下半身"), QStringLiteral("mapTo"), QStringLiteral("Hips"), 0),
            makeRule(QStringLiteral("exact:左足"), QStringLiteral("mapTo"), QStringLiteral("LeftUpperLeg"), 20),
            makeRule(QStringLiteral("exact:左ひざ"), QStringLiteral("mapTo"), QStringLiteral("LeftLowerLeg"), 20),
            makeRule(QStringLiteral("exact:左足首"), QStringLiteral("mapTo"), QStringLiteral("LeftFoot"), 20),
            makeRule(QStringLiteral("exact:右足"), QStringLiteral("mapTo"), QStringLiteral("RightUpperLeg"), 20),
            makeRule(QStringLiteral("exact:右ひざ"), QStringLiteral("mapTo"), QStringLiteral("RightLowerLeg"), 20),
            makeRule(QStringLiteral("exact:右足首"), QStringLiteral("mapTo"), QStringLiteral("RightFoot"), 20),
            makeRule(QStringLiteral("regex:^(.+)D$"), QStringLiteral("excludeAssignment"), QString(), 0),
        };
    }
    if (policy == QStringLiteral("deform")) {
        return {
            makeRule(QStringLiteral("exact:下半身"), QStringLiteral("mapTo"), QStringLiteral("Hips"), 0),
            makeRule(QStringLiteral("exact:左足D"), QStringLiteral("mapTo"), QStringLiteral("LeftUpperLeg"), 20),
            makeRule(QStringLiteral("exact:左ひざD"), QStringLiteral("mapTo"), QStringLiteral("LeftLowerLeg"), 20),
            makeRule(QStringLiteral("exact:左足首D"), QStringLiteral("mapTo"), QStringLiteral("LeftFoot"), 20),
            makeRule(QStringLiteral("exact:右足D"), QStringLiteral("mapTo"), QStringLiteral("RightUpperLeg"), 20),
            makeRule(QStringLiteral("exact:右ひざD"), QStringLiteral("mapTo"), QStringLiteral("RightLowerLeg"), 20),
            makeRule(QStringLiteral("exact:右足首D"), QStringLiteral("mapTo"), QStringLiteral("RightFoot"), 20),
            makeRule(QStringLiteral("glob:*_Handle"), QStringLiteral("excludeAssignment"), QString(), 0),
        };
    }
    if (policy == QStringLiteral("custom")) {
        return {};
    }
    // auto
    return {
        makeRule(QStringLiteral("exact:下半身"), QStringLiteral("mapTo"), QStringLiteral("Hips"), 0),
        makeRule(QStringLiteral("exact:左足"), QStringLiteral("mapTo"), QStringLiteral("LeftUpperLeg"), 10),
        makeRule(QStringLiteral("exact:左ひざ"), QStringLiteral("mapTo"), QStringLiteral("LeftLowerLeg"), 10),
        makeRule(QStringLiteral("exact:左足首"), QStringLiteral("mapTo"), QStringLiteral("LeftFoot"), 10),
        makeRule(QStringLiteral("exact:右足"), QStringLiteral("mapTo"), QStringLiteral("RightUpperLeg"), 10),
        makeRule(QStringLiteral("exact:右ひざ"), QStringLiteral("mapTo"), QStringLiteral("RightLowerLeg"), 10),
        makeRule(QStringLiteral("exact:右足首"), QStringLiteral("mapTo"), QStringLiteral("RightFoot"), 10),
        makeRule(QStringLiteral("regex:^(.+)D$"), QStringLiteral("follow"), QStringLiteral("$1"), 0),
        makeRule(QStringLiteral("glob:*Skirt*"), QStringLiteral("assignGroup"), QStringLiteral("Skirt"), 0),
        makeRule(QStringLiteral("glob:*_Handle"), QStringLiteral("excludeAssignment"), QString(), 0),
    };
}

QStringList defaultCanonicalBones()
{
    return {
        QStringLiteral("Hips"), QStringLiteral("Spine"), QStringLiteral("Chest"),
        QStringLiteral("Neck"), QStringLiteral("Head"),
        QStringLiteral("LeftUpperLeg"), QStringLiteral("LeftLowerLeg"),
        QStringLiteral("LeftFoot"), QStringLiteral("LeftToes"),
        QStringLiteral("RightUpperLeg"), QStringLiteral("RightLowerLeg"),
        QStringLiteral("RightFoot"), QStringLiteral("RightToes"),
        QStringLiteral("LeftUpperArm"), QStringLiteral("LeftLowerArm"), QStringLiteral("LeftHand"),
        QStringLiteral("RightUpperArm"), QStringLiteral("RightLowerArm"), QStringLiteral("RightHand"),
    };
}

struct MatchResult {
    QStringList matchedNodeIds;
    QStringList matchedNames;
    QString error;
};

MatchResult evaluateRule(const QVariantMap &rule, const QVariantList &nodes)
{
    MatchResult res;
    const QString trimmed = rule.value(QStringLiteral("pattern")).toString().trimmed();
    const QString action = rule.value(QStringLiteral("action")).toString();
    const QString target = rule.value(QStringLiteral("target")).toString();

    if (trimmed.isEmpty()) {
        res.error = QStringLiteral("Pattern is empty.");
        return res;
    }

    QRegularExpression rx;
    bool isExact = false;
    QString exactValue;

    if (trimmed.startsWith(QStringLiteral("exact:"))) {
        isExact = true;
        exactValue = trimmed.mid(6);
    } else if (trimmed.startsWith(QStringLiteral("glob:"))) {
        rx = QRegularExpression(QRegularExpression::anchoredPattern(
            QRegularExpression::wildcardToRegularExpression(trimmed.mid(5))));
    } else if (trimmed.startsWith(QStringLiteral("regex:"))) {
        rx = QRegularExpression(trimmed.mid(6));
    } else {
        rx = QRegularExpression(QRegularExpression::anchoredPattern(
            QRegularExpression::wildcardToRegularExpression(trimmed, QRegularExpression::UnanchoredWildcardConversion)));
    }

    if (!isExact && !rx.isValid()) {
        res.error = QStringLiteral("Invalid regex: %1").arg(rx.errorString());
        return res;
    }

    QStringList allNames;
    allNames.reserve(nodes.size());
    for (const QVariant &entry : nodes)
        allNames.push_back(entry.toMap().value(QStringLiteral("name")).toString());

    for (const QVariant &entry : nodes) {
        const QVariantMap node = entry.toMap();
        const QString name = node.value(QStringLiteral("name")).toString();
        const QString id = node.value(QStringLiteral("id")).toString();
        bool matched = false;
        QRegularExpressionMatch m;
        if (isExact) {
            matched = (name == exactValue);
        } else {
            m = rx.match(name);
            matched = m.hasMatch();
        }
        if (!matched) continue;

        res.matchedNodeIds.push_back(id);
        res.matchedNames.push_back(name);

        if (action == QStringLiteral("follow") && !isExact) {
            QString resolved = target;
            for (int g = 1; g <= m.lastCapturedIndex(); ++g)
                resolved.replace(QStringLiteral("$%1").arg(g), m.captured(g));
            if (!resolved.isEmpty() && !allNames.isEmpty() && !allNames.contains(resolved) && res.error.isEmpty())
                res.error = QStringLiteral("Follow target '%1' not found.").arg(resolved);
        }
    }
    return res;
}

class NumericItem final : public QTableWidgetItem {
public:
    explicit NumericItem(int value)
        : QTableWidgetItem(QString::number(value))
    {
        setData(Qt::EditRole, value);
        setTextAlignment(Qt::AlignCenter);
    }

    bool operator<(const QTableWidgetItem &other) const override
    {
        return data(Qt::EditRole).toInt() < other.data(Qt::EditRole).toInt();
    }
};

class RuleItemDelegate final : public QStyledItemDelegate {
public:
    RuleItemDelegate(QTableWidget *table, const QStringList *mappingTargets, QObject *parent = nullptr)
        : QStyledItemDelegate(parent), m_table(table), m_mappingTargets(mappingTargets) {}

    QWidget *createEditor(QWidget *parent, const QStyleOptionViewItem &option,
                          const QModelIndex &index) const override
    {
        if (index.column() == 2) {
            auto *combo = new QComboBox(parent);
            combo->addItems({
                QStringLiteral("Assign Group"),
                QStringLiteral("Follow"),
                QStringLiteral("Map To"),
                QStringLiteral("Exclude Assignment"),
            });
            return combo;
        }
        if (index.column() == 3) {
            const auto *actionItem = m_table->item(index.row(), 2);
            const QString action = actionItem ? actionFromLabel(actionItem->text()) : QStringLiteral("assignGroup");
            if (action == QStringLiteral("excludeAssignment"))
                return nullptr;
            if (action == QStringLiteral("mapTo")) {
                auto *combo = new QComboBox(parent);
                combo->addItems(m_mappingTargets && !m_mappingTargets->isEmpty()
                    ? *m_mappingTargets
                    : defaultCanonicalBones());
                return combo;
            }
        }
        if (index.column() == 4) {
            auto *spin = new QSpinBox(parent);
            spin->setRange(-100, 100);
            return spin;
        }
        return QStyledItemDelegate::createEditor(parent, option, index);
    }

    void setEditorData(QWidget *editor, const QModelIndex &index) const override
    {
        if (auto *combo = qobject_cast<QComboBox *>(editor)) {
            const int i = combo->findText(index.data(Qt::EditRole).toString());
            if (i >= 0) combo->setCurrentIndex(i);
            return;
        }
        if (auto *spin = qobject_cast<QSpinBox *>(editor)) {
            spin->setValue(index.data(Qt::EditRole).toInt());
            return;
        }
        QStyledItemDelegate::setEditorData(editor, index);
    }

    void setModelData(QWidget *editor, QAbstractItemModel *model,
                      const QModelIndex &index) const override
    {
        if (auto *combo = qobject_cast<QComboBox *>(editor)) {
            model->setData(index, combo->currentText(), Qt::EditRole);
            return;
        }
        if (auto *spin = qobject_cast<QSpinBox *>(editor)) {
            model->setData(index, spin->value(), Qt::EditRole);
            return;
        }
        QStyledItemDelegate::setModelData(editor, model, index);
    }

private:
    QTableWidget *m_table = nullptr;
    const QStringList *m_mappingTargets = nullptr;
};

class PatternEditorDialog final : public QDialog {
public:
    PatternEditorDialog(const QString &pattern, const QVariantList &nodes, QWidget *parent = nullptr)
        : QDialog(parent), m_nodes(nodes)
    {
        setWindowTitle(QStringLiteral("Edit Pattern"));
        resize(540, 260);
        auto *layout = new QVBoxLayout(this);

        m_edit = new QPlainTextEdit(pattern, this);
        m_edit->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
        m_edit->setPlaceholderText(QStringLiteral("exact:腰\nglob:*Skirt*\nregex:^(.+)D$"));
        layout->addWidget(m_edit, 1);

        m_status = new QLabel(this);
        m_status->setWordWrap(true);
        layout->addWidget(m_status);

        auto *buttons = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel, this);
        connect(buttons, &QDialogButtonBox::accepted, this, &QDialog::accept);
        connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::reject);
        layout->addWidget(buttons);

        connect(m_edit, &QPlainTextEdit::textChanged, this, [this] { updateStatus(); });
        updateStatus();
    }

    QString pattern() const { return m_edit->toPlainText().trimmed(); }

private:
    void updateStatus()
    {
        const QVariantMap tmp{{QStringLiteral("pattern"), pattern()}};
        const MatchResult mr = evaluateRule(tmp, m_nodes);
        if (!mr.error.isEmpty()) {
            m_status->setText(mr.error);
        } else if (!m_nodes.isEmpty()) {
            m_status->setText(QStringLiteral("Matched %1 bone(s)").arg(mr.matchedNodeIds.size()));
        } else {
            m_status->setText(QString());
        }
    }

    QVariantList m_nodes;
    QPlainTextEdit *m_edit = nullptr;
    QLabel *m_status = nullptr;
};

} // namespace

RigRulesPage::RigRulesPage(QWidget *parent)
    : QWidget(parent)
    , m_ui(new Ui::RigRulesPage)
{
    m_ui->setupUi(this);

    auto *header = m_ui->rulesTable->horizontalHeader();
    header->setFont(font());
    header->setSectionResizeMode(QHeaderView::Interactive);
    header->setSectionResizeMode(1, QHeaderView::Stretch);
    header->setSortIndicatorShown(true);
    header->setSectionsClickable(true);
    m_ui->rulesTable->setColumnWidth(0, 40);
    m_ui->rulesTable->setColumnWidth(2, 132);
    m_ui->rulesTable->setColumnWidth(3, 120);
    m_ui->rulesTable->setColumnWidth(4, 72);
    m_ui->rulesTable->setColumnWidth(5, 74);

    m_ui->warningDetails->setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    m_ui->warningDetails->setAccessibleName(QStringLiteral("Rule warning details"));
    m_ui->warningLayout->setAlignment(Qt::AlignTop);
    m_ui->warningBox->setMinimumHeight(88);
    m_ui->warningBox->hide();
    m_ui->rigRulesSplitter->setStretchFactor(0, 1);
    m_ui->rigRulesSplitter->setStretchFactor(1, 0);
    m_ui->rigRulesSplitter->setSizes({320, 120});
    SplitterPersistence::bind(m_ui->rigRulesSplitter, QStringLiteral("rigRulesSplitter"));

    m_ui->rulesTable->setItemDelegate(new RuleItemDelegate(m_ui->rulesTable, &m_mappingTargets, m_ui->rulesTable));
    m_ui->rulesTable->setContextMenuPolicy(Qt::CustomContextMenu);

    auto *presetMenu = new QMenu(this);
    presetMenu->addAction(QStringLiteral("MMD *D Follow (regex)"), this, [this] {
        addRule(makeRule(QStringLiteral("regex:^(.+)D$"), QStringLiteral("follow"), QStringLiteral("$1"), 10));
    });
    presetMenu->addAction(QStringLiteral("Skirt Group (glob)"), this, [this] {
        addRule(makeRule(QStringLiteral("glob:*Skirt*"), QStringLiteral("assignGroup"), QStringLiteral("Skirt"), 0));
    });
    presetMenu->addAction(QStringLiteral("Exclude Handles (glob)"), this, [this] {
        addRule(makeRule(QStringLiteral("glob:*_Handle"), QStringLiteral("excludeAssignment"), QString(), 0));
    });
    presetMenu->addAction(QStringLiteral("Hips Exact (腰)"), this, [this] {
        addRule(makeRule(QStringLiteral("exact:腰"), QStringLiteral("mapTo"), QStringLiteral("Hips"), 0));
    });
    m_ui->presetsButton->setMenu(presetMenu);
    m_ui->presetsButton->setPopupMode(QToolButton::InstantPopup);

    const QString policyHelp = QStringLiteral(
        "Auto, Control, and Deform show locked built-in rules.\n\n"
        "Switching to Custom unlocks those rules so you can edit, disable, or extend them.\n\n"
        "Native model constraints (such as PMX append inheritance) always remain active.");
    m_ui->helpPolicyButton->setIcon(DesktopIcon::icon(QStringLiteral("help-contextual")));
    m_ui->helpPolicyButton->setAccessibleName(QStringLiteral("Assignment policy help"));
    m_ui->helpPolicyButton->setToolTip(policyHelp);
    connect(m_ui->helpPolicyButton, &QToolButton::clicked, this, [this, policyHelp] {
        QWhatsThis::showText(
            m_ui->helpPolicyButton->mapToGlobal(QPoint(0, m_ui->helpPolicyButton->height())),
            policyHelp, m_ui->helpPolicyButton);
    });

    const QString rulesHelp = QStringLiteral(
        "Double-click any cell to edit when Custom is active.\n"
        "Right-click a Pattern cell to open the expanded multi-line editor.\n"
        "Click column headers to sort, or drag column borders to resize.\n\n"
        "Pattern syntax:\n"
        "  exact:腰\n"
        "  glob:*Skirt*\n"
        "  regex:^(.+)D$ (use $1 in Target)");
    m_ui->helpRulesButton->setIcon(DesktopIcon::icon(QStringLiteral("help-contextual")));
    m_ui->helpRulesButton->setAccessibleName(QStringLiteral("Rule editing help"));
    m_ui->helpRulesButton->setToolTip(rulesHelp);
    connect(m_ui->helpRulesButton, &QToolButton::clicked, this, [this, rulesHelp] {
        QWhatsThis::showText(
            m_ui->helpRulesButton->mapToGlobal(QPoint(0, m_ui->helpRulesButton->height())),
            rulesHelp, m_ui->helpRulesButton);
    });

    connect(m_ui->policyCombo, qOverload<int>(&QComboBox::activated), this, &RigRulesPage::onPolicyActivated);
    connect(m_ui->inheritDefaultCheck, &QCheckBox::toggled, this, [this](bool checked) {
        if (m_rebuilding) return;
        m_inheriting = checked;
        updateEditableState();
        rebuildTable();
        emit inheritDefaultToggled(checked);
    });

    connect(m_ui->rulesTable, &QTableWidget::customContextMenuRequested, this, [this](const QPoint &pos) {
        if (!isEditingEnabled()) return;
        const QModelIndex idx = m_ui->rulesTable->indexAt(pos);
        if (!idx.isValid()) return;
        const int ruleIndex = ruleIndexForRow(idx.row());
        if (ruleIndex < 0 || ruleIndex >= m_customRules.size()) return;
        QMenu menu(this);
        menu.addAction(QStringLiteral("Edit pattern in expanded view…"), this, [this, ruleIndex] {
            QVariantMap r = m_customRules[ruleIndex].toMap();
            PatternEditorDialog dlg(r.value(QStringLiteral("pattern")).toString(), m_nodes, this);
            if (dlg.exec() == QDialog::Accepted) {
                r[QStringLiteral("pattern")] = dlg.pattern();
                m_customRules[ruleIndex] = r;
                rebuildTable();
                emitRules();
            }
        });
        menu.exec(m_ui->rulesTable->viewport()->mapToGlobal(pos));
    });

    connect(m_ui->addRuleButton, &QPushButton::clicked, this, [this] {
        addRule(makeRule(QStringLiteral("glob:*"), QStringLiteral("assignGroup"), QStringLiteral("Custom"), 0));
    });
    connect(m_ui->duplicateRuleButton, &QPushButton::clicked, this, [this] {
        if (!isEditingEnabled()) return;
        const int ruleIndex = ruleIndexForRow(m_ui->rulesTable->currentRow());
        if (ruleIndex < 0 || ruleIndex >= m_customRules.size()) return;
        QVariantMap copy = m_customRules[ruleIndex].toMap();
        copy[QStringLiteral("id")] = QUuid::createUuid().toString(QUuid::WithoutBraces);
        m_customRules.insert(ruleIndex + 1, copy);
        rebuildTable();
        emitRules();
    });
    connect(m_ui->removeRuleButton, &QPushButton::clicked, this, [this] {
        if (!isEditingEnabled()) return;
        const int ruleIndex = ruleIndexForRow(m_ui->rulesTable->currentRow());
        if (ruleIndex < 0 || ruleIndex >= m_customRules.size()) return;
        m_customRules.removeAt(ruleIndex);
        rebuildTable();
        emitRules();
    });

    connect(m_ui->rulesTable, &QTableWidget::itemChanged, this, [this](QTableWidgetItem *item) {
        if (m_rebuilding || !isEditingEnabled() || !item) return;
        const int ruleIndex = ruleIndexForRow(item->row());
        if (ruleIndex < 0 || ruleIndex >= m_customRules.size()) return;
        QVariantMap r = m_customRules[ruleIndex].toMap();
        switch (item->column()) {
        case 0:
            r[QStringLiteral("enabled")] = (item->checkState() == Qt::Checked);
            break;
        case 1:
            r[QStringLiteral("pattern")] = item->text().trimmed();
            break;
        case 2: {
            const QString action = actionFromLabel(item->text());
            r[QStringLiteral("action")] = action;
            if (action == QStringLiteral("excludeAssignment"))
                r[QStringLiteral("target")] = QString();
            else if (action == QStringLiteral("mapTo") && r.value(QStringLiteral("target")).toString().isEmpty())
                r[QStringLiteral("target")] = QStringLiteral("Hips");
            break;
        }
        case 3:
            r[QStringLiteral("target")] = item->text().trimmed();
            break;
        case 4:
            r[QStringLiteral("priority")] = item->data(Qt::EditRole).toInt();
            break;
        default:
            return;
        }
        m_customRules[ruleIndex] = r;
        rebuildTable();
        emitRules();
    });

    connect(m_ui->resetRulesButton, &QPushButton::clicked, this, [this] {
        emit resetRulesRequested();
    });

    connect(m_ui->rulesTable, &QTableWidget::itemSelectionChanged, this, [this] {
        updateValidation();
        if (!m_rebuilding)
            emitHighlightForSelection();
    });

    updateEditableState();
    rebuildTable();
}

RigRulesPage::~RigRulesPage()
{
    delete m_ui;
}

void RigRulesPage::setContext(bool isDefaults, bool inheritingFromDefaults)
{
    m_isDefaults = isDefaults;
    m_inheriting = !isDefaults && inheritingFromDefaults;
    m_rebuilding = true;
    m_ui->inheritDefaultCheck->setVisible(!isDefaults);
    m_ui->inheritDefaultCheck->setChecked(m_inheriting);
    m_ui->rulesTable->setColumnHidden(5, isDefaults);
    m_rebuilding = false;
    updateEditableState();
}

void RigRulesPage::setState(const QString &policy, const QVariantList &rules)
{
    m_policy = policy.isEmpty() ? QStringLiteral("auto") : policy;
    m_customRules = rules;
    {
        const QSignalBlocker blocker(m_ui->policyCombo);
        m_ui->policyCombo->setCurrentIndex(indexFromPolicy(m_policy));
    }
    updateEditableState();
    rebuildTable();
}

void RigRulesPage::setRigNodes(const QVariantList &nodes, const QStringList &mappingTargets)
{
    m_nodes = nodes;
    m_mappingTargets = mappingTargets;
    rebuildTable();
}

bool RigRulesPage::isEditingEnabled() const
{
    return !m_inheriting && m_policy == QStringLiteral("custom");
}

int RigRulesPage::ruleIndexForRow(int row) const
{
    if (row < 0) return -1;
    const auto *item = m_ui->rulesTable->item(row, 0);
    return item ? item->data(kRuleIndexRole).toInt() : -1;
}

void RigRulesPage::onPolicyActivated(int index)
{
    const QString next = policyFromIndex(index);
    if (next == m_policy) return;
    const QString previous = m_policy;
    m_policy = next;
    if (next == QStringLiteral("custom") && previous != QStringLiteral("custom")) {
        // Unlock and preserve the built-in rules from the previous policy
        const QVariantList copiedRules = builtInRulesFor(previous);
        m_customRules = copiedRules;
        updateEditableState();
        rebuildTable();
        emit policyChanged(m_policy);
        emit rulesChanged(copiedRules);
        return;
    }
    updateEditableState();
    rebuildTable();
    emit policyChanged(m_policy);
}

void RigRulesPage::addRule(const QVariantMap &rule)
{
    if (!isEditingEnabled()) return;
    m_customRules.push_back(rule);
    rebuildTable();
    emitRules();
}

void RigRulesPage::emitRules()
{
    emit rulesChanged(m_customRules);
}

void RigRulesPage::updateEditableState()
{
    const bool editable = isEditingEnabled();
    m_ui->policyCombo->setEnabled(!m_inheriting);
    m_ui->addRuleButton->setEnabled(editable);
    m_ui->duplicateRuleButton->setEnabled(editable);
    m_ui->removeRuleButton->setEnabled(editable);
    m_ui->presetsButton->setEnabled(editable);
    m_ui->resetRulesButton->setEnabled(!m_inheriting || !m_isDefaults);
}

void RigRulesPage::rebuildTable()
{
    m_rebuilding = true;
    const bool wasSorting = m_ui->rulesTable->isSortingEnabled();
    m_ui->rulesTable->setSortingEnabled(false);

    const bool editable = isEditingEnabled();
    const QVariantList rulesCopy = (m_policy == QStringLiteral("custom"))
        ? m_customRules
        : builtInRulesFor(m_policy);
    m_ui->rulesTable->setRowCount(rulesCopy.size());

    int errorCount = 0;
    const Qt::ItemFlags baseFlags = Qt::ItemIsSelectable | Qt::ItemIsEnabled;

    for (int row = 0; row < rulesCopy.size(); ++row) {
        const QVariantMap r = rulesCopy[row].toMap();
        const bool enabled = r.value(QStringLiteral("enabled"), true).toBool();
        const QString pattern = r.value(QStringLiteral("pattern")).toString();
        const QString action = r.value(QStringLiteral("action"), QStringLiteral("assignGroup")).toString();
        const QString target = r.value(QStringLiteral("target")).toString();
        const int priority = r.value(QStringLiteral("priority"), 0).toInt();

        const MatchResult mr = evaluateRule(r, m_nodes);
        if (!mr.error.isEmpty()) ++errorCount;

        auto *onItem = new QTableWidgetItem();
        onItem->setData(kRuleIndexRole, row);
        onItem->setCheckState(enabled ? Qt::Checked : Qt::Unchecked);
        onItem->setFlags(editable ? (baseFlags | Qt::ItemIsUserCheckable) : Qt::ItemIsSelectable);
        m_ui->rulesTable->setItem(row, 0, onItem);

        auto *patternItem = new QTableWidgetItem(pattern);
        patternItem->setToolTip(pattern);
        patternItem->setFlags(editable ? (baseFlags | Qt::ItemIsEditable) : baseFlags);
        m_ui->rulesTable->setItem(row, 1, patternItem);

        auto *actionItem = new QTableWidgetItem(actionLabel(action));
        actionItem->setFlags(editable ? (baseFlags | Qt::ItemIsEditable) : baseFlags);
        m_ui->rulesTable->setItem(row, 2, actionItem);

        const bool targetDisabled = (action == QStringLiteral("excludeAssignment"));
        auto *targetItem = new QTableWidgetItem(targetDisabled ? QStringLiteral("None") : target);
        targetItem->setToolTip(targetDisabled ? QString() : target);
        if (targetDisabled) {
            targetItem->setTextAlignment(Qt::AlignCenter);
            targetItem->setFlags(baseFlags);
        } else {
            targetItem->setFlags(editable ? (baseFlags | Qt::ItemIsEditable) : baseFlags);
        }
        m_ui->rulesTable->setItem(row, 3, targetItem);

        auto *prioItem = new NumericItem(priority);
        prioItem->setFlags(editable ? (baseFlags | Qt::ItemIsEditable) : baseFlags);
        m_ui->rulesTable->setItem(row, 4, prioItem);

        auto *matchItem = new NumericItem(mr.matchedNodeIds.size());
        matchItem->setFlags(baseFlags);
        if (!mr.error.isEmpty()) {
            matchItem->setToolTip(mr.error);
        } else if (!mr.matchedNames.isEmpty()) {
            matchItem->setToolTip(mr.matchedNames.join(QStringLiteral("\n")));
        }
        m_ui->rulesTable->setItem(row, 5, matchItem);
    }

    m_ui->rulesTable->setSortingEnabled(wasSorting);
    m_rebuilding = false;

    m_ui->summaryLabel->setText(errorCount > 0
        ? QStringLiteral("%1 rules, %2 %3")
              .arg(rulesCopy.size())
              .arg(errorCount)
              .arg(errorCount == 1 ? QStringLiteral("warning") : QStringLiteral("warnings"))
        : QStringLiteral("%1 rules").arg(rulesCopy.size()));
    updateValidation();
}

void RigRulesPage::updateValidation()
{
    const QVariantList rulesCopy = (m_policy == QStringLiteral("custom"))
        ? m_customRules
        : builtInRulesFor(m_policy);
    QStringList warnings;
    for (const QVariant &entry : rulesCopy) {
        const QVariantMap rule = entry.toMap();
        const MatchResult result = evaluateRule(rule, m_nodes);
        if (result.error.isEmpty())
            continue;
        warnings.push_back(QStringLiteral("%1\n  %2")
                               .arg(rule.value(QStringLiteral("pattern")).toString(), result.error));
    }
    const QString warningText = warnings.join(QStringLiteral("\n\n"));
    m_ui->warningDetails->setPlainText(warningText);
    m_ui->warningBox->setVisible(!warnings.isEmpty());
    m_ui->summaryLabel->setToolTip(warnings.join(QLatin1Char('\n')));
}

void RigRulesPage::emitHighlightForSelection()
{
    if (m_isDefaults)
        return;
    const int ruleIndex = ruleIndexForRow(m_ui->rulesTable->currentRow());
    const QVariantList rulesCopy = (m_policy == QStringLiteral("custom"))
        ? m_customRules
        : builtInRulesFor(m_policy);
    if (ruleIndex < 0 || ruleIndex >= rulesCopy.size()) {
        emit matchedNodeIdsSelected({});
        return;
    }
    const MatchResult mr = evaluateRule(rulesCopy[ruleIndex].toMap(), m_nodes);
    emit matchedNodeIdsSelected(mr.matchedNodeIds);
}
