import QtQuick
import QtQuick.Shapes

// An interactive curve with draggable handles that emits a value array.
//   mode "bezier"  values = [x1, y1, x2, y2]: the two control points of a cubic easing curve from
//                  (0,0) to (1,1); x in [0,1], y in [minY,maxY].
//   mode "nodes"   values = [v0 ... vn]: evenly spaced speed/value nodes, dragged vertically
//                  within [minY,maxY]; the curve is a smooth spline through them.
//   mode "points"  values = [x0,y0, x1,y1 ...]: free points of a tone curve in [0,1]^2 sorted by x.
//                  Double-tap empty space to add a point, double-tap a point (or Delete) to remove
//                  it; the end points stay.
// Signals: edited(var values) on every change by the user, committed() when the drag ends.
// Keys: [ / ] choose a handle, arrows nudge it by 1% (Shift 10%), Delete removes (points mode).
FocusScope {
    id: root
    // A graph is not mirrored.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property string mode: "bezier"
    property var values: [0.25, 0.1, 0.25, 1]
    property real minY: 0
    property real maxY: 1
    property int selectedHandle: -1
    property string name: qsTr("Curve")
    readonly property int pad: Theme.space3
    readonly property real _hit: Theme.touch ? 28 : 14
    signal edited(var values)
    signal committed

    // The host's values, when set: shown whenever no handle is being dragged.
    property var follows: undefined
    property bool dragging: false
    function _follow() {
        if (follows !== undefined && !dragging)
            values = follows
    }
    onFollowsChanged: _follow()
    onDraggingChanged: _follow()
    Component.onCompleted: _follow()

    activeFocusOnTab: true
    implicitWidth: 240
    implicitHeight: 200
    Accessible.role: Accessible.Slider
    Accessible.name: name
    Accessible.focusable: true

    // handle positions in plot units: [{x, y}], x in [0,1], y in [minY, maxY]
    readonly property var handles: {
        var h = []
        var v = values
        if (mode === "bezier") {
            h.push({ x: v[0], y: v[1] }, { x: v[2], y: v[3] })
        } else if (mode === "nodes") {
            for (var i = 0; i < v.length; i++)
                h.push({ x: v.length > 1 ? i / (v.length - 1) : 0, y: v[i] })
        } else {
            for (var j = 0; j + 1 < v.length; j += 2)
                h.push({ x: v[j], y: v[j + 1] })
        }
        return h
    }
    // the curve sampled in plot units
    readonly property var samples: {
        var out = []
        var h = handles
        if (mode === "bezier" && h.length === 2) {
            for (var i = 0; i <= 48; i++) {
                var t = i / 48, u = 1 - t
                out.push({ x: 3 * u * u * t * h[0].x + 3 * u * t * t * h[1].x + t * t * t,
                           y: 3 * u * u * t * h[0].y + 3 * u * t * t * h[1].y + t * t * t })
            }
        } else if (h.length > 1) {
            // the spline the renderer uses (crates/fx/src/curves.rs): monotone between the points
            var m = _slopes(h)
            for (var k = 0; k < h.length - 1; k++) {
                var p1 = h[k], p2 = h[k + 1], w = p2.x - p1.x
                for (var s = 0; s < 12; s++) {
                    var f = s / 12, f2 = f * f, f3 = f2 * f
                    out.push({ x: p1.x + w * f,
                               y: Format.clamp((2 * f3 - 3 * f2 + 1) * p1.y + (f3 - 2 * f2 + f) * w * m[k]
                                   + (3 * f2 - 2 * f3) * p2.y + (f3 - f2) * w * m[k + 1], minY, maxY) })
                }
            }
            out.push(h[h.length - 1])
        }
        return out
    }

    // Fritsch-Carlson slopes at the points.
    function _slopes(p) {
        var n = p.length, h = [], d = [], m = []
        for (var i = 0; i < n - 1; i++) {
            h.push(p[i + 1].x - p[i].x)
            d.push((p[i + 1].y - p[i].y) / h[i])
        }
        if (n === 2)
            return [d[0], d[0]]
        function end(h0, h1, d0, d1) {
            var s = ((2 * h0 + h1) * d0 - h0 * d1) / (h0 + h1)
            if (s * d0 <= 0)
                return 0
            return d0 * d1 <= 0 && Math.abs(s) > Math.abs(3 * d0) ? 3 * d0 : s
        }
        m.push(end(h[0], h[1], d[0], d[1]))
        for (var k = 1; k < n - 1; k++) {
            var w1 = 2 * h[k] + h[k - 1], w2 = h[k] + 2 * h[k - 1]
            m.push(d[k - 1] * d[k] > 0 ? (w1 + w2) / (w1 / d[k - 1] + w2 / d[k]) : 0)
        }
        m.push(end(h[n - 2], h[n - 3], d[n - 2], d[n - 3]))
        return m
    }

    function toScreen(x, y) {
        return Qt.point(pad + x * (plot.width - 2 * pad),
                        pad + (1 - (y - minY) / (maxY - minY)) * (plot.height - 2 * pad))
    }
    function fromScreen(px, py) {
        return { x: Format.clamp((px - pad) / (plot.width - 2 * pad), 0, 1),
                 y: Format.clamp(minY + (1 - (py - pad) / (plot.height - 2 * pad)) * (maxY - minY), minY, maxY) }
    }
    function _nearest(px, py) {
        var best = -1, bestD = _hit * _hit
        for (var i = 0; i < handles.length; i++) {
            var s = toScreen(handles[i].x, handles[i].y)
            var d = (s.x - px) * (s.x - px) + (s.y - py) * (s.y - py)
            if (d <= bestD) { bestD = d; best = i }
        }
        return best
    }
    function _round(v) { return Math.round(v * 10000) / 10000 }
    // Moves handle i to plot position (x, y), respecting each mode's constraints.
    function setHandle(i, x, y) {
        var v = values.slice()
        y = Format.clamp(y, minY, maxY)
        x = Format.clamp(x, 0, 1)
        if (mode === "bezier") {
            v[i * 2] = _round(x)
            v[i * 2 + 1] = _round(y)
        } else if (mode === "nodes") {
            v[i] = _round(y)
        } else {
            var n = handles.length
            var lo = i === 0 ? 0 : v[(i - 1) * 2] + 0.001
            var hi = i === n - 1 ? 1 : v[(i + 1) * 2] - 0.001
            if (i === 0 || i === n - 1)
                x = v[i * 2]
            v[i * 2] = _round(Format.clamp(x, lo, hi))
            v[i * 2 + 1] = _round(y)
        }
        values = v
        edited(v)
    }
    function removeHandle(i) {
        if (mode !== "points" || i <= 0 || i >= handles.length - 1)
            return false
        var v = values.slice()
        v.splice(i * 2, 2)
        values = v
        selectedHandle = -1
        edited(v)
        committed()
        return true
    }
    function addPoint(x, y) {
        if (mode !== "points")
            return -1
        var v = values.slice()
        var at = 0
        while (at < handles.length && handles[at].x < x) at++
        if (at === 0 || at >= handles.length)
            return -1
        v.splice(at * 2, 0, _round(x), _round(Format.clamp(y, minY, maxY)))
        values = v
        selectedHandle = at
        edited(v)
        committed()
        return at
    }

    Keys.onPressed: event => {
        var n = handles.length
        var d = ((event.modifiers & Qt.ShiftModifier) ? 0.1 : 0.01)
        if (event.key === Qt.Key_BracketRight) selectedHandle = (selectedHandle + 1) % n
        else if (event.key === Qt.Key_BracketLeft) selectedHandle = (selectedHandle - 1 + n) % n
        else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace) removeHandle(selectedHandle)
        else if (selectedHandle >= 0 && selectedHandle < n && (event.key === Qt.Key_Left || event.key === Qt.Key_Right
                                                                 || event.key === Qt.Key_Up || event.key === Qt.Key_Down)) {
            var h = handles[selectedHandle]
            var dx = event.key === Qt.Key_Right ? d : (event.key === Qt.Key_Left ? -d : 0)
            var dy = (event.key === Qt.Key_Up ? d : (event.key === Qt.Key_Down ? -d : 0)) * (maxY - minY)
            setHandle(selectedHandle, h.x + dx, h.y + dy)
            committed()
        } else return
        event.accepted = true
    }

    Rectangle {
        id: plot
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: root.activeFocus ? Theme.focusWidth : Theme.borderWidth
        border.color: root.activeFocus ? Theme.accent : Theme.border

        Repeater {  // grid
            model: 5
            delegate: Item {
                required property int index
                Rectangle {
                    x: root.pad + index * (plot.width - 2 * root.pad) / 4
                    y: root.pad
                    width: 1
                    height: plot.height - 2 * root.pad
                    color: Theme.border
                }
                Rectangle {
                    x: root.pad
                    y: root.pad + index * (plot.height - 2 * root.pad) / 4
                    width: plot.width - 2 * root.pad
                    height: 1
                    color: Theme.border
                }
            }
        }
        Shape {  // handle arms (bezier only)
            visible: root.mode === "bezier" && root.handles.length === 2
            anchors.fill: parent
            ShapePath {
                strokeColor: Theme.muted
                strokeWidth: 1
                fillColor: Theme.transparent
                startX: root.toScreen(0, root.minY).x; startY: root.toScreen(0, root.minY).y
                PathLine { x: root.toScreen(root.handles[0].x, root.handles[0].y).x; y: root.toScreen(root.handles[0].x, root.handles[0].y).y }
            }
            ShapePath {
                strokeColor: Theme.muted
                strokeWidth: 1
                fillColor: Theme.transparent
                startX: root.toScreen(1, root.maxY).x; startY: root.toScreen(1, root.maxY).y
                PathLine { x: root.toScreen(root.handles[1].x, root.handles[1].y).x; y: root.toScreen(root.handles[1].x, root.handles[1].y).y }
            }
        }
        Shape {
            anchors.fill: parent
            ShapePath {
                strokeColor: Theme.accent
                strokeWidth: 2
                fillColor: Theme.transparent
                PathPolyline {
                    path: {
                        var pts = []
                        for (var i = 0; i < root.samples.length; i++)
                            pts.push(root.toScreen(root.samples[i].x, root.samples[i].y))
                        return pts
                    }
                }
            }
        }
        Repeater {
            model: root.handles.length
            delegate: Rectangle {
                required property int index
                readonly property point at: root.toScreen(root.handles[index].x, root.handles[index].y)
                x: at.x - width / 2
                y: at.y - height / 2
                width: Theme.touch ? 20 : 12
                height: width
                radius: width / 2
                color: root.selectedHandle === index ? Theme.accent : Theme.text
                border.width: Theme.focusWidth
                border.color: Theme.ground
            }
        }
        PointerPad {
            anchors.fill: parent
            property int active: -1
            onPositioned: (x, y) => {
                if (!tapActive) {
                    active = root._nearest(x, y)
                    root.selectedHandle = active
                    root.forceActiveFocus()
                    tapActive = true
                    root.dragging = true
                }
                if (active >= 0) {
                    var p = root.fromScreen(x, y)
                    root.setHandle(active, p.x, p.y)
                }
            }
            onReleased: {
                tapActive = false
                if (active >= 0)
                    root.committed()
                active = -1
                root.dragging = false
            }
            onDoubleTapped: (x, y) => {
                var near = root._nearest(x, y)
                if (near >= 0) {
                    root.removeHandle(near)
                } else {
                    var p = root.fromScreen(x, y)
                    root.addPoint(p.x, p.y)
                }
            }
            property bool tapActive: false
        }
    }
}
