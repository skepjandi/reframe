import QtQuick
import QtQuick.Shapes

// Painting on the picture. It lies in a GraphicOverlay (`stage`), which maps the picture and runs the actions;
// the session decides what a stroke becomes. A ring as large as the brush follows the pointer.
// Properties: brush (the session's `graphic.brush`), stage, look ({ size in canvas pixels, softness, strength,
//   erase, color, or "" for that of the project }), taking (the next press says where a repair takes from).
// Signals: lookPicked(look), taken() after such a press.
// Keys: the arrows move the ring, with Shift further, and Space paints a dot there. [ and ] change the size,
//   X swaps painting and erasing, Alt with a press says where to take from. Enter and Esc end it.
FocusScope {
    id: root
    required property var stage
    property var brush: null
    property var look: ({ size: 60, softness: 0.5, strength: 1, erase: false, color: "" })
    property bool taking: false
    signal lookPicked(var look)
    signal taken
    readonly property bool repairs: brush !== null && (brush.what === "clone" || brush.what === "heal")
    readonly property bool erasing: look.erase && !repairs
    property point at: Qt.point(width / 2, height / 2)
    property bool drawing: false
    property var waiting: []
    property var trail: []

    Accessible.role: Accessible.Canvas
    Accessible.name: erasing ? qsTr("Eraser, %1 pixels").arg(Math.round(look.size)) : qsTr("Brush, %1 pixels").arg(Math.round(look.size))
    onVisibleChanged: {
        drawing = false
        trail = []
        if (visible)
            forceActiveFocus()
        else
            focus = false // hidden, it must not keep the keyboard from the canvas
    }

    // Moved by keys, the ring stays there until the pointer moves; Qt also tells where one is that rests.
    property bool keyed: false
    property var rest: null
    function hover(x, y) {
        if (keyed) {
            if (rest === null)
                rest = Qt.point(x, y)
            if (rest.x === x && rest.y === y)
                return
            keyed = false
        }
        at = Qt.point(x, y)
    }
    function resize(by) { lookPicked(Object.assign({}, look, { size: Format.clamp(look.size * by, 1, 2000) })) }
    function place(x, y, pressure) {
        var p = stage.toCanvas(x, y)
        return [p.x, p.y, pressure > 0 ? Math.min(1, pressure) : 1]
    }
    function send(points, on) {
        return stage.run("brush_stroke", { points: points, on: on, size: look.size, softness: look.softness, strength: look.strength,
                                           erase: erasing, color: brush.what === "painting" ? String(look.color) || null : null }).ok
    }
    function begin(x, y, pressure, alternate) {
        forceActiveFocus()
        at = Qt.point(x, y)
        if (taking || (alternate && repairs)) {
            var from = stage.toCanvas(x, y)
            if (stage.run("take_from", { x: from.x, y: from.y }).ok)
                taken()
            return
        }
        waiting = []
        drawing = send([place(x, y, pressure)], false)
        trail = drawing && brush.what !== "painting" ? [Qt.point(x, y), Qt.point(x + 0.1, y)] : []
    }
    function follow(x, y, pressure) {
        at = Qt.point(x, y)
        if (!drawing)
            return
        waiting.push(place(x, y, pressure))
        if (trail.length > 0)
            trail = trail.concat([Qt.point(x, y)])
    }
    function flush() {
        if (!drawing || waiting.length === 0)
            return
        var points = waiting
        waiting = []
        drawing = send(points, true)
    }
    function end() {
        flush()
        drawing = false
        trail = []
    }

    // all that came since the last picture goes together
    FrameAnimation { running: root.drawing; onTriggered: root.flush() }

    Keys.onPressed: event => {
        var step = (event.modifiers & Qt.ShiftModifier) ? Theme.space5 : Theme.space1
        var dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0
        var dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0
        if (event.key === Qt.Key_Escape || event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
            stage.run("close_brush", {})
        else if (event.key === Qt.Key_Space) {
            begin(at.x, at.y, 1, (event.modifiers & Qt.AltModifier) !== 0)
            end()
        } else if (event.key === Qt.Key_BracketLeft)
            resize(0.8)
        else if (event.key === Qt.Key_BracketRight)
            resize(1.25)
        else if (event.key === Qt.Key_X)
            lookPicked(Object.assign({}, look, { erase: !look.erase }))
        else if (dx !== 0 || dy !== 0) {
            if (!keyed)
                rest = null
            keyed = true
            at = Qt.point(Format.clamp(at.x + dx, 0, width), Format.clamp(at.y + dy, 0, height))
        } else
            return
        event.accepted = true
    }

    // nothing under it is picked while something is painted
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; preventStealing: true; cursorShape: Qt.BlankCursor }
    Item { // above that area, whose press would end here otherwise
        anchors.fill: parent
        PointHandler {
            id: pointer
            acceptedButtons: Qt.LeftButton
            onActiveChanged: active ? root.begin(point.position.x, point.position.y, point.pressure, (point.modifiers & Qt.AltModifier) !== 0)
                                    : root.end()
            onPointChanged: if (active) root.follow(point.position.x, point.position.y, point.pressure)
        }
        HoverHandler {
            cursorShape: Qt.BlankCursor
            onPointChanged: if (!pointer.active) root.hover(point.position.x, point.position.y)
        }
    }

    Shape {
        anchors.fill: parent
        visible: root.trail.length > 1
        opacity: Theme.disabledOpacity
        ShapePath {
            strokeColor: root.erasing ? Theme.text : Theme.accent
            strokeWidth: Math.max(1, root.look.size * root.stage.canvasScale)
            fillColor: Theme.transparent
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathPolyline { path: root.trail }
        }
    }
    component Ring: Item {
        id: ring
        property real size: Math.max(Theme.space1, root.look.size * root.stage.canvasScale)
        // light in dark, so that it is seen on every picture
        Repeater {
            model: 2
            Rectangle {
                required property int index
                anchors.centerIn: parent
                width: ring.size + index * 2 * Theme.borderWidth
                height: width
                radius: width / 2
                color: Theme.transparent
                border.width: Theme.borderWidth
                border.color: index === 0 ? Theme.text : Theme.stage
            }
        }
    }
    Ring { x: root.at.x; y: root.at.y }
    Ring { // where a repair takes from
        visible: root.repairs && (root.brush.away !== null || root.brush.source !== null)
        readonly property var away: root.repairs ? root.brush.away : null
        readonly property var source: root.repairs ? root.brush.source : null
        size: Theme.space3
        x: away ? root.at.x + away[0] * root.stage.canvasScale : source ? root.stage.stageX(source[0]) : 0
        y: away ? root.at.y + away[1] * root.stage.canvasScale : source ? root.stage.stageY(source[1]) : 0
    }
}
