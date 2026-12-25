import QtQuick
import QtQuick.Controls

// A split of resizable panes whose sizes persist in LayoutStore under `storeKey`. Children take
// part as in SplitView; to restore a pane give it `SplitView.preferredWidth: pane.stored(i, 340)`
// (preferredHeight when vertical). Sizes are saved when a drag ends or after a keyboard resize.
// Keyboard: focus the divider group and press the arrow keys along the axis (Shift = 64 px, else
// 16 px); this resizes the first pane. Properties: storeKey, name.
SplitView {
    id: root
    property string storeKey: ""
    property string name: qsTr("Pane divider")

    function stored(index, fallback) {
        var v = LayoutStore.get(storeKey)
        return v[index] !== undefined ? v[index] : fallback
    }
    function save() {
        if (storeKey === "")
            return
        var sizes = []
        for (var i = 0; i < count; i++) {
            var it = itemAt(i)
            sizes.push(Math.round(orientation === Qt.Horizontal ? it.width : it.height))
        }
        LayoutStore.set(storeKey, sizes)
    }

    activeFocusOnTab: true
    Accessible.role: Accessible.Splitter
    Accessible.name: name
    onResizingChanged: if (!resizing) save()
    Keys.onPressed: event => {
        var along = orientation === Qt.Horizontal
        var dec = along ? Qt.Key_Left : Qt.Key_Up
        var inc = along ? Qt.Key_Right : Qt.Key_Down
        if ((event.key !== dec && event.key !== inc) || count < 2)
            return
        var delta = ((event.modifiers & Qt.ShiftModifier) ? 64 : 16) * (event.key === inc ? 1 : -1)
        var first = itemAt(0)
        var size = Math.max(0, (along ? first.width : first.height) + delta)
        if (along) first.SplitView.preferredWidth = size
        else first.SplitView.preferredHeight = size
        Qt.callLater(save)
        event.accepted = true
    }

    handle: Item {
        implicitWidth: Theme.touch ? 16 : 8
        implicitHeight: Theme.touch ? 16 : 8
        Rectangle {
            anchors.centerIn: parent
            width: root.orientation === Qt.Horizontal ? 2 : parent.width - 2 * Theme.space2
            height: root.orientation === Qt.Horizontal ? parent.height - 2 * Theme.space2 : 2
            radius: Math.min(width, height) / 2
            color: SplitHandle.pressed ? Theme.accent : (SplitHandle.hovered ? Theme.muted : Theme.transparent)
        }
    }
}
