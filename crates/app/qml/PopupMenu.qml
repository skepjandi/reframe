import QtQuick
import QtQuick.Controls

// A popup menu. `model` entries: {label, icon, shortcut, checked, enabled, danger, separator}.
// Open with openAt(item) (below the item) or popupAt(x, y) (in the window). Signal:
// triggered(int index, var entry). Keys: Up/Down move, Enter/Space trigger, Esc/click-away close.
// Home/End jump. The highlighted row follows the pointer.
Popup {
    id: root
    property var model: []
    property int highlighted: -1
    property real minWidth: 200
    property string name: "Menu"
    signal triggered(int index, var entry)

    function _enabled(i) {
        var e = model[i]
        return e && !e.separator && e.enabled !== false
    }
    function _move(dir) {
        var n = model.length
        for (var k = 1; k <= n; k++) {
            var i = ((highlighted < 0 ? (dir > 0 ? -1 : 0) : highlighted) + dir * k + n * 2) % n
            if (_enabled(i)) {
                highlighted = i
                return
            }
        }
    }
    function choose(i) {
        if (!_enabled(i))
            return
        var entry = model[i]
        close()
        triggered(i, entry)
    }
    function openAt(item) {
        parent = item
        x = 0
        y = item.height + Theme.space1
        highlighted = -1
        open()
    }
    function popupAt(x, y) {
        parent = Overlay.overlay
        root.x = x
        root.y = y
        highlighted = -1
        open()
    }

    modal: false
    focus: true
    padding: Theme.space1
    margins: Theme.space1
    width: Math.max(minWidth, col.implicitWidth + 2 * padding)
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationFast } }
    exit: null

    background: Rectangle {
        color: Theme.raised
        radius: Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.outline
    }
    contentItem: FocusScope {
        Accessible.role: Accessible.PopupMenu
        Accessible.name: root.name
        implicitWidth: col.implicitWidth
        implicitHeight: col.implicitHeight
        focus: true
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Down) root._move(1)
            else if (event.key === Qt.Key_Up) root._move(-1)
            else if (event.key === Qt.Key_Home) { root.highlighted = -1; root._move(1) }
            else if (event.key === Qt.Key_End) { root.highlighted = 0; root._move(-1) }
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) root.choose(root.highlighted)
            else return
            event.accepted = true
        }
        Column {
            id: col
            width: parent.width
            Repeater {
                model: root.model
                delegate: Item {
                    id: row
                    required property int index
                    required property var modelData
                    readonly property bool sep: modelData.separator === true
                    readonly property bool live: !sep && modelData.enabled !== false
                    width: col.width
                    height: sep ? Theme.space2 + 1 : Theme.controlHeight
                    implicitWidth: sep ? 0 : lead.width + label.implicitWidth + shortcut.implicitWidth + 4 * Theme.space3
                    Accessible.role: sep ? Accessible.Separator : Accessible.MenuItem
                    Accessible.name: sep ? "" : modelData.label
                    Accessible.checkable: modelData.checked !== undefined
                    Accessible.checked: modelData.checked === true
                    Accessible.onPressAction: root.choose(index)
                    Rectangle {
                        visible: row.sep
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width
                        height: 1
                        color: Theme.border
                    }
                    Rectangle {
                        visible: !row.sep
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: root.highlighted === index && row.live ? Theme.pressedFill : Theme.transparent
                    }
                    Item {
                        id: lead
                        visible: !row.sep
                        width: Theme.iconSize + Theme.space2
                        height: parent.height
                        x: Theme.space2
                        Icon {
                            anchors.centerIn: parent
                            name: row.modelData.checked === true ? "check" : (row.modelData.icon ? row.modelData.icon : "")
                            size: Theme.iconSizeSmall + 2
                            color: row.modelData.danger === true ? Theme.danger : (row.modelData.checked === true ? Theme.accent : Theme.text)
                        }
                    }
                    Txt {
                        id: label
                        visible: !row.sep
                        text: row.sep ? "" : row.modelData.label
                        color: row.modelData.danger === true ? Theme.danger : Theme.text
                        x: lead.x + lead.width + Theme.space1
                        height: parent.height
                    }
                    Txt {
                        id: shortcut
                        visible: !row.sep
                        text: row.modelData.shortcut ? row.modelData.shortcut : ""
                        muted: true
                        small: true
                        mono: true
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.space3
                        height: parent.height
                    }
                    opacity: row.sep || row.live ? 1 : Theme.disabledOpacity
                    HoverHandler {
                        enabled: row.live
                        onHoveredChanged: if (hovered) root.highlighted = row.index
                        cursorShape: Qt.PointingHandCursor
                    }
                    TapHandler {
                        enabled: row.live
                        onTapped: root.choose(row.index)
                    }
                }
            }
        }
    }
}
