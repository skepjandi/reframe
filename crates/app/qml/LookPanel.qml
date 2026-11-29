import QtQuick
import QtQuick.Layouts

// A picker panel for filters, effects and transitions: a grid of tiles, the applied one marked, and
// (for a filter) its strength. It needs a selected clip; without one it says so.
// Properties: model [{id, name}], current (applied id), hasClip, icon, noneLabel, name,
//   amount (0..1, shown when `showAmount` and something is applied), hint.
// Signals: picked(id), cleared(), amountMoved(real).
ColumnLayout {
    id: root
    property var model: []
    property string current: ""
    property bool hasClip: false
    property string icon: "sparkles"
    property string noneLabel: ""
    property string name: "Options"
    property bool showAmount: false
    property real amount: 1
    property string hint: "Select a clip to apply this"
    signal picked(string id)
    signal cleared
    signal amountMoved(real value)

    spacing: Theme.space2

    StackedSlider {
        visible: root.hasClip && root.showAmount && root.current !== ""
        Layout.fillWidth: true
        label: "Intensity"
        from: 0
        to: 1
        step: 0.01
        defaultValue: 1
        value: root.amount
        onMoved: v => root.amountMoved(v)
    }
    OptionGrid {
        visible: root.hasClip
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: root.name
        model: root.model
        current: root.current
        icon: root.icon
        noneLabel: root.noneLabel
        onPicked: id => root.picked(id)
        onCleared: root.cleared()
    }
    EmptyState {
        visible: !root.hasClip
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: root.icon
        title: "No clip selected"
        hint: root.hint
    }
}
