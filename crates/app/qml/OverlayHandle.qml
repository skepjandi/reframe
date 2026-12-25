import QtQuick

// A drag handle for the player overlays. The visible knob is small; the hit area is a full touch
// target in the touch class. It reports pointer positions in the coordinates of `reference` (the
// stage the overlay sits in), so the host item moving under the pointer does not skew the gesture.
// Hit areas overlap on a small box, and every surface under the pointer sees it: `arbiter` (the
// overlay, with claim(item) and letGo(item)) lets the topmost one have the gesture alone.
// Properties: name (required), reference, arbiter, shape ("square" | "circle" | "diamond"), cursor, knob.
// Signals: pressedAt(x, y), movedTo(x, y), released(), nudged(dx, dy, big) from the arrow keys.
FocusScope {
    id: root
    property string name: ""
    property Item reference: parent
    property Item arbiter: null
    property string shape: "square"
    property alias cursor: pad.cursor
    property real knob: Theme.touch ? 16 : 10
    readonly property bool active: pad.active
    readonly property int modifiers: pad.modifiers
    property bool _first: true
    property bool _keyboardFocus: false
    signal pressedAt(real x, real y)
    signal movedTo(real x, real y)
    signal released
    signal nudged(real dx, real dy, bool big)

    width: Theme.touch ? Theme.hitMinTouch : Theme.space5
    height: width
    activeFocusOnTab: true
    Accessible.role: Accessible.Slider
    Accessible.name: name
    Accessible.focusable: true
    onActiveFocusChanged: if (activeFocus) _keyboardFocus = true
    Keys.onPressed: event => {
        root._keyboardFocus = true
        var big = (event.modifiers & Qt.ShiftModifier) !== 0
        if (event.key === Qt.Key_Left) nudged(-1, 0, big)
        else if (event.key === Qt.Key_Right) nudged(1, 0, big)
        else if (event.key === Qt.Key_Up) nudged(0, -1, big)
        else if (event.key === Qt.Key_Down) nudged(0, 1, big)
        else return
        event.accepted = true
    }

    Rectangle {
        anchors.centerIn: parent
        width: root.knob
        height: root.knob
        radius: root.shape === "circle" ? width / 2 : (root.shape === "diamond" ? 2 : 2)
        rotation: root.shape === "diamond" ? 45 : 0
        color: root.active ? Theme.accent : Theme.text
        border.width: Theme.borderWidth
        border.color: Theme.stage
    }
    FocusRing {
        visible: root.activeFocus && root._keyboardFocus
        inset: 0
        radius: width / 2
    }
    PointerPad {
        id: pad
        anchors.fill: parent
        onPositioned: (x, y) => {
            if (root.arbiter && !root.arbiter.claim(root))
                return
            root._keyboardFocus = false
            var p = root.mapToItem(root.reference, x, y)
            if (root._first) {
                root._first = false
                root.pressedAt(p.x, p.y)
            } else {
                root.movedTo(p.x, p.y)
            }
        }
        onReleased: {
            var ours = !root._first
            root._first = true
            if (root.arbiter)
                root.arbiter.letGo(root)
            if (ours)
                root.released()
        }
    }
}
