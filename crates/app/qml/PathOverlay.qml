import QtQuick
import QtQuick.Shapes

// The points of one path over the picture: choosing, dragging, and pulling handles. It lies in a
// GraphicOverlay (`stage`), which maps the picture, runs the actions and shows the guides.
// Properties: points (the session's `graphic.points`), stage.
// A point is dragged; with Alt handles are pulled out of it, or a handle is moved without the other one.
// Shift keeps to steps of 45 degrees. A double click on the line adds a point there, on a point makes it
// smooth or a corner, and beside the line it leaves. On touch what the keys do is in the menu of a long press.
Item {
    id: root
    required property var stage
    property var points: null
    readonly property var dots: points ? points.dots : []
    readonly property real reach: (Theme.touch ? Theme.hitMinTouch / 2 : Theme.space2) / stage.canvasScale

    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Points of the path: %1, %2 chosen").arg(dots.length).arg(points ? points.chosen : 0)

    function menuAt(x, y) {
        var p = mapToItem(null, x, y)
        menu.popupAt(p.x, p.y)
    }
    PopupMenu {
        id: menu
        name: qsTr("Points")
        model: PointWays.of(root.points).map(function (way) { return Object.assign({}, way, { checked: way.checked ? true : undefined }) })
        onTriggered: (index, entry) => root.stage.changePoints(entry.how)
    }

    Shape { // the line, at one width at every zoom
        x: root.stage.originX
        y: root.stage.originY
        ShapePath {
            strokeColor: Theme.accent
            strokeWidth: Theme.borderWidth
            fillColor: Theme.transparent
            scale: Qt.size(root.stage.canvasScale, root.stage.canvasScale)
            PathSvg { path: root.points ? root.points.outline : "" }
        }
    }
    Repeater {
        model: root.points ? root.points.arms : []
        delegate: Item {
            id: arm
            required property var modelData
            readonly property real fromX: root.stage.stageX(modelData.from[0])
            readonly property real fromY: root.stage.stageY(modelData.from[1])
            readonly property real toX: root.stage.stageX(modelData.at[0])
            readonly property real toY: root.stage.stageY(modelData.at[1])
            Rectangle {
                x: arm.fromX
                y: arm.fromY
                width: Math.hypot(arm.toX - arm.fromX, arm.toY - arm.fromY)
                height: Theme.borderWidth
                transformOrigin: Item.Left
                rotation: Math.atan2(arm.toY - arm.fromY, arm.toX - arm.fromX) * 180 / Math.PI
                color: Theme.accent
            }
            Rectangle {
                width: Theme.touch ? Theme.space3 : Theme.space2
                height: width
                radius: width / 2
                x: arm.toX - width / 2
                y: arm.toY - height / 2
                color: Theme.accent
                border.width: Theme.borderWidth
                border.color: Theme.stage
            }
        }
    }
    // Thousands of points are two shapes, not thousands of items. Squares are corners, circles smooth.
    component Dots: ShapePath {
        property bool chosen: false
        strokeColor: chosen ? Theme.text : Theme.accent
        strokeWidth: Theme.borderWidth
        fillColor: chosen ? Theme.accent : Theme.text
        PathSvg {
            path: {
                var half = (Theme.touch ? Theme.space3 : Theme.space2) / 2, data = []
                for (var i = 0; i < root.dots.length; i++) {
                    var dot = root.dots[i]
                    if ((dot[3] === 1) !== chosen)
                        continue
                    var x = root.stage.stageX(dot[0]), y = root.stage.stageY(dot[1])
                    if (x < -half || y < -half || x > root.width + half || y > root.height + half)
                        continue
                    if (dot[2] === 0)
                        data.push("M", x - half, " ", y - half, "h", 2 * half, "v", 2 * half, "h", -2 * half, "z")
                    else
                        data.push("M", x - half, " ", y, "a", half, " ", half, " 0 1 0 ", 2 * half, " 0a", half, " ", half, " 0 1 0 ", -2 * half, " 0z")
                }
                return data.join("")
            }
        }
    }
    Shape {
        anchors.fill: parent
        Dots { chosen: false }
        Dots { chosen: true }
    }
    MouseArea {
        id: pad
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        property point from: Qt.point(0, 0)
        property point to: Qt.point(0, 0)
        property point last: Qt.point(-1, -1) // of the press before
        property string found: ""
        property string doing: ""
        property string side: ""
        readonly property bool far: Math.abs(to.x - from.x) + Math.abs(to.y - from.y) > Theme.space1
        onPressed: mouse => {
            root.stage.forceActiveFocus()
            last = from
            from = to = Qt.point(mouse.x, mouse.y)
            var p = root.stage.toCanvas(mouse.x, mouse.y)
            var hit = root.stage.run("pick_point", { x: p.x, y: p.y, reach: root.reach, add: (mouse.modifiers & Qt.ShiftModifier) !== 0 })
            found = hit.ok && hit.data.found ? hit.data.found : ""
            side = found === "handle" ? hit.data.side : ""
            doing = found === "handle" || found === "point" ? "press" : "area"
            if (mouse.button === Qt.RightButton) {
                doing = ""
                root.menuAt(mouse.x, mouse.y)
            }
        }
        onPositionChanged: mouse => {
            to = Qt.point(mouse.x, mouse.y)
            if (doing === "press" && far) {
                doing = "drag"
                // Alt on a point pulls new handles out of it.
                var pull = found === "point" && (mouse.modifiers & Qt.AltModifier) !== 0
                root.stage.beginPoints(found === "handle" || pull ? "handle" : "points", side, from.x, from.y)
            }
            if (doing === "drag")
                root.stage.goOn(mouse.x, mouse.y, mouse.modifiers)
        }
        onReleased: mouse => {
            var now = doing
            doing = ""
            if (now === "drag") {
                root.stage.finishDrag()
            } else if (now === "area" && far) {
                var a = root.stage.toCanvas(from.x, from.y), b = root.stage.toCanvas(mouse.x, mouse.y)
                root.stage.run("pick_points", { x: a.x, y: a.y, x2: b.x, y2: b.y, add: (mouse.modifiers & Qt.ShiftModifier) !== 0 })
            }
        }
        onCanceled: { doing = ""; root.stage.finishDrag() }
        onDoubleClicked: mouse => {
            // two quick drags with a finger are no double click
            if (mouse.button !== Qt.LeftButton || Math.abs(from.x - last.x) + Math.abs(from.y - last.y) > Theme.space4)
                return
            doing = ""
            var p = root.stage.toCanvas(mouse.x, mouse.y)
            if (found === "line")
                root.stage.run("add_point", { x: p.x, y: p.y, reach: root.reach })
            else if (found === "point")
                root.stage.changePoints(root.points.kind === "corner" ? "smooth" : "corner")
            else if (found === "")
                root.stage.run("close_points", {})
        }
        onPressAndHold: mouse => {
            if (Theme.touch && doing === "press" && found === "point") {
                doing = ""
                root.menuAt(mouse.x, mouse.y)
            }
        }
    }
    Rectangle {
        visible: pad.pressed && pad.doing === "area" && pad.far
        x: Math.min(pad.from.x, pad.to.x)
        y: Math.min(pad.from.y, pad.to.y)
        width: Math.abs(pad.to.x - pad.from.x)
        height: Math.abs(pad.to.y - pad.from.y)
        color: Theme.selectedFill
        opacity: 0.4
        border.width: Theme.borderWidth
        border.color: Theme.accent
    }
}
