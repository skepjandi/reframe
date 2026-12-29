import QtQuick
import QtQuick.Controls

// A grid of choice tiles: filters, effects and transitions. `model` is [{id, name}]; `current` the
// applied id ("" for none). The first tile clears the choice when `noneLabel` is set.
// A tile shows its choice: `picture` (a URL) or `shape` (a mask's shape, or {w, h}) of its entry, or what
// the session makes of the selected clip: `lookKind` (see crates/session/src/look.rs), `lookClip` and
// `lookKey` ("" for no picture), with the entry's `look` or `id`. Without any of them it shows `icon`.
// Something that moves does so under the pointer, and on touch once it is picked.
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
    property string lookKind: ""
    property var lookClip: 0
    property string lookKey: ""
    property string _pointed: ""
    property int _phase: 0
    readonly property string _moving: ["head", "tail", "in", "out", "loop", "whole"].indexOf(lookKind) < 0 || lookKey === "" ? ""
                                      : Theme.touch ? current : _pointed
    function _picture(entry) {
        if (entry.none === true)
            return ""
        if (entry.picture)
            return entry.picture
        if (lookKind === "" || lookKey === "")
            return ""
        return "image://thumbs/look/" + [lookClip, lookKind, entry.look || entry.id, Math.min(256, Math.ceil(Theme.rowTall * Screen.devicePixelRatio)), lookKey].join("/")
                + (_moving === entry.id && !Theme.reducedMotion ? "/" + _phase : "")
    }
    on_MovingChanged: _phase = 0
    Timer {
        interval: 125 // the session has 8 pictures of a round, which takes a second
        repeat: true
        running: root._moving !== "" && root.visible && !Theme.reducedMotion
        onTriggered: root._phase = (root._phase + 1) % 8
    }
    signal picked(string id)
    signal pointed(string id) // the tile under the pointer, or ""
    signal cleared

    // one height for all tiles, also while their pictures are made
    readonly property bool _pictured: (lookKind !== "" && lookKey !== "") || model.some(function (entry) { return !!entry.picture })
    readonly property var entries: noneLabel === "" ? model : [{ id: "", name: noneLabel, none: true }].concat(model)
    Accessible.role: Accessible.List
    Accessible.name: name

    GridView {
        id: grid
        // The tiles end where other controls do: the space around each, and the lane of the bar, lie outside.
        anchors.fill: parent
        anchors.margins: -Theme.space1
        anchors.rightMargin: Theme.touch ? -Theme.space1 : -Theme.space3
        anchors.bottomMargin: 0
        clip: true
        model: root.entries
        cellWidth: Math.floor((root.width + 2 * Theme.space1) / root.columns)
        cellHeight: Theme.rowTall + Theme.space5 + (root._pictured ? Theme.space5 : 0)
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: ThemedScrollBar {}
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
                onHoveredChanged: {
                    root._pointed = hovered && cell.entry.none !== true ? cell.entry.id : ""
                    root.pointed(root._pointed)
                }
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
                    Item {
                        anchors.horizontalCenter: parent.horizontalCenter
                        width: parent.width
                        height: root._pictured ? Theme.rowTall : Theme.iconSize
                        Image {
                            id: picture
                            anchors.fill: parent
                            source: root._picture(cell.entry)
                            fillMode: Image.PreserveAspectFit
                            asynchronous: true
                            retainWhileLoading: true
                        }
                        ShapeMark {
                            anchors.centerIn: parent
                            visible: cell.entry.shape !== undefined
                            shape: cell.entry.shape || ""
                            color: cell.on ? Theme.accent : Theme.muted
                            size: Theme.iconSizeLarge
                        }
                        Icon {
                            anchors.centerIn: parent
                            visible: picture.status !== Image.Ready && cell.entry.shape === undefined
                            name: cell.entry.none === true ? "circle-x" : root.icon
                            color: cell.on ? Theme.accent : Theme.muted
                        }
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
