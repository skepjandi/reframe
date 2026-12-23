import QtQuick

// A two-state switch. Properties: checked, text (optional label). Signal: toggled(bool) on user
// input only. Space/Enter/click/tap toggle; Accessible role CheckBox with checked state.
Interactive {
    id: root
    property bool checked: false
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
    implicitWidth: track.width + (text !== "" ? label.implicitWidth + Theme.gap : 0)
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: checked
    onActivated: {
        checked = !checked
        toggled(checked)
        _follow()
    }

    Rectangle {
        id: track
        width: Theme.touch ? 52 : 36
        height: Theme.touch ? 30 : 20
        anchors.verticalCenter: parent.verticalCenter
        radius: height / 2
        color: root.checked ? Theme.accent : Theme.field
        border.width: Theme.borderWidth
        border.color: root.checked ? Theme.accent : Theme.outline
        Behavior on color { ColorAnimation { duration: Theme.durationFast } }
        Rectangle {
            width: parent.height - 8
            height: width
            radius: width / 2
            y: 4
            x: root.checked ? parent.width - width - 4 : 4
            color: root.checked ? Theme.textOnAccent : Theme.muted
            Behavior on x { NumberAnimation { duration: Theme.durationFast; easing.type: Theme.easing } }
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
        anchors.left: track.right
        anchors.leftMargin: Theme.gap
        anchors.verticalCenter: parent.verticalCenter
    }
}
