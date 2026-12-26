import QtQuick
import QtQuick.Layouts

// The clip's motion: an entrance, an exit, a loop, or a camera move over the whole clip.
// Properties: inspector, inOut, loops, cameras (preset ids), slot. Signals: animationPicked(slot, id),
//   animationCleared(slot), durationMoved(slot, id, seconds), cameraPicked(id), cameraCleared().
ColumnLayout {
    id: root
    property var inspector: ({})
    property var inOut: []
    property var loops: []
    property var cameras: []
    property string slot: "in"
    signal animationPicked(string slot, string id)
    signal animationCleared(string slot)
    signal durationMoved(string slot, string id, real seconds)
    signal cameraPicked(string id)
    signal cameraCleared
    readonly property bool _camera: slot === "camera"
    readonly property var _applied: inspector["animation_" + (_camera ? "whole" : slot)] || null
    spacing: Theme.space2
    Segmented {
        Layout.fillWidth: true
        name: qsTr("Animation slot")
        model: [{value: "in", label: qsTr("In")}, {value: "out", label: qsTr("Out")}, {value: "loop", label: qsTr("Loop")},
                {value: "camera", label: qsTr("Camera")}]
        selection: ["in", "out", "loop", "camera"].indexOf(root.slot)
        onPicked: (index, value) => root.slot = value
    }
    StackedSlider {
        visible: root._applied !== null && !root._camera
        Layout.fillWidth: true
        label: root.slot === "loop" ? qsTr("Length of one cycle") : qsTr("Length")
        from: 0.1
        to: Math.max(0.2, Math.min(10, Format.ticksToSeconds(root.inspector.duration || 0)))
        step: 0.1
        decimals: 1
        suffix: " s"
        defaultValue: 0.5
        follows: root._applied ? Format.ticksToSeconds(root._applied.amount) : 0.5
        onMoved: v => root.durationMoved(root.slot, root._applied.id, v)
    }
    OptionGrid {
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: root._camera ? qsTr("Camera moves") : qsTr("Clip animation")
        icon: root._camera ? "camera" : "wand-sparkles"
        noneLabel: qsTr("None")
        model: (root._camera ? root.cameras : (root.slot === "loop" ? root.loops : root.inOut)).map(function(id) {
            return {id: id, name: Format.label(id)}
        })
        lookKind: root._camera ? "whole" : root.slot
        lookClip: root.inspector.clip || 0
        lookKey: root.inspector.look_key || ""
        current: root._applied ? root._applied.id : ""
        markNone: true
        onPicked: id => root._camera ? root.cameraPicked(id) : root.animationPicked(root.slot, id)
        onCleared: root._camera ? root.cameraCleared() : root.animationCleared(root.slot)
    }
}
