import QtQuick

// A media-pool cell: thumbnail (image url or a placeholder icon by kind), name, duration badge and
// state. Properties: source (image url), kind ("video" | "image" | "audio" | "lut" | "font"), title, duration
// (ticks), selected, loading, missing, addable (draws a plus: a tap adds it to the timeline). Signals: activated() (select), opened() (double-click or
// Enter), dragStarted() (the cell was dragged; the host starts a drop onto the timeline).
Interactive {
    id: root
    property url source: ""
    property string kind: "video"
    property string title: ""
    property real duration: 0
    property bool loading: false
    property bool missing: false
    property bool addable: false
    signal opened
    signal dragStarted
    signal dragDropped(real x, real y)

    pointerActivates: false
    name: title + (missing ? " (missing)" : "")
    implicitWidth: 112
    implicitHeight: 112 * 9 / 16 + (Theme.touch ? Theme.controlCompact : Theme.iconSizeLarge)
    Accessible.role: Accessible.ListItem
    Keys.onReturnPressed: opened()

    Rectangle {
        id: frame
        width: parent.width
        height: parent.height - (Theme.touch ? Theme.controlCompact : Theme.iconSizeLarge)
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: root.selected ? Theme.focusWidth : Theme.borderWidth
        border.color: root.selected ? Theme.accent : Theme.border
        clip: true
        Image {
            anchors.fill: parent
            source: root.source
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            visible: status === Image.Ready
        }
        Icon {
            anchors.centerIn: parent
            visible: root.source == "" || root.missing
            name: root.missing ? "circle-exclamation-point" : (root.kind === "audio" ? "audio-lines" : (root.kind === "image" ? "image" : (root.kind === "lut" ? "pipette" : (root.kind === "font" ? "type" : "film"))))
            color: root.missing ? Theme.danger : Theme.muted
            size: Theme.iconSizeLarge
        }
        ProgressRing {
            visible: root.loading
            anchors.centerIn: parent
            size: Theme.controlCompact
            indeterminate: true
        }
        Rectangle {
            visible: root.stateLayer !== Theme.transparent
            anchors.fill: parent
            color: root.stateLayer
        }
        Rectangle {  // duration badge
            visible: root.duration > 0
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.margins: Theme.space1
            radius: height / 2
            color: Theme.scrim
            width: dur.implicitWidth + Theme.space2
            height: dur.implicitHeight + 2
            Txt {
                id: dur
                anchors.centerIn: parent
                text: Format.duration(root.duration)
                mono: true
                small: true
            }
        }
        Rectangle {  // add affordance
            visible: root.addable && !root.missing
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: Theme.space1
            width: Theme.iconSize + Theme.borderWidth
            height: width
            radius: width / 2
            color: Theme.scrim
            Icon {
                anchors.centerIn: parent
                name: "plus"
                size: Theme.iconSizeSmall
                color: Theme.text
            }
        }
        Rectangle {  // selected check
            visible: root.selected
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.margins: Theme.space1
            width: Theme.iconSize + Theme.borderWidth
            height: width
            radius: width / 2
            color: Theme.accent
            Icon {
                anchors.centerIn: parent
                name: "check"
                size: Theme.iconSizeSmall - Theme.borderWidth * 2
                color: Theme.textOnAccent
            }
        }
    }
    Txt {
        anchors.top: frame.bottom
        anchors.topMargin: Theme.space1
        width: parent.width
        text: root.title
        small: !Theme.touch
        muted: !root.selected
    }
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton
        onClicked: mouse => {
            root.focusFromPointer()
            root.activatedWithModifiers(mouse.modifiers)
            root.activate()
        }
    }
    TapHandler {
        onDoubleTapped: root.opened()
    }
    DragHandler {
        id: drag
        target: null
        onActiveChanged: {
            root.dragging = active
            if (active)
                root.dragStarted()
            else
                root.dragDropped(centroid.scenePosition.x, centroid.scenePosition.y)
        }
    }
}
