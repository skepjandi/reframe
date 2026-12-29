import QtQuick
import QtQuick.Controls

// A popup menu. `model` entries: {label, icon, shortcut, checked, enabled, danger, separator}.
// Open with openAt(item) (below the item) or popupAt(x, y) (in the window). Signal:
// triggered(int index, var entry). Keys: Up/Down move, Enter/Space trigger, Esc/click-away close.
// Home/End jump. The highlighted row follows the pointer.
// On a phone the menu is an action sheet instead: it rises from the bottom edge over a scrim, with
// the menu's `name` as its title and 56 px rows, wherever it was asked to open.
Popup {
    id: root
    property var model: []
    property int highlighted: -1
    property real minWidth: 200
    // the widest row; the rows themselves are as wide as the menu, so the column cannot tell
    readonly property real _natural: {
        var widest = 0
        for (var i = 0; i < rows.count; i++)
            widest = Math.max(widest, rows.itemAt(i) ? rows.itemAt(i).implicitWidth : 0)
        return widest
    }
    property string name: qsTr("Menu")
    readonly property bool sheet: Theme.phone
    readonly property real safeBottom: Overlay.overlay ? Overlay.overlay.SafeArea.margins.bottom : 0
    readonly property real rowHeight: sheet ? Theme.rowTall : Theme.controlHeight
    signal triggered(int index, var entry)

    function _dock() {
        parent = Overlay.overlay
        x = 0
        y = Qt.binding(function () { return root.parent ? root.parent.height - root.height : 0 })
        highlighted = -1
        open()
    }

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
        if (sheet)
            return _dock()
        parent = item
        x = 0
        y = item.height + Theme.space1
        highlighted = -1
        open()
    }
    function popupAt(x, y) {
        if (sheet)
            return _dock()
        parent = Overlay.overlay
        root.x = x
        root.y = y
        highlighted = -1
        open()
    }

    onHighlightedChanged: {
        var row = highlighted >= 0 ? rows.itemAt(highlighted) : null
        if (row)
            list.contentY = Format.clamp(list.contentY, row.y + row.height - list.height, row.y)
    }
    onAboutToShow: list.contentY = 0
    onOpenedChanged: Covered.change(root, opened)
    Component.onDestruction: Covered.change(root, false)
    modal: true // a tap beside it closes it and does nothing else
    focus: true
    padding: sheet ? 0 : Theme.space1
    margins: sheet ? 0 : Theme.space1
    width: sheet ? (Overlay.overlay ? Overlay.overlay.width : 0) : Math.max(minWidth, _natural + 2 * padding)
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    readonly property Transition _fade: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationFast } }
    readonly property Transition _rise: Transition {
        NumberAnimation { property: "y"; from: root.parent ? root.parent.height : 0
                          duration: Theme.durationMed; easing.type: Theme.easing }
    }
    enter: sheet ? _rise : _fade
    exit: null
    Overlay.modal: Rectangle { color: root.sheet ? Theme.scrim : Theme.transparent }

    background: Rectangle {
        color: Theme.overlay
        radius: root.sheet ? Theme.radiusSheet : Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.border
        // the controls in front grab passively; without this a tap on them reaches the window behind
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds }
        Rectangle {  // square the bottom corners of the sheet
            visible: root.sheet
            anchors.bottom: parent.bottom
            width: parent.width
            height: parent.radius
            color: parent.color
        }
    }
    contentItem: FocusScope {
        Accessible.role: Accessible.PopupMenu
        Accessible.name: root.name
        implicitWidth: root._natural
        // a list longer than the window scrolls
        implicitHeight: Math.min(sheetHeader.height + col.implicitHeight,
                                 (Overlay.overlay ? Overlay.overlay.height : col.implicitHeight) - 2 * Theme.space5)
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
        Item {  // the sheet's grip and title
            id: sheetHeader
            visible: root.sheet
            width: parent.width
            height: root.sheet ? Theme.sheetHandleHeight + Theme.controlHeight : 0
            Rectangle {
                width: Theme.controlProminent
                height: Theme.space1
                radius: height / 2
                color: Theme.outline
                anchors.horizontalCenter: parent.horizontalCenter
                y: Theme.space2
            }
            Txt {
                x: Theme.space4
                y: Theme.sheetHandleHeight
                width: parent.width - 2 * Theme.space4
                height: Theme.controlHeight
                text: root.name
                muted: true
                font.weight: Font.Medium
                Accessible.ignored: true
            }
        }
        Flickable {
            id: list
            y: sheetHeader.height
            width: parent.width
            height: parent.height - y
            contentHeight: col.implicitHeight
            clip: true
            interactive: contentHeight > height
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThemedScrollBar { visible: list.interactive }
            Column {
                id: col
                width: parent.width
                bottomPadding: root.sheet ? root.safeBottom + Theme.space2 : 0
                Repeater {
                    id: rows
                    model: root.model
                    delegate: Item {
                        id: row
                        required property int index
                        required property var modelData
                        readonly property bool sep: modelData.separator === true
                        readonly property bool live: !sep && modelData.enabled !== false
                        enabled: live
                        width: col.width
                        height: sep ? Theme.space2 + 1 : root.rowHeight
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
                            anchors.leftMargin: root.sheet ? Theme.space2 : 0
                            anchors.rightMargin: root.sheet ? Theme.space2 : 0
                            radius: Theme.radiusSmall
                            color: (root.highlighted === index || tap.pressed) && row.live ? Theme.hover : Theme.transparent
                        }
                        Item {
                            id: lead
                            visible: !row.sep
                            width: Theme.iconSize + Theme.space2
                            height: parent.height
                            x: root.sheet ? Theme.space3 : Theme.space2 // under the title of the sheet
                            Icon {
                                anchors.centerIn: parent
                                name: row.modelData.checked === true ? "check" : (row.modelData.icon ? row.modelData.icon : "")
                                size: root.sheet ? Theme.iconSize : Theme.iconSizeSmall + 2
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
                            id: tap
                            enabled: row.live
                            onTapped: root.choose(row.index)
                        }
                    }
                }
            }
        }
    }
}
