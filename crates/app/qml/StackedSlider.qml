import QtQuick

// A touch slider: the label and the value on one line, a full-width track below it with a 44 px
// hit area, and an optional keyframe diamond. Values snap to `step`; a double tap resets.
// Properties: label, from, to, value, defaultValue, step, decimals, suffix, keyframeable,
// keyframeState ("off" | "on" | "between"). Signals: moved(real), keyframeToggled().
FocusScope {
    id: root
    property string label: ""
    property real from: 0
    property real to: 1
    property real value: 0
    property real defaultValue: 0
    property real step: 0.01
    property int decimals: 2
    property string suffix: ""
    property bool keyframeable: false
    property string keyframeState: "off"
    property bool dragging: false
    readonly property real position: to > from ? Format.clamp((value - from) / (to - from), 0, 1) : 0
    readonly property real zero: (from < 0 && to > 0) ? -from / (to - from) : 0
    signal moved(real value)
    signal keyframeToggled

    // The host's state, when set: the control shows it, and returns to it when an edit is refused.
    // Binding `value` instead would stop following the host after the first edit.
    property var follows: undefined
    function _follow() {
        if (follows !== undefined && !dragging)
            value = Number(follows)
    }
    onFollowsChanged: _follow()
    Component.onCompleted: _follow()
    onDraggingChanged: _follow()

    function setValue(v) {
        var c = Format.clamp(v, from, to)
        var snapped = step > 0 ? from + Math.round((c - from) / step) * step : c
        snapped = Format.clamp(Number(snapped.toFixed(Math.max(decimals, 6))), from, to)
        if (snapped !== value) {
            value = snapped
            moved(snapped)
            _follow()
        }
    }

    implicitHeight: Theme.controlHeight + Theme.rowTall - Theme.space3
    implicitWidth: 320
    opacity: enabled ? 1 : Theme.disabledOpacity
    activeFocusOnTab: true
    Accessible.role: Accessible.Slider
    Accessible.name: label
    Accessible.description: Format.local(value.toFixed(decimals)) + suffix
    Accessible.focusable: true
    Accessible.onIncreaseAction: setValue(value + step)
    Accessible.onDecreaseAction: setValue(value - step)
    Keys.onPressed: event => {
        if (event.key === Qt.Key_Right || event.key === Qt.Key_Up) setValue(value + step)
        else if (event.key === Qt.Key_Left || event.key === Qt.Key_Down) setValue(value - step)
        else return
        event.accepted = true
    }

    Item {
        id: head
        width: parent.width
        height: Theme.controlHeight
        Txt {
            anchors.left: parent.left
            anchors.right: readout.left
            anchors.rightMargin: Theme.space2
            height: parent.height
            text: root.label
            font.weight: Font.Medium
        }
        Txt {
            id: readout
            anchors.right: diamond.visible ? diamond.left : parent.right
            height: parent.height
            text: Format.local(root.value.toFixed(root.decimals)) + root.suffix
            mono: true
            color: root.value !== root.defaultValue ? Theme.accent : Theme.muted
        }
        KeyframeDiamond {
            id: diamond
            visible: root.keyframeable
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            keyframeState: root.keyframeState
            Accessible.name: qsTr("Toggle keyframe for %1").arg(root.label)
            onToggled: root.keyframeToggled()
        }
    }
    Item {
        id: track
        anchors.top: head.bottom
        width: parent.width
        height: Theme.controlHeight
        readonly property real handle: Theme.iconSize + Theme.space1
        readonly property real usable: Math.max(1, width - handle)
        function valueAt(px) {
            return root.from + Format.clamp((px - handle / 2) / usable, 0, 1) * (root.to - root.from)
        }
        Rectangle {
            id: rail
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: Theme.space1 + 2
            radius: height / 2
            color: Theme.field
            border.width: Theme.borderWidth
            border.color: Theme.border
        }
        Rectangle {
            readonly property real a: track.handle / 2 + track.usable * Math.min(root.zero, root.position)
            readonly property real b: track.handle / 2 + track.usable * Math.max(root.zero, root.position)
            x: a
            width: b - a
            height: rail.height
            radius: height / 2
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.accent
        }
        Rectangle {
            id: knob
            x: root.position * track.usable
            width: track.handle
            height: width
            radius: width / 2
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.text
            border.width: root.dragging || root.activeFocus ? Theme.focusWidth : 0
            border.color: Theme.accent
        }
        TapHandler {
            onPressedChanged: if (pressed) {
                root.forceActiveFocus()
                root.setValue(track.valueAt(point.position.x))
            }
            onDoubleTapped: root.setValue(root.defaultValue)
        }
        DragHandler {
            target: null
            yAxis.enabled: false
            onActiveChanged: root.dragging = active
            onCentroidChanged: if (active) root.setValue(track.valueAt(centroid.position.x))
        }
    }
}
