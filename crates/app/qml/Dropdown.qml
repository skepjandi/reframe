import QtQuick

// A dropdown picker. `model` is an array of strings or {value, label, icon}; `current` is the chosen
// index. Signal: picked(int index, var value) on user input. Click/Enter/Space/Down open the list.
Interactive {
    id: root
    property var model: []
    property int current: -1
    property string placeholder: qsTr("Select")
    readonly property string currentLabel: current >= 0 && current < model.length ? _label(model[current]) : placeholder
    signal picked(int index, var value)

    // The host's choice, when set, as in Segmented: the control shows it, and returns to it when the
    // host does not accept a pick.
    property var selection: undefined
    function _follow() {
        if (selection !== undefined)
            current = selection
    }
    onSelectionChanged: _follow()
    Component.onCompleted: _follow()

    function _label(item) { return typeof item === "string" ? item : item.label }
    function _value(item) { return typeof item === "string" ? item : item.value }

    implicitWidth: 160
    Accessible.role: Accessible.ComboBox
    Accessible.description: currentLabel
    onActivated: menu.openAt(root)
    Keys.onDownPressed: menu.openAt(root)

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: menu.opened ? Theme.focusWidth : Theme.borderWidth
        border.color: menu.opened ? Theme.accent : Theme.outline
    }
    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root.stateLayer
    }
    Txt {
        text: root.currentLabel
        muted: root.current < 0
        anchors.left: parent.left
        anchors.leftMargin: Theme.space3
        anchors.right: chevron.left
        anchors.rightMargin: Theme.space1
        height: parent.height
    }
    Icon {
        id: chevron
        name: "chevron-down"
        size: Theme.iconSizeSmall + 2
        color: Theme.muted
        anchors.right: parent.right
        anchors.rightMargin: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
    }
    PopupMenu {
        id: menu
        name: root.name
        minWidth: root.width
        model: {
            var out = []
            for (var i = 0; i < root.model.length; i++) {
                var it = root.model[i]
                out.push({ label: root._label(it), icon: typeof it === "string" ? "" : it.icon,
                           checked: i === root.current ? true : undefined })
            }
            return out
        }
        onTriggered: (index, entry) => {
            root.current = index
            root.picked(index, root._value(root.model[index]))
            root._follow()
        }
    }
}
