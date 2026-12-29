import QtQuick

// A labelled parameter slider: label, track, mono numeric field, reset, and a keyframe diamond slot.
// Properties: label, from, to, value, defaultValue, step, decimals, suffix, keyframeable,
// keyframeState ("off" | "on" | "between"). Signals: moved(real) on user input, reset(),
// keyframeToggled(). Keys: Left/Right step (Shift x10), PgUp/PgDn x10, Home/End, Backspace resets.
// Double-click the track to reset. Bipolar ranges (from < 0 < to) fill from zero.
FocusScope {
    id: root
    property string label: ""
    property real from: 0
    property real to: 100
    property real value: 0
    property real defaultValue: 0
    property real step: 1
    property int decimals: 0
    property string suffix: ""
    property bool keyframeable: false
    property string keyframeState: "off"
    property bool dragging: false
    // In a narrow panel the track goes on its own line under the label and the value.
    readonly property bool stacked: width > 0 && width < Theme.space6 * 10
    readonly property real _line: Theme.controlHeight
    readonly property bool hovered: hover.hovered
    readonly property real position: to > from ? Format.clamp((value - from) / (to - from), 0, 1) : 0
    readonly property bool changed: value !== defaultValue
    signal moved(real value)
    signal resetRequested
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
        setExactly(step > 0 ? from + Math.round((c - from) / step) * step : c)
    }
    // A number that was typed, and the default, need not be on a step of the track.
    function setExactly(v) {
        var next = Format.clamp(Number(v.toFixed(Math.max(decimals, 6))), from, to)
        if (next !== value) {
            value = next
            moved(next)
            _follow()
        }
    }
    function reset() {
        setExactly(defaultValue)
        resetRequested()
    }

    activeFocusOnTab: true
    implicitHeight: stacked ? _line + Theme.controlCompact : _line
    implicitWidth: 320
    opacity: enabled ? 1 : Theme.disabledOpacity
    Accessible.role: Accessible.Slider
    Accessible.name: label
    Accessible.description: value + suffix
    Accessible.focusable: true
    Accessible.onIncreaseAction: setValue(value + step)
    Accessible.onDecreaseAction: setValue(value - step)
    Keys.onPressed: event => {
        var m = (event.modifiers & Qt.ShiftModifier) ? 10 : 1
        var handled = true
        if (event.key === Qt.Key_Right || event.key === Qt.Key_Up) setValue(value + step * m)
        else if (event.key === Qt.Key_Left || event.key === Qt.Key_Down) setValue(value - step * m)
        else if (event.key === Qt.Key_PageUp) setValue(value + step * 10)
        else if (event.key === Qt.Key_PageDown) setValue(value - step * 10)
        else if (event.key === Qt.Key_Home) setValue(from)
        else if (event.key === Qt.Key_End) setValue(to)
        else if (event.key === Qt.Key_Backspace || event.key === Qt.Key_Delete) reset()
        else handled = false
        event.accepted = handled
    }

    Txt {
        id: caption
        visible: root.label !== ""
        text: root.label
        muted: true
        width: !visible ? 0 : (root.stacked ? Math.max(0, numeric.x - Theme.gap) : (Theme.phone ? 72 : 96))
        y: (root._line - height) / 2
    }
    Item {
        id: track
        x: root.stacked ? 0 : caption.width + (caption.visible ? Theme.gap : 0)
        y: root.stacked ? root._line : 0
        width: root.stacked ? root.width : numeric.x - Theme.gap - x
        height: root.stacked ? Theme.controlCompact : root._line
        readonly property real handle: Theme.touch ? 24 : 14
        readonly property real usable: Math.max(1, width - handle)

        function valueAt(px) {
            return root.from + Format.clamp((px - handle / 2) / usable, 0, 1) * (root.to - root.from)
        }

        Rectangle {
            id: rail
            height: 4
            radius: Math.min(width, height) / 2
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.field
            border.width: Theme.borderWidth
            border.color: Theme.border
        }
        Rectangle {  // fill, from zero when the range straddles it
            readonly property real zero: (root.from < 0 && root.to > 0) ? -root.from / (root.to - root.from) : 0
            readonly property real a: track.handle / 2 + track.usable * Math.min(zero, root.position)
            readonly property real b: track.handle / 2 + track.usable * Math.max(zero, root.position)
            x: a
            width: b - a
            height: 4
            radius: Math.min(width, height) / 2
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.accent
        }
        Rectangle {
            id: knob
            width: track.handle
            height: width
            radius: width / 2
            x: root.position * track.usable
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.text
            border.width: root.activeFocus ? Theme.focusWidth : 0
            border.color: Theme.accent
            scale: root.dragging ? 1.15 : 1
            Rectangle {
                anchors.fill: parent
                radius: parent.radius
                color: root.hovered ? Theme.hover : Theme.transparent
            }
        }
        HoverHandler {
            id: hover
            cursorShape: Qt.PointingHandCursor
        }
        TapHandler {
            onPressedChanged: if (pressed) {
                if (numeric.editing)
                    numeric.cancel() // what was half typed would overwrite the new value later
                numeric.focus = false
                root.forceActiveFocus()
                root.setValue(track.valueAt(point.position.x))
            }
            onDoubleTapped: root.reset()
        }
        DragHandler {
            target: null
            yAxis.enabled: false
            onActiveChanged: root.dragging = active
            onCentroidChanged: if (active) root.setValue(track.valueAt(centroid.position.x))
        }
    }
    NumberField {
        id: numeric
        name: qsTr("%1 value").arg(root.label)
        follows: root.value
        from: root.from
        to: root.to
        step: root.step
        decimals: root.decimals
        suffix: root.suffix
        width: 72
        anchors.right: resetBtn.left
        anchors.rightMargin: Theme.space1
        y: (root._line - height) / 2
        height: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight - 4
        onEdited: v => root.setExactly(v)
    }
    IconBtn {
        id: resetBtn
        icon: "rotate-ccw"
        name: qsTr("Reset %1").arg(root.label)
        size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight - 4
        opacity: root.changed ? 1 : 0
        enabled: root.changed
        activeFocusOnTab: root.changed
        anchors.right: diamond.left
        y: (root._line - height) / 2
        onActivated: root.reset()
    }
    KeyframeDiamond {
        id: diamond
        visible: root.keyframeable
        width: visible ? implicitWidth : 0
        keyframeState: root.keyframeState
        activeFocusOnTab: root.keyframeable
        anchors.right: parent.right
        y: (root._line - height) / 2
        onToggled: root.keyframeToggled()
    }
    FocusRing { visible: root.activeFocus && !numeric.activeFocus; inset: -1 }
}
