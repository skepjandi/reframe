import QtQuick

// A gradient over the picture: its start, its end and its colours are dragged. It lies in a GraphicOverlay
// (`stage`), which maps the picture and runs the actions. The same is done with the keyboard in the list of
// colours in the Draw panel.
// Properties: gradient (one of the session's `graphic.gradients`), stage. A double click on the line adds a
// colour there.
Item {
    id: root
    required property var stage
    property var gradient: null
    readonly property var from: gradient ? gradient.from : [0, 0]
    readonly property var to: gradient ? gradient.to : [0, 0]
    readonly property real fromX: stage.stageX(from[0])
    readonly property real fromY: stage.stageY(from[1])
    readonly property real wide: stage.stageX(to[0]) - fromX
    readonly property real high: stage.stageY(to[1]) - fromY

    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Gradient on the picture")

    function change(how, index, x, y) {
        var p = stage.toCanvas(x, y)
        stage.run("edit_gradient", { path: gradient.path, how: how, index: index, x: p.x, y: p.y })
    }

    Item { // the line
        x: root.fromX
        y: root.fromY - height / 2
        width: Math.hypot(root.wide, root.high)
        height: Theme.touch ? Theme.hitMinTouch : Theme.space4
        transformOrigin: Item.Left
        rotation: Math.atan2(root.high, root.wide) * 180 / Math.PI
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: 3 * Theme.borderWidth
            color: Theme.text
            border.width: Theme.borderWidth
            border.color: Theme.stage
        }
        MouseArea {
            anchors.fill: parent
            enabled: root.gradient !== null && root.gradient.kind !== "angular"
            onDoubleClicked: mouse => {
                var p = mapToItem(root, mouse.x, mouse.y)
                root.change("add", 0, p.x, p.y)
            }
        }
    }
    component Grip: Item {
        id: grip
        property var place: [0, 0]
        property string how: ""
        property int index: 0
        property real size: Theme.space3
        property alias look: face
        width: Theme.touch ? Theme.hitMinTouch : Theme.space5
        height: width
        x: root.stage.stageX(place[0]) - width / 2
        y: root.stage.stageY(place[1]) - height / 2
        Accessible.role: Accessible.Slider
        Rectangle {
            id: face
            anchors.centerIn: parent
            width: grip.size
            height: width
            radius: width / 2
            color: Theme.text
            border.width: Theme.focusWidth
            border.color: pad.containsMouse || pad.pressed ? Theme.accent : Theme.stage
        }
        MouseArea { // not a passive handler: what lies under it must not be picked
            id: pad
            anchors.fill: parent
            hoverEnabled: true
            preventStealing: true
            cursorShape: Qt.PointingHandCursor
            property point from: Qt.point(0, 0)
            property bool moved: false
            onPressed: mouse => {
                from = mapToItem(root, mouse.x, mouse.y)
                moved = false
                root.stage.run("begin_gesture", {})
            }
            // The handle moves under the pointer, so only its place on the stage counts.
            onPositionChanged: mouse => {
                if (!pressed)
                    return
                var p = mapToItem(root, mouse.x, mouse.y)
                moved = moved || Math.abs(p.x - from.x) + Math.abs(p.y - from.y) > Theme.borderWidth
                if (moved)
                    root.change(grip.how, grip.index, p.x, p.y)
            }
            onReleased: root.stage.run("end_gesture", {})
            onCanceled: root.stage.run("end_gesture", {})
        }
    }
    // The ends lie beyond the first and last colour, which are often in the same place.
    Grip {
        how: "start"
        place: root.from
        size: Theme.space4
        Accessible.name: root.gradient && root.gradient.kind === "linear" ? qsTr("Start of the gradient") : qsTr("Middle of the gradient")
        look.radius: Theme.radiusSmall
    }
    Grip {
        how: "end"
        place: root.to
        size: Theme.space4
        Accessible.name: root.gradient && root.gradient.kind === "angular" ? qsTr("Where the gradient begins") : qsTr("End of the gradient")
        look.radius: Theme.radiusSmall
    }
    Repeater {
        model: root.gradient ? root.gradient.stops.length : 0
        delegate: Grip {
            required property int modelData
            readonly property var stop: root.gradient.stops[modelData] || ({ at: 0, color: "", place: [0, 0] })
            // Beside the line, so that the ends stay free.
            readonly property real reach: Math.max(1, Math.hypot(root.wide, root.high))
            how: "stop"
            index: modelData
            place: stop.place
            size: Theme.space3
            transform: Translate {
                x: -root.high / reach * Theme.space5
                y: root.wide / reach * Theme.space5
            }
            look.color: Format.projectColor(stop.color, Theme.text)
            Accessible.name: qsTr("Colour %1 of the gradient, at %2%").arg(modelData + 1).arg(Math.round(stop.at * 100))
        }
    }
}
