import QtQuick

// A numeric field in the mono face. Drag horizontally on it to scrub (4 px per step), click or
// press Enter to type, Up/Down step (Shift x10), Enter commits, Esc reverts. Typed text that is not
// a finite number is rejected (the field keeps its value and shows `invalid`); valid numbers clamp
// to [from, to]. Properties: value, from, to, step, decimals, suffix, name.
// Signal: edited(real value) on user input only.
Interactive {
    id: root
    property real value: 0
    property real from: -1e9
    property real to: 1e9
    property real step: 1
    property int decimals: 0
    property string suffix: ""
    property bool invalid: false
    readonly property bool editing: input.activeFocus && !input.readOnly
    property real _scrubStart: 0
    signal edited(real value)

    // The host's state, when set: the control shows it, and returns to it when an edit is refused.
    // Binding `value` instead would stop following the host after the first edit.
    property var follows: undefined
    function _follow() {
        if (follows !== undefined)
            value = Number(follows)
    }
    onFollowsChanged: _follow()
    Component.onCompleted: _follow()

    implicitWidth: Theme.touch ? 88 : 72
    keyActivates: false
    Accessible.role: Accessible.EditableText
    Accessible.focusable: true

    function format(v) {
        return v.toFixed(decimals) + suffix
    }
    // Parses typed text; returns NaN when it is not a finite number.
    function parse(text) {
        var t = String(text).trim()
        if (suffix !== "" && t.endsWith(suffix))
            t = t.slice(0, t.length - suffix.length).trim()
        t = t.replace(",", ".")
        if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(t))
            return NaN
        return Number(t)
    }
    function setValue(v) {
        var c = Format.clamp(v, from, to)
        var s = decimals >= 0 ? Number(c.toFixed(decimals)) : c
        if (s !== value) {
            value = s
            edited(s)
            _follow()
        }
    }
    function beginEdit() {
        invalid = false
        input.readOnly = false
        input.text = format(value)
        input.forceActiveFocus()
        input.selectAll()
    }
    function commit() {
        var v = parse(input.text)
        if (isNaN(v)) {
            invalid = true
        } else {
            invalid = false
            setValue(v)
        }
        input.readOnly = true
        input.text = Qt.binding(function() { return root.format(root.value) })
        root.forceActiveFocus()
    }
    function cancel() {
        invalid = false
        input.readOnly = true
        input.text = Qt.binding(function() { return root.format(root.value) })
        root.forceActiveFocus()
    }

    onActivated: beginEdit()
    Keys.onPressed: event => {
        root._keyboardFocus = true
        var m = (event.modifiers & Qt.ShiftModifier) ? 10 : 1
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_F2) {
            beginEdit()
            event.accepted = true
        } else if (event.key === Qt.Key_Up || event.key === Qt.Key_Right) {
            setValue(value + step * m)
            event.accepted = true
        } else if (event.key === Qt.Key_Down || event.key === Qt.Key_Left) {
            setValue(value - step * m)
            event.accepted = true
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: root.editing || root.invalid ? Theme.focusWidth : Theme.borderWidth
        border.color: root.invalid ? Theme.danger : (root.editing ? Theme.accent : Theme.outline)
    }
    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root.editing ? Theme.transparent : root.stateLayer
    }
    TextInput {
        id: input
        anchors.fill: parent
        anchors.leftMargin: Theme.space2
        anchors.rightMargin: Theme.space2
        horizontalAlignment: TextInput.AlignRight
        verticalAlignment: TextInput.AlignVCenter
        color: Theme.text
        selectionColor: Theme.accent
        selectedTextColor: Theme.textOnAccent
        font.family: Theme.monoFamily
        font.pixelSize: Theme.fontSizeMono
        readOnly: true
        selectByMouse: true
        activeFocusOnTab: false
        text: root.format(root.value)
        Accessible.name: root.name
        Accessible.role: Accessible.EditableText
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                if (input.readOnly) root.beginEdit(); else root.commit()
                event.accepted = true
            } else if (event.key === Qt.Key_Escape && !input.readOnly) {
                root.cancel()
                event.accepted = true
            } else if (input.readOnly && (event.key === Qt.Key_Up || event.key === Qt.Key_Down)) {
                root.setValue(root.value + (event.key === Qt.Key_Up ? 1 : -1) * root.step)
                event.accepted = true
            }
        }
        onActiveFocusChanged: if (!activeFocus && !readOnly) root.commit()
    }
    DragHandler {
        id: scrub
        enabled: !root.editing
        target: null
        xAxis.enabled: true
        yAxis.enabled: false
        cursorShape: Qt.SizeHorCursor
        onActiveChanged: {
            root.dragging = active
            if (active) root._scrubStart = root.value
        }
        onActiveTranslationChanged: {
            if (active)
                root.setValue(root._scrubStart + Math.round(activeTranslation.x / 4) * root.step)
        }
    }
}
