import QtQuick
import QtQuick.Layouts

// A picker panel for filters, effects and transitions: a grid of tiles, the applied one marked, and
// (for a filter) its strength. It needs a selected clip; without one it says so.
// Properties: model [{id, name}], current (applied id), hasClip, icon, noneLabel, name,
//   amount (0..1, shown when `showAmount` and something is applied), seconds and maxSeconds (the
//   length, shown when `showLength` and something is applied), hint.
// Signals: picked(id), cleared(), amountMoved(real), lengthMoved(seconds).
ColumnLayout {
    id: root
    property var model: []
    property string current: ""
    property bool hasClip: false
    property string icon: "sparkles"
    property string noneLabel: ""
    property string name: qsTr("Options")
    property bool showAmount: false
    property real amount: 1
    property string hint: qsTr("Select a clip to apply this")
    property string previewKind: ""
    property var previewClip: 0
    property string previewKey: "base"
    // a length in seconds, shown while something is applied
    property bool showLength: false
    property real seconds: 0.5
    property real maxSeconds: 2
    signal lengthMoved(real seconds)
    signal picked(string id)
    signal cleared
    signal amountMoved(real value)

    spacing: Theme.space2

    StackedSlider {
        visible: root.hasClip && root.showAmount && root.current !== ""
        Layout.fillWidth: true
        label: qsTr("Intensity")
        from: 0
        to: 1
        step: 0.01
        defaultValue: 1
        follows: root.amount
        onMoved: v => root.amountMoved(v)
    }
    StackedSlider {
        visible: root.hasClip && root.showLength && root.current !== ""
        Layout.fillWidth: true
        label: qsTr("Length")
        from: 0.1
        to: Math.max(0.2, root.maxSeconds)
        step: 0.1
        decimals: 1
        suffix: " s"
        defaultValue: 0.5
        follows: root.seconds
        onMoved: v => root.lengthMoved(v)
    }
    OptionGrid {
        visible: root.hasClip || root.previewKind !== ""
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: root.name
        model: root.model
        current: root.current
        icon: root.icon
        previewKind: root.previewKind
        previewClip: root.previewClip
        previewKey: root.previewKey
        choicesEnabled: root.hasClip
        onPicked: id => root.picked(id)
        onCleared: root.cleared()
    }
    EmptyState {
        visible: !root.hasClip && root.previewKind === ""
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: root.icon
        title: qsTr("No clip selected")
        hint: root.hint
    }
}
