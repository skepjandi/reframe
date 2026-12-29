import QtQuick

// A segmented control. `model` is an array of {value, label, icon}; `current` is the chosen index.
// `selection`, when set from the host's state (`selection: expr`), is the one source of truth: the
// control follows it, and snaps back to it when the host does not accept a pick. Binding `current`
// instead stops following the host after the first pick (the control assigns `current` itself).
// Signal: picked(int index, var value). Left/Right move the choice. Segments are at least the
// touch hit size in the touch class.
FocusScope {
    id: root
    property var model: []
    property int current: 0
    property var selection: undefined
    property string name: ""
    signal picked(int index, var value)

    function choose(i) {
        if (i < 0 || i >= model.length || i === current)
            return
        current = i
        picked(i, model[i].value)
        _follow()
    }
    function _follow() {
        if (selection !== undefined)
            current = selection
    }
    onSelectionChanged: _follow()
    Component.onCompleted: _follow()

    activeFocusOnTab: true
    implicitHeight: Theme.controlHeight
    implicitWidth: _labels.widest * model.length
    // Equal segments, or, when the longest label does not fit in its share, what each label needs.
    readonly property var _labels: {
        var widest = 0, together = 0
        for (var i = 0; i < segments.count; i++) {
            var need = segments.itemAt(i) ? segments.itemAt(i).implicitWidth : 0
            widest = Math.max(widest, need)
            together += need
        }
        return { widest: widest, together: together }
    }
    readonly property real _share: width / Math.max(1, model.length)
    Accessible.role: Accessible.Grouping
    Accessible.name: name
    Keys.onPressed: event => {
        if (event.key === Qt.Key_Right) { root.choose(current + 1); event.accepted = true }
        else if (event.key === Qt.Key_Left) { root.choose(current - 1); event.accepted = true }
    }

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: Theme.field
        border.width: Theme.borderWidth
        border.color: Theme.outline
    }
    Row {
        id: row
        height: parent.height
        Repeater {
            id: segments
            model: root.model
            delegate: Interactive {
                id: seg
                required property int index
                required property var modelData
                readonly property bool on: root.current === index
                height: row.height
                width: root._labels.widest <= root._share ? root._share
                     : implicitWidth + Math.max(0, root.width - root._labels.together) / Math.max(1, root.model.length)
                name: modelData.label !== undefined && modelData.label !== "" ? modelData.label : modelData.value
                selected: on
                activeFocusOnTab: false
                keyActivates: false
                implicitWidth: Math.max(Theme.controlHeight, segRow.implicitWidth + 2 * Theme.pad)
                Accessible.role: Accessible.RadioButton
                Accessible.checkable: true
                Accessible.checked: on
                onActivated: {
                    root.forceActiveFocus()
                    root.choose(index)
                }
                Rectangle {
                    anchors.fill: parent
                    anchors.margins: 2
                    radius: Theme.radiusSmall - 1
                    color: seg.on ? Theme.accent : seg.stateLayer
                }
                Row {
                    id: segRow
                    anchors.centerIn: parent
                    spacing: Theme.space1
                    Icon {
                        visible: !!seg.modelData.icon
                        name: seg.modelData.icon ? seg.modelData.icon : ""
                        size: Theme.iconSizeSmall
                        color: seg.on ? Theme.textOnAccent : Theme.text
                        anchors.verticalCenter: parent.verticalCenter
                    }
                    Txt {
                        visible: !!seg.modelData.label
                        text: seg.modelData.label ? seg.modelData.label : ""
                        color: seg.on ? Theme.textOnAccent : Theme.text
                        font.weight: Font.Medium
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }
            }
        }
    }
    FocusRing { visible: root.activeFocus }
}
