import QtQuick

// A seek bar in ticks. Click or drag (mouse or touch) to seek; frame-quantized. The keys come
// from `keySequences` (id -> sequences, the session's `shortcuts` snapshot): a frame back and
// forward, ten frames (Shift), Home/End; the defaults are the session's. Properties: value,
// duration (ticks), fpsNum, fpsDen, name. Signal: seekRequested(ticks). The bar is
// Theme.controlHeight tall so it is a full touch target.
FocusScope {
    id: root
    // Time runs from left to right in every language.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property real value: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property string name: qsTr("Seek")
    // the keymap the keys below dispatch against; the defaults are the session's
    property var keySequences: ({ prev_frame: ["Left"], next_frame: ["Right"],
                                 jump_back: ["Shift+Left"], jump_forward: ["Shift+Right"],
                                 start: ["Home"], end: ["End"] })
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
    Accessible.description: qsTr("%1 of %2").arg(Format.timecode(value, fpsNum, fpsDen)).arg(Format.timecode(duration, fpsNum, fpsDen))
    Accessible.focusable: true
    onActiveFocusChanged: if (activeFocus) _keyboardFocus = true
    Keys.onPressed: event => {
        root._keyboardFocus = true
        var id = KeyMatch.action(root.keySequences, event.key, event.modifiers)
        if (id === "prev_frame")
            seekRequested(Math.max(0, value - frameTicks))
        else if (id === "next_frame")
            seekRequested(Math.min(duration, value + frameTicks))
        else if (id === "jump_back")
            seekRequested(Math.max(0, value - 10 * frameTicks))
        else if (id === "jump_forward")
            seekRequested(Math.min(duration, value + 10 * frameTicks))
        else if (id === "start")
            seekRequested(0)
        else if (id === "end")
            seekRequested(duration)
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
