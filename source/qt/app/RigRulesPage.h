#pragma once

#include <QStringList>
#include <QVariantList>
#include <QWidget>

namespace Ui {
class RigRulesPage;
}

/// Qt Designer-backed Rig Rules page (`ui/RigRulesPage.ui`, compiled with AUTOUIC).
class RigRulesPage : public QWidget {
    Q_OBJECT

public:
    explicit RigRulesPage(QWidget *parent = nullptr);
    ~RigRulesPage() override;

    void setContext(bool isDefaults, bool inheritingFromDefaults);
    void setState(const QString &policy, const QVariantList &rules);
    void setRigNodes(const QVariantList &nodes, const QStringList &mappingTargets);

signals:
    void policyChanged(const QString &policy);
    void rulesChanged(const QVariantList &rules);
    void inheritDefaultToggled(bool useDefault);
    void resetRulesRequested();
    void matchedNodeIdsSelected(const QStringList &nodeIds);

private:
    bool isEditingEnabled() const;
    int ruleIndexForRow(int row) const;
    void onPolicyActivated(int index);
    void addRule(const QVariantMap &rule);
    void emitRules();
    void updateEditableState();
    void rebuildTable();
    void updateValidation();
    void emitHighlightForSelection();

    Ui::RigRulesPage *m_ui = nullptr;
    bool m_isDefaults = true;
    bool m_inheriting = false;
    bool m_rebuilding = false;
    QString m_policy = QStringLiteral("auto");
    QVariantList m_customRules;
    QVariantList m_nodes;
    QStringList m_mappingTargets;
};
