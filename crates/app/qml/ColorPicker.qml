import QtQuick

// An HSV color picker: saturation/value square, hue bar, optional alpha bar, hex field,
// eyedropper hook and a swatch swatches. Properties: value (color), alphaEnabled, swatches (array of
// colors). Signals: picked(color) on user input, eyedropperRequested() (the host samples the screen
// or player and sets `value`). Keys on the square/hue: arrows adjust by 1% (Shift 10%).
Item {
    id: root
    // A colour field is not mirrored.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property color value: Theme.accent
    property bool alphaEnabled: false
    // Whether the host can sample a colour from the picture.
    property bool eyedropper: false
    property var swatches: []
    property real hue: 0
    property real sat: 0
    property real val: 1
    property real alpha: 1
    property bool _internal: false
    signal picked(color color)
    signal eyedropperRequested

    // The host's state, when set: the control shows it, and returns to it when an edit is refused.
    // Binding `value` instead would stop following the host after the first edit.
    property var follows: undefined
    function _follow() {
        if (follows !== undefined)
            value = follows
    }
    onFollowsChanged: _follow()
    Component.onCompleted: {
        _follow()
        _syncFromValue()
    }

    implicitWidth: 240
    implicitHeight: col.implicitHeight
    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Colour picker")

    function _emit() {
        _internal = true
        value = Qt.hsva(hue, sat, val, alpha)
        _internal = false
        picked(value)
    }
    function _syncFromValue() {
        if (_internal)
            return
        // keep the hue when the color is grey or black so the bar does not jump
        if (value.hsvSaturation > 0 && value.hsvValue > 0)
            hue = value.hsvHue
        sat = value.hsvSaturation
        val = value.hsvValue
        alpha = value.a
    }
    onValueChanged: _syncFromValue()

    Column {
        id: col
        width: parent.width
        spacing: Theme.gap

        Item {  // saturation / value square
            id: square
            width: parent.width
            height: Math.max(120, width * 0.6)
            activeFocusOnTab: true
            property string name: qsTr("Saturation and brightness")
            Accessible.role: Accessible.Slider
            Accessible.name: name
            Accessible.focusable: true
            Keys.onPressed: event => {
                var d = (event.modifiers & Qt.ShiftModifier) ? 0.1 : 0.01
                var h = true
                if (event.key === Qt.Key_Left) root.sat = Format.clamp(root.sat - d, 0, 1)
                else if (event.key === Qt.Key_Right) root.sat = Format.clamp(root.sat + d, 0, 1)
                else if (event.key === Qt.Key_Up) root.val = Format.clamp(root.val + d, 0, 1)
                else if (event.key === Qt.Key_Down) root.val = Format.clamp(root.val - d, 0, 1)
                else h = false
                if (h) { root._emit(); event.accepted = true }
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0; color: Qt.hsva(root.hue, 0, 1, 1) }
                    GradientStop { position: 1; color: Qt.hsva(root.hue, 1, 1, 1) }
                }
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                gradient: Gradient {
                    GradientStop { position: 0; color: Qt.hsva(0, 0, 0, 0) }
                    GradientStop { position: 1; color: Qt.hsva(0, 0, 0, 1) }
                }
            }
            PointerPad {
                anchors.fill: parent
                onPositioned: (x, y) => {
                    square.forceActiveFocus()
                    root.sat = Format.clamp(x / width, 0, 1)
                    root.val = 1 - Format.clamp(y / height, 0, 1)
                    root._emit()
                }
            }
            Rectangle {
                x: root.sat * square.width - width / 2
                y: (1 - root.val) * square.height - height / 2
                width: Theme.iconSizeLarge
                height: Theme.iconSizeLarge
                radius: width / 2
                color: Theme.transparent
                border.width: Theme.focusWidth
                border.color: root.val > 0.5 ? Theme.ground : Theme.text
            }
            FocusRing { visible: square.activeFocus; inset: -1 }
        }
        Item {  // hue bar
            id: hueBar
            width: parent.width
            height: Theme.touch ? Theme.hitMinTouch : 16
            activeFocusOnTab: true
            property string name: qsTr("Hue")
            Accessible.role: Accessible.Slider
            Accessible.name: name
            Accessible.focusable: true
            Keys.onPressed: event => {
                var d = (event.modifiers & Qt.ShiftModifier) ? 0.1 : 0.01
                if (event.key === Qt.Key_Left) root.hue = Format.clamp(root.hue - d, 0, 1)
                else if (event.key === Qt.Key_Right) root.hue = Format.clamp(root.hue + d, 0, 1)
                else return
                root._emit()
                event.accepted = true
            }
            Rectangle {
                width: parent.width
                height: 16
                anchors.verticalCenter: parent.verticalCenter
                radius: height / 2
                gradient: Gradient {
                    orientation: Gradient.Horizontal
                    GradientStop { position: 0.0; color: Qt.hsva(0 / 6, 1, 1, 1) }
                    GradientStop { position: 1 / 6; color: Qt.hsva(1 / 6, 1, 1, 1) }
                    GradientStop { position: 2 / 6; color: Qt.hsva(2 / 6, 1, 1, 1) }
                    GradientStop { position: 3 / 6; color: Qt.hsva(3 / 6, 1, 1, 1) }
                    GradientStop { position: 4 / 6; color: Qt.hsva(4 / 6, 1, 1, 1) }
                    GradientStop { position: 5 / 6; color: Qt.hsva(5 / 6, 1, 1, 1) }
                    GradientStop { position: 1.0; color: Qt.hsva(0.999, 1, 1, 1) }
                }
            }
            PointerPad {
                anchors.fill: parent
                onPositioned: (x, y) => {
                    hueBar.forceActiveFocus()
                    root.hue = Format.clamp(x / width, 0, 0.999)
                    root._emit()
                }
            }
            Rectangle {
                x: root.hue * (hueBar.width - width)
                width: 20
                height: width
                y: (hueBar.height - height) / 2
                radius: width / 2
                color: Qt.hsva(root.hue, 1, 1, 1)
                border.width: Theme.focusWidth
                border.color: Theme.text
            }
            FocusRing { visible: hueBar.activeFocus; inset: -1 }
        }
        ParamSlider {
            visible: root.alphaEnabled
            width: parent.width
            label: qsTr("Alpha")
            from: 0
            to: 100
            step: 1
            suffix: "%"
            defaultValue: 100
            follows: root.alpha * 100
            onMoved: v => { root.alpha = v / 100; root._emit() }
        }
        Row {
            spacing: Theme.gap
            width: parent.width
            ColorSwatch {
                value: root.value
                name: qsTr("Current colour")
                activeFocusOnTab: false
            }
            Field {
                id: hexField
                name: qsTr("Hex colour")
                width: parent.width - (root.eyedropper ? 2 : 1) * (Theme.controlHeight + Theme.gap)
                text: Format.hex(root.value)
                invalid: false
                onEdited: t => {
                    var c = Format.parseHex(t)
                    hexField.invalid = c === null && t !== ""
                    if (c !== null) {
                        root.hue = c.hsvSaturation > 0 && c.hsvValue > 0 ? c.hsvHue : root.hue
                        root.sat = c.hsvSaturation
                        root.val = c.hsvValue
                        root._emit()
                    }
                }
                function _show() {
                    if (activeFocus)
                        return
                    text = Format.hex(root.value)
                    invalid = false
                }
                onActiveFocusChanged: _show()
                Connections {
                    target: root
                    function onValueChanged() { hexField._show() }
                }
            }
            IconBtn {
                visible: root.eyedropper
                icon: "pipette"
                name: qsTr("Eyedropper")
                onActivated: root.eyedropperRequested()
            }
        }
        Flow {
            visible: root.swatches.length > 0
            width: parent.width
            spacing: Theme.space1
            Repeater {
                model: root.swatches
                delegate: ColorSwatch {
                    required property color modelData
                    value: modelData
                    selected: Format.hex(modelData) === Format.hex(root.value)
                    onActivated: {
                        root.value = modelData
                        root.picked(modelData)
                    }
                }
            }
        }
    }
}
