import QtQuick
import QtQuick.Controls

// A grid of choice tiles: filters, effects and transitions. `model` is [{id, name}]; `current` the
// applied id ("" for none). The first tile clears the choice when `noneLabel` is set.
// Properties: model, current, icon (tile glyph), noneLabel, columns. Signals: picked(id), cleared().
FocusScope {
    id: root
    property var model: []
    property string current: ""
    property string icon: "sparkles"
    property string noneLabel: ""
    // Whether the clearing tile is marked while nothing is applied (off when `current` is unknown).
    property bool markNone: true
    property int columns: Math.max(2, Math.floor(width / (Theme.rowTall * 1.6)))
    property string name: qsTr("Options")
    signal picked(string id)
    signal pointed(string id) // the tile under the pointer, or ""
    signal cleared

    readonly property var entries: noneLabel === "" ? model : [{ id: "", name: noneLabel, none: true }].concat(model)
    Accessible.role: Accessible.List
    Accessible.name: name

    GridView {
        id: grid
        anchors.fill: parent
        clip: true
        model: root.entries
        cellWidth: Math.floor((width - (Theme.touch ? 0 : bar.gridGutter(root.entries.length, root.columns, cellHeight, height))) / root.columns)
        cellHeight: Theme.rowTall + Theme.space5
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ThemedScrollBar { id: bar }
        delegate: Item {
            id: cell
            required property var modelData
            required property int index
            // the model is replaced wholesale when the selection changes; a dying delegate briefly sees undefined
            readonly property var entry: modelData || ({ id: "", name: "" })
            readonly property bool on: entry.none === true ? root.markNone && root.current === "" : root.current === entry.id
            width: grid.cellWidth
            height: grid.cellHeight
            Interactive {
                anchors.fill: parent
                anchors.margins: Theme.space1
                name: cell.entry.name
                selected: cell.on
                onHoveredChanged: root.pointed(hovered && cell.entry.none !== true ? cell.entry.id : "")
                Accessible.role: Accessible.Button
                Accessible.checkable: true
                Accessible.checked: cell.on
                onActivated: cell.entry.none === true ? root.cleared() : root.picked(cell.entry.id)
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: cell.on ? Theme.selectedFill : Theme.raised
                    border.width: cell.on ? Theme.focusWidth : Theme.borderWidth
                    border.color: cell.on ? Theme.accent : Theme.border
                }
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: parent.stateLayer
                }
                Column {
                    anchors.centerIn: parent
                    width: parent.width - Theme.space2
                    spacing: Theme.space1
                    Icon {
                        anchors.horizontalCenter: parent.horizontalCenter
                        name: cell.entry.none === true ? "circle-x" : root.icon
                        color: cell.on ? Theme.accent : Theme.muted
                    }
                    Txt {
                        width: parent.width
                        text: cell.entry.name
                        small: true
                        color: cell.on ? Theme.accent : Theme.text
                        horizontalAlignment: Text.AlignHCenter
                    }
                }
            }
        }
    }
}
