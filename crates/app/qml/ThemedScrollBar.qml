import QtQuick
import QtQuick.Controls

// The scroll bar used by every scrolling surface: a pill that floats in from the edge while the
// pointer is over the surface or the surface scrolls, by any means, and fades out afterwards. It
// widens under the pointer. A surface whose content reaches the edge keeps `gutter` free for it.
// It appears only when the content overflows by more than a couple of pixels: fractional display
// scaling (125%, 150% on Windows) rounds a panel's content a hair past its viewport, and that must
// not draw a bar on every panel.
ScrollBar {
    id: root
    readonly property real _length: horizontal ? width : height
    readonly property bool overflows: size > 0 && _length / size - _length > 2
    readonly property bool engaged: hovered || pressed
    readonly property bool shown: overflows && (engaged || active || surface.hovered || linger.running)
    // for content whose height does not depend on its width; other content keeps Theme.space3 always
    readonly property real gutter: overflows && !Theme.touch ? Theme.space3 : 0
    // The same for a grid whose cells take the width that is left. Counted from its rows: what the grid
    // reports as its size follows from the width of the cells.
    function gridGutter(count, columns, cellHeight, height) {
        return Math.ceil(count / columns) * cellHeight - height > 2 ? Theme.space3 : 0
    }
    readonly property real _rest: 4
    readonly property real _grown: 6

    policy: ScrollBar.AsNeeded
    // an unseen bar must not take the presses of what is under it
    interactive: overflows && (shown || !Theme.touch)
    minimumSize: Math.min(1, Theme.space6 / Math.max(1, _length))
    padding: 2
    topPadding: horizontal ? padding : Theme.space1
    bottomPadding: topPadding
    leftPadding: horizontal ? Theme.space1 : padding
    rightPadding: leftPadding
    implicitWidth: Theme.space3
    implicitHeight: Theme.space3
    onPositionChanged: linger.restart()

    HoverHandler {
        id: surface
        parent: root.parent
    }
    Timer {
        id: linger
        interval: 800
    }

    contentItem: Item {
        opacity: root.shown ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }

        Rectangle {
            readonly property real thickness: root.engaged ? root._grown : root._rest
            anchors.right: root.horizontal ? undefined : parent.right
            anchors.bottom: root.horizontal ? parent.bottom : undefined
            width: root.horizontal ? parent.width : thickness
            height: root.horizontal ? thickness : parent.height
            radius: Math.min(width, height) / 2
            color: root.pressed ? Theme.text : (root.hovered ? Theme.muted : Theme.outline)
            Behavior on width { enabled: !root.horizontal; NumberAnimation { duration: Theme.durationFast } }
            Behavior on height { enabled: root.horizontal; NumberAnimation { duration: Theme.durationFast } }
        }
    }
    background: Item {}
}
