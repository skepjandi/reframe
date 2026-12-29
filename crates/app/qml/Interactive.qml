import QtQuick

// Base of every pointer/touch/keyboard control: hover, pressed and focus state, an accessible name,
// a tooltip and one `activated()` signal fired by click, tap, Space or Enter.
//
// Properties: name (accessible name, required), tip (tooltip + accessible description), selected,
//   dragging, hovered/pressed/focusVisible (read-only). Signal: activated().
// States: hover and pressed are state layers, focus is the accent ring (keyboard focus only),
//   disabled dims to Theme.disabledOpacity and drops all input, selected/dragging are drawn by the
//   subclass from the flags.
FocusScope {
    id: root
    property string name: ""
    property string tip: ""
    property bool selected: false
    property bool dragging: false
    property bool keyActivates: true
    // a click leaves the keyboard with it, for its own keys; other controls give it back
    property bool keepsFocus: false
    property int heldKeys: Qt.NoModifier // Shift, Ctrl or Cmd held at the click, while `activated` is told
    // controls inside this one that handle their own taps (a tap on them is not ours)
    property list<Item> excluded
    readonly property bool hovered: hover.hovered
    readonly property bool pressed: tap.pressed
    readonly property bool focusVisible: activeFocus && _keyboardFocus
    // the state layer a subclass paints under its content
    readonly property color stateLayer: pressed ? Theme.pressedFill : (hovered ? Theme.hover : Theme.transparent)
    property bool _keyboardFocus: false
    property bool _pointerFocus: false
    signal activated

    activeFocusOnTab: enabled
    opacity: enabled ? 1 : Theme.disabledOpacity
    implicitHeight: Theme.controlHeight
    Accessible.role: Accessible.Button
    Accessible.ignored: Covered.hides(root)
    Accessible.name: name
    Accessible.description: tip
    Accessible.focusable: true
    Accessible.onPressAction: root.activate()

    function activate() {
        if (enabled)
            activated()
    }
    // Pointer activation must not leave a button as the keyboard target. The shell ends text
    // editing on an outside press; popup controls remain within their popup focus scope.
    function focusFromPointer() {
        var focused = root.Window.activeFocusItem
        _pointerFocus = true
        if (keepsFocus) {
            forceActiveFocus()
        } else if (focused && focused.cursorPosition !== undefined) {
            forceActiveFocus()
            focus = false // or it gets the keyboard back later, and Space presses it
        }
        _pointerFocus = activeFocus
        _keyboardFocus = false
    }
    onActiveFocusChanged: {
        if (!activeFocus)
            _pointerFocus = false
        else if (!_pointerFocus)
            _keyboardFocus = true
    }

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }
    TapHandler {
        id: tap
        onTapped: eventPoint => {
            root.focusFromPointer()
            for (var i = 0; i < root.excluded.length; i++) {
                var item = root.excluded[i]
                if (item && item.visible && item.contains(item.mapFromItem(root, eventPoint.position.x, eventPoint.position.y)))
                    return
            }
            root.heldKeys = point.modifiers
            root.activate()
            root.heldKeys = Qt.NoModifier
        }
    }
    Keys.onPressed: event => {
        if (!root._keyboardFocus)
            return
        if (root.keyActivates && (event.key === Qt.Key_Space || event.key === Qt.Key_Return
                                  || event.key === Qt.Key_Enter)) {
            root.activate()
            event.accepted = true
        }
    }
    FocusRing { visible: root.focusVisible }
    // made only while pointed at: a popup for every control would be most of the window's objects
    Loader {
        active: root.hovered && root.tip !== "" && !Theme.touch
        sourceComponent: Tip {
            target: root
            text: root.tip
            wanted: true
        }
    }
}
