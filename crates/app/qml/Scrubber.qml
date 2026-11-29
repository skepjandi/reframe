import QtQuick

// A seek bar in ticks. Click or drag (mouse or touch) to seek; frame-quantized. Keys: Left/Right
// one frame (Shift: ten), Home/End. Properties: value, duration (ticks), fpsNum, fpsDen, name.
// Signal: seekRequested(ticks). The bar is Theme.controlHeight tall so it is a full touch target.
FocusScope {
    id: root
    property real value: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property string name: "Seek"
    readonly property real fraction: duration > 0 ? Format.clamp(value / duration, 0, 1) : 0
    readonly property real frameTicks: TimelineMath.frame(fpsNum, fpsDen)
    property bool _keyboardFocus: false
    signal seekRequested(real ticks)

    function seekToFraction(f) {
        var t = TimelineMath.quantize(Format.clamp(f, 0, 1) * duration, frameTicks)
        seekRequested(Math.min(t, duration))
    }

    implicitHeight: Theme.controlHeight
    implicitWidth: 240
    activeFocusOnTab: true
    opacity: enabled ? 1 : Theme.disabledOpacity
    Accessible.role: Accessible.Slider
    Accessible.name: name
    Accessible.description: Format.timecode(value, fpsNum, fpsDen) + " of " + Format.timecode(duration, fpsNum, fpsDen)
    Accessible.focusable: true
    onActiveFocusChanged: if (activeFocus) _keyboardFocus = true
    Keys.onPressed: event => {
        root._keyboardFocus = true
        var big = (event.modifiers & Qt.ShiftModifier) ? 10 : 1
        if (event.key === Qt.Key_Left) seekRequested(Math.max(0, value - frameTicks * big))
        else if (event.key === Qt.Key_Right) seekRequested(Math.min(duration, value + frameTicks * big))
        else if (event.key === Qt.Key_Home) seekRequested(0)
        else if (event.key === Qt.Key_End) seekRequested(duration)
        else return
        event.accepted = true
    }

    Rectangle {
        id: track
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        height: 4
        radius: Math.min(width, height) / 2
        color: Theme.field
        border.width: Theme.borderWidth
        border.color: Theme.border
        Rectangle {
            width: parent.width * root.fraction
            height: parent.height
            radius: Math.min(width, height) / 2
            color: Theme.accent
        }
    }
    Rectangle {  // thumb
        anchors.verticalCenter: parent.verticalCenter
        x: (root.width - width) * root.fraction
        width: pad.active ? 16 : 12
        height: width
        radius: width / 2
        color: Theme.text
    }
    FocusRing {
        visible: root.activeFocus && root._keyboardFocus
    }
    PointerPad {
        id: pad
        anchors.fill: parent
        onPositioned: x => { root.forceActiveFocus(); root._keyboardFocus = false; root.seekToFraction(x / root.width) }
    }
}
