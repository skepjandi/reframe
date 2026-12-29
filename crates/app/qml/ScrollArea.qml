import QtQuick
import QtQuick.Controls

// A scrollable column of content with themed scroll bars (wheel, touch flick, bars and keys:
// Up/Down 40 px, PgUp/PgDn a page, Home/End). Content goes in the default property and sizes the
// scroll range. Properties: name, horizontal (scroll sideways instead of down).
Flickable {
    id: root
    property string name: qsTr("Scrollable area")
    property bool horizontal: false
    default property alias content: inner.data
    // As the root of a panel, its content leaves this much free at the right for the bar (SlotHost).
    readonly property bool ownLane: !Theme.phone

    clip: true
    boundsBehavior: Flickable.StopAtBounds
    contentWidth: horizontal ? Math.max(width, inner.childrenRect.width) : width
    contentHeight: horizontal ? height : Math.max(height, inner.childrenRect.height)
    activeFocusOnTab: true
    Accessible.role: Accessible.Pane
    Accessible.name: name
    Accessible.focusable: true
    Keys.onPressed: event => {
        var step = event.key === Qt.Key_PageDown || event.key === Qt.Key_PageUp ? (horizontal ? width : height) : 40
        var dir = (event.key === Qt.Key_Down || event.key === Qt.Key_PageDown || event.key === Qt.Key_Right) ? 1
                : (event.key === Qt.Key_Up || event.key === Qt.Key_PageUp || event.key === Qt.Key_Left) ? -1 : 0
        if (event.key === Qt.Key_Home) {
            if (horizontal) contentX = 0; else contentY = 0
        } else if (event.key === Qt.Key_End) {
            if (horizontal) contentX = Math.max(0, contentWidth - width); else contentY = Math.max(0, contentHeight - height)
        } else if (dir !== 0) {
            if (horizontal) contentX = Format.clamp(contentX + dir * step, 0, Math.max(0, contentWidth - width))
            else contentY = Format.clamp(contentY + dir * step, 0, Math.max(0, contentHeight - height))
        } else return
        event.accepted = true
    }

    Item {
        id: inner
        width: root.horizontal ? childrenRect.width : root.width
        height: root.horizontal ? root.height : childrenRect.height
    }
    ScrollBar.vertical: ThemedScrollBar { visible: !root.horizontal }
    ScrollBar.horizontal: ThemedScrollBar { visible: root.horizontal }
    FocusRing { visible: root.activeFocus; inset: -1 }
}
