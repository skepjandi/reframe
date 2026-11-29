import QtQuick

// A mask drawn over the player with handles. The item IS the mask's bounding box (x, y, width,
// height, rotation in the stage's coordinates, set by the host).
//   shape "rect" | "circle" | "linear" | "mirror" | "heart" | "star"
//   rect has a corner-roundness handle; every shape has a feather handle (edge softness) and a
//   rotate knob; the corners resize; the body moves. `inverted` shades the inside instead.
// Signals (incremental, one per pointer step; the arrow keys emit the same signals):
//   translated(dx, dy)        px in the stage's coordinates
//   resized(dw, dh)           px change of width and height (symmetric about the center)
//   rotated(degrees)
//   featherAdjusted(delta)     px of extra softness (positive = softer)
//   roundnessAdjusted(delta)   change of corner roundness, in 0..1 units
//   gestureStarted() gestureEnded()
Item {
    id: root
    property string shape: "rect"
    property real feather: 0
    property real roundness: 0
    property bool inverted: false
    property Item reference: parent
    property string name: "Mask"
    property var _last: null
    signal translated(real dx, real dy)
    signal resized(real dw, real dh)
    signal rotated(real degrees)
    signal featherAdjusted(real delta)
    signal roundnessAdjusted(real delta)
    signal gestureStarted
    signal gestureEnded

    Accessible.role: Accessible.Grouping
    Accessible.name: name + " (" + shape + ")"
    onShapeChanged: outline.requestPaint()
    onRoundnessChanged: outline.requestPaint()
    onInvertedChanged: outline.requestPaint()
    onWidthChanged: outline.requestPaint()
    onHeightChanged: outline.requestPaint()

    function local(p) {
        return root.mapFromItem(root.reference, p.x, p.y)
    }
    function angleAt(px, py) {
        var c = root.mapToItem(root.reference, width / 2, height / 2)
        return GeometryMath.angleDeg(c.x, c.y, px, py)
    }

    Canvas {
        id: outline
        anchors.fill: parent
        renderTarget: Canvas.Image
        Accessible.ignored: true
        function trace(ctx, w, h) {
            ctx.beginPath()
            if (root.shape === "circle") {
                ctx.ellipse(0, 0, w, h)
            } else if (root.shape === "linear") {
                ctx.moveTo(0, h / 2)
                ctx.lineTo(w, h / 2)
            } else if (root.shape === "mirror") {
                ctx.moveTo(0, h * 0.25); ctx.lineTo(w, h * 0.25)
                ctx.moveTo(0, h * 0.75); ctx.lineTo(w, h * 0.75)
            } else if (root.shape === "heart") {
                ctx.moveTo(w / 2, h)
                ctx.bezierCurveTo(-w * 0.1, h * 0.55, w * 0.1, -h * 0.1, w / 2, h * 0.3)
                ctx.bezierCurveTo(w * 0.9, -h * 0.1, w * 1.1, h * 0.55, w / 2, h)
            } else if (root.shape === "star") {
                for (var i = 0; i < 10; i++) {
                    var r = i % 2 === 0 ? 0.5 : 0.2
                    var a = -Math.PI / 2 + i * Math.PI / 5
                    var px = w / 2 + Math.cos(a) * r * w * 2 * 0.5
                    var py = h / 2 + Math.sin(a) * r * h * 2 * 0.5
                    if (i === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py)
                }
                ctx.closePath()
            } else {
                var rad = root.roundness * Math.min(w, h) / 2
                ctx.roundedRect(0, 0, w, h, rad, rad)
            }
        }
        onPaint: {
            var ctx = getContext("2d")
            ctx.reset()
            ctx.lineWidth = 2
            ctx.strokeStyle = Format.css(Theme.accent)
            ctx.fillStyle = Format.css(Theme.selectedFill)
            trace(ctx, width, height)
            if (root.shape !== "linear" && root.shape !== "mirror")
                ctx.fill()
            ctx.stroke()
        }
    }

    PointerPad {
        anchors.fill: parent
        cursor: Qt.SizeAllCursor
        onPositioned: (x, y) => {
            var p = mapToItem(root.reference, x, y)
            if (root._last === null) {
                root._last = p
                root.gestureStarted()
            } else {
                root.translated(p.x - root._last.x, p.y - root._last.y)
                root._last = p
            }
        }
        onReleased: { root._last = null; root.gestureEnded() }
    }
    FocusScope {
        id: bodyKeys
        anchors.fill: parent
        activeFocusOnTab: true
        Accessible.role: Accessible.Slider
        Accessible.name: root.name + " position"
        Accessible.focusable: true
        Keys.onPressed: event => {
            var step = (event.modifiers & Qt.ShiftModifier) ? 10 : 1
            if (event.key === Qt.Key_Left) root.translated(-step, 0)
            else if (event.key === Qt.Key_Right) root.translated(step, 0)
            else if (event.key === Qt.Key_Up) root.translated(0, -step)
            else if (event.key === Qt.Key_Down) root.translated(0, step)
            else return
            event.accepted = true
        }
        FocusRing { visible: bodyKeys.activeFocus }
    }

    // corners resize about the center: a pointer step of (ddx, ddy) along the corner's direction
    // changes the size by twice that
    Repeater {
        model: [
            { id: "top left", sx: -1, sy: -1 }, { id: "top right", sx: 1, sy: -1 },
            { id: "bottom right", sx: 1, sy: 1 }, { id: "bottom left", sx: -1, sy: 1 }
        ]
        delegate: OverlayHandle {
            required property var modelData
            property var last: null
            reference: root.reference
            name: "Resize mask " + modelData.id
            cursor: modelData.sx * modelData.sy > 0 ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
            visible: root.shape !== "linear"
            x: (modelData.sx + 1) / 2 * root.width - width / 2
            y: (modelData.sy + 1) / 2 * root.height - height / 2
            onPressedAt: (px, py) => { last = root.local(Qt.point(px, py)); root.gestureStarted() }
            onMovedTo: (px, py) => {
                var now = root.local(Qt.point(px, py))
                root.resized((now.x - last.x) * modelData.sx * 2, (now.y - last.y) * modelData.sy * 2)
                last = now
            }
            onReleased: { last = null; root.gestureEnded() }
            onNudged: (dx, dy, big) => {
                var s = big ? 10 : 1
                root.resized(dx * s * 2 * modelData.sx, dy * s * 2 * modelData.sy)
            }
        }
    }

    OverlayHandle {  // feather: below the box
        reference: root.reference
        name: "Feather"
        shape: "diamond"
        cursor: Qt.SizeVerCursor
        property real lastY: 0
        x: root.width / 2 - width / 2
        y: root.height + Theme.space2
        onPressedAt: (px, py) => { lastY = root.local(Qt.point(px, py)).y; root.gestureStarted() }
        onMovedTo: (px, py) => {
            var y = root.local(Qt.point(px, py)).y
            root.featherAdjusted(y - lastY)
            lastY = y
        }
        onReleased: root.gestureEnded()
        onNudged: (dx, dy, big) => root.featherAdjusted((dx + dy) * (big ? 10 : 1))
    }
    OverlayHandle {  // corner roundness (rect only): inside the top-left corner
        visible: root.shape === "rect"
        reference: root.reference
        name: "Corner roundness"
        shape: "circle"
        cursor: Qt.PointingHandCursor
        property real lastX: 0
        x: Theme.space3
        y: Theme.space3
        onPressedAt: (px, py) => { lastX = root.local(Qt.point(px, py)).x; root.gestureStarted() }
        onMovedTo: (px, py) => {
            var xx = root.local(Qt.point(px, py)).x
            root.roundnessAdjusted((xx - lastX) / Math.max(1, Math.min(root.width, root.height) / 2))
            lastX = xx
        }
        onReleased: root.gestureEnded()
        onNudged: (dx, dy, big) => root.roundnessAdjusted((dx + dy) * (big ? 0.1 : 0.01))
    }
    OverlayHandle {
        reference: root.reference
        name: "Rotate mask"
        shape: "circle"
        cursor: Qt.CrossCursor
        property real lastAngle: 0
        x: root.width / 2 - width / 2
        y: -height - Theme.space3
        onPressedAt: (px, py) => { lastAngle = root.angleAt(px, py); root.gestureStarted() }
        onMovedTo: (px, py) => {
            var a = root.angleAt(px, py)
            root.rotated(GeometryMath.turn(lastAngle, a))
            lastAngle = a
        }
        onReleased: root.gestureEnded()
        onNudged: (dx, dy, big) => root.rotated((dx + dy) * (big ? 15 : 1))
    }
}
