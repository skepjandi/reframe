import QtQuick

// The animations of the open graphic as bars over the length of its clip. A bar is dragged to move it
// in time, its ends to make it longer or shorter; with the keyboard the arrows move it by 0.05 s, with
// Shift they change its length, and Delete removes it.
// Properties: animations (of the inspector's `graphic`), duration (of the clip, ticks), playhead
//   (after the start of the clip, ticks). Signals: gestureStarted(), gestureEnded(),
//   changed(animation, from, to), picked(node), removed(animation), seekRequested(ticks).
Item {
    id: root
    // Time runs from left to right everywhere.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property var animations: []
    property real duration: 0
    property real playhead: 0
    readonly property real rowHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
    readonly property real labels: Theme.phone ? Theme.space6 * 2 : Theme.space6 * 4
    readonly property real perTick: duration > 0 ? (width - labels - Theme.space2) / duration : 0
    signal gestureStarted
    signal gestureEnded
    signal changed(var animation, real from, real to)
    signal picked(var node)
    signal removed(var animation)
    signal seekRequested(real ticks)

    implicitHeight: animations.length * rowHeight
    Accessible.role: Accessible.List
    Accessible.name: qsTr("Animations of the graphic")

    // The new first and last moment for a pointer that moved by `ticks`; `part` is what is held.
    function moved(from, to, part, ticks) {
        var least = Format.secondsToTicks(0.05)
        if (part === "from")
            return [Math.max(0, Math.min(to - least, from + ticks)), to]
        if (part === "to")
            return [from, Math.min(duration, Math.max(from + least, to + ticks))]
        var by = Math.max(-from, Math.min(duration - to, ticks))
        return [from + by, to + by]
    }

    Repeater {
        model: root.animations.length
        delegate: Item {
            id: row
            required property int index
            readonly property var item: root.animations[index] || ({ id: 0, node: null, name: "", preset: "", from: 0, to: 0, selected: false })
            y: index * root.rowHeight
            width: root.width
            height: root.rowHeight
            Txt {
                width: root.labels - Theme.space2
                x: Theme.space1
                anchors.verticalCenter: parent.verticalCenter
                text: row.item.name
                muted: !row.item.selected
                small: true
                elide: Text.ElideRight
            }
            FocusScope {
                id: bar
                x: root.labels + row.item.from * root.perTick
                width: Math.max(Theme.space3, (row.item.to - row.item.from) * root.perTick)
                height: parent.height - Theme.space1
                y: Theme.space1 / 2
                activeFocusOnTab: true
                Accessible.role: Accessible.Slider
                Accessible.name: qsTr("%1 of %2").arg(Format.label(row.item.preset)).arg(row.item.name)
                Accessible.focusable: true
                Keys.onPressed: event => {
                    var by = Format.secondsToTicks(0.05) * (event.key === Qt.Key_Left ? -1 : event.key === Qt.Key_Right ? 1 : 0)
                    if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace) {
                        root.removed(row.item.id)
                    } else if (by !== 0) {
                        var next = root.moved(row.item.from, row.item.to, (event.modifiers & Qt.ShiftModifier) ? "to" : "all", by)
                        root.changed(row.item.id, next[0], next[1])
                    } else return
                    event.accepted = true
                }
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: row.item.selected ? Theme.selectedFill : Theme.raised
                    border.width: row.item.selected ? Theme.focusWidth : Theme.borderWidth
                    border.color: row.item.selected ? Theme.accent : Theme.outline
                }
                Txt {
                    anchors.fill: parent
                    anchors.leftMargin: Theme.space2
                    verticalAlignment: Text.AlignVCenter
                    text: Format.label(row.item.preset)
                    small: true
                    elide: Text.ElideRight
                }
                FocusRing { visible: bar.activeFocus }
                PointerPad {
                    id: pad
                    property var start: null
                    readonly property real grip: Math.min(width / 3, Theme.touch ? Theme.space5 : Theme.space2)
                    anchors.fill: parent
                    cursor: Qt.SizeHorCursor
                    onPositioned: (x, y) => {
                        var at = mapToItem(root, x, y).x
                        if (start === null) {
                            start = { x: at, from: row.item.from, to: row.item.to, part: x < grip ? "from" : x > width - grip ? "to" : "all" }
                            if (row.item.node !== null)
                                root.picked(row.item.node)
                            root.gestureStarted()
                        } else if (root.perTick > 0) {
                            var next = root.moved(start.from, start.to, start.part, (at - start.x) / root.perTick)
                            root.changed(row.item.id, next[0], next[1])
                        }
                    }
                    onReleased: if (start !== null) { start = null; root.gestureEnded() }
                }
            }
        }
    }
    Rectangle {
        visible: root.playhead >= 0 && root.playhead <= root.duration
        x: root.labels + root.playhead * root.perTick
        width: Theme.borderWidth
        height: parent.height
        color: Theme.playhead
    }
}
