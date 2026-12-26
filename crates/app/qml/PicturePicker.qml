import QtQuick

// Takes a colour from the picture that it lies on: a magnifier follows the pointer. The arrow keys move by
// a pixel of the picture (with Shift by ten), Enter takes the colour, and Esc gives it up. On touch the
// colour is taken where the finger is lifted.
// Properties: colorsAt(x, y) (the colours around a place, 0..1 across and down, as `Magnifier` shows them),
//   pixel (how large a pixel of the picture is). Signals: picked(x, y), canceled().
Item {
    id: root
    property var colorsAt: function (x, y) { return [] }
    property real pixel: 1
    property point spot: Qt.point(0, 0)
    property var seen: []
    // Moved by keys, it stays there until the pointer moves; Qt also tells where one is that rests.
    property bool keyed: false
    property var rest: null
    function follow(x, y) {
        if (keyed) {
            if (rest === null)
                rest = Qt.point(x, y)
            if (rest.x === x && rest.y === y)
                return
            keyed = false
        }
        look(x, y)
    }
    signal picked(real x, real y)
    signal canceled
    Accessible.role: Accessible.Button
    Accessible.name: qsTr("Pick a colour from the picture")
    focus: visible
    onVisibleChanged: {
        seen = []
        if (visible) {
            forceActiveFocus()
            look(width / 2, height / 2)
        }
    }
    function look(x, y) {
        spot = Qt.point(Math.max(0, Math.min(width, x)), Math.max(0, Math.min(height, y)))
        seen = root.colorsAt(spot.x / width, spot.y / height)
    }
    function take() { root.picked(spot.x / width, spot.y / height) }
    Keys.onPressed: event => {
        // one pixel of the picture, with Shift ten
        var step = root.pixel * ((event.modifiers & Qt.ShiftModifier) ? 10 : 1)
        if (event.key === Qt.Key_Left) root.look(spot.x - step, spot.y)
        else if (event.key === Qt.Key_Right) root.look(spot.x + step, spot.y)
        else if (event.key === Qt.Key_Up) root.look(spot.x, spot.y - step)
        else if (event.key === Qt.Key_Down) root.look(spot.x, spot.y + step)
        else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space) root.take()
        else if (event.key === Qt.Key_Escape) root.canceled()
        else return
        if (!root.keyed)
            root.rest = null
        root.keyed = true
        event.accepted = true
    }
    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.CrossCursor
        onPositionChanged: mouse => pressed ? root.look(mouse.x, mouse.y) : root.follow(mouse.x, mouse.y)
        onPressed: mouse => root.look(mouse.x, mouse.y)
        // a finger covers what it is on, so it is let go where the magnifier shows the colour
        onReleased: mouse => {
            root.look(mouse.x, mouse.y)
            root.take()
        }
    }
    Magnifier {
        visible: colors.length > 0
        colors: root.seen
        x: root.spot.x + (root.spot.x + width + Theme.space5 > root.width ? -width - Theme.space4 : Theme.space4)
        y: root.spot.y + (root.spot.y - height - Theme.space5 < 0 ? Theme.space4 : -height - Theme.space5)
    }
}
