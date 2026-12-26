import QtQuick

// Pixels of a picture, enlarged, with the one in the middle framed. `colors` are "#rrggbbaa" texts row by
// row, null outside of the picture.
Rectangle {
    id: root
    property var colors: []
    readonly property int across: Math.round(Math.sqrt(colors.length))
    readonly property string middle: colors.length > 0 ? colors[(colors.length - 1) / 2] || "" : ""

    width: across * Theme.space3 + 2 * Theme.borderWidth
    height: grid.height + label.height + 2 * Theme.borderWidth
    color: Theme.overlay
    radius: Theme.radiusSmall
    border.width: Theme.borderWidth
    border.color: Theme.border

    Grid {
        id: grid
        x: Theme.borderWidth
        y: Theme.borderWidth
        columns: root.across
        Repeater {
            model: root.colors.length
            delegate: Rectangle {
                required property int index
                width: Theme.space3
                height: width
                color: Format.projectColor(root.colors[index] || "", Theme.stage)
            }
        }
    }
    Rectangle {
        anchors.centerIn: grid
        width: Theme.space3 + 2 * Theme.focusWidth
        height: width
        color: Theme.transparent
        border.width: Theme.focusWidth
        border.color: Theme.accent
    }
    Txt {
        id: label
        anchors.top: grid.bottom
        width: parent.width
        horizontalAlignment: Text.AlignHCenter
        mono: true
        small: true
        text: root.middle.slice(0, 7)
    }
}
