import QtQuick

// The Reframe mark drawn from theme tokens: clips on a timeline cut by the accent playhead
// (DESIGN.md#brand). The geometry is the 256-unit master in assets/brand; at 32 px and below it
// switches to the small-size cut, whose clips and playhead are heavier. Decorative: the app name
// beside it names it. Properties: size (the side of the square it is drawn in).
Item {
    id: root
    property real size: 32

    readonly property real unit: size / 256
    readonly property bool compact: size <= 32
    readonly property var clips: compact
        ? [[16, 40, 136, 48], [80, 104, 160, 48], [16, 168, 104, 48], [144, 168, 96, 48]]
        : [[24, 48, 136, 40], [88, 108, 144, 40], [24, 168, 104, 40], [152, 168, 80, 40]]
    readonly property var playhead: compact ? [168, 16, 32, 224] : [176, 24, 24, 208]

    implicitWidth: size
    implicitHeight: size
    Accessible.ignored: true

    Repeater {
        model: root.clips
        delegate: Rectangle {
            required property var modelData
            x: modelData[0] * root.unit
            y: modelData[1] * root.unit
            width: modelData[2] * root.unit
            height: modelData[3] * root.unit
            radius: 8 * root.unit
            color: Theme.text
        }
    }
    Rectangle {
        x: root.playhead[0] * root.unit
        y: root.playhead[1] * root.unit
        width: root.playhead[2] * root.unit
        height: root.playhead[3] * root.unit
        radius: width / 2
        color: Theme.accent
    }
}
