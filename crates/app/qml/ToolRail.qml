import QtQuick

// The tool rail: a vertical (desktop/tablet) or horizontal (phone bottom toolbar) list of tools.
// `model` is an array of {id, icon, label}; `current` the active tool id ("" for none).
// Properties: collapsed (icons only; the vertical rail only), horizontal.
// Signals: picked(string id), collapseToggled(bool). Up/Down (Left/Right when horizontal) move.
FocusScope {
    id: root
    property var model: []
    property string current: ""
    property bool collapsed: false
    property bool horizontal: false
    property string name: "Tools"
    signal picked(string id)
    signal collapseToggled(bool collapsed)

    readonly property int _cell: Theme.touch ? Theme.hitTouch : 48
    implicitWidth: horizontal ? flow.implicitWidth : (collapsed ? Theme.toolRailCollapsed : Theme.toolRailWidth)
    implicitHeight: horizontal ? Theme.hitTouch + Theme.space4 : flow.implicitHeight + (collapseBtn.visible ? collapseBtn.height : 0)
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
        current = model[i].id
        picked(model[i].id)
    }
    Keys.onPressed: event => {
        var next = horizontal ? Qt.Key_Right : Qt.Key_Down
        var prev = horizontal ? Qt.Key_Left : Qt.Key_Up
        if (event.key === next) choose(Math.min(model.length - 1, _index() + 1))
        else if (event.key === prev) choose(Math.max(0, _index() - 1))
        else return
        event.accepted = true
    }

    // The horizontal strip scrolls: nine 64 px cells are wider than a phone screen, and a Grid
    // larger than its rail simply drew past the window edge.
    Flickable {
        id: strip
        anchors.fill: parent
        clip: root.horizontal
        interactive: root.horizontal
        boundsBehavior: Flickable.StopAtBounds
        contentWidth: root.horizontal ? Math.max(width, flow.implicitWidth) : width
        contentHeight: root.horizontal ? height : Math.max(height, flow.implicitHeight)
        Grid {
            id: flow
            columns: root.horizontal ? root.model.length : 1
            spacing: Theme.space1
            Repeater {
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
                    width: root.horizontal ? Math.max(root._cell + Theme.space2, 64) : root.width
                    height: root.horizontal ? root.height - Theme.space2 : (root.collapsed ? root._cell : root._cell + Theme.space3)
                    Accessible.checkable: true
                    Accessible.checked: on
                    onActivated: {
                        root.forceActiveFocus()
                        root.choose(tool.index)
                    }
                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: 2
                        radius: Theme.radiusSmall
                        color: tool.on ? Theme.accentSoft : tool.stateLayer
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: 2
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
                            width: Math.min(implicitWidth, tool.width - 4)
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
        name: root.collapsed ? "Expand tool rail" : "Collapse tool rail"
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        onActivated: {
            root.collapsed = !root.collapsed
            root.collapseToggled(root.collapsed)
        }
    }
    FocusRing { visible: root.activeFocus; inset: -1 }
}
