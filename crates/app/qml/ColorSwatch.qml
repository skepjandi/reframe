import QtQuick

// A color chip, optionally selectable. Properties: value (color), selected. Signal: activated().
// A checkerboard under translucent colors shows alpha.
Interactive {
    id: root
    property color value: Theme.accent

    name: qsTr("Colour %1").arg(Format.hex(value))
    Accessible.role: Accessible.Button
    Accessible.name: name
    implicitWidth: Theme.touch ? Theme.hitMinTouch : Theme.controlCompact
    implicitHeight: implicitWidth

    Rectangle {
        anchors.fill: parent
        anchors.margins: 2
        radius: Theme.radiusSmall
        color: Theme.text
        clip: true
        Rectangle {  // checkerboard: two half tiles in the muted color
            width: parent.width / 2
            height: parent.height / 2
            color: Theme.muted
        }
        Rectangle {
            x: parent.width / 2
            y: parent.height / 2
            width: parent.width / 2
            height: parent.height / 2
            color: Theme.muted
        }
        Rectangle {
            anchors.fill: parent
            color: root.value
        }
    }
    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall + 1
        color: Theme.transparent
        border.width: root.selected ? Theme.focusWidth : Theme.borderWidth
        border.color: root.selected ? Theme.accent : (root.hovered ? Theme.text : Theme.outline)
    }
}
