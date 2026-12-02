import QtQuick

// A single-choice group. `model` is an array of strings or {value, label}; `current` is the chosen
// index (-1 for none). Signal: picked(int index, var value) on user input. Arrow keys move the
// choice, Home/End jump, one tab stop for the whole group.
// `selection`, when set from the host's state (`selection: expr`), is the one source of truth: the
// control follows it and snaps back to it when the host does not accept a pick. Binding `current`
// instead stops following the host after the first pick.
FocusScope {
    id: root
    property var model: []
    property int current: -1
    property var selection: undefined
    property int orientation: Qt.Vertical
    property string name: ""
    signal picked(int index, var value)

    function _label(item) { return typeof item === "string" ? item : item.label }
    function _value(item) { return typeof item === "string" ? item : item.value }
    function choose(i) {
        if (i < 0 || i >= model.length || i === current)
            return
        current = i
        picked(i, _value(model[i]))
        _follow()
    }
    function _follow() {
        if (selection !== undefined)
            current = selection
    }
    onSelectionChanged: _follow()
    Component.onCompleted: _follow()

    activeFocusOnTab: true
    implicitWidth: flow.implicitWidth
    implicitHeight: flow.implicitHeight
    Accessible.role: Accessible.Grouping
    Accessible.name: name
    Keys.onPressed: event => {
        var next = -1
        var fwd = root.orientation === Qt.Vertical ? Qt.Key_Down : Qt.Key_Right
        var back = root.orientation === Qt.Vertical ? Qt.Key_Up : Qt.Key_Left
        if (event.key === fwd) next = Math.min(model.length - 1, Math.max(0, current + 1))
        else if (event.key === back) next = Math.max(0, current - 1)
        else if (event.key === Qt.Key_Home) next = 0
        else if (event.key === Qt.Key_End) next = model.length - 1
        if (next >= 0) {
            root.choose(next)
            event.accepted = true
        }
    }

    Grid {
        id: flow
        columns: root.orientation === Qt.Vertical ? 1 : root.model.length
        spacing: Theme.gap
        Repeater {
            model: root.model
            delegate: Interactive {
                id: option
                required property int index
                required property var modelData
                readonly property bool on: root.current === index
                name: root._label(modelData)
                tip: ""
                selected: on
                activeFocusOnTab: false
                keyActivates: false
                implicitWidth: dot.width + label.implicitWidth + Theme.gap
                Accessible.role: Accessible.RadioButton
                Accessible.checkable: true
                Accessible.checked: on
                onActivated: {
                    root.forceActiveFocus()
                    root.choose(index)
                }

                Rectangle {
                    id: dot
                    width: Theme.touch ? Theme.controlCompact : 18
                    height: width
                    radius: width / 2
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.field
                    border.width: option.on ? 5 : Theme.borderWidth
                    border.color: option.on ? Theme.accent : Theme.outline
                    Rectangle {
                        anchors.fill: parent
                        radius: parent.radius
                        color: option.stateLayer
                    }
                }
                Txt {
                    id: label
                    text: option.name
                    anchors.left: dot.right
                    anchors.leftMargin: Theme.gap
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }
    }
    FocusRing { visible: root.activeFocus && root.model.length > 0; inset: -4 }
}
