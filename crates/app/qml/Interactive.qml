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
    property bool pointerActivates: true
    property list<Item> excluded
    readonly property bool hovered: hover.hovered
    readonly property bool pressed: tap.pressed
    readonly property bool focusVisible: activeFocus && _keyboardFocus
    // the state layer a subclass paints under its content
    readonly property color stateLayer: pressed ? Theme.pressedFill : (hovered ? Theme.hover : Theme.transparent)
    property bool _keyboardFocus: false
    signal activated
    signal activatedWithModifiers(int modifiers)

    activeFocusOnTab: enabled
    opacity: enabled ? 1 : Theme.disabledOpacity
    implicitHeight: Theme.controlHeight
    Accessible.role: Accessible.Button
    Accessible.name: name
    Accessible.description: tip
    Accessible.focusable: true
    Accessible.onPressAction: root.activate()

    function activate() {
        if (enabled)
            activated()
    }
    // Focus from the pointer must not draw the keyboard ring.
    function focusFromPointer() {
        forceActiveFocus()
        _keyboardFocus = false
    }
    onActiveFocusChanged: if (activeFocus) _keyboardFocus = true

    HoverHandler {
        id: hover
        cursorShape: Qt.PointingHandCursor
    }
    TapHandler {
        id: tap
        enabled: root.pointerActivates
        onPressedChanged: if (pressed) root.focusFromPointer()
        onTapped: eventPoint => {
            for (var i = 0; i < root.excluded.length; i++) {
                var item = root.excluded[i]
                if (item && item.visible && item.contains(item.mapFromItem(root, eventPoint.position.x, eventPoint.position.y)))
                    return
            }
            root.activatedWithModifiers(Qt.NoModifier)
            root.activate()
        }
    }
    Keys.onPressed: event => {
        root._keyboardFocus = true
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
