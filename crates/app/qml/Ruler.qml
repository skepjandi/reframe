import QtQuick

// The timeline ruler: tick marks and tabular time labels for the visible range, frame-accurate at
// high zoom. Click or drag anywhere on it (mouse or touch) to seek.
// Properties: pixelsPerSecond, scrollX (px), playhead (ticks), fpsNum, fpsDen, markers
// ([{id, at, label}]). Signals: seekRequested(ticks), markerActivated(id),
//   markerMenuRequested(id, x, y), rangePicked(from, to, x) after a drag with Shift.
Item {
    id: root
    // Time runs from left to right in every language.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property real pixelsPerSecond: 80
    property real scrollX: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property var markers: []
    property real minLabelPx: Theme.touch ? 96 : 80
    signal seekRequested(real ticks)
    signal markerActivated(string id)
    signal markerMenuRequested(string id, real x, real y)
    signal rangePicked(real from, real to, real x)
    function _ticksAt(x) {
        return TimelineMath.quantize(TimelineMath.toTicks(Math.max(0, x + scrollX), pixelsPerSecond), TimelineMath.frame(fpsNum, fpsDen))
    }

    implicitHeight: Theme.rulerHeight
    clip: true
    Accessible.role: Accessible.Slider
    Accessible.name: qsTr("Ruler")
    Accessible.description: qsTr("Click to move the playhead")

    readonly property var marks: TimelineMath.rulerMarks(pixelsPerSecond,
            TimelineMath.toTicks(scrollX, pixelsPerSecond),
            TimelineMath.toTicks(scrollX + width, pixelsPerSecond), minLabelPx)
    readonly property real majorSeconds: TimelineMath.majorStep(pixelsPerSecond, minLabelPx)

    Rectangle {
        anchors.fill: parent
        color: Theme.panel
    }
    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: Theme.borderWidth
        color: Theme.border
    }
    Repeater {
        model: root.marks
        delegate: Item {
            id: mark
            required property var modelData
            x: TimelineMath.toX(modelData.at, root.pixelsPerSecond) - root.scrollX
            height: root.height
            Rectangle {
                anchors.bottom: parent.bottom
                width: Theme.borderWidth
                height: mark.modelData.major ? root.height * 0.45 : root.height * 0.2
                color: mark.modelData.major ? Theme.muted : Theme.outline
            }
            Txt {
                visible: mark.modelData.major
                x: Theme.space1
                y: Theme.space1 / 2
                text: TimelineMath.rulerLabel(mark.modelData.at, root.majorSeconds)
                mono: true
                small: true
                muted: true
                elide: Text.ElideNone
                Accessible.ignored: true
            }
        }
    }
    Repeater {
        model: root.markers
        delegate: MarkerFlag {
            required property var modelData
            x: TimelineMath.toX(modelData.at, root.pixelsPerSecond) - root.scrollX - width / 2
            y: root.height - height
            label: modelData.label || ""
            onActivated: root.markerActivated(modelData.id)
            onMenuRequested: (x, y) => root.markerMenuRequested(modelData.id, x, y)
        }
    }
    PointerPad {
        anchors.fill: parent
        z: -1
        onPositioned: x => root.seekRequested(root._ticksAt(x))
    }
    DragHandler {
        id: range
        property real from
        property real to
        target: null
        acceptedModifiers: Qt.ShiftModifier
        onCentroidChanged: if (active) {
            from = Math.min(centroid.pressPosition.x, centroid.position.x)
            to = Math.max(centroid.pressPosition.x, centroid.position.x)
        }
        onActiveChanged: if (!active && root._ticksAt(to) > root._ticksAt(from))
            root.rangePicked(root._ticksAt(from), root._ticksAt(to), to)
    }
    Rectangle {
        visible: range.active
        x: range.from
        width: range.to - range.from
        height: parent.height
        color: Theme.transparent
        border.width: Theme.focusWidth
        border.color: Theme.accent
    }
}
