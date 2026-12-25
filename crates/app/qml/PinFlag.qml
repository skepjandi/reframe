import QtQuick

// A note of the user on the picture: a numbered dot, or a box with the number in its corner. The
// host gives it the picture's rectangle. Properties: pin (from the timeline snapshot), number,
// picture (width and height of the picture). Signal: activated().
Item {
    id: root
    property var pin: ({ text: "", area: null, answer: null })
    property int number: 1
    property size picture: Qt.size(0, 0)
    readonly property var area: pin.area || { x: 0, y: 0, width: 0, height: 0 }
    readonly property bool boxed: area.width > 0 && area.height > 0
    signal activated

    x: area.x * picture.width
    y: area.y * picture.height
    width: area.width * picture.width
    height: area.height * picture.height

    Rectangle {
        visible: root.boxed
        anchors.fill: parent
        color: Theme.transparent
        border.width: Theme.focusWidth
        border.color: Theme.accent
    }
    Interactive {
        // on its point, and never outside of the picture
        x: Math.max(-root.x, Math.min(root.picture.width - root.x - width, root.boxed ? 0 : -width / 2))
        y: Math.max(-root.y, Math.min(root.picture.height - root.y - height, root.boxed ? 0 : -height / 2))
        width: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
        height: width
        name: qsTr("Note %1: %2").arg(root.number).arg(root.pin.text)
        tip: root.pin.text
        Accessible.role: Accessible.Button
        onActivated: root.activated()
        Badge {
            anchors.centerIn: parent
            text: String(root.number)
        }
    }
}
