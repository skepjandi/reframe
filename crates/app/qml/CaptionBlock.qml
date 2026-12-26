import QtQuick

// One caption on the timeline: its text in a block as long as it is shown. A click opens it, a drag moves
// it, a drag of an edge changes when it begins or ends; on touch only the selected one moves.
// Properties: text, times (words for a screen reader), selected, overlaps (another caption is shown at the
// same time). Signals: opened(), dragStarted(part), dragged(part, dx), dragEnded(); part is "move", "start"
// or "end", dx in px since the press.
Item {
    id: root
    property string text: ""
    property string times: ""
    property bool selected: false
    property bool overlaps: false
    readonly property real _handle: Math.min(Theme.touch ? Theme.hitMinTouch / 2 : Theme.clipHandleWidth, width / 3)
    signal opened
    signal dragStarted(string part)
    signal dragged(string part, real dx)
    signal dragEnded

    Accessible.role: Accessible.ListItem
    Accessible.name: qsTr("Caption %1, %2").arg(text).arg(times)
    Accessible.description: overlaps ? qsTr("Overlaps another caption") : ""
    Accessible.selectable: true
    Accessible.selected: selected
    Accessible.onPressAction: root.opened()

    component Part: DragHandler {
        property string part
        target: null
        // the timeline's pan and marquee may not take it, nor the other parts
        grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.CanTakeOverFromHandlersOfDifferentType
        yAxis.enabled: false
        enabled: !Theme.touch || root.selected
        onActiveChanged: active ? root.dragStarted(part) : root.dragEnded()
        onCentroidChanged: if (active) root.dragged(part, centroid.scenePosition.x - centroid.scenePressPosition.x)
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.raised
        border.width: root.selected ? Theme.focusWidth : Theme.borderWidth
        border.color: root.selected ? Theme.accent : root.overlaps ? Theme.danger : Theme.outline
        clip: true
        Icon {
            id: warning
            visible: root.overlaps && root.width > 3 * Theme.iconSizeSmall
            name: "circle-exclamation-point"
            size: Theme.iconSizeSmall
            color: Theme.danger
            x: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
        }
        Txt {
            anchors.left: warning.visible ? warning.right : parent.left
            anchors.right: parent.right
            anchors.leftMargin: Theme.space1
            anchors.rightMargin: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            text: root.text
            small: true
            Accessible.ignored: true
        }
    }
    HoverHandler { cursorShape: Qt.OpenHandCursor }
    TapHandler {
        gesturePolicy: TapHandler.ReleaseWithinBounds
        onTapped: root.opened()
    }
    Item { // the edges have their own
        x: root._handle
        width: root.width - 2 * root._handle
        height: root.height
        Part { part: "move" }
    }
    Repeater {
        model: ["start", "end"]
        Item {
            id: edge
            required property string modelData
            x: modelData === "start" ? 0 : root.width - width
            width: root._handle
            height: root.height
            HoverHandler { cursorShape: Qt.SizeHorCursor }
            Rectangle {
                visible: root.selected
                anchors.verticalCenter: parent.verticalCenter
                x: edge.modelData === "start" ? Theme.borderWidth * 2 : parent.width - width - Theme.borderWidth * 2
                width: Theme.borderWidth * 2
                height: parent.height / 2
                radius: width / 2
                color: Theme.accent
            }
            Part { part: edge.modelData }
        }
    }
}
