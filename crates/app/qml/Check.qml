import QtQuick

// A checkbox with an optional label. Properties: checked, partial (mixed state), text.
// Signal: toggled(bool) on user input only.
Interactive {
    id: root
    property bool checked: false
    property bool partial: false
    property string text: ""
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

    name: text
    implicitWidth: box.width + (text !== "" ? label.implicitWidth + Theme.gap : 0)
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: checked
    onActivated: {
        partial = false
        checked = !checked
        toggled(checked)
        _follow()
    }

    Rectangle {
        id: box
        width: Theme.touch ? Theme.controlCompact : 18
        height: width
        anchors.verticalCenter: parent.verticalCenter
        radius: Theme.radiusSmall - 1
        color: (root.checked || root.partial) ? Theme.accent : Theme.field
        border.width: Theme.borderWidth
        border.color: (root.checked || root.partial) ? Theme.accent : Theme.outline
        Icon {
            anchors.centerIn: parent
            size: parent.width - 4
            visible: root.checked || root.partial
            name: root.partial && !root.checked ? "minus" : "check"
            color: Theme.textOnAccent
        }
        Rectangle {
            anchors.fill: parent
            radius: parent.radius
            color: root.stateLayer
        }
    }
    Txt {
        id: label
        visible: root.text !== ""
        text: root.text
        anchors.left: box.right
        anchors.leftMargin: Theme.gap
        anchors.verticalCenter: parent.verticalCenter
    }
}
