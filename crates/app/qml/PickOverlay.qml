import QtQuick
import QtQuick.Shapes

// Choosing a thing in a picture: a press says where it is, one with Alt (or while `away` is on) what does not
// belong to it, and a drag draws a frame around it. It lies in a GraphicOverlay (`stage`).
// Properties: pick (the session's `graphic.pick`), stage, away.
// Keys: the arrows move the mark, with Shift further, Space says that the thing is there, with Alt that it is
//   not. Backspace takes the last place back, Esc ends it.
FocusScope {
    id: root
    required property var stage
    property var pick: null
    property bool away: false
    property point at: Qt.point(width / 2, height / 2)
    property var from: null // where a press began
    readonly property bool framing: from !== null && Math.max(Math.abs(at.x - from.x), Math.abs(at.y - from.y)) > Theme.space2

    Accessible.role: Accessible.Canvas
    Accessible.name: qsTr("Choose a thing in the picture")
    onVisibleChanged: {
        from = null
        if (visible)
            forceActiveFocus()
        else
            focus = false // hidden, it must not keep the keyboard from the canvas
    }
    function say(x, y, not) {
        var p = stage.toCanvas(x, y)
        stage.run("pick_at", { x: p.x, y: p.y, away: not })
    }
    function begin(x, y) {
        forceActiveFocus()
        at = Qt.point(x, y)
        from = at
    }
    function end(alternate) {
        if (from === null)
            return
        if (framing) {
            var a = stage.toCanvas(from.x, from.y), b = stage.toCanvas(at.x, at.y)
            stage.run("pick_in", { x: a.x, y: a.y, to_x: b.x, to_y: b.y })
        } else
            say(at.x, at.y, away || alternate)
        from = null
    }

    Keys.onPressed: event => {
        var step = (event.modifiers & Qt.ShiftModifier) ? Theme.space5 : Theme.space1
        var dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0
        var dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0
        if (event.key === Qt.Key_Escape)
            stage.run("close_pick", {})
        else if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
            say(at.x, at.y, away || (event.modifiers & Qt.AltModifier) !== 0)
        else if (event.key === Qt.Key_Backspace)
            stage.run("pick_back", {})
        else if (dx !== 0 || dy !== 0)
            at = Qt.point(Format.clamp(at.x + dx, 0, width), Format.clamp(at.y + dy, 0, height))
        else
            return
        event.accepted = true
    }

    MouseArea {
        anchors.fill: parent
        preventStealing: true
        cursorShape: Qt.CrossCursor
        onPressed: mouse => root.begin(mouse.x, mouse.y)
        onPositionChanged: mouse => root.at = Qt.point(mouse.x, mouse.y)
        onReleased: mouse => root.end((mouse.modifiers & Qt.AltModifier) !== 0)
        onCanceled: root.from = null
    }

    // light in dark, so that it is seen on every picture
    readonly property var paths: (pick ? pick.outlines : []).map(function (own) {
        var line = []
        for (var i = 0; i + 1 < own.length; i += 2)
            line.push(Qt.point(stage.stageX(own[i]), stage.stageY(own[i + 1])))
        return line
    })
    Shape {
        anchors.fill: parent
        visible: root.paths.length > 0
        opacity: Theme.disabledOpacity
        ShapePath {
            strokeColor: Theme.transparent
            fillColor: Theme.accent
            fillRule: ShapePath.OddEvenFill
            PathMultiline { paths: root.paths }
        }
    }
    Repeater {
        model: 2
        Shape {
            id: line
            required property int index
            anchors.fill: parent
            visible: root.paths.length > 0
            ShapePath {
                strokeColor: line.index === 0 ? Theme.stage : Theme.text
                strokeWidth: line.index === 0 ? Theme.focusWidth + 2 * Theme.borderWidth : Theme.borderWidth
                fillColor: Theme.transparent
                PathMultiline { paths: root.paths }
            }
        }
    }
    Repeater {
        model: root.pick ? root.pick.points : []
        Rectangle {
            required property var modelData
            width: Theme.iconSizeSmall
            height: width
            radius: width / 2
            x: root.stage.stageX(modelData.x) - width / 2
            y: root.stage.stageY(modelData.y) - height / 2
            color: modelData.away ? Theme.danger : Theme.accent
            border.width: Theme.borderWidth
            border.color: Theme.text
            Icon {
                anchors.centerIn: parent
                size: parent.width * 0.7
                name: modelData.away ? "minus" : "plus"
                color: Theme.textOnAccent
            }
        }
    }
    Rectangle { // the frame that is being drawn
        visible: root.framing
        x: root.from !== null ? Math.min(root.from.x, root.at.x) : 0
        y: root.from !== null ? Math.min(root.from.y, root.at.y) : 0
        width: root.from !== null ? Math.abs(root.at.x - root.from.x) : 0
        height: root.from !== null ? Math.abs(root.at.y - root.from.y) : 0
        color: Theme.transparent
        border.width: Theme.focusWidth
        border.color: Theme.accent
    }
    Icon { // where the keys are
        visible: root.activeFocus && root.from === null
        x: root.at.x - width / 2
        y: root.at.y - height / 2
        name: "crosshair"
        size: Theme.iconSizeSmall
        color: Theme.text
    }
}
