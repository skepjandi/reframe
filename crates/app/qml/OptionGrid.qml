import QtQuick
import QtQuick.Controls

// A grid of choice tiles: entries may provide picture, shape, or ratio data; current is the applied
// id ("" for none). The first tile clears the choice when `noneLabel` is set.
// Properties: model, current, icon, noneLabel, columns. Signals: picked(id), cleared().
FocusScope {
    id: root
    property var model: []
    property string current: ""
    property string icon: "sparkles"
    property string noneLabel: ""
    // Whether the clearing tile is marked while nothing is applied (off when `current` is unknown).
    property bool markNone: true
    property int columns: Math.max(2, Math.floor(width / (Theme.rowTall * 1.6)))
    property string previewKind: ""
    property var previewClip: 0
    property string previewKey: "base"
    property string pointedId: ""
    property bool choicesEnabled: true
    property int previewPhase: 0
    function pictureFor(entry) {
        if (entry.picture)
            return entry.picture
        if (previewKind === "")
            return ""
        var look = entry.previewId === undefined ? entry.id : entry.previewId
        var source = "image://thumbs/look/" + previewClip + "/" + previewKind + "/" + look + "/" + Theme.rowTall + "/" + previewKey
        var motion = previewKind === "animation" || previewKind === "transition"
        var animate = motion && (pointedId === entry.id || (Theme.phone && current === entry.id))
        return source + (animate ? "/" + previewPhase : "")
    }
    Timer {
        interval: Theme.durationSlow
        repeat: true
        running: !Theme.reducedMotion && (root.previewKind === "animation" || root.previewKind === "transition")
                 && (root.pointedId !== "" || (Theme.phone && root.current !== ""))
        onTriggered: root.previewPhase = (root.previewPhase + 1) % 8
    }
    onCurrentChanged: grid.forceLayout()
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
        cellWidth: Math.floor((width - bar.gutter) / root.columns)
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
            onOnChanged: shapePreview.requestPaint()
            width: grid.cellWidth
            height: grid.cellHeight
            Interactive {
                anchors.fill: parent
                anchors.margins: Theme.space1
                enabled: root.choicesEnabled
                name: cell.entry.name
                selected: cell.on
                onHoveredChanged: {
                    root.pointedId = hovered && cell.entry.none !== true ? cell.entry.id : ""
                    root.pointed(root.pointedId)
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
                        width: Theme.rowTall
                        height: Theme.rowTall
                        visible: cell.entry.none !== true
                        objectName: "option-preview"
                        Image {
                            id: sampleImage
                            anchors.fill: parent
                            visible: !!source && status === Image.Ready
                            objectName: "option-picture"
                            source: parent.pictureSource
                            sourceSize: Qt.size(width, height)
                            fillMode: Image.PreserveAspectFit
                            asynchronous: true
                        }
                        Rectangle {
                            anchors.centerIn: parent
                            visible: cell.entry.ratioW > 0 && cell.entry.ratioH > 0
                            objectName: "option-ratio"
                            width: Math.min(parent.width, parent.height * cell.entry.ratioW / cell.entry.ratioH)
                            height: Math.min(parent.height, parent.width * cell.entry.ratioH / cell.entry.ratioW)
                            color: Theme.transparent
                            border.color: cell.on ? Theme.accent : Theme.text
                            border.width: Theme.focusWidth
                            radius: Theme.radiusSmall
                        }
                        Canvas {
                            id: shapePreview
                            anchors.fill: parent
                            visible: !!cell.entry.shape
                            objectName: "option-shape"
                            renderTarget: Canvas.Image
                            onPaint: {
                                var ctx = getContext("2d")
                                ctx.reset()
                                ctx.lineWidth = Theme.focusWidth
                                ctx.strokeStyle = Format.css(cell.on ? Theme.accent : Theme.text)
                                ctx.fillStyle = Format.css(cell.on ? Theme.selectedFill : Theme.raised)
                                var w = width, h = height, s = Math.min(w, h)
                                ctx.beginPath()
                                if (cell.entry.shape === "circle") ctx.ellipse(0, 0, w, h)
                                else if (cell.entry.shape === "linear") { ctx.moveTo(w / 2, 0); ctx.lineTo(w / 2, h) }
                                else if (cell.entry.shape === "mirror") { ctx.moveTo(0, 0); ctx.lineTo(0, h); ctx.moveTo(w, 0); ctx.lineTo(w, h) }
                                else if (cell.entry.shape === "heart") {
                                    for (var i = 0; i < 96; i++) {
                                        var t = i / 96 * 2 * Math.PI
                                        var y = -(13 * Math.cos(t) - 5 * Math.cos(2 * t) - 2 * Math.cos(3 * t) - Math.cos(4 * t))
                                        ctx.lineTo(w / 2 + 16 * Math.pow(Math.sin(t), 3) * s / 32, h / 2 + y * s / 32)
                                    }
                                    ctx.closePath()
                                } else if (cell.entry.shape === "star") {
                                    for (var j = 0; j < 10; j++) {
                                        var r = s / 2 * (j % 2 === 0 ? 1 : 0.5)
                                        var a = -Math.PI / 2 + j * Math.PI / 5
                                        ctx.lineTo(w / 2 + Math.cos(a) * r, h / 2 + Math.sin(a) * r)
                                    }
                                    ctx.closePath()
                                } else ctx.roundedRect(0, 0, w, h, Theme.radiusSmall, Theme.radiusSmall)
                                ctx.fill()
                                ctx.stroke()
                            }
                            onVisibleChanged: requestPaint()
                        }
                        Txt {
                            anchors.centerIn: parent
                            visible: !!cell.entry.sample
                            objectName: "option-sample"
                            text: cell.entry.sample || ""
                            color: cell.on ? Theme.accent : Theme.text
                            font.weight: Font.Medium
                            small: true
                        }
                        Icon {
                            anchors.centerIn: parent
                            visible: cell.entry.none === true || (!sampleImage.visible && !cell.entry.shape && !(cell.entry.ratioW > 0 && cell.entry.ratioH > 0) && !cell.entry.sample)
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
