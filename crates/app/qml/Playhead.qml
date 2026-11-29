import QtQuick

// The playhead: the only red-orange on screen. A 2 px line with a head that sits on the ruler;
// `x` is the line's center. Decorative: the timecode readout names the position.
Item {
    id: root
    property real headWidth: Theme.touch ? 16 : 12
    property real headHeight: Theme.touch ? 14 : 12
    width: headWidth
    Accessible.ignored: true

    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        width: Theme.playheadWidth
        height: parent.height
        color: Theme.playhead
    }
    Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: parent.top
        width: root.headWidth
        height: root.headHeight
        radius: Math.min(width, height) / 2
        color: Theme.playhead
    }
}
