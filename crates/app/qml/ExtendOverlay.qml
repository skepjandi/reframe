import QtQuick

// Pulls the edges of a picture out, for a model to paint what is there. It lies in a GraphicOverlay (`stage`).
// Properties: box (the layer: its middle, width and height in canvas pixels), sides (left, top, right and bottom
//   in units of the graphic), scale_ (canvas pixels for each unit), stage. Signals: pulled(sides), canceled().
// Keys: Tab goes through the edges, the arrows pull the one with the focus, with Shift further. Esc ends it.
Item {
    id: root
    required property var stage
    property var box: null
    property var sides: null
    property real scale_: 1
    signal pulled(var sides)
    signal canceled
    readonly property var by: (sides || [0, 0, 0, 0]).map(function (own) { return own * root.scale_ * root.stage.canvasScale })
    readonly property real left_: box ? stage.stageX(box.x - box.width / 2) : 0
    readonly property real top_: box ? stage.stageY(box.y - box.height / 2) : 0
    readonly property real right_: box ? stage.stageX(box.x + box.width / 2) : 0
    readonly property real bottom_: box ? stage.stageY(box.y + box.height / 2) : 0
    function pull(index, pixels) {
        var next = (sides || [0, 0, 0, 0]).slice()
        next[index] = Math.max(0, Math.round(pixels / (scale_ * stage.canvasScale)))
        pulled(next)
    }
    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Pull the edges of the picture")
    Keys.onEscapePressed: canceled()

    // nothing under it is picked meanwhile
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
    Rectangle {
        id: frame
        x: root.left_ - root.by[0]
        y: root.top_ - root.by[1]
        width: root.right_ - root.left_ + root.by[0] + root.by[2]
        height: root.bottom_ - root.top_ + root.by[1] + root.by[3]
        color: Theme.transparent
        border.width: Theme.focusWidth
        border.color: Theme.accent
    }
    Repeater {
        model: [qsTr("Left edge"), qsTr("Upper edge"), qsTr("Right edge"), qsTr("Lower edge")]
        OverlayHandle {
            id: edge
            required property string modelData
            required property int index
            readonly property bool across: index % 2 === 0
            name: modelData
            reference: root
            cursor: across ? Qt.SizeHorCursor : Qt.SizeVerCursor
            x: (index === 0 ? frame.x : index === 2 ? frame.x + frame.width : frame.x + frame.width / 2) - width / 2
            y: (index === 1 ? frame.y : index === 3 ? frame.y + frame.height : frame.y + frame.height / 2) - height / 2
            onMovedTo: (x, y) => root.pull(index, index === 0 ? root.left_ - x : index === 1 ? root.top_ - y : index === 2 ? x - root.right_ : y - root.bottom_)
            onNudged: (dx, dy, big) => {
                var step = (across ? dx : dy) * (index < 2 ? -1 : 1) * (big ? Theme.space5 : Theme.space1)
                if (step !== 0)
                    root.pull(index, root.by[index] + step)
            }
        }
    }
}
