import QtQuick

// A clip on the timeline. Its width is `duration` at `pixelsPerSecond`; the host places it (x, y).
// Variants by `kind`: "video" (picture, thumbnail slot), "overlay", "text" (icon + label on the
// overlay colour) and "audio" (waveform). The kind is also an icon, so colour is never the only cue.
//
// Properties: clipId, kind, label, start, duration (ticks), pixelsPerSecond, fpsNum, fpsDen,
//   selected, dragging, locked, muted, waveform (audio waveform image url), thumb (image url), thumbnails
//   (Component slot drawn over the clip body), trimmingStart / trimmingEnd.
// Signals (pixel deltas are from the press point; the host does the tick maths):
//   tapped(mode)            "replace" | "extend" (Shift) | "toggle" (Ctrl/Cmd)
//   doubleTapped()
//   moveBegan(alone) moveDelta(dx, dy) moveEnded()      `alone`: Alt was held at the press
//   menuRequested(x, y)     right click or long press, in window coordinates
//   trimBegan(edge, alone) trimDelta(edge, dx) trimEnded(edge)     edge is "start" | "end"
// Touch: only a selected clip moves or trims (an unselected clip is panned over, not dragged), and
// the trim handles are wider. Keyboard handling belongs to the timeline (arrows, [ ], Ctrl+B).
Item {
    id: root
    property string clipId: ""
    property string kind: "video"
    property string label: ""
    property real start: 0
    property real duration: 0
    property real pixelsPerSecond: 80
    property int fpsNum: 30
    property int fpsDen: 1
    property bool selected: false
    property bool marked: false // changed by the agent's last turn
    property bool dragging: false
    property bool locked: false
    property bool muted: false
    // Plays in sync with another clip, and by how much it does not (ticks, positive is late).
    property bool linked: false
    property real outOfSync: 0
    property bool grouped: false
    // Keeps its place on the main-track clip under it.
    property bool follow: false
    readonly property string relation: outOfSync !== 0 ? "unlink" : (linked ? "link" : (grouped ? "group" : (follow ? "crosshair" : "")))
    property url waveform: ""
    // What the window shows of this clip, in its own pixels.
    property real viewFrom: 0
    property real viewTo: width
    property real labelOffset: 0
    property url thumb: ""
    property Component thumbnails: null
    property bool trimmingStart: false
    property bool trimmingEnd: false
    readonly property bool hovered: hover.hovered
    readonly property bool handlesShown: !locked && (selected || (hovered && !Theme.touch))
    readonly property color fill: kind === "audio" ? Theme.clipAudio
            : (kind === "video" ? Theme.clipVideo : Theme.clipOverlay)
    readonly property string kindIcon: kind === "audio" ? "audio-lines" : (kind === "text" ? "type"
            : (kind === "overlay" ? "layers" : "film"))
    // the trim handle's hit width: a full touch target when the clip is wide enough to spare it
    readonly property real handleHit: Math.min(Theme.touch ? Theme.hitMinTouch : Theme.clipHandleWidth,
                                                Math.max(Theme.clipHandleWidth, width / 3))
    signal tapped(string mode)
    signal doubleTapped
    signal moveBegan(bool alone)
    signal moveDelta(real dx, real dy)
    signal moveEnded
    signal trimBegan(string edge, bool alone)
    signal trimDelta(string edge, real dx)
    signal trimEnded(string edge)
    signal menuRequested(real x, real y)

    width: Math.max(1, TimelineMath.toX(duration, pixelsPerSecond))
    height: Theme.trackHeight
    opacity: dragging ? 0.85 : (muted ? 0.6 : 1)
    Accessible.role: Accessible.ListItem
    Accessible.name: qsTr("%1, %2 clip").arg(label).arg(kind)
    Accessible.description: qsTr("Starts %1").arg(Format.timecode(start, fpsNum, fpsDen))
            + qsTr(", duration %1").arg(Format.timecode(duration, fpsNum, fpsDen)) + (locked ? qsTr(", locked") : "")
            + (outOfSync !== 0 ? qsTr(", out of sync, %1").arg(lateness()) : (linked ? qsTr(", linked") : ""))
            + (grouped ? qsTr(", in a group") : "") + (follow ? qsTr(", keeps its place on the main track") : "")
    function lateness() {
        return (outOfSync > 0 ? qsTr("%1 s late") : qsTr("%1 s early")).arg(Format.local(Math.abs(outOfSync / Format.ticksPerSecond).toFixed(2)))
    }
    Accessible.selectable: true
    Accessible.selected: selected

    Rectangle {
        id: body
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root.fill
        border.width: root.selected ? Theme.focusWidth : Theme.borderWidth
        border.color: root.selected ? Theme.accent : Qt.lighter(root.fill, 1.5)
        clip: true

        Image {
            anchors.fill: parent
            visible: root.thumb != "" && status === Image.Ready
            source: root.thumb
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            opacity: 0.55
        }
        Loader {
            anchors.fill: parent
            active: root.thumbnails !== null
            sourceComponent: root.thumbnails
        }
        Loader {
            anchors.fill: parent
            anchors.topMargin: Theme.space3 + Theme.space2
            active: root.waveform != ""
            sourceComponent: WaveformView {
                base: root.waveform
                viewFrom: root.viewFrom
                viewTo: root.viewTo
                color: Theme.text
                opacity: 0.7
            }
        }
        Rectangle {  // hover and press layer
            anchors.fill: parent
            color: root.hovered && !root.dragging ? Theme.hover : Theme.transparent
        }
        Row {
            anchors.left: parent.left
            anchors.top: parent.top
            anchors.margins: Theme.space1 + 2
            anchors.leftMargin: Math.max(root.handleHit < Theme.clipHandleWidth ? Theme.space1 : Theme.clipHandleWidth + 2,
                                         root.labelOffset)
            spacing: Theme.space1
            width: Math.max(0, parent.width - anchors.leftMargin - Theme.space1)
            Icon {
                name: root.locked ? "lock" : root.kindIcon
                size: Theme.iconSizeSmall - 2
                color: Theme.text
                anchors.verticalCenter: parent.verticalCenter
            }
            Icon {
                visible: root.relation !== ""
                name: root.relation
                size: Theme.iconSizeSmall - 2
                color: Theme.text
                anchors.verticalCenter: parent.verticalCenter
            }
            Icon {
                visible: root.marked
                name: "bot"
                size: Theme.iconSizeSmall - 2
                color: Theme.text
                anchors.verticalCenter: parent.verticalCenter
            }
            Badge {
                visible: root.outOfSync !== 0
                text: root.lateness()
                tone: "danger"
                anchors.verticalCenter: parent.verticalCenter
                Accessible.ignored: true
            }
            Txt {
                width: Math.max(0, parent.width - x)
                text: root.label
                small: true
                font.weight: Font.Medium
                anchors.verticalCenter: parent.verticalCenter
                Accessible.ignored: true
            }
        }
    }

    // trim handles
    Repeater {
        model: ["start", "end"]
        delegate: Item {
            id: handle
            required property string modelData
            readonly property bool isStart: modelData === "start"
            readonly property bool shown: root.handlesShown
            visible: shown
            width: root.handleHit
            height: root.height
            x: isStart ? 0 : root.width - width
            Accessible.role: Accessible.Slider
            Accessible.name: (isStart ? qsTr("Trim start of %1") : qsTr("Trim end of %1")).arg(root.label)
            Accessible.ignored: !shown
            Rectangle {  // the grip: a rounded bar that reads as a handle, accent on the selected clip
                anchors.verticalCenter: parent.verticalCenter
                x: handle.isStart ? Theme.space1 : parent.width - width - Theme.space1
                width: Theme.touch ? Theme.borderWidth * 4 : Theme.borderWidth * 3
                height: Theme.touch ? parent.height * 0.6 : parent.height * 0.5
                radius: Math.min(width, height) / 2
                color: root.selected ? Theme.accent : Theme.text
                opacity: handleHover.hovered || root.trimmingStart && handle.isStart
                         || root.trimmingEnd && !handle.isStart ? 1 : 0.8
            }
            HoverHandler {
                id: handleHover
                cursorShape: Qt.SizeHorCursor
            }
            DragHandler {
                target: null
                grabPermissions: PointerHandler.CanTakeOverFromAnything    // nobody takes a trim from us
                xAxis.enabled: true
                yAxis.enabled: false
                onActiveChanged: active ? root.trimBegan(handle.modelData, (centroid.modifiers & Qt.AltModifier) !== 0) : root.trimEnded(handle.modelData)
                onCentroidChanged: if (active)
                    root.trimDelta(handle.modelData, centroid.scenePosition.x - centroid.scenePressPosition.x)
            }
        }
    }

    HoverHandler {
        id: hover
        cursorShape: root.locked ? Qt.ForbiddenCursor : Qt.OpenHandCursor
    }
    TapHandler {
        acceptedModifiers: Qt.NoModifier
        gesturePolicy: TapHandler.ReleaseWithinBounds
        onTapped: root.tapped("replace")
        onDoubleTapped: root.doubleTapped()
    }
    TapHandler {
        acceptedModifiers: Qt.ShiftModifier
        gesturePolicy: TapHandler.ReleaseWithinBounds
        onTapped: root.tapped("extend")
    }
    TapHandler {
        acceptedModifiers: Qt.ControlModifier
        gesturePolicy: TapHandler.ReleaseWithinBounds
        onTapped: root.tapped("toggle")
    }
    TapHandler {    // Cmd on macOS arrives as Control; Meta covers the Windows/Super key
        acceptedModifiers: Qt.MetaModifier
        gesturePolicy: TapHandler.ReleaseWithinBounds
        onTapped: root.tapped("toggle")
    }
    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: root.menuRequested(point.scenePosition.x, point.scenePosition.y)
    }
    TapHandler {
        acceptedDevices: PointerDevice.TouchScreen
        onLongPressed: root.menuRequested(point.scenePosition.x, point.scenePosition.y)
    }
    // The body drag lives on the middle of the clip: while the trim handles show, they own the edges,
    // so a handle and the body never compete for the same press.
    Item {
        x: root.handlesShown ? Math.min(root.handleHit, root.width / 2) : 0
        width: root.handlesShown ? Math.max(0, root.width - 2 * Math.min(root.handleHit, root.width / 2)) : root.width
        height: root.height
        DragHandler {
            id: bodyDrag
            target: null
            grabPermissions: PointerHandler.CanTakeOverFromItems | PointerHandler.CanTakeOverFromHandlersOfDifferentType | PointerHandler.ApprovesTakeOverByHandlersOfSameType    // the timeline's pan and marquee may not take a clip drag
            enabled: !root.locked && (!Theme.touch || root.selected)
            onActiveChanged: active ? root.moveBegan((centroid.modifiers & Qt.AltModifier) !== 0) : root.moveEnded()
            onCentroidChanged: if (active)
                root.moveDelta(centroid.scenePosition.x - centroid.scenePressPosition.x,
                               centroid.scenePosition.y - centroid.scenePressPosition.y)
        }
    }
}
