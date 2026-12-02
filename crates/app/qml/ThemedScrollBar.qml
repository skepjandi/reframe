import QtQuick
import QtQuick.Controls

// The scroll bar used by every scrolling surface: an overlay thumb that rests as a thin line and
// grows to a grabbable bar while the pointer is over it, it is dragged or its surface scrolls;
// accent while dragged. It appears only when the content overflows by more than a couple of pixels:
// fractional display scaling (125%, 150% on Windows) rounds a panel's content a hair past its
// viewport, and that must not draw a bar on every panel.
ScrollBar {
    id: root
    readonly property real _length: horizontal ? width : height
    readonly property bool overflows: size > 0 && _length / size - _length > 2
    readonly property bool engaged: active || hovered || pressed
    readonly property real _rest: Theme.touch ? 4 : 3
    readonly property real _grown: 6

    policy: ScrollBar.AsNeeded
    minimumSize: 0.1
    padding: 2
    implicitWidth: Theme.touch ? 12 : 10
    implicitHeight: Theme.touch ? 12 : 10

    contentItem: Item {
        implicitWidth: root.horizontal ? 24 : root._grown
        implicitHeight: root.horizontal ? root._grown : 24
        opacity: root.policy === ScrollBar.AlwaysOn || root.overflows ? 1 : 0

        Rectangle {
            readonly property real thickness: root.engaged ? root._grown : root._rest
            anchors.right: root.horizontal ? undefined : parent.right
            anchors.bottom: root.horizontal ? parent.bottom : undefined
            width: root.horizontal ? parent.width : thickness
            height: root.horizontal ? thickness : parent.height
            radius: Math.min(width, height) / 2
            color: root.pressed ? Theme.accent : (root.hovered ? Theme.muted : Theme.outline)
            Behavior on width { enabled: !root.horizontal; NumberAnimation { duration: Theme.durationFast } }
            Behavior on height { enabled: root.horizontal; NumberAnimation { duration: Theme.durationFast } }
        }
    }
    background: Item {}
}
