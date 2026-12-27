import QtQuick
import QtQuick.Controls
import QtQuick.Shapes

// Working inside of a graphic on the picture: picking, a selection box with handles, guides, drawing
// tools, the pen and typing in place. It covers the whole stage; `canvasScale`, `originX` and
// `originY` map canvas pixels to it. All decisions are the session's: `run(action, args)` runs one and
// returns its result.
// Properties: graphic (the inspector's `graphic`, or null), run, tool ("select" or something to draw),
//   picture (asset id for the image tool), menu (entries of the selection's menu), showPivot, gradient.
// Signals: toolDone() after something was drawn, menuPicked(entry).
// Keys: arrows move by 1 (Shift 10), Tab and Shift+Tab go to the next one, Enter goes into a group or
//   a text or shows the points of a path, Esc comes out, Delete deletes, [ and ] change the order (with Shift all the way), Ctrl with
//   A, C, X, V, D, G selects all, copies, cuts, pastes, duplicates and groups (Shift+G ungroups),
//   Ctrl+Alt with C and V copies a style.
FocusScope {
    id: root
    // It lies on the picture.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property var graphic: null
    property var run: function (action, args) { return ({ ok: false, data: ({}) }) }
    property real canvasScale: 1
    property real originX: 0
    property real originY: 0
    property string tool: "select"
    property var picture: null
    property var menu: []
    property var gradient: null // the one that is changed on the picture
    property real cropRatio: 0 // of the shape a crop keeps to, 0: any
    property bool levelling: false
    property int photoPart: -1 // the changed part of a photo whose handles are shown
    signal levelled
    property var brushLook: ({ size: 60, softness: 0.5, strength: 1, erase: false, color: "" })
    property bool takingFrom: false // the next press says where a repair takes from
    signal brushLookPicked(var look)
    property bool pickAway: false // a press says what does not belong to the thing
    property var marking: ({ "with": "frame", size: 60, erase: false }) // how a part is marked for a model
    property var extend: null // how far the edges of a picture are pulled out, or null
    signal extendPicked(var sides)
    signal taken
    property bool showPivot: false // it covers the middle, so only when asked for
    property var guides: []
    property var pen: []
    property bool typing: false
    signal toolDone
    signal menuPicked(var entry)

    property real grid: 0 // a drag catches on it, in canvas pixels
    readonly property var boxes: graphic ? graphic.boxes : []
    readonly property var single: boxes.length === 1 ? boxes[0] : null
    readonly property var box: single || (graphic ? graphic.around : null)
    readonly property bool selecting: tool === "select"
    readonly property bool penning: tool === "pen"
    // how near is near, in canvas pixels
    readonly property real reach: (Theme.touch ? Theme.space4 : Theme.space2) / canvasScale
    readonly property real catching: Theme.space2 / canvasScale

    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Graphic on the picture")
    activeFocusOnTab: true

    function toCanvas(x, y) {
        return { x: (x - originX) / canvasScale, y: (y - originY) / canvasScale }
    }
    function stageX(x) { return originX + x * canvasScale }
    function stageY(y) { return originY + y * canvasScale }

    // ---- dragging: from any handle or the body
    property bool dragging: false
    function beginPoints(grip, side, x, y) {
        var p = toCanvas(x, y), args = { grip: grip, x: p.x, y: p.y }
        if (side !== "")
            args.side = side
        dragging = run("start_drag", args).ok === true
    }
    function changePoints(how) {
        return run("edit_points", { how: how, within: 1 / canvasScale })
    }
    function beginDrag(grip, x, y, sideX, sideY) {
        var p = toCanvas(x, y)
        dragging = run("start_drag", { grip: grip, x: p.x, y: p.y, side_x: sideX || 0, side_y: sideY || 0 }).ok === true
    }
    function goOn(x, y, modifiers) {
        if (!dragging)
            return
        var p = toCanvas(x, y)
        var result = run("drag_to", {
            x: p.x, y: p.y,
            uniform: (modifiers & Qt.ShiftModifier) !== 0,
            centered: (modifiers & Qt.AltModifier) !== 0,
            snap: (modifiers & (Qt.ControlModifier | Qt.MetaModifier)) ? 0 : catching,
            grid: grid
        })
        guides = result.ok ? result.data.guides : []
    }
    function finishDrag() {
        if (dragging)
            run("end_drag", {})
        dragging = false
        guides = []
    }

    function edit() {
        if (graphic && graphic.words) {
            typing = true
            editor.begin()
        }
    }
    function endPen(closed) {
        var points = pen
        pen = []
        if (points.length > 1)
            run("draw_path", { points: points, closed: closed, from: penFrom })
        penFrom = null
        toolDone()
    }
    property var penFrom: null // the end of a path that the pen goes on from
    onToolChanged: { pen = []; penFrom = null; typing = false }
    onVisibleChanged: if (!visible) { typing = false; pen = [] }

    Keys.onPressed: event => {
        var ctrl = (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) !== 0
        var shift = (event.modifiers & Qt.ShiftModifier) !== 0
        var alt = (event.modifiers & Qt.AltModifier) !== 0
        var step = shift ? 10 : 1
        var how = ""
        if (ctrl) {
            if (event.key === Qt.Key_A) { run("select_nodes", { all: true }); event.accepted = true; return }
            else if (event.key === Qt.Key_C) how = alt ? "copy_style" : "copy"
            else if (event.key === Qt.Key_V) how = alt ? "paste_style" : "paste"
            else if (event.key === Qt.Key_X) how = "cut"
            else if (event.key === Qt.Key_D) how = "duplicate"
            else if (event.key === Qt.Key_G) how = shift ? "ungroup" : "group"
            else return
        } else if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace) {
            // with nothing selected it must not reach the timeline, which would delete the whole graphic
            if (boxes.length === 0) {
                event.accepted = true
                return
            }
            how = "delete"
        } else if (event.key === Qt.Key_BracketRight || event.key === Qt.Key_BraceRight) how = shift ? "front" : "forward"
        else if (event.key === Qt.Key_BracketLeft || event.key === Qt.Key_BraceLeft) how = shift ? "back" : "backward"
        if (how !== "") {
            run("arrange_nodes", { how: how })
            event.accepted = true
            return
        }
        var points = graphic ? graphic.points || null : null
        if (alt && points !== null) {
            // the handles of the chosen points: Alt the one after, with Shift the one before
            var dx = event.key === Qt.Key_Left ? -1 : event.key === Qt.Key_Right ? 1 : 0
            var dy = event.key === Qt.Key_Up ? -1 : event.key === Qt.Key_Down ? 1 : 0
            if (dx !== 0 || dy !== 0) {
                run("nudge_handle", { side: shift ? "before" : "after", dx: dx, dy: dy })
                event.accepted = true
            }
            return
        }
        if (alt) return
        if (event.key === Qt.Key_Escape) {
            if (pen.length > 0) endPen(false)
            else if (!selecting) toolDone()
            else run("leave_group", {})
        } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            if (pen.length > 0) endPen(false)
            else if (graphic && graphic.words) edit()
            else if (points !== null) return
            else if (graphic && graphic.can_open_points) run("open_points", {})
            else if (graphic && graphic.can_crop) run("open_crop", {})
            else if (box) run("pick_node", { x: box.x, y: box.y, reach: reach, enter: true })
        } else if (event.key === Qt.Key_Tab) run("step_node", {})
        else if (event.key === Qt.Key_Backtab) run("step_node", { back: true })
        else if (boxes.length === 0) return
        else if (event.key === Qt.Key_Left) run("nudge_nodes", { dx: -step, dy: 0 })
        else if (event.key === Qt.Key_Right) run("nudge_nodes", { dx: step, dy: 0 })
        else if (event.key === Qt.Key_Up) run("nudge_nodes", { dx: 0, dy: -step })
        else if (event.key === Qt.Key_Down) run("nudge_nodes", { dx: 0, dy: step })
        else return
        event.accepted = true
    }

    MouseArea {
        id: surface
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        hoverEnabled: root.penning
        cursorShape: root.selecting ? Qt.ArrowCursor : Qt.CrossCursor
        property point from: Qt.point(0, 0)
        property point to: Qt.point(0, 0)
        // "move" once the pointer went far enough, "area" or "draw" from the start
        property string doing: ""
        readonly property bool far: Math.abs(to.x - from.x) + Math.abs(to.y - from.y) > Theme.space1

        onPressed: mouse => {
            root.forceActiveFocus()
            root.typing = false
            from = to = Qt.point(mouse.x, mouse.y)
            var p = root.toCanvas(mouse.x, mouse.y)
            if (root.penning) {
                var first = root.pen[0]
                var end = root.run("pen_end", { x: p.x, y: p.y, reach: root.reach }).data
                end = end && end.end ? end : null
                if (!first && end !== null) {
                    root.penFrom = end.end
                    root.pen = [{ at: end.at }]
                    doing = "pen"
                    return
                }
                if (root.penFrom !== null && end !== null && end.end[0] === root.penFrom[0] && end.end[1] !== root.penFrom[1]) {
                    root.pen = root.pen.concat([{ at: end.at }])
                    root.endPen(true)
                    return
                }
                if (root.penFrom === null && root.pen.length > 2 && Math.abs(first.at[0] - p.x) + Math.abs(first.at[1] - p.y) < 2 * root.reach) {
                    root.endPen(true)
                    return
                }
                root.pen = root.pen.concat([{ at: [p.x, p.y] }])
                doing = "pen"
                return
            }
            if (!root.selecting) {
                doing = "draw"
                return
            }
            var add = (mouse.modifiers & Qt.ShiftModifier) !== 0
            var hit = root.run("pick_node", { x: p.x, y: p.y, reach: root.reach, add: add })
            if (mouse.button === Qt.RightButton) {
                doing = ""
                if (root.boxes.length > 0)
                    root.openMenu(mouse.x, mouse.y)
                return
            }
            doing = hit.ok && hit.data.node !== null ? "press" : "area"
        }
        onPositionChanged: mouse => {
            to = Qt.point(mouse.x, mouse.y)
            if (!pressed)
                return
            if (doing === "press" && far) {
                doing = "move"
                root.beginDrag("move", from.x, from.y)
            }
            if (doing === "move") {
                root.goOn(mouse.x, mouse.y, mouse.modifiers)
            } else if (doing === "pen" && far) {
                // pulled away from the point: its curve goes both ways
                var p = root.toCanvas(mouse.x, mouse.y)
                var points = root.pen.slice()
                var at = points[points.length - 1].at
                points[points.length - 1] = { at: at, after: [p.x, p.y], before: [2 * at[0] - p.x, 2 * at[1] - p.y] }
                root.pen = points
            }
        }
        onReleased: mouse => {
            var a = root.toCanvas(from.x, from.y), b = root.toCanvas(mouse.x, mouse.y)
            var now = doing
            doing = ""
            if (now === "move") {
                root.finishDrag()
            } else if (now === "area" && far) {
                root.run("pick_nodes", { x: a.x, y: a.y, x2: b.x, y2: b.y, add: (mouse.modifiers & Qt.ShiftModifier) !== 0 })
            } else if (now === "draw") {
                var drawn = root.tool
                var made = root.run("draw_node", { tool: drawn, x: a.x, y: a.y, x2: far ? b.x : a.x, y2: far ? b.y : a.y,
                                                   uniform: (mouse.modifiers & Qt.ShiftModifier) !== 0, picture: root.picture })
                root.toolDone()
                if (made.ok && drawn === "text")
                    Qt.callLater(root.edit)
            }
        }
        onCanceled: { doing = ""; root.finishDrag() }
        onDoubleClicked: mouse => {
            if (root.penning) {
                root.endPen(false)
                return
            }
            if (!root.selecting || mouse.button !== Qt.LeftButton)
                return
            doing = ""
            var p = root.toCanvas(mouse.x, mouse.y)
            var hit = root.run("pick_node", { x: p.x, y: p.y, reach: root.reach, enter: true })
            if (hit.ok && hit.data.type)
                Qt.callLater(root.edit)
            else if (root.graphic && root.graphic.can_open_points)
                root.run("open_points", {})
            else if (root.graphic && root.graphic.can_crop)
                root.run("open_crop", {})
        }
        onPressAndHold: mouse => {
            if (Theme.touch && doing === "press" && root.boxes.length > 0) {
                doing = ""
                root.openMenu(mouse.x, mouse.y)
            }
        }
    }

    function openMenu(x, y) {
        var p = mapToItem(null, x, y)
        selectionMenu.popupAt(p.x, p.y)
    }
    PopupMenu {
        id: selectionMenu
        name: qsTr("Selection")
        model: root.menu
        onTriggered: (index, entry) => root.menuPicked(entry)
    }

    // ---- pictures that are still to come, and what an agent just did
    component Spot: Rectangle {
        property var own: ({ x: 0, y: 0, width: 0, height: 0, rotation: 0 })
        width: own.width * root.canvasScale
        height: own.height * root.canvasScale
        x: root.stageX(own.x) - width / 2
        y: root.stageY(own.y) - height / 2
        rotation: own.rotation
        color: Theme.transparent
    }
    Repeater {
        model: root.graphic ? root.graphic.awaited || [] : []
        delegate: Spot {
            required property var modelData
            own: modelData
            color: Theme.raised
            border.width: Theme.borderWidth
            border.color: Theme.outline
            Column {
                anchors.centerIn: parent
                width: parent.width - 2 * Theme.space2
                visible: width > Theme.rowTall && parent.height > Theme.rowTall
                spacing: Theme.space1
                Icon { name: "image"; size: Theme.iconSizeLarge; color: Theme.muted; anchors.horizontalCenter: parent.horizontalCenter }
                Txt {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: modelData.name
                    muted: true
                    wrapMode: Text.WordWrap
                    maximumLineCount: 4
                }
            }
        }
    }
    readonly property real touches: graphic ? graphic.touches || 0 : 0
    property bool pointing: false
    onTouchesChanged: if (touches > 0) {
        pointing = true
        enough.restart()
    }
    Timer { id: enough; interval: Theme.toastDuration / 2; onTriggered: root.pointing = false }
    Repeater {
        model: root.graphic ? root.graphic.touched || [] : []
        delegate: Spot {
            required property var modelData
            own: modelData
            border.width: Theme.focusWidth
            border.color: Theme.text
            opacity: root.pointing ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.durationSlow; easing.type: Theme.easing } }
        }
    }

    // ---- what is selected
    Repeater {
        model: root.boxes.length
        delegate: Rectangle {
            required property int index
            readonly property var own: root.boxes[index] || ({ x: 0, y: 0, width: 0, height: 0, rotation: 0 })
            visible: root.boxes.length > 1
            width: own.width * root.canvasScale
            height: own.height * root.canvasScale
            x: root.stageX(own.x) - width / 2
            y: root.stageY(own.y) - height / 2
            rotation: own.rotation
            color: Theme.transparent
            border.width: Theme.borderWidth
            border.color: Theme.accent
        }
    }
    Item {
        id: frame
        visible: root.box !== null && root.selecting && !root.typing && !pathOverlay.visible && !cropOverlay.visible && !partOverlay.visible && !brushOverlay.visible && !pickOverlay.visible
        width: root.box ? root.box.width * root.canvasScale : 0
        height: root.box ? root.box.height * root.canvasScale : 0
        x: root.box ? root.stageX(root.box.x) - width / 2 : 0
        y: root.box ? root.stageY(root.box.y) - height / 2 : 0
        rotation: root.box ? root.box.rotation : 0
        readonly property real span: 3 * (Theme.touch ? Theme.hitMinTouch : Theme.space5)
        readonly property real spanX: Math.max(width, span)
        readonly property real spanY: Math.max(height, span)
        property Item owner: null
        function claim(item) {
            if (owner === null)
                owner = item
            return owner === item
        }
        function letGo(item) {
            if (owner === item)
                owner = null
        }
        Rectangle {
            anchors.fill: parent
            color: Theme.transparent
            border.width: Theme.borderWidth
            border.color: Theme.accent
        }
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
                visible: corner || root.single !== null
                enabled: visible
                reference: root
                arbiter: frame
                name: qsTr("Size %1").arg(Format.side(modelData.id))
                shape: corner ? "square" : "diamond"
                cursor: corner ? ((modelData.sx * modelData.sy > 0) ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor)
                               : (modelData.sx !== 0 ? Qt.SizeHorCursor : Qt.SizeVerCursor)
                x: (frame.width + modelData.sx * frame.spanX - width) / 2
                y: (frame.height + modelData.sy * frame.spanY - height) / 2
                onPressedAt: (px, py) => root.beginDrag("resize", px, py, modelData.sx, modelData.sy)
                onMovedTo: (px, py) => root.goOn(px, py, modifiers)
                onReleased: root.finishDrag()
                onNudged: (dx, dy, big) => root.nudgeHandle("resize", handle, dx, dy, big, modelData.sx, modelData.sy)
            }
        }
        OverlayHandle {
            id: turner
            reference: root
            arbiter: frame
            name: qsTr("Turn")
            shape: "circle"
            cursor: Qt.CrossCursor
            x: (frame.width - width) / 2
            y: (frame.height - frame.spanY) / 2 - height - Theme.space3
            onPressedAt: (px, py) => root.beginDrag("rotate", px, py)
            onMovedTo: (px, py) => root.goOn(px, py, modifiers)
            onReleased: root.finishDrag()
            onNudged: (dx, dy, big) => root.run("set_node", { path: "rotation", value: root.rowValue("rotation") + (dx + dy) * (big ? 15 : 1) })
        }
    }
    OverlayHandle {
        id: pivotHandle
        readonly property var at: root.graphic ? root.graphic.pivot : null
        visible: root.showPivot && frame.visible && at !== null && root.single !== null
        reference: root
        arbiter: frame
        name: qsTr("Point it turns about")
        shape: "circle"
        knob: Theme.space2
        cursor: Qt.SizeAllCursor
        enabled: visible
        x: at ? root.stageX(at[0]) - width / 2 : 0
        y: at ? root.stageY(at[1]) - height / 2 : 0
        onPressedAt: (px, py) => root.beginDrag("pivot", px, py)
        onMovedTo: (px, py) => root.goOn(px, py, modifiers)
        onReleased: root.finishDrag()
        onNudged: (dx, dy, big) => root.nudgeHandle("pivot", pivotHandle, dx, dy, big)
    }
    // A handle moved by the arrow keys: a short drag.
    function nudgeHandle(grip, handle, dx, dy, big, sideX, sideY) {
        var p = handle.mapToItem(root, handle.width / 2, handle.height / 2)
        var step = (big ? 10 : 1) * canvasScale
        beginDrag(grip, p.x, p.y, sideX, sideY)
        goOn(p.x + dx * step, p.y + dy * step, Qt.ControlModifier)
        finishDrag()
    }
    function rowValue(path) {
        var sections = graphic ? graphic.sections : []
        for (var i = 0; i < sections.length; i++)
            for (var j = 0; j < sections[i].properties.length; j++)
                if (sections[i].properties[j].path === path)
                    return Number(sections[i].properties[j].value)
        return 0
    }

    PathOverlay {
        id: pathOverlay
        anchors.fill: parent
        stage: root
        visible: points !== null && root.selecting
        points: root.graphic ? root.graphic.points || null : null
    }

    GradientOverlay {
        anchors.fill: parent
        stage: root
        visible: gradient !== null && root.selecting && !pathOverlay.visible && !cropOverlay.visible
        gradient: root.gradient
    }

    MaskOverlay { // where a part of a photo is changed
        id: partOverlay
        readonly property var own: root.graphic && root.graphic.parts ? root.graphic.parts[root.photoPart] || null : null
        readonly property var place: own !== null ? own.place : ({ x: 0, y: 0, width: 1, height: 1, rotation: 0 })
        visible: own !== null && !own.painted && root.selecting && !cropOverlay.visible && !brushOverlay.visible && !pickOverlay.visible
        reference: root
        name: qsTr("Part %1 of the photo").arg(root.photoPart + 1)
        shape: own === null ? "circle" : own.shape === "rectangle" ? "rect" : own.shape
        inverted: own !== null && own.invert
        feather: own !== null ? own.feather : 0
        width: place.width * root.canvasScale
        height: place.height * root.canvasScale
        x: root.stageX(place.x) - width / 2
        y: root.stageY(place.y) - height / 2
        rotation: place.rotation
        function put(args) { root.run("place_part", Object.assign({ part: root.photoPart }, args)) }
        onGestureStarted: root.run("begin_gesture", {})
        onGestureEnded: root.run("end_gesture", {})
        onTranslated: (dx, dy) => put({ x: place.x + dx / root.canvasScale, y: place.y + dy / root.canvasScale })
        onResized: (dw, dh) => put({ width: Math.max(1, place.width + dw / root.canvasScale), height: Math.max(1, place.height + dh / root.canvasScale) })
        onRotated: degrees => put({ rotation: place.rotation + degrees })
        onFeatherAdjusted: delta => put({ feather: feather + delta * 100 / Math.max(1, Math.min(width, height)) })
    }
    CropOverlay {
        id: cropOverlay
        anchors.fill: parent
        stage: root
        visible: crop !== null
        crop: root.graphic ? root.graphic.crop || null : null
        ratio: root.cropRatio
        levelling: root.levelling
        onLevelled: root.levelled()
    }
    BrushOverlay {
        id: brushOverlay
        anchors.fill: parent
        stage: root
        visible: brush !== null
        brush: root.graphic ? root.graphic.brush || null : null
        look: root.brushLook
        taking: root.takingFrom
        onLookPicked: look => root.brushLookPicked(look)
        onTaken: root.taken()
    }
    PickOverlay {
        id: pickOverlay
        anchors.fill: parent
        stage: root
        visible: pick !== null
        pick: root.graphic ? root.graphic.pick || null : null
        away: root.pickAway
    }
    MarkOverlay {
        id: markOverlay
        anchors.fill: parent
        stage: root
        visible: mark !== null
        mark: root.graphic ? root.graphic.mark || null : null
        marking: root.marking
    }
    ExtendOverlay {
        anchors.fill: parent
        stage: root
        visible: root.extend !== null && root.single !== null
        box: root.single
        sides: root.extend
        scale_: root.graphic ? root.graphic.scale || 1 : 1
        onPulled: sides => root.extendPicked(sides)
        onCanceled: root.extendPicked(null)
    }

    // ---- guides, the area being chosen or drawn, and the pen's path
    Repeater {
        model: root.guides
        delegate: Rectangle {
            required property var modelData
            readonly property real dx: (modelData[2] - modelData[0]) * root.canvasScale
            readonly property real dy: (modelData[3] - modelData[1]) * root.canvasScale
            x: root.stageX(modelData[0])
            y: root.stageY(modelData[1])
            width: Math.sqrt(dx * dx + dy * dy)
            height: Theme.borderWidth
            transformOrigin: Item.Left
            rotation: Math.atan2(dy, dx) * 180 / Math.PI
            color: Theme.text
        }
    }
    Rectangle {
        visible: surface.pressed && surface.far && (surface.doing === "area" || surface.doing === "draw")
        x: Math.min(surface.from.x, surface.to.x)
        y: Math.min(surface.from.y, surface.to.y)
        width: Math.abs(surface.to.x - surface.from.x)
        height: Math.abs(surface.to.y - surface.from.y)
        color: surface.doing === "area" ? Theme.selectedFill : Theme.transparent
        opacity: surface.doing === "area" ? 0.4 : 1
        border.width: Theme.borderWidth
        border.color: Theme.accent
    }
    Shape {
        visible: root.pen.length > 0
        anchors.fill: parent
        ShapePath {
            strokeColor: Theme.accent
            strokeWidth: 2 * Theme.borderWidth
            fillColor: Theme.transparent
            PathSvg {
                path: {
                    var show = function (p) { return root.stageX(p[0]) + " " + root.stageY(p[1]) + " " }
                    var data = ""
                    for (var i = 0; i < root.pen.length; i++) {
                        var b = root.pen[i], a = root.pen[i - 1]
                        if (i === 0) data += "M" + show(b.at)
                        else data += "C" + show(a.after || a.at) + show(b.before || b.at) + show(b.at)
                    }
                    var last = root.pen[root.pen.length - 1]
                    if (last && surface.doing !== "pen" && surface.containsMouse)
                        data += "C" + show(last.after || last.at) + surface.to.x + " " + surface.to.y + " " + surface.to.x + " " + surface.to.y
                    return data
                }
            }
        }
    }
    Repeater {
        model: root.pen
        delegate: Rectangle {
            required property var modelData
            required property int index
            width: Theme.space2
            height: width
            radius: index === 0 ? width / 2 : 0
            x: root.stageX(modelData.at[0]) - width / 2
            y: root.stageY(modelData.at[1]) - height / 2
            color: Theme.text
            border.width: Theme.borderWidth
            border.color: Theme.accent
        }
    }

    // ---- typing in place
    Item {
        id: typer
        visible: root.typing && root.graphic !== null && root.graphic.words !== null
        readonly property var words: root.graphic ? root.graphic.words : null
        width: Math.max(root.single ? root.single.width * root.canvasScale : 0, Theme.space6 * 4)
        x: Math.max(0, Math.min(root.width - width, root.single ? root.stageX(root.single.x) - width / 2 : 0))
        y: {
            var top = root.single ? root.stageY(root.single.y) - editor.height / 2 : 0
            return Math.max(0, Math.min(root.height - editor.height, top))
        }
        height: editor.height
        TextArea {
            id: editor
            width: parent.width
            property string sent: ""
            function begin() {
                sent = text = typer.words.text
                forceActiveFocus()
                selectAll()
            }
            Accessible.name: qsTr("Text")
            horizontalAlignment: !typer.words || typer.words.align === "center" ? TextArea.AlignHCenter
                                 : typer.words.align === "right" ? TextArea.AlignRight : TextArea.AlignLeft
            wrapMode: TextArea.Wrap
            color: Theme.text
            selectionColor: Theme.accent
            selectedTextColor: Theme.textOnAccent
            persistentSelection: true
            font.pixelSize: Math.max(Theme.fontSize, Math.min(typer.words ? typer.words.size * root.canvasScale : 0, Theme.rowTall))
            background: Rectangle {
                color: Theme.field
                radius: Theme.radiusSmall
                border.width: Theme.focusWidth
                border.color: Theme.accent
            }
            onTextChanged: {
                if (!root.typing || text === sent)
                    return
                sent = text
                root.run("set_node", { path: "kind.content.text", value: text })
            }
            Keys.onEscapePressed: { root.typing = false; root.forceActiveFocus() }
        }
        Flow {
            y: parent.y > height + Theme.space1 ? -height - Theme.space1 : editor.height + Theme.space1
            width: Math.max(parent.width, Theme.space6 * 8)
            spacing: Theme.space1
            visible: editor.selectionEnd > editor.selectionStart
            component Look: Btn {
                property var look: ({})
                onActivated: root.run("style_words", { from: Array.from(editor.text.slice(0, editor.selectionStart)).length,
                                                       to: Array.from(editor.text.slice(0, editor.selectionEnd)).length, set: look })
            }
            Look { text: qsTr("Bold"); look: ({ weight: 700 }) }
            Look { text: qsTr("Italic"); look: ({ italic: true }) }
            Look { text: qsTr("Underline"); look: ({ underline: true }) }
            Look { text: qsTr("Larger"); look: ({ scale: 1.4 }) }
            ColorField {
                name: qsTr("Colour of these letters")
                onPicked: hex => root.run("style_words", { from: Array.from(editor.text.slice(0, editor.selectionStart)).length,
                                                           to: Array.from(editor.text.slice(0, editor.selectionEnd)).length, set: { color: hex } })
            }
            Look { text: qsTr("Plain"); look: ({ weight: null, italic: null, underline: null, scale: null, color: null }) }
        }
    }
}
