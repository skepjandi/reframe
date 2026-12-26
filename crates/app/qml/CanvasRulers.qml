import QtQuick

// Rulers along the top and the left of the canvas, the guides, and the grid. It covers the stage.
// Properties: look (a CanvasLook), rulers (shown), grid (pixels of the picture between its lines, 0 for
//   none), guides ({x: [], y: []}), movable (guides can be dragged). A guide is pulled out of a ruler, and
//   goes when it is dropped on one again; with the keyboard arrows move it and Delete removes it.
// Signal: guidesEdited(guides).
Item {
    id: root
    required property CanvasLook look
    property bool rulers: true
    property real grid: 0
    property var guides: ({ x: [], y: [] })
    property bool movable: true
    readonly property var upright: guides.x || []
    readonly property var level: guides.y || []
    readonly property real thick: rulers ? Theme.rulerWidth : 0
    signal guidesEdited(var guides)

    // the guide being dragged: its axis, its place in the list (-1 for a new one) and where it is
    property string heldAxis: ""
    property int heldIndex: -1
    property real heldAt: 0

    function along(axis) { return axis === "x" ? look.place.x : look.place.y }
    function _whole(at) { return look.scale >= 4 ? Math.round(at * 2) / 2 : Math.round(at) }
    function hold(axis, index, position) {
        heldAxis = axis
        heldIndex = index
        heldAt = _whole((position - along(axis)) / look.scale)
    }
    function letGo(position) {
        var axis = heldAxis, index = heldIndex
        heldAxis = ""
        if (axis === "")
            return
        set(axis, index, position < thick ? null : heldAt)
    }
    // `at` null takes the guide away.
    function set(axis, index, at) {
        var next = { x: upright.slice(), y: level.slice() }
        if (index >= 0)
            next[axis].splice(index, 1)
        if (at !== null)
            next[axis].splice(index >= 0 ? index : next[axis].length, 0, at)
        guidesEdited(next)
    }

    // ---- grid
    Repeater {
        model: root.grid > 0 && root.grid * root.look.scale >= Theme.space1 ? ["x", "y"] : []
        delegate: Item {
            id: rows
            required property string modelData
            readonly property bool upright: modelData === "x"
            readonly property real step: root.grid * root.look.scale
            readonly property real start: root.along(modelData)
            readonly property real length: upright ? root.width : root.height
            readonly property int first: Math.max(1, Math.ceil(-start / step))
            readonly property int last: Math.min(Math.ceil(((upright ? root.look.place.width : root.look.place.height)) / step) - 1, Math.floor((length - start) / step))
            anchors.fill: parent
            Repeater {
                model: Math.max(0, rows.last - rows.first + 1)
                delegate: Rectangle {
                    required property int index
                    readonly property real at: rows.start + (rows.first + index) * rows.step
                    x: rows.upright ? at : Math.max(0, root.look.place.x)
                    y: rows.upright ? Math.max(0, root.look.place.y) : at
                    width: rows.upright ? Theme.borderWidth : Math.min(root.width, root.look.place.x + root.look.place.width) - x
                    height: rows.upright ? Math.min(root.height, root.look.place.y + root.look.place.height) - y : Theme.borderWidth
                    color: Theme.gridLine
                }
            }
        }
    }

    // ---- guides
    component Line: Rectangle {
        property string axis: "x"
        property real at: 0
        x: axis === "x" ? root.look.place.x + at * root.look.scale : 0
        y: axis === "y" ? root.look.place.y + at * root.look.scale : 0
        width: axis === "x" ? Theme.borderWidth : root.width
        height: axis === "y" ? Theme.borderWidth : root.height
        color: Theme.guideLine
    }
    Repeater {
        model: root.upright.map(function (at, i) { return { axis: "x", at: at, index: i } })
               .concat(root.level.map(function (at, i) { return { axis: "y", at: at, index: i } }))
        delegate: Line {
            id: line
            required property var modelData
            axis: modelData.axis
            at: modelData.at
            opacity: root.heldAxis === axis && root.heldIndex === modelData.index ? 0 : 1
            FocusScope {
                anchors.centerIn: parent
                width: line.axis === "x" ? Theme.guideReach : line.width
                height: line.axis === "y" ? Theme.guideReach : line.height
                enabled: root.movable
                activeFocusOnTab: root.movable
                Accessible.role: Accessible.Slider
                readonly property string name: (line.axis === "x" ? qsTr("Upright guide at %1") : qsTr("Level guide at %1")).arg(line.at)
                Accessible.name: name
                Accessible.focusable: true
                Keys.onPressed: event => {
                    var step = event.modifiers & Qt.ShiftModifier ? 10 : 1
                    var back = event.key === (line.axis === "x" ? Qt.Key_Left : Qt.Key_Up)
                    var on = event.key === (line.axis === "x" ? Qt.Key_Right : Qt.Key_Down)
                    if (event.key === Qt.Key_Delete || event.key === Qt.Key_Backspace) root.set(line.axis, line.modelData.index, null)
                    else if (back || on) root.set(line.axis, line.modelData.index, line.at + (on ? step : -step))
                    else return
                    event.accepted = true
                }
                FocusRing { visible: parent.activeFocus; inset: 0 }
                MouseArea {
                    anchors.fill: parent
                    preventStealing: true
                    cursorShape: line.axis === "x" ? Qt.SplitHCursor : Qt.SplitVCursor
                    function on(mouse) { var p = mapToItem(root, mouse.x, mouse.y); return line.axis === "x" ? p.x : p.y }
                    onPositionChanged: mouse => root.hold(line.axis, line.modelData.index, on(mouse))
                    onReleased: mouse => root.letGo(on(mouse))
                    onCanceled: root.heldAxis = ""
                }
            }
        }
    }
    Line {
        visible: root.heldAxis !== ""
        axis: root.heldAxis || "x"
        at: root.heldAt
        Badge {
            x: parent.axis === "x" ? Theme.space1 : root.thick + Theme.space1
            y: parent.axis === "x" ? root.thick + Theme.space1 : Theme.space1
            text: root.heldAt
        }
    }

    // ---- rulers
    component Ruler: Rectangle {
        id: ruler
        property string axis: "x"
        readonly property bool level: axis === "x"
        readonly property real start: root.along(axis)
        readonly property real length: level ? width : height
        // 1, 2 or 5 times a power of ten, with room for its number
        readonly property real step: {
            var least = Theme.rulerStep / root.look.scale
            var ten = Math.pow(10, Math.floor(Math.log(least) / Math.LN10))
            var by = least / ten
            return Math.max(1, ten * (by <= 1 ? 1 : by <= 2 ? 2 : by <= 5 ? 5 : 10))
        }
        readonly property int first: Math.floor(-start / root.look.scale / step)
        visible: root.rulers
        color: Theme.panel
        clip: true
        Accessible.role: Accessible.Grouping
        readonly property string name: level ? qsTr("Ruler across") : qsTr("Ruler down")
        Accessible.name: name
        Repeater {
            model: root.rulers ? Math.ceil(ruler.length / (ruler.step * root.look.scale)) + 1 : 0
            delegate: Item {
                required property int index
                readonly property real value: (ruler.first + index) * ruler.step
                readonly property real at: ruler.start + value * root.look.scale
                x: ruler.level ? at : 0
                y: ruler.level ? 0 : at
                Rectangle {
                    x: ruler.level ? 0 : ruler.width - width
                    y: ruler.level ? ruler.height - height : 0
                    width: ruler.level ? Theme.borderWidth : Theme.space1
                    height: ruler.level ? Theme.space1 : Theme.borderWidth
                    color: Theme.outline
                }
                Txt {
                    x: ruler.level ? Theme.space1 : 0
                    y: ruler.level ? 0 : Theme.space1
                    text: parent.value
                    small: true
                    mono: true
                    muted: true
                    font.pixelSize: Theme.fontSizeRuler
                    rotation: ruler.level ? 0 : -90
                    transformOrigin: Item.TopLeft
                    transform: Translate { y: ruler.level ? 0 : implicitWidth }
                    elide: Text.ElideNone
                    Accessible.ignored: true
                }
            }
        }
        Rectangle {
            x: ruler.level ? 0 : ruler.width - width
            y: ruler.level ? ruler.height - height : 0
            width: ruler.level ? ruler.width : Theme.borderWidth
            height: ruler.level ? Theme.borderWidth : ruler.height
            color: Theme.border
        }
        MouseArea {
            anchors.fill: parent
            enabled: root.movable
            preventStealing: true
            cursorShape: ruler.level ? Qt.SplitVCursor : Qt.SplitHCursor
            // A level guide comes out of the ruler across.
            function on(mouse) { var p = mapToItem(root, mouse.x, mouse.y); return ruler.level ? p.y : p.x }
            onPositionChanged: mouse => root.hold(ruler.level ? "y" : "x", -1, on(mouse))
            onReleased: mouse => root.letGo(on(mouse))
            onCanceled: root.heldAxis = ""
        }
    }
    Ruler {
        axis: "x"
        width: parent.width
        height: Theme.rulerWidth
    }
    Ruler {
        axis: "y"
        y: Theme.rulerWidth
        width: Theme.rulerWidth
        height: parent.height - y
    }
}
