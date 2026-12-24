import QtQuick

// A pointer surface that reports positions in its own coordinates on press and while dragging
// (mouse or touch). Used by every 2-D control (color square, curve editor, wheel, scrub bars).
// Signals: positioned(x, y), released(), doubleTapped(x, y). Property: active (pressed).
// A PointHandler follows the pointer without a drag threshold, so no distance is lost between the
// press and the point where a drag would be recognised.
Item {
    id: root
    readonly property bool active: track.active
    readonly property int modifiers: track.point.modifiers
    property alias cursor: hover.cursorShape
    property alias hovered: hover.hovered
    signal positioned(real x, real y)
    signal released
    signal doubleTapped(real x, real y)
    property real _lastX: NaN
    property real _lastY: NaN

    HoverHandler { id: hover }
    PointHandler {
        id: track
        function report() {
            var x = point.position.x, y = point.position.y
            if (x === root._lastX && y === root._lastY)
                return
            root._lastX = x
            root._lastY = y
            root.positioned(x, y)
        }
        onActiveChanged: {
            if (active) {
                report()
            } else {
                root._lastX = NaN
                root._lastY = NaN
                root.released()
            }
        }
        onPointChanged: if (active) report()
    }
    TapHandler {
        onDoubleTapped: eventPoint => root.doubleTapped(eventPoint.position.x, eventPoint.position.y)
    }
}
