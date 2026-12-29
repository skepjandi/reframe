import QtQuick
import QtQuick.Shapes

// Marking a part of a picture that a model fills: a frame, a line around it, or a brush. It lies in a
// GraphicOverlay (`stage`).
// Properties: mark (the session's `graphic.mark`), stage, marking ({ with, size (in canvas pixels), erase }).
// Keys: the arrows move the mark, with Shift further. Space begins and ends a frame, a line or a stroke.
//   Backspace takes the last one back, Esc ends it. Alt takes away.
FocusScope {
    id: root
    required property var stage
    property var mark: null
    property var marking: ({ "with": "frame", size: 60, erase: false })
    property point at: Qt.point(width / 2, height / 2)
    property var way: [] // where the pointer went, in pixels of the stage
    property bool held: false
    readonly property bool frame: marking["with"] === "frame"

    Accessible.role: Accessible.Canvas
    Accessible.name: qsTr("Mark a part of the picture")
    onVisibleChanged: {
        way = []
        held = false
        if (visible)
            forceActiveFocus()
        else
            focus = false // hidden, it must not keep the keyboard from the canvas
    }
    function begin(x, y) {
        forceActiveFocus()
        at = Qt.point(x, y)
        way = [Qt.point(x, y)] // `at` itself would move along
        held = true
    }
    function go(x, y) {
        at = Qt.point(x, y)
        if (!held)
            return
        var last = way[way.length - 1]
        if (frame)
            way = [way[0], Qt.point(x, y)]
        else if (Math.abs(last.x - x) + Math.abs(last.y - y) >= Theme.borderWidth * 2)
            way = way.concat([Qt.point(x, y)])
    }
    function end(alternate) {
        if (!held)
            return
        held = false
        var points = way.map(function (own) { var p = root.stage.toCanvas(own.x, own.y); return [p.x, p.y] })
        way = []
        if (marking["with"] === "brush" || points.length > 1)
            stage.run("mark", { "with": marking["with"], points: points, size: marking.size, erase: marking.erase !== alternate })
    }
    Keys.onPressed: event => {
        var step = (event.modifiers & Qt.ShiftModifier) ? Theme.space5 : Theme.space1
        var dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0
        var dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0
        if (event.key === Qt.Key_Escape)
            stage.run("close_mark", {})
        else if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            if (held)
                end((event.modifiers & Qt.AltModifier) !== 0)
            else
                begin(at.x, at.y)
        } else if (event.key === Qt.Key_Backspace)
            stage.run("mark_back", {})
        else if (dx !== 0 || dy !== 0)
            go(Format.clamp(at.x + dx, 0, width), Format.clamp(at.y + dy, 0, height))
        else
            return
        event.accepted = true
    }
    MouseArea {
        anchors.fill: parent
        preventStealing: true
        cursorShape: Qt.CrossCursor
        onPressed: mouse => root.begin(mouse.x, mouse.y)
        onPositionChanged: mouse => root.go(mouse.x, mouse.y)
        onReleased: mouse => root.end((mouse.modifiers & Qt.AltModifier) !== 0)
        onCanceled: {
            root.held = false
            root.way = []
        }
    }
    function line(points) {
        var out = []
        for (var i = 0; i + 1 < points.length; i += 2)
            out.push(Qt.point(stage.stageX(points[i]), stage.stageY(points[i + 1])))
        return out
    }
    Repeater {
        model: root.mark ? root.mark.strokes : []
        Shape {
            id: own
            required property var modelData
            readonly property color tone: modelData.erase ? Theme.stage : Theme.accent
            readonly property var points: root.line(modelData.points)
            anchors.fill: parent
            opacity: Theme.disabledOpacity
            ShapePath {
                strokeColor: own.tone
                strokeWidth: own.modelData.area ? Theme.focusWidth : Math.max(Theme.borderWidth, own.modelData.size * root.stage.canvasScale)
                fillColor: own.modelData.area ? own.tone : Theme.transparent
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                // a dot is a line of no length
                PathPolyline { path: own.points.length === 1 ? [own.points[0], own.points[0]] : own.points }
            }
        }
    }
    Shape { // what is being drawn
        anchors.fill: parent
        visible: root.held && root.way.length > 0
        ShapePath {
            strokeColor: root.marking.erase ? Theme.danger : Theme.accent
            strokeWidth: root.marking["with"] === "brush" ? Math.max(Theme.borderWidth, root.marking.size * root.stage.canvasScale) : Theme.focusWidth
            fillColor: Theme.transparent
            capStyle: ShapePath.RoundCap
            joinStyle: ShapePath.RoundJoin
            PathPolyline {
                path: root.way.length === 0 ? [] : root.frame && root.way.length > 1
                      ? [root.way[0], Qt.point(root.way[1].x, root.way[0].y), root.way[1], Qt.point(root.way[0].x, root.way[1].y), root.way[0]]
                      : root.way.length === 1 ? [root.way[0], root.way[0]] : root.way
            }
        }
    }
    Icon { // where the keys are
        visible: root.activeFocus && !root.held
        x: root.at.x - width / 2
        y: root.at.y - height / 2
        name: "crosshair"
        size: Theme.iconSizeSmall
        color: Theme.text
    }
}
