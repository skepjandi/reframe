import QtQuick
import QtQuick.Layouts

// Under the canvas while a picture is open, where a video has its transport: undo and redo, how large the
// picture is shown, what helps to line things up, and the way back to the timeline.
// Properties: look (a CanvasLook), canUndo, canRedo, rulers, grid (pixels, 0 for none), hasSelection,
//   timeline (it is shown), canHide (there is a choice about that).
// Signals: undoRequested(), redoRequested(), selectionRequested() (show what is selected),
//   rulersToggled(on), gridPicked(size), timelineToggled(on).
RowLayout {
    id: root
    required property CanvasLook look
    property bool canUndo: false
    property bool canRedo: false
    property bool rulers: false
    property real grid: 0
    property bool hasSelection: false
    property bool timeline: false
    property bool canHide: false
    signal undoRequested
    signal redoRequested
    signal selectionRequested
    signal rulersToggled(bool on)
    signal gridPicked(real size)
    signal timelineToggled(bool on)
    spacing: Theme.space1
    Accessible.role: Accessible.ToolBar
    Accessible.name: qsTr("Canvas")

    IconBtn { icon: "undo-2"; name: qsTr("Undo"); enabled: root.canUndo; onActivated: root.undoRequested() }
    IconBtn { icon: "redo-2"; name: qsTr("Redo"); enabled: root.canRedo; onActivated: root.redoRequested() }
    Item { Layout.fillWidth: true }
    IconBtn { icon: "minus"; name: qsTr("Zoom out of the picture"); onActivated: root.look.zoomBy(1 / 1.5) }
    Btn {
        id: level
        text: qsTr("%1%").arg(root.look.shown < 0.1 ? (root.look.shown * 100).toFixed(1) : Math.round(root.look.shown * 100))
        name: qsTr("Size of the view: %1").arg(text)
        variant: "ghost"
        onActivated: menu.openAt(level)
    }
    IconBtn { icon: "plus"; name: qsTr("Zoom into the picture"); onActivated: root.look.zoomBy(1.5) }
    Item { Layout.fillWidth: true }
    Btn {
        visible: root.canHide
        text: Theme.phone ? "" : root.timeline ? qsTr("Hide timeline") : qsTr("Timeline")
        name: root.timeline ? qsTr("Hide the timeline") : qsTr("Show the timeline")
        icon: "clapperboard"
        variant: "ghost"
        onActivated: root.timelineToggled(!root.timeline)
    }
    PopupMenu {
        id: menu
        name: qsTr("View")
        model: [
            { id: "fit", label: qsTr("All of the picture"), icon: "scan-line", shortcut: "Ctrl+0" },
            { id: "selection", label: qsTr("What is selected"), icon: "crosshair", shortcut: "Ctrl+2", enabled: root.hasSelection },
            { id: "level", level: 0.5, label: "50%" }, { id: "level", level: 1, label: "100%", shortcut: "Ctrl+1" },
            { id: "level", level: 2, label: "200%" }, { id: "level", level: 8, label: "800%" },
            { separator: true },
            { id: "rulers", label: qsTr("Rulers and guides"), icon: "ratio", checked: root.rulers },
            { id: "grid", size: 0, label: qsTr("No grid"), checked: root.grid === 0 ? true : undefined }
        ].concat([8, 16, 50, 100].map(function (size) {
            return { id: "grid", size: size, label: qsTr("Grid of %1 pixels").arg(size), checked: root.grid === size ? true : undefined }
        }))
        onTriggered: (index, entry) => {
            if (entry.id === "fit") root.look.fit()
            else if (entry.id === "selection") root.selectionRequested()
            else if (entry.id === "level") root.look.zoomTo(entry.level)
            else if (entry.id === "rulers") root.rulersToggled(!root.rulers)
            else root.gridPicked(entry.size)
        }
    }
}
