import QtQuick

// A mask drawn over the player with handles. The item IS the mask's bounding box (x, y, width,
// height, rotation in the stage's coordinates, set by the host).
//   shape "rect" | "circle" | "linear" | "mirror" | "heart" | "star" (starPoints, starInner)
//   The outline is the one the renderer cuts (crates/engine/src/mask.rs): linear keeps the left
//   half, mirror a band as wide as the box, a heart is as large as the box's longer side and a
//   star as its shorter one.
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
    // It lies on the picture.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property string shape: "rect"
    property real feather: 0
    property real roundness: 0
    property int starPoints: 5
    property real starInner: 0.5
    property bool inverted: false
    property Item reference: parent
    property string name: qsTr("Mask")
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

    // The surface that has the running gesture; see OverlayHandle.
    property Item _owner: null
    function claim(item) {
        if (_owner === null)
            _owner = item
        return _owner === item
    }
    function letGo(item) {
        if (_owner === item)
            _owner = null
    }
    // Handles stand around at least this much, so they never cover a small box or each other.
    readonly property real _span: 3 * (Theme.touch ? Theme.hitMinTouch : Theme.space5)
    readonly property real _spanX: Math.max(width, _span)
    readonly property real _spanY: Math.max(height, _span)

    function local(p) {
        return root.mapFromItem(root.reference, p.x, p.y)
    }
    function angleAt(px, py) {
        var c = root.mapToItem(root.reference, width / 2, height / 2)
        return GeometryMath.angleDeg(c.x, c.y, px, py)
    }

    Canvas {
        id: outline
        readonly property real side: root.shape === "heart" ? Math.max(root.width, root.height) + 2 * Theme.focusWidth : 0
        anchors.centerIn: parent
        width: side || root.width
        height: side || root.height
        renderTarget: Canvas.Image
        Accessible.ignored: true
        function trace(ctx, w, h) {
            ctx.beginPath()
            if (root.shape === "circle") {
                ctx.ellipse(0, 0, w, h)
            } else if (root.shape === "linear") {
                ctx.moveTo(w / 2, 0)
                ctx.lineTo(w / 2, h)
            } else if (root.shape === "mirror") {
                ctx.moveTo(1, 0); ctx.lineTo(1, h)
                ctx.moveTo(w - 1, 0); ctx.lineTo(w - 1, h)
            } else if (root.shape === "heart") {
                var heart = [], top = Infinity, bottom = -Infinity
                for (var k = 0; k < 96; k++) {
                    var t = k / 96 * 2 * Math.PI
                    var y = -(13 * Math.cos(t) - 5 * Math.cos(2 * t) - 2 * Math.cos(3 * t) - Math.cos(4 * t))
                    heart.push([16 * Math.pow(Math.sin(t), 3), y])
                    top = Math.min(top, y)
                    bottom = Math.max(bottom, y)
                }
                var zoom = (w - 2 * Theme.focusWidth) / 32 // it is 32 units wide and a little less high
                heart.forEach(function (p) {
                    ctx.lineTo(w / 2 + p[0] * zoom, h / 2 + (p[1] - (top + bottom) / 2) * zoom)
                })
                ctx.closePath()
            } else if (root.shape === "star") {
                for (var i = 0; i < root.starPoints * 2; i++) {
                    var r = Math.min(w, h) / 2 * (i % 2 === 0 ? 1 : root.starInner)
                    var a = -Math.PI / 2 + i * Math.PI / root.starPoints
                    ctx.lineTo(w / 2 + Math.cos(a) * r, h / 2 + Math.sin(a) * r)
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
            if (root.shape === "linear")
                ctx.fillRect(0, 0, width / 2, height)
            else if (root.shape === "mirror")
                ctx.fillRect(0, 0, width, height)
            else
                ctx.fill()
            ctx.stroke()
        }
    }

    PointerPad {
        id: body
        anchors.fill: parent
        cursor: Qt.SizeAllCursor
        onPositioned: (x, y) => {
            if (!root.claim(body))
                return
            var p = mapToItem(root.reference, x, y)
            if (root._last === null) {
                root._last = p
                root.gestureStarted()
            } else {
                root.translated(p.x - root._last.x, p.y - root._last.y)
                root._last = p
            }
        }
        onReleased: {
            root.letGo(body)
            if (root._last === null)
                return
            root._last = null
            root.gestureEnded()
        }
    }
    FocusScope {
        id: bodyKeys
        anchors.fill: parent
        activeFocusOnTab: true
        Accessible.role: Accessible.Slider
        Accessible.name: qsTr("%1 position").arg(root.name)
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
            name: qsTr("Resize mask %1").arg(modelData.id)
            cursor: modelData.sx * modelData.sy > 0 ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
            visible: root.shape !== "linear"
            arbiter: root
            x: (root.width + modelData.sx * root._spanX - width) / 2
            y: (root.height + modelData.sy * root._spanY - height) / 2
            onPressedAt: (px, py) => { last = Qt.point(px, py); root.gestureStarted() }
            onMovedTo: (px, py) => {
                // kept in the stage's coordinates: the box, and with it its own, changes at every step
                var now = Qt.point(px, py), a = root.local(last), b = root.local(now)
                root.resized((b.x - a.x) * modelData.sx * 2, (b.y - a.y) * modelData.sy * 2)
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
        name: qsTr("Feather")
        shape: "diamond"
        cursor: Qt.SizeVerCursor
        property real lastY: 0
        x: root.width / 2 - width / 2
        arbiter: root
        y: (root.height + root._spanY) / 2 + Theme.space2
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
        name: qsTr("Corner roundness")
        shape: "circle"
        cursor: Qt.PointingHandCursor
        property real lastX: 0
        arbiter: root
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
        name: qsTr("Rotate mask")
        shape: "circle"
        cursor: Qt.CrossCursor
        property real lastAngle: 0
        x: root.width / 2 - width / 2
        arbiter: root
        y: (root.height - root._spanY) / 2 - height - Theme.space3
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
