import QtQuick

// An icon-only button. `name` (accessible name) is required and doubles as the tooltip.
// Properties: icon, checkable, checked, size, iconColor, round, filled. Signals: activated(), toggled(bool).
// Checked/selected is the filled tile: a soft accent fill under an accent icon.
Interactive {
    id: root
    property string icon: ""
    property bool checkable: false
    property bool checked: false
    property real size: Theme.controlHeight
    property color iconColor: Theme.text
    // round: a pill-shaped tile; filled: a raised, outlined tile (the phone's play button)
    property bool round: false
    property bool filled: false
    signal toggled(bool checked)

    // The host's state, when set: the control shows it, and returns to it when an edit is refused.
    // Binding `checked` instead would stop following the host after the first edit.
    property var follows: undefined
    function _follow() {
        if (follows !== undefined)
            checked = follows === true
    }
    onFollowsChanged: _follow()
    Component.onCompleted: _follow()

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
            if (typeof _follow === "function") // the button is gone when its own list was made anew
                _follow()
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: root.round ? height / 2 : Theme.radiusSmall
        color: root.selected ? Theme.selectedFill : (root.filled ? Theme.raised : Theme.transparent)
        border.width: root.filled ? Theme.borderWidth : 0
        border.color: Theme.outline
    }
    Rectangle {
        anchors.fill: parent
        radius: root.round ? height / 2 : Theme.radiusSmall
        color: root.stateLayer
    }
    Icon {
        anchors.centerIn: parent
        name: root.icon
        color: root.selected ? Theme.accent : root.iconColor
    }
}
