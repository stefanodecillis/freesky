// Runs inside KWin and tells FreeSky where the windows are. SERVICE is filled in.
function box(r) { return [r.x, r.y, r.width, r.height]; }

function shown(w) {
    const here = w.desktops.length === 0 || w.desktops.some(d => d.id === workspace.currentDesktop.id);
    return here && !w.minimized && !w.hidden;
}

function report() {
    const windows = workspace.stackingOrder.filter(w => !w.desktopWindow && !w.dock && !w.deleted).map(w => ({
        id: String(w.internalId), app: String(w.desktopFileName || w.resourceClass || ""), title: String(w.caption),
        pid: w.pid, outer: box(w.frameGeometry), content: box(w.clientGeometry), focused: w.active, visible: shown(w),
        popup: Boolean(w.popupWindow || w.tooltip || w.dropdownMenu || w.popupMenu || w.comboBox),
    }));
    const first = workspace.screenOrder && workspace.screenOrder.length ? workspace.screenOrder[0].name : null;
    callDBus("SERVICE", "/windows", "org.freesky.Windows", "Update", JSON.stringify({ windows: windows, primary: first }));
}

// Some signals come before what they announce, such as the new stacking order.
const again = new QTimer();
again.singleShot = true;
again.interval = 40;
again.timeout.connect(report);
function changed() { report(); again.start(); }

function follow(w) {
    for (const signal of ["frameGeometryChanged", "clientGeometryChanged", "minimizedChanged", "hiddenChanged",
                          "desktopsChanged", "desktopFileNameChanged", "captionChanged"]) {
        if (w[signal]) w[signal].connect(changed);
    }
}

workspace.stackingOrder.forEach(follow);
workspace.windowAdded.connect(w => { follow(w); changed(); });
workspace.windowRemoved.connect(changed);
workspace.windowActivated.connect(changed);
workspace.currentDesktopChanged.connect(changed);
if (workspace.stackingOrderChanged) workspace.stackingOrderChanged.connect(changed);
if (workspace.screenOrderChanged) workspace.screenOrderChanged.connect(changed);
report();
