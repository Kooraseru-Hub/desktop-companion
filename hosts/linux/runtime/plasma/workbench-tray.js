// Called through Plasma's desktop scripting interface.
const widgetId = "org.kooraseru.desktopcompanion";
const trays = [];

for (const panel of panels()) {
    for (const widget of panel.widgets("org.kde.plasma.systemtray")) {
        const id = Number(widget.readConfig("SystrayContainmentId", 0));
        const tray = id ? desktopById(id) : widget;
        if (tray && !trays.some(entry => entry.tray.id === tray.id)) {
            tray.currentConfigGroup = ["General"];
            trays.push({ tray, screen: panel.screen });
        }
    }
}

function itemsIn(tray, key) {
    const items = tray.readConfig(key, "");
    return (Array.isArray(items) ? items : String(items).split(",")).filter(Boolean);
}

const visibilityKeys = ["extraItems", "shownItems", "hiddenItems"];

function setMembership(tray, key, member) {
    const items = itemsIn(tray, key);
    if (items.includes(widgetId) === member) return;
    tray.writeConfig(key, member ? [...items, widgetId] : items.filter(item => item !== widgetId));
}

function setEnabled(tray, enabled) {
    setMembership(tray, "extraItems", enabled);
    tray.reloadConfig();
}

function readCompanionTrays() {
    for (const { tray } of trays) {
        const membership = visibilityKeys.map(key => Number(itemsIn(tray, key).includes(widgetId)));
        print("companion-tray-" + tray.id + "-" + membership.join(""));
    }
}

function restoreCompanionTray(id, membership) {
    const tray = trays.find(entry => entry.tray.id === id)?.tray;
    if (!tray) return;
    visibilityKeys.forEach((key, index) => setMembership(tray, key, membership[index] === "1"));
    tray.reloadConfig();
}

function enableCompanionTray() {
    if (trays.some(entry => itemsIn(entry.tray, "extraItems").includes(widgetId))) {
        print("companion-enabled");
        return;
    }
    const target = trays.find(entry => entry.screen === 0) ?? trays[0];
    if (!target) {
        print("companion-no-tray");
        return;
    }
    setEnabled(target.tray, true);
    print("companion-enabled");
}
