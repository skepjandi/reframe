import QtQuick
import QtQuick.Controls

// The scroll bar used by every scrolling surface: a slim rounded thumb, wider on touch, accent
// while dragged. Visible only when the content overflows.
ScrollBar {
    id: root
    policy: ScrollBar.AsNeeded
    minimumSize: 0.1
    padding: 2
    implicitWidth: Theme.touch ? 10 : 8
    implicitHeight: Theme.touch ? 10 : 8

    contentItem: Rectangle {
        implicitWidth: root.horizontal ? 24 : (Theme.touch ? 6 : 4)
        implicitHeight: root.horizontal ? (Theme.touch ? 6 : 4) : 24
        radius: Math.min(width, height) / 2
        color: root.pressed ? Theme.accent : (root.hovered ? Theme.muted : Theme.outline)
        opacity: root.policy === ScrollBar.AlwaysOn || root.size < 1 ? 1 : 0
    }
    background: Item {}
}
