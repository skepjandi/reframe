import QtQuick

// The sheet that starts a project: pick a canvas shape, then Create. `presets` is the registry's
// aspect list [{id, label, ratio_w, ratio_h, width, height}]. Signal: created(width, height).
BottomSheet {
    id: root
    property var presets: []
    property int current: 0
    signal created(int width, int height)

    title: qsTr("New project")
    autoHeight: true
    onAboutToShow: current = Math.max(0, _indexOf("vertical9x16"))

    function _indexOf(id) {
        for (var i = 0; i < presets.length; i++)
            if (presets[i].id === id)
                return i
        return -1
    }

    Column {
        width: parent.width
        spacing: Theme.space3
        topPadding: Theme.space1
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            text: qsTr("Canvas shape")
            muted: true
            small: true
            font.weight: Font.Medium
        }
        Grid {
            id: grid
            x: Theme.space3
            columns: 4
            spacing: Theme.space2
            readonly property real cell: Math.floor((root.width - 2 * Theme.space3 - 3 * spacing) / 4)
            Repeater {
                model: root.presets
                delegate: Interactive {
                    id: tile
                    required property int index
                    required property var modelData
                    readonly property bool on: root.current === index
                    readonly property real longSide: Theme.controlProminent
                    width: grid.cell
                    height: Theme.rowTall + Theme.space5
                    name: qsTr("Canvas %1").arg(modelData.label)
                    selected: on
                    Accessible.role: Accessible.RadioButton
                    Accessible.checkable: true
                    Accessible.checked: on
                    onActivated: root.current = index
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: tile.on ? Theme.selectedFill : Theme.raised
                        border.width: tile.on ? Theme.focusWidth : Theme.borderWidth
                        border.color: tile.on ? Theme.accent : Theme.border
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: tile.stateLayer
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: Theme.space2
                        Item {
                            width: tile.longSide
                            height: tile.longSide
                            anchors.horizontalCenter: parent.horizontalCenter
                            Rectangle {
                                readonly property real rw: tile.modelData.ratio_w
                                readonly property real rh: tile.modelData.ratio_h
                                anchors.centerIn: parent
                                width: rw >= rh ? tile.longSide : tile.longSide * rw / rh
                                height: rw >= rh ? tile.longSide * rh / rw : tile.longSide
                                radius: Theme.space1 / 2
                                color: Theme.transparent
                                border.width: Theme.focusWidth
                                border.color: tile.on ? Theme.accent : Theme.muted
                            }
                        }
                        Txt {
                            text: tile.modelData.label
                            small: true
                            mono: true
                            color: tile.on ? Theme.accent : Theme.text
                            anchors.horizontalCenter: parent.horizontalCenter
                        }
                    }
                }
            }
        }
        Txt {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            visible: root.presets.length > 0
            text: root.presets.length > root.current
                  ? qsTr("%1 × %2 px").arg(root.presets[root.current].width).arg(root.presets[root.current].height) : ""
            muted: true
            small: true
            mono: true
        }
        Btn {
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            implicitHeight: Theme.rowTall
            text: qsTr("Create project")
            icon: "plus"
            variant: "primary"
            enabled: root.presets.length > 0
            onActivated: {
                var preset = root.presets[root.current]
                root.close()
                root.created(preset.width, preset.height)
            }
        }
    }
}
