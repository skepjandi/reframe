import QtQuick
import QtQuick.Layouts

// Tone curves for color grading: a channel tab strip (Luma, Red, Green, Blue) over a points-mode
// CurveEditor, with a reset. `curves` maps channel id -> flat [x0,y0,...] points (identity when
// absent). Signals: curveChanged(string channel, var points) on every edit,
// curveCommitted(string channel) when the drag ends, curveReset(string channel).
ColumnLayout {
    id: root
    property var curves: ({})
    property int channel: 0
    readonly property var channels: [
        { id: "luma", label: "Luma" }, { id: "red", label: "Red" },
        { id: "green", label: "Green" }, { id: "blue", label: "Blue" }
    ]
    readonly property var identity: [0, 0, 1, 1]
    signal curveChanged(string channel, var points)
    signal curveCommitted(string channel)
    signal curveReset(string channel)

    spacing: Theme.gap
    implicitWidth: 260
    implicitHeight: 280
    Accessible.role: Accessible.Grouping
    Accessible.name: "Curves"

    TabStrip {
        name: "Curve channel"
        model: root.channels
        selection: root.channel
        Layout.fillWidth: true
        onPicked: index => root.channel = index
    }
    CurveEditor {
        id: editor
        name: root.channels[root.channel].label + " curve"
        mode: "points"
        values: root.curves[root.channels[root.channel].id] !== undefined ? root.curves[root.channels[root.channel].id] : root.identity
        Layout.fillWidth: true
        Layout.fillHeight: true
        onEdited: points => {
            var next = Object.assign({}, root.curves)
            next[root.channels[root.channel].id] = points
            root.curves = next
            root.curveChanged(root.channels[root.channel].id, points)
        }
        onCommitted: root.curveCommitted(root.channels[root.channel].id)
    }
    Btn {
        text: "Reset curve"
        icon: "rotate-ccw"
        Layout.alignment: Qt.AlignRight
        onActivated: {
            var id = root.channels[root.channel].id
            var next = Object.assign({}, root.curves)
            next[id] = root.identity
            root.curves = next
            root.curveReset(id)
        }
    }
}
