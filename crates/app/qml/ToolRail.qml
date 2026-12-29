import QtQuick
import QtQuick.Controls

// The tool rail: a vertical (desktop/tablet) or horizontal (phone bottom toolbar) list of tools.
// `model` is an array of {id, icon, label}; `current` the active tool id ("" for none).
// The horizontal rail scrolls: a phone carries more tools than its width. The selected tool is
// the filled tile (soft accent fill, accent icon and label), the one selection indicator used by
// every tab and rail.
// `selection`, when set from the host's state (`selection: expr`), is the one source of truth: the
// control follows it and snaps back to it when the host does not accept a pick. Binding `current`
// instead stops following the host after the first pick.
// Properties: collapsed (icons only; the vertical rail only), horizontal, sticky (false: a pick
// emits `picked` but leaves `current` to the host, for rails that mix actions with panels).
// Signals: picked(string id), collapseToggled(bool). Up/Down (Left/Right when horizontal) move.
FocusScope {
    id: root
    property var model: []
    property string current: ""
    property var selection: undefined
    property bool collapsed: false
    property bool horizontal: false
    property bool sticky: true
    property string name: qsTr("Tools")
    signal picked(string id)
    signal collapseToggled(bool collapsed)

    // one cell's height: the touch floor on phone, the desktop control plus its label elsewhere
    // (the horizontal phone toolbar uses a taller cell: icon over label, easy to hit with a thumb)
    readonly property real _cell: horizontal && Theme.phone ? Theme.rowTall
            : (Theme.touch ? Theme.hitMinTouch : Theme.controlProminent)
    readonly property real _nominalCellWidth: Math.max(_cell + Theme.space4, Theme.toolRailWidth)
    readonly property real _cellWidth: {
        var gap = Theme.space1
        var overflow = model.length * _nominalCellWidth + Math.max(0, model.length - 1) * gap > width
        if (!horizontal || !overflow)
            return _nominalCellWidth
        var fullCells = Math.floor((width + gap) / (_nominalCellWidth + gap))
        return Math.max(Theme.hitMinTouch, (width - fullCells * gap) / (fullCells + 0.5))
    }
    // the space of the scroll bar, only while there is something to scroll
    readonly property real _lane: !horizontal && !Theme.touch && strip.contentHeight - strip.height > 2 ? Theme.space3 : 0
    implicitWidth: horizontal ? Math.min(flow.width, flow.implicitWidth) : (collapsed ? Theme.toolRailCollapsed : Theme.toolRailWidth)
    implicitHeight: horizontal ? _cell + Theme.space2 : flow.implicitHeight + (collapseBtn.visible ? collapseBtn.height : 0)
    activeFocusOnTab: true
    Accessible.role: Accessible.ToolBar
    Accessible.name: name

    function _index() {
        for (var i = 0; i < model.length; i++)
            if (model[i].id === current)
                return i
        return -1
    }
    function choose(i) {
        if (i < 0 || i >= model.length)
            return
        if (sticky)
            current = model[i].id
        picked(model[i].id)
        _follow()
    }
    function _follow() {
        if (selection !== undefined)
            current = selection
        Qt.callLater(_reveal)
    }
    function _reveal() {
        var i = _index()
        if (i < 0)
            return
        var item = tools.itemAt(i)
        if (!item || !(strip.width > 0) || !(strip.height > 0)) // not laid out yet
            return
        if (horizontal) {
            if (item.x < strip.contentX)
                strip.contentX = item.x
            else if (item.x + item.width > strip.contentX + strip.width)
                strip.contentX = item.x + item.width - strip.width
        } else {
            if (item.y + flow.y < strip.contentY)
                strip.contentY = item.y + flow.y
            else if (item.y + flow.y + item.height > strip.contentY + strip.height)
                strip.contentY = item.y + flow.y + item.height - strip.height
        }
    }
    onSelectionChanged: _follow()
    onCurrentChanged: Qt.callLater(_reveal)
    Component.onCompleted: _follow()
    Keys.onPressed: event => {
        var next = horizontal ? Qt.Key_Right : Qt.Key_Down
        var prev = horizontal ? Qt.Key_Left : Qt.Key_Up
        if (event.key === next) choose(Math.min(model.length - 1, _index() + 1))
        else if (event.key === prev) choose(Math.max(0, _index() - 1))
        else return
        event.accepted = true
    }

    // Horizontal overflow keeps a half-visible trailing cell to show the strip continues.
    Flickable {
        id: strip
        onWidthChanged: Qt.callLater(root._reveal)
        onHeightChanged: Qt.callLater(root._reveal)
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: collapseBtn.visible ? collapseBtn.top : parent.bottom
        clip: true
        interactive: root.horizontal || contentHeight > height
        boundsBehavior: Flickable.StopAtBounds
        contentWidth: root.horizontal ? Math.max(width, flow.implicitWidth) : width
        contentHeight: root.horizontal ? height : Math.max(height, flow.implicitHeight)
        ScrollBar.vertical: ThemedScrollBar {
            visible: !root.horizontal && strip.contentHeight > strip.height
        }
        Grid {
            id: flow
            y: root.horizontal ? Theme.space1 : 0
            columns: root.horizontal ? root.model.length : 1
            spacing: Theme.space1
            Repeater {
                id: tools
                model: root.model
                delegate: Interactive {
                    id: tool
                    required property int index
                    required property var modelData
                    readonly property bool on: root.current === modelData.id
                    name: modelData.label
                    tip: root.collapsed ? modelData.label : ""
                    selected: on
                    activeFocusOnTab: false
                    keyActivates: false
                    width: root.horizontal ? root._cellWidth : Math.max(0, root.width - root._lane)
                    height: root.horizontal ? root._cell : (root.collapsed ? root._cell : root._cell + Theme.fontSizeSmall + Theme.space1)
                    Accessible.checkable: true
                    Accessible.checked: on
                    onActivated: {
                        root.forceActiveFocus()
                        root.choose(tool.index)
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: tool.on ? Theme.selectedFill : tool.stateLayer
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: Theme.borderWidth * 2
                        Icon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            name: tool.modelData.icon
                            color: tool.on ? Theme.accent : Theme.text
                        }
                        Txt {
                            visible: !root.collapsed
                            anchors.horizontalCenter: parent.horizontalCenter
                            text: tool.modelData.label
                            small: true
                            color: tool.on ? Theme.accent : Theme.muted
                            width: Math.min(implicitWidth, tool.width - Theme.borderWidth * 2)
                            horizontalAlignment: Text.AlignHCenter
                        }
                    }
                }
            }
        }
    }
    IconBtn {
        id: collapseBtn
        visible: !root.horizontal
        icon: root.collapsed ? "chevrons-right" : "chevrons-left"
        name: root.collapsed ? qsTr("Expand tool rail") : qsTr("Collapse tool rail")
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        onActivated: {
            root.collapsed = !root.collapsed
            root.collapseToggled(root.collapsed)
        }
    }
    FocusRing { visible: root.activeFocus; inset: -1 }
}
