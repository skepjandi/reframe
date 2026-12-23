import QtQuick
import QtQuick.Layouts

// Tone curves for color grading: a channel tab strip (All, Red, Green, Blue) over a points-mode
// CurveEditor, with a reset. `curves` maps channel id -> flat [x0,y0,...] points (identity when
// absent); `follows` is the same from the host's state. Signals: curveChanged(string channel, var points) on every edit,
// curveCommitted(string channel) when the drag ends, curveReset(string channel).
ColumnLayout {
    id: root
    property var curves: ({})
    property var follows: undefined
    onFollowsChanged: if (follows !== undefined) curves = follows
    Component.onCompleted: if (follows !== undefined) curves = follows
    property int channel: 0
    readonly property var channels: [
        { id: "master", label: "All" }, { id: "red", label: "Red" },
        { id: "green", label: "Green" }, { id: "blue", label: "Blue" }
    ]
    readonly property string channelId: channels[channel].id
    readonly property var identity: [0, 0, 1, 1]
    signal curveChanged(string channel, var points)
    signal curveCommitted(string channel)
    signal curveReset(string channel)

    function _set(points) {
        var next = Object.assign({}, curves)
        next[channelId] = points
        curves = next
    }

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
        follows: root.curves[root.channelId] !== undefined ? root.curves[root.channelId] : root.identity
        Layout.fillWidth: true
        Layout.fillHeight: true
        onEdited: points => {
            root._set(points)
            root.curveChanged(root.channelId, points)
        }
        onCommitted: root.curveCommitted(root.channelId)
    }
    Txt {
        Layout.fillWidth: true
        text: "Double-tap the curve to add a point, a point to remove it"
        small: true
        muted: true
        wrapMode: Text.WordWrap
    }
    Btn {
        text: "Reset curve"
        icon: "rotate-ccw"
        Layout.alignment: Qt.AlignRight
        onActivated: {
            root._set(root.identity)
            root.curveReset(root.channelId)
        }
    }
}
