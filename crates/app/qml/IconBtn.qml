import QtQuick

// An icon-only button. `name` (accessible name) is required and doubles as the tooltip.
// Properties: icon, checkable, checked, size, iconColor. Signals: activated(), toggled(bool).
// Checked/selected is the filled tile: a soft accent fill under an accent icon.
Interactive {
    id: root
    property string icon: ""
    property bool checkable: false
    property bool checked: false
    property real size: Theme.controlHeight
    property color iconColor: Theme.text
    signal toggled(bool checked)

    tip: name
    selected: checked
    implicitWidth: size
    implicitHeight: size
    Accessible.checkable: checkable
    Accessible.checked: checked
    onActivated: {
        if (checkable) {
            checked = !checked
            toggled(checked)
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root.selected ? Theme.selectedFill : root.stateLayer
    }
    Icon {
        anchors.centerIn: parent
        name: root.icon
        color: root.selected ? Theme.accent : root.iconColor
    }
}
