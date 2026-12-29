import QtQuick

// Cropping a picture on the picture: its edges and corners are dragged, the inside moves the crop, and what
// is cut off stays visible, darkened. It lies in a GraphicOverlay (`stage`), which maps the picture and runs
// the actions; the session decides what a crop becomes.
// Properties: crop (the session's `graphic.crop`), stage, ratio (width by height of the shape, 0: any),
//   levelling (a drag draws the line that should be level). Signal: levelled() after such a line.
// Keys: the arrows move the crop, with Shift further; with Alt they move its lower right corner. Enter and
//   Esc end it.
FocusScope {
    id: root
    required property var stage
    property var crop: null
    property real ratio: 0
    property bool levelling: false
    signal levelled
    readonly property var now: crop || ({ left: 0, top: 0, right: 0, bottom: 0, size: [0, 0], frame: { x: 0, y: 0, width: 1, height: 1, rotation: 0 } })

    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Crop, %1 by %2 pixels are left").arg(now.size[0]).arg(now.size[1])
    // hidden, it must not keep the keyboard from the canvas
    onVisibleChanged: visible ? forceActiveFocus() : focus = false

    function change(sides) {
        if (ratio > 0)
            sides.ratio = ratio
        stage.run("crop_photo", sides)
    }
    // The whole crop by parts of the picture, no further than the picture goes.
    function move(from, dx, dy) {
        dx = Math.max(-from.left, Math.min(from.right, dx))
        dy = Math.max(-from.top, Math.min(from.bottom, dy))
        stage.run("crop_photo", { left: from.left + dx, right: from.right - dx, top: from.top + dy, bottom: from.bottom - dy })
    }
    Keys.onPressed: event => {
        var step = (event.modifiers & Qt.ShiftModifier) ? 0.1 : 0.01
        var dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0
        var dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0
        if (event.key === Qt.Key_Escape || event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
            stage.run("close_crop", {})
        else if (dx === 0 && dy === 0)
            return
        else if (event.modifiers & Qt.AltModifier)
            change(dx !== 0 ? { right: now.right - dx } : { bottom: now.bottom - dy })
        else
            move(now, dx, dy)
        event.accepted = true
    }

    // nothing under it is picked while a picture is cropped
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; onPressed: root.forceActiveFocus() }

    Item {
        id: frame
        width: root.now.frame.width * root.stage.canvasScale
        height: root.now.frame.height * root.stage.canvasScale
        x: root.stage.stageX(root.now.frame.x) - width / 2
        y: root.stage.stageY(root.now.frame.y) - height / 2
        rotation: root.now.frame.rotation
        readonly property real atLeft: root.now.left * width
        readonly property real atTop: root.now.top * height
        readonly property real atRight: width - root.now.right * width
        readonly property real atBottom: height - root.now.bottom * height

        component Shade: Rectangle { color: Theme.scrim }
        Shade { width: frame.width; height: frame.atTop }
        Shade { y: frame.atBottom; width: frame.width; height: frame.height - frame.atBottom }
        Shade { y: frame.atTop; width: frame.atLeft; height: frame.atBottom - frame.atTop }
        Shade { x: frame.atRight; y: frame.atTop; width: frame.width - frame.atRight; height: frame.atBottom - frame.atTop }
        Rectangle {
            id: kept
            x: frame.atLeft
            y: frame.atTop
            width: frame.atRight - frame.atLeft
            height: frame.atBottom - frame.atTop
            color: Theme.transparent
            border.width: root.activeFocus ? Theme.focusWidth : Theme.borderWidth
            border.color: root.activeFocus ? Theme.accent : Theme.text
            Repeater { // thirds
                model: 4
                Rectangle {
                    required property int index
                    readonly property bool upright: index < 2
                    readonly property real part: (index % 2 + 1) / 3
                    x: upright ? kept.width * part : 0
                    y: upright ? 0 : kept.height * part
                    width: upright ? Theme.borderWidth : kept.width
                    height: upright ? kept.height : Theme.borderWidth
                    color: Theme.safeArea
                }
            }
        }

        component DragArea: MouseArea {
            id: drag
            property point from: Qt.point(0, 0)
            property var start: null
            signal went(real dx, real dy) // in parts of the picture
            preventStealing: true
            onPressed: mouse => {
                root.forceActiveFocus()
                from = mapToItem(frame, mouse.x, mouse.y)
                start = root.now
            }
            onPositionChanged: mouse => {
                if (start === null)
                    return
                var p = mapToItem(frame, mouse.x, mouse.y)
                went((p.x - from.x) / frame.width, (p.y - from.y) / frame.height)
            }
            onReleased: start = null
            onCanceled: start = null
        }
        DragArea {
            x: frame.atLeft
            y: frame.atTop
            width: frame.atRight - frame.atLeft
            height: frame.atBottom - frame.atTop
            enabled: !root.levelling
            cursorShape: Qt.SizeAllCursor
            onWent: (dx, dy) => root.move(start, dx, dy)
        }
        Repeater {
            model: [[-1, 0], [1, 0], [0, -1], [0, 1], [-1, -1], [1, -1], [-1, 1], [1, 1]]
            delegate: Item {
                id: grip
                required property var modelData
                readonly property int across: modelData[0]
                readonly property int down: modelData[1]
                readonly property bool corner: across !== 0 && down !== 0
                readonly property real reach: Theme.touch ? Theme.hitMinTouch : Theme.space5
                visible: !root.levelling
                width: across !== 0 ? reach : Math.max(0, frame.atRight - frame.atLeft - reach)
                height: down !== 0 ? reach : Math.max(0, frame.atBottom - frame.atTop - reach)
                x: (across < 0 ? frame.atLeft : across > 0 ? frame.atRight : (frame.atLeft + frame.atRight) / 2) - width / 2
                y: (down < 0 ? frame.atTop : down > 0 ? frame.atBottom : (frame.atTop + frame.atBottom) / 2) - height / 2
                Rectangle {
                    anchors.centerIn: parent
                    width: grip.corner ? Theme.space3 : grip.across !== 0 ? Theme.space1 : Theme.space5
                    height: grip.corner ? Theme.space3 : grip.down !== 0 ? Theme.space1 : Theme.space5
                    radius: grip.corner ? Theme.radiusSmall : height / 2
                    color: Theme.text
                    border.width: Theme.borderWidth
                    border.color: Theme.stage
                }
                DragArea {
                    anchors.fill: parent
                    cursorShape: !grip.corner ? (grip.across !== 0 ? Qt.SizeHorCursor : Qt.SizeVerCursor)
                                 : grip.across === grip.down ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
                    onWent: (dx, dy) => {
                        var sides = {}
                        if (grip.across < 0) sides.left = start.left + dx
                        if (grip.across > 0) sides.right = start.right - dx
                        if (grip.down < 0) sides.top = start.top + dy
                        if (grip.down > 0) sides.bottom = start.bottom - dy
                        root.change(sides)
                    }
                }
            }
        }
    }

    // the line that should be level
    MouseArea {
        id: level
        anchors.fill: parent
        visible: root.levelling
        cursorShape: Qt.CrossCursor
        property point from: Qt.point(0, 0)
        property point to: Qt.point(0, 0)
        onPressed: mouse => from = to = Qt.point(mouse.x, mouse.y)
        onPositionChanged: mouse => to = Qt.point(mouse.x, mouse.y)
        onReleased: mouse => {
            var a = root.stage.toCanvas(from.x, from.y), b = root.stage.toCanvas(mouse.x, mouse.y)
            if (root.stage.run("level_photo", { x: a.x, y: a.y, x2: b.x, y2: b.y }).ok)
                root.levelled()
        }
        Rectangle {
            visible: level.pressed
            x: level.from.x
            y: level.from.y - height / 2
            width: Math.hypot(level.to.x - level.from.x, level.to.y - level.from.y)
            height: Theme.focusWidth
            transformOrigin: Item.Left
            rotation: Math.atan2(level.to.y - level.from.y, level.to.x - level.from.x) * 180 / Math.PI
            color: Theme.accent
        }
    }
}
