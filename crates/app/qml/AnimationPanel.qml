import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var inspector: ({})
    property var inOut: []
    property var loops: []
    property string slot: "in"
    signal animationPicked(string slot, string id)
    signal animationCleared(string slot)
    signal durationMoved(string path, real seconds)
    spacing: Theme.space2
    Segmented {
        Layout.fillWidth: true
        name: "Animation slot"
        model: [{value: "in", label: "In"}, {value: "out", label: "Out"}, {value: "loop", label: "Loop"}]
        current: root.slot === "in" ? 0 : (root.slot === "out" ? 1 : 2)
        onPicked: (index, value) => root.slot = value
    }
    OptionGrid {
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: "Clip animation"
        icon: "wand-sparkles"
        noneLabel: "None"
        model: (root.slot === "loop" ? root.loops : root.inOut).map(function(id) {
            return {id: id, name: id.replaceAll("_", " ")}
        })
        current: {
            var a = root.inspector["animation_" + root.slot]
            return a ? a.id : ""
        }
        onPicked: id => root.animationPicked(root.slot, id)
        onCleared: root.animationCleared(root.slot)
    }
}
