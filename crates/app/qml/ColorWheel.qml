import QtQuick

// A color-grading wheel: hue by angle, saturation (strength) by radius, plus a luma slider.
// Properties: hue (0..1), sat (0..1), luma (-1..1, default 0), label, showLuma.
// Signals: changed(hue, sat, luma) on user input, reset() on double-tap. The center is neutral.
// Keys: arrows move the puck by 1% of the radius (Shift 10%), Backspace resets.
FocusScope {
    id: root
    property real hue: 0
    property real sat: 0
    property real luma: 0
    property string label: ""
    property bool showLuma: true
    readonly property real radiusPx: Math.min(wheel.width, wheel.height) / 2 - Theme.space2
    signal changed(real hue, real sat, real luma)
    signal reset

    function setFromPoint(x, y) {
        var dx = x - wheel.width / 2, dy = y - wheel.height / 2
        var r = Math.sqrt(dx * dx + dy * dy)
        var a = Math.atan2(dy, dx) / (2 * Math.PI)   // turns, clockwise from the right
        hue = (a + 1) % 1
        sat = Format.clamp(r / radiusPx, 0, 1)
        changed(hue, sat, luma)
    }
    function resetAll() {
        sat = 0
        luma = 0
        reset()
        changed(hue, sat, luma)
    }

    activeFocusOnTab: true
    implicitWidth: 160
    implicitHeight: 160 + (showLuma ? Theme.controlHeight : 0) + (label !== "" ? Theme.controlHeight : 0)
    Accessible.role: Accessible.Slider
    Accessible.name: label !== "" ? qsTr("%1 wheel").arg(label) : qsTr("Colour wheel")
    Accessible.description: qsTr("Hue %1 degrees, strength %2 percent").arg(Math.round(hue * 360)).arg(Math.round(sat * 100))
    Accessible.focusable: true
    Keys.onPressed: event => {
        var d = (event.modifiers & Qt.ShiftModifier) ? 0.1 : 0.01
        var dx = event.key === Qt.Key_Right ? d : (event.key === Qt.Key_Left ? -d : 0)
        var dy = event.key === Qt.Key_Down ? d : (event.key === Qt.Key_Up ? -d : 0)
        if (event.key === Qt.Key_Backspace || event.key === Qt.Key_Delete) {
            resetAll()
        } else if (dx !== 0 || dy !== 0) {
            var px = wheel.width / 2 + Math.cos(hue * 2 * Math.PI) * sat * radiusPx + dx * radiusPx
            var py = wheel.height / 2 + Math.sin(hue * 2 * Math.PI) * sat * radiusPx + dy * radiusPx
            setFromPoint(px, py)
        } else return
        event.accepted = true
    }

    Txt {
        id: caption
        visible: root.label !== ""
        text: root.label
        muted: true
        width: parent.width
        height: visible ? Theme.controlHeight : 0
        horizontalAlignment: Text.AlignHCenter
    }
    Item {
        id: wheel
        anchors.top: caption.bottom
        width: parent.width
        height: parent.width
        Canvas {
            id: canvas
            anchors.fill: parent
            renderTarget: Canvas.Image
            renderStrategy: Canvas.Immediate
            onWidthChanged: requestPaint()
            onPaint: {
                var ctx = getContext("2d")
                ctx.reset()
                var cx = width / 2, cy = height / 2, r = root.radiusPx
                var steps = 180
                for (var i = 0; i < steps; i++) {
                    ctx.beginPath()
                    ctx.moveTo(cx, cy)
                    ctx.arc(cx, cy, r, (i - 0.6) / steps * 2 * Math.PI, (i + 1.6) / steps * 2 * Math.PI)
                    ctx.closePath()
                    ctx.fillStyle = Format.css(Qt.hsva(i / steps, 1, 1, 1))
                    ctx.fill()
                }
                var g = ctx.createRadialGradient(cx, cy, 0, cx, cy, r)
                g.addColorStop(0, Format.css(Qt.rgba(0.5, 0.5, 0.5, 1)))
                g.addColorStop(1, Format.css(Qt.rgba(0.5, 0.5, 0.5, 0)))
                ctx.beginPath()
                ctx.arc(cx, cy, r, 0, 2 * Math.PI)
                ctx.fillStyle = g
                ctx.fill()
            }
        }
        Rectangle {  // rim
            anchors.centerIn: parent
            width: root.radiusPx * 2
            height: width
            radius: width / 2
            color: Theme.transparent
            border.width: root.activeFocus ? Theme.focusWidth : Theme.borderWidth
            border.color: root.activeFocus ? Theme.accent : Theme.outline
        }
        Rectangle {  // puck
            x: wheel.width / 2 + Math.cos(root.hue * 2 * Math.PI) * root.sat * root.radiusPx - width / 2
            y: wheel.height / 2 + Math.sin(root.hue * 2 * Math.PI) * root.sat * root.radiusPx - height / 2
            width: Theme.touch ? 24 : 14
            height: width
            radius: width / 2
            color: Qt.hsva(root.hue, root.sat, 1, 1)
            border.width: Theme.focusWidth
            border.color: Theme.text
        }
        PointerPad {
            anchors.fill: parent
            onPositioned: (x, y) => {
                root.forceActiveFocus()
                root.setFromPoint(x, y)
            }
            onDoubleTapped: root.resetAll()
        }
    }
    ParamSlider {
        visible: root.showLuma
        anchors.top: wheel.bottom
        width: parent.width
        label: qsTr("Luma")
        from: -100
        to: 100
        value: root.luma * 100
        defaultValue: 0
        step: 1
        onMoved: v => {
            root.luma = v / 100
            root.changed(root.hue, root.sat, root.luma)
        }
    }
}
