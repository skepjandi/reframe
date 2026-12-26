import QtQuick

// Transform and crop handles over the player. The item IS the box: the host sets x, y, width, height
// and rotation (in the stage's coordinates) and applies the deltas this emits.
//   mode "transform": drag the body to move; corners scale about the center (uniform), edge
//     handles scale one axis, the knob above the top edge rotates.
//   mode "crop": the edge handles trim that side of the picture; the corners trim two sides.
// Signals (all incremental, one per pointer step; the arrow keys emit the same signals):
//   translated(dx, dy)           pixels, in the stage's coordinates
//   scaled(sx, sy)               factors to multiply the current scale by
//   rotated(degrees)             signed degrees
//   cropped(side, amount)        side "left" | "top" | "right" | "bottom"; px, positive = inward
//   gestureStarted() gestureEnded()
// `bounds` (in the coordinates of `reference`): the handles stay inside of it, so a box as large as the
//   picture keeps all of them in reach and none covers a control beside the player.
// Keyboard: focus the body (Tab) and use the arrows to move 1 px (Shift 10 px); the handles move
// with their own arrows (rotate 1 degree / Shift 15; scale 1% / Shift 10%; crop 1 px / Shift 10).
Item {
    id: root
    // It lies on the picture.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property string mode: "transform"
    property Item reference: parent
    property string name: qsTr("Selection")
    readonly property bool cropping: mode === "crop"
    property rect bounds: Qt.rect(0, 0, 0, 0) // empty: anywhere
    property var _last: null
    signal translated(real dx, real dy)
    signal scaled(real sx, real sy)
    signal rotated(real degrees)
    signal cropped(string side, real amount)
    signal gestureStarted
    signal gestureEnded

    Accessible.role: Accessible.Grouping
    Accessible.name: (cropping ? qsTr("%1, crop box") : qsTr("%1, transform box")).arg(name)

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

    // Where a handle that wants its middle at (lx, ly) in this box goes: the nearest place inside `bounds`.
    function within(lx, ly, size) {
        if (!(bounds.width > 0) || !(bounds.height > 0))
            return Qt.point(lx, ly)
        var turn = rotation * Math.PI / 180, cos = Math.cos(turn), sin = Math.sin(turn)
        var cx = x + width / 2, cy = y + height / 2
        var dx = lx - width / 2, dy = ly - height / 2
        var half = Math.min(size, bounds.width, bounds.height) / 2
        dx = Format.clamp(cx + cos * dx - sin * dy, bounds.x + half, bounds.x + bounds.width - half) - cx
        dy = Format.clamp(cy + sin * (lx - width / 2) + cos * dy, bounds.y + half, bounds.y + bounds.height - half) - cy
        return Qt.point(width / 2 + cos * dx + sin * dy, height / 2 - sin * dx + cos * dy)
    }
    // Whether a point of `reference` is on a handle.
    function onHandle(px, py) {
        for (var i = 0; i < children.length; i++) {
            var item = children[i]
            if (item.knob !== undefined && item.visible && item.contains(item.mapFromItem(reference, px, py)))
                return true
        }
        return false
    }

    // pointer position in this box's own (rotated) coordinates
    function local(p) {
        return root.mapFromItem(root.reference, p.x, p.y)
    }

    Rectangle {  // the box outline
        anchors.fill: parent
        color: Theme.transparent
        border.width: Theme.borderWidth + (root.cropping ? 1 : 0)
        border.color: Theme.accent
    }

    // body: move
    PointerPad {
        id: body
        anchors.fill: parent
        enabled: !root.cropping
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
        activeFocusOnTab: !root.cropping
        enabled: !root.cropping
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

    // scale / crop handles: [name, side, x fraction, y fraction]
    Repeater {
        model: [
            { id: "top-left", sx: -1, sy: -1 }, { id: "top", sx: 0, sy: -1 }, { id: "top-right", sx: 1, sy: -1 },
            { id: "right", sx: 1, sy: 0 }, { id: "bottom-right", sx: 1, sy: 1 }, { id: "bottom", sx: 0, sy: 1 },
            { id: "bottom-left", sx: -1, sy: 1 }, { id: "left", sx: -1, sy: 0 }
        ]
        delegate: OverlayHandle {
            id: handle
            required property var modelData
            readonly property bool corner: modelData.sx !== 0 && modelData.sy !== 0
            property var last: null
            reference: root.reference
            name: (root.cropping ? qsTr("Crop %1") : qsTr("Scale %1")).arg(Format.side(modelData.id))
            shape: corner ? "square" : "diamond"
            cursor: corner ? ((modelData.sx * modelData.sy > 0) ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor)
                           : (modelData.sx !== 0 ? Qt.SizeHorCursor : Qt.SizeVerCursor)
            arbiter: root
            readonly property point place: root.within((root.width + modelData.sx * root._spanX) / 2,
                                                       (root.height + modelData.sy * root._spanY) / 2, width)
            x: place.x - width / 2
            y: place.y - height / 2
            onPressedAt: (px, py) => { last = Qt.point(px, py); root.gestureStarted() }
            onMovedTo: (px, py) => {
                // kept in the stage's coordinates: the box, and with it its own, changes at every step
                var now = Qt.point(px, py)
                root.apply(modelData, root.local(last), root.local(now))
                last = now
            }
            onReleased: { last = null; root.gestureEnded() }
            onNudged: (dx, dy, big) => {
                var grow = (dx !== 0 ? dx * modelData.sx : dy * modelData.sy) || 1
                var amount = big ? 10 : 1
                root.applyKey(modelData, dx, dy, amount, grow)
            }
        }
    }

    OverlayHandle {
        id: rotateHandle
        visible: !root.cropping
        reference: root.reference
        name: qsTr("Rotate")
        shape: "circle"
        cursor: Qt.CrossCursor
        property real lastAngle: 0
        arbiter: root
        // above the box, or where that is outside, inside of it below the handle of the top edge
        readonly property real upper: (root.height - root._spanY) / 2
        readonly property real above: upper - height / 2 - Theme.space3
        readonly property point outside: root.within(root.width / 2, above, height)
        readonly property bool fits: Math.abs(outside.x - root.width / 2) < 1 && Math.abs(outside.y - above) < 1
        readonly property point edge: root.within(root.width / 2, upper, height)
        readonly property point place: fits ? outside : root.within(root.width / 2, edge.y + height + Theme.space1, height)
        x: place.x - width / 2
        y: place.y - height / 2
        onPressedAt: (px, py) => { lastAngle = root.angleAt(px, py); root.gestureStarted() }
        onMovedTo: (px, py) => {
            var a = root.angleAt(px, py)
            root.rotated(GeometryMath.turn(lastAngle, a))
            lastAngle = a
        }
        onReleased: root.gestureEnded()
        onNudged: (dx, dy, big) => root.rotated((dx + dy) * (big ? 15 : 1))
    }

    // the angle of a stage point around the box center, in the stage's frame
    function angleAt(px, py) {
        var c = root.mapToItem(root.reference, width / 2, height / 2)
        return GeometryMath.angleDeg(c.x, c.y, px, py)
    }

    // one pointer step of a handle drag, from `a` to `b` in the box's local coordinates
    function apply(h, a, b) {
        if (cropping) {
            if (h.sx !== 0)
                cropped(h.sx < 0 ? "left" : "right", (b.x - a.x) * -h.sx)
            if (h.sy !== 0)
                cropped(h.sy < 0 ? "top" : "bottom", (b.y - a.y) * -h.sy)
            return
        }
        var cx = width / 2, cy = height / 2
        var fx = h.sx !== 0 ? GeometryMath.ratio(a.x - cx, b.x - cx) : 1
        var fy = h.sy !== 0 ? GeometryMath.ratio(a.y - cy, b.y - cy) : 1
        if (h.sx !== 0 && h.sy !== 0) {
            var f = GeometryMath.ratio(GeometryMath.dist(cx, cy, a.x, a.y), GeometryMath.dist(cx, cy, b.x, b.y))
            fx = f
            fy = f
        }
        scaled(fx, fy)
    }
    function applyKey(h, dx, dy, amount, grow) {
        if (cropping) {
            if (h.sx !== 0)
                cropped(h.sx < 0 ? "left" : "right", amount * (grow > 0 ? -1 : 1))
            if (h.sy !== 0)
                cropped(h.sy < 0 ? "top" : "bottom", amount * (grow > 0 ? -1 : 1))
            return
        }
        var f = 1 + (grow > 0 ? 1 : -1) * amount / 100
        scaled(h.sx !== 0 ? f : 1, h.sy !== 0 ? f : 1)
    }
}
