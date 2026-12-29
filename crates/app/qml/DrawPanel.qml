import QtQuick
import QtQuick.Layouts

// Drawing and the layers of the open graphic: tools, lining up, and a list to name, hide, lock and
// reorder by dragging.
// Properties: graphic (the inspector's `graphic`, or null), canOpen (a graphic, text or sticker is
//   selected), tool, pictures ([{id, name}]), pivotShown. Signals: toolPicked(tool, picture), openRequested(),
//   closeRequested(), arranged(how), pointsRequested(on), pointsEdited(how), pathRequested(), pivotToggled(on), layerPicked(id, add), layerChanged(id, set),
//   layerMoved(id, parent, index), gradientPicked(path) ("" ends it), gradientEdited(args).
// `gradientPath` is the gradient whose handles are on the picture; `kit` are the colours of the brand kit.
ScrollArea {
    id: root
    name: qsTr("Draw")
    property var graphic: null
    property bool canOpen: false
    property string tool: "select"
    property var pictures: []
    property bool pivotShown: false
    property string gradientPath: ""
    property var kit: null
    readonly property var gradients: graphic ? graphic.gradients || [] : []
    readonly property var gradient: gradients.filter(function (own) { return own.path === root.gradientPath })[0] || gradients[0] || null
    // cropping: `cropRatio` (0: any shape) and `levelling` are the host's
    readonly property var crop: graphic ? graphic.crop || null : null
    property real cropRatio: 0
    property bool levelling: false
    readonly property var parts: graphic ? graphic.parts || [] : []
    property int photoPart: -1
    signal photoPartPicked(int part)
    readonly property var brush: graphic ? graphic.brush || null : null
    property var brushLook: ({ size: 60, softness: 0.5, strength: 1, erase: false, color: "" })
    property bool takingFrom: false
    signal brushLookPicked(var look)
    readonly property var pick: graphic ? graphic.pick || null : null
    property bool pickAway: false
    signal pickAwayToggled(bool on)
    signal takingToggled(bool on)
    // making pictures with a model
    readonly property var remake: graphic ? graphic.remake || null : null
    property var making: ({ makers: [], jobs: [] })
    property var run: function (action, args) { return ({ ok: false }) }
    property var clip: null
    property var room: [0, 0]
    property var marking: ({ "with": "frame", size: 60, erase: false })
    property var extend: null
    signal makeRequested(var asked)
    signal setupRequested
    signal markingPicked(var marking)
    signal extendPicked(var sides)
    signal photoRan(string action, var args)
    signal cropRatioPicked(real ratio)
    signal levellingToggled(bool on)
    signal gradientPicked(string path)
    signal gradientEdited(var args)
    function gradientName(path) {
        if (path.indexOf("fills.") === 0) return qsTr("Fill %1").arg(Number(path.split(".")[1]) + 2)
        if (path.indexOf("strokes.") === 0) return qsTr("Line %1").arg(Number(path.split(".")[1]) + 2)
        return path === "stroke.paint" ? qsTr("Line") : qsTr("Fill")
    }
    readonly property bool cut: layers.some(function (layer) { return layer.selected && (layer.cuts || layer.cut_by !== null && layer.cut_by !== undefined) })
    signal toolPicked(string tool, var picture)
    signal openRequested
    signal closeRequested
    signal arranged(string how)
    signal pointsRequested(bool on)
    signal pointsEdited(string how)
    signal pathRequested
    signal pivotToggled(bool on)
    signal layerPicked(var id, bool add)
    signal layerChanged(var id, var set)
    signal layerMoved(var id, var parent, int index)

    readonly property var layers: graphic ? graphic.layers : []
    readonly property var points: graphic ? graphic.points || null : null
    readonly property var chosenKinds: layers.filter(function (layer) { return layer.selected }).map(function (layer) { return layer.kind })
    readonly property bool combined: layers.some(function (layer) { return layer.selected && !!layer.combine })
    readonly property bool shapes: layers.every(function (layer) { return !layer.selected || layer.shape !== false })
    readonly property bool grouped: chosenKinds.indexOf("group") >= 0
    function fits(way) {
        return selected >= way.least && (!way.combined || combined) && (!way.cut || cut) && (!way.shapes || shapes) && (!way.grouped || grouped)
    }
    readonly property bool isText: chosenKinds.indexOf("text") >= 0
    readonly property bool canBecomePath: chosenKinds.length > 0 && chosenKinds.every(function (kind) { return ["text", "rectangle", "ellipse", "polygon"].indexOf(kind) >= 0 })
    readonly property int selected: graphic ? graphic.nodes.length : 0
    readonly property var tools: [
        { id: "select", icon: "mouse-pointer-2", name: qsTr("Select") }, { id: "rectangle", icon: "square", name: qsTr("Rectangle") },
        { id: "ellipse", icon: "circle", name: qsTr("Ellipse") }, { id: "triangle", icon: "triangle", name: qsTr("Triangle") },
        { id: "star", icon: "star", name: qsTr("Star") }, { id: "line", icon: "minus", name: qsTr("Line") },
        { id: "arrow", icon: "arrow-right", name: qsTr("Arrow") }, { id: "pen", icon: "spline", name: qsTr("Pen") },
        { id: "painting", icon: "brush", name: qsTr("Brush") },
        { id: "text", icon: "type", name: qsTr("Text") }, { id: "image", icon: "image", name: qsTr("Picture") }
    ]
    readonly property var ways: [
        { how: "left", icon: "align-start-vertical", name: qsTr("Left edges"), least: 1 },
        { how: "center", icon: "align-center-vertical", name: qsTr("Middle, across"), least: 1 },
        { how: "right", icon: "align-end-vertical", name: qsTr("Right edges"), least: 1 },
        { how: "top", icon: "align-start-horizontal", name: qsTr("Top edges"), least: 1 },
        { how: "middle", icon: "align-center-horizontal", name: qsTr("Middle, down"), least: 1 },
        { how: "bottom", icon: "align-end-horizontal", name: qsTr("Bottom edges"), least: 1 },
        { how: "spread_across", icon: "move-horizontal", name: qsTr("Equal gaps across"), least: 3 },
        { how: "spread_down", icon: "move-vertical", name: qsTr("Equal gaps down"), least: 3 },
        { how: "unite", icon: "layers", name: qsTr("Unite the shapes"), least: 2, shapes: true },
        { how: "subtract", icon: "blend", name: qsTr("Cut the upper shapes out of the lowest"), least: 2, shapes: true },
        { how: "intersect", icon: "contrast", name: qsTr("Keep only where the shapes meet"), least: 2, shapes: true },
        { how: "exclude", icon: "ban", name: qsTr("Keep only where the shapes do not meet"), least: 2, shapes: true },
        { how: "flatten", icon: "spline", name: qsTr("Make one path of the combined shapes"), least: 1, combined: true },
        { how: "mask", icon: "square-dashed", name: qsTr("Use the upper layer as a mask for the others"), least: 2 },
        { how: "release_mask", icon: "expand", name: qsTr("Release the mask"), least: 1, cut: true },
        { how: "group", icon: "group", name: qsTr("Group (Ctrl+G)"), least: 1 },
        { how: "ungroup", icon: "ungroup", name: qsTr("Ungroup (Ctrl+Shift+G)"), least: 1, grouped: true },
        { how: "forward", icon: "arrow-up", name: qsTr("One up (])"), least: 1 },
        { how: "backward", icon: "arrow-down", name: qsTr("One down ([)"), least: 1 },
        { how: "duplicate", icon: "copy", name: qsTr("Duplicate (Ctrl+D)"), least: 1 },
        { how: "delete", icon: "trash", name: qsTr("Delete"), least: 1 }
    ]
    readonly property var icons: ({ group: "folder", rectangle: "square", ellipse: "circle", polygon: "triangle", path: "spline",
                                    text: "type", image: "image", chart: "chart-spline", mark: "highlighter", particles: "sparkles", painting: "brush", device: "smartphone" })

    // Where a layer goes when it is let go above the row `to` of the list (`layers.length`: under all).
    // Onto a group it goes into it, on top. Null when it would be put into itself.
    function target(from, to, onto) {
        var layer = layers[from]
        if (onto) {
            var group = layers[to]
            if (!group || group.kind !== "group" || group.id === layer.id || _inside(group, layer.id))
                return null
            return { parent: group.id, index: layers.filter(function (l) { return l.parent === group.id && l.id !== layer.id }).length }
        }
        var next = layers[to]
        if (!next)
            return { parent: null, index: 0 }
        if (next.id === layer.id || _inside(next, layer.id))
            return null
        // above `next`: one higher than it, not counting the layer itself
        var below = next.parent === layer.parent && layer.index < next.index ? 1 : 0
        return { parent: next.parent, index: next.index + 1 - below }
    }
    function _inside(layer, id) {
        while (layer && layer.parent !== null) {
            if (layer.parent === id)
                return true
            var up = layer.parent
            layer = layers.filter(function (l) { return l.id === up })[0]
        }
        return false
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2

        Flow {
            Layout.fillWidth: true
            spacing: Theme.space1
            Repeater {
                model: root.tools
                delegate: IconBtn {
                    required property var modelData
                    icon: modelData.icon
                    name: modelData.name
                    size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                    selected: root.brush !== null ? modelData.id === "painting" && root.brush.what === "painting" : root.tool === modelData.id
                    Rectangle {
                        anchors.fill: parent
                        z: -1
                        radius: Theme.radiusSmall
                        color: parent.selected ? Theme.selectedFill : Theme.transparent
                    }
                    onActivated: {
                        if (modelData.id === "image" && root.pictures.length > 0)
                            pictureMenu.openAt(this)
                        else if (modelData.id === "painting")
                            root.photoRan("open_brush", { "for": "painting" })
                        else
                            root.toolPicked(modelData.id, null)
                    }
                }
            }
        }
        PopupMenu {
            id: pictureMenu
            name: qsTr("Picture to put in")
            model: [{ id: "", label: qsTr("An empty box, for a model to fill"), icon: "square-dashed" }].concat(root.pictures.map(function (picture) { return { id: picture.id, label: picture.name, icon: "image" } }))
            onTriggered: (index, entry) => root.toolPicked("image", entry.id === "" ? null : entry.id)
        }
        Txt {
            visible: root.graphic === null
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            text: root.canOpen ? qsTr("Open what is selected to change its parts, or draw something new.")
                               : qsTr("Choose a shape and draw on the picture. It becomes a graphic at the playhead.")
        }
        Btn {
            visible: root.graphic === null && root.canOpen
            text: qsTr("Edit the parts")
            icon: "square-pen"
            variant: "primary"
            onActivated: root.openRequested()
        }

        RowLayout {
            visible: root.points !== null || (root.graphic !== null && root.graphic.can_open_points === true)
            Layout.fillWidth: true
            Txt { text: qsTr("Points"); font.weight: Font.Medium; Layout.fillWidth: true }
            Btn {
                text: root.points !== null ? qsTr("Done") : qsTr("Edit points")
                name: root.points !== null ? qsTr("Done with the points") : qsTr("Edit points")
                icon: root.points !== null ? "check" : "spline"
                onActivated: root.pointsRequested(root.points === null)
            }
        }
        Flow {
            visible: root.points !== null
            Layout.fillWidth: true
            spacing: Theme.space1
            Repeater {
                model: PointWays.of(root.points)
                delegate: IconBtn {
                    required property var modelData
                    icon: modelData.icon
                    name: modelData.label
                    size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                    enabled: modelData.enabled === true
                    checked: modelData.checked
                    onActivated: root.pointsEdited(modelData.how)
                }
            }
        }
        Txt {
            visible: root.points !== null && root.points.is_shape
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            muted: true
            small: true
            text: qsTr("This shape becomes a path when you change a point.")
        }
        Btn {
            visible: root.points === null && root.canBecomePath
            text: qsTr("Turn into a path")
            icon: "spline"
            onActivated: root.isText ? toPath.open() : root.pathRequested()
        }
        Modal {
            id: toPath
            title: qsTr("Turn the text into a path?")
            acceptText: qsTr("Turn into a path")
            onAccepted: root.pathRequested()
            Txt {
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.margins: Theme.space4
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                text: qsTr("The letters can be reshaped then, but the words can no longer be typed. You can undo it.")
            }
        }

        CropTools {
            visible: root.crop !== null || (root.graphic !== null && root.graphic.can_crop === true)
            Layout.fillWidth: true
            crop: root.crop
            ratio: root.cropRatio
            original: root.graphic && root.graphic.photo_ratio ? root.graphic.photo_ratio : 0
            levelling: root.levelling
            onOpened: root.photoRan("open_crop", {})
            onDone: root.photoRan("close_crop", {})
            onRan: (action, args) => root.photoRan(action, args)
            onRatioPicked: ratio => root.cropRatioPicked(ratio)
            onLevellingToggled: on => root.levellingToggled(on)
        }
        PickTools {
            visible: root.pick !== null || (root.crop === null && root.brush === null && root.chosenKinds.length === 1 && root.chosenKinds[0] === "image")
            Layout.fillWidth: true
            pick: root.pick
            away: root.pickAway
            onRan: (action, args) => root.photoRan(action, args)
            onAwayToggled: on => root.pickAwayToggled(on)
        }
        RemakeTools {
            visible: remake !== null && root.crop === null && root.brush === null && root.pick === null
            Layout.fillWidth: true
            remake: root.remake
            mark: root.graphic ? root.graphic.mark || null : null
            node: root.selected === 1 ? root.graphic.nodes[0] : null
            clip: root.clip
            making: root.making
            run: root.run
            marking: root.marking
            extend: root.extend
            room: root.room
            box: {
                var one = root.graphic && (root.graphic.boxes || []).length === 1 ? root.graphic.boxes[0] : null
                var by = root.graphic ? root.graphic.scale : 1
                return one === null ? null : { x: (one.x - one.width / 2) / by, y: (one.y - one.height / 2) / by, width: one.width / by, height: one.height / by }
            }
            onRan: (action, args) => root.photoRan(action, args)
            onMakeRequested: asked => root.makeRequested(asked)
            onSetupRequested: root.setupRequested()
            onMarkingPicked: marking => root.markingPicked(marking)
            onExtendPicked: sides => root.extendPicked(sides)
        }
        BrushTools {
            visible: root.crop === null && root.pick === null && (root.brush !== null || root.selected === 1)
            Layout.fillWidth: true
            brush: root.brush
            look: root.brushLook
            kit: root.kit
            isPicture: root.chosenKinds.length === 1 && root.chosenKinds[0] === "image"
            isCutout: isPicture && root.layers.some(function (layer) { return layer.selected && layer.cutout === true })
            taking: root.takingFrom
            onRan: (action, args) => root.photoRan(action, args)
            onLookPicked: look => root.brushLookPicked(look)
            onTakingToggled: on => root.takingToggled(on)
        }
        RowLayout {
            visible: root.parts.length > 0 && root.crop === null
            Layout.fillWidth: true
            spacing: Theme.space1
            Txt { text: qsTr("Handles of a part"); Layout.fillWidth: true; elide: Text.ElideRight }
            Repeater {
                model: root.parts.length
                delegate: Chip {
                    required property int index
                    text: String(index + 1)
                    name: qsTr("Handles of part %1").arg(index + 1)
                    selected: root.photoPart === index
                    onActivated: root.parts[index].painted ? root.photoRan("open_brush", { "for": "part", part: index })
                                                                   : root.photoPartPicked(root.photoPart === index ? -1 : index)
                }
            }
        }
        Interactive { // as long as it is held
            id: original
            visible: root.graphic !== null && root.graphic.has_photo_look === true
            Layout.fillWidth: true
            implicitHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
            name: qsTr("Hold to see the original")
            Accessible.role: Accessible.Button
            Accessible.name: name
            onPressedChanged: root.photoRan("show_original", { on: pressed })
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                color: original.pressed ? Theme.selectedFill : original.stateLayer
                border.width: Theme.borderWidth
                border.color: Theme.border
            }
            Txt { anchors.centerIn: parent; text: original.name }
        }

        RowLayout {
            visible: root.gradient !== null
            Layout.fillWidth: true
            Txt { text: qsTr("Gradient"); font.weight: Font.Medium; Layout.fillWidth: true }
            Dropdown {
                visible: root.gradients.length > 1
                name: qsTr("Which gradient")
                model: root.gradients.map(function (own) { return { value: own.path, label: root.gradientName(own.path) } })
                selection: root.gradients.indexOf(root.gradient)
                onPicked: (index, value) => root.gradientPicked(value)
            }
            IconBtn {
                icon: "vector-square"
                name: qsTr("Handles on the picture")
                size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                checkable: true
                follows: root.gradientPath !== ""
                onToggled: on => root.gradientPicked(on && root.gradient ? root.gradient.path : "")
            }
        }
        GradientList {
            visible: root.gradient !== null
            Layout.fillWidth: true
            gradient: root.gradient
            kit: root.kit
            onEdited: args => root.gradientEdited(Object.assign({ path: root.gradient.path }, args))
        }

        Txt { visible: root.selected > 0; text: qsTr("Arrange"); font.weight: Font.Medium }
        Flow {
            visible: root.selected > 0
            Layout.fillWidth: true
            spacing: Theme.space1
            Repeater {
                model: root.ways
                delegate: IconBtn {
                    required property var modelData
                    icon: modelData.icon
                    name: modelData.name
                    size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                    enabled: root.fits(modelData)
                    onActivated: root.arranged(modelData.how)
                }
            }
            IconBtn {
                icon: "crosshair"
                name: qsTr("Move the point it turns about")
                size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                checkable: true
                follows: root.pivotShown
                onToggled: on => root.pivotToggled(on)
            }
        }

        RowLayout {
            visible: root.graphic !== null
            Layout.fillWidth: true
            Txt { text: qsTr("Layers"); font.weight: Font.Medium; Layout.fillWidth: true }
            Btn { text: qsTr("Done"); icon: "check"; onActivated: root.closeRequested() }
        }
        Txt { // who made the layer that is picked
            readonly property var own: root.layers.filter(function (layer) { return layer.selected })[0]
            readonly property string maker: own && root.selected === 1 ? own.maker || "hand" : ""
            visible: maker === "agent" || maker === "generated"
            Layout.fillWidth: true
            text: maker === "generated" ? qsTr("Generated with these words: %1").arg(own.words) : qsTr("Made by the agent")
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.WordWrap
            maximumLineCount: 4
        }
        Column {
            id: list
            visible: root.graphic !== null
            Layout.fillWidth: true
            readonly property real rowHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
            property int held: -1
            property real at: 0 // where the held row is, from the top
            readonly property int over: Math.max(0, Math.min(root.layers.length, Math.floor(at / rowHeight + 0.25)))
            readonly property bool onto: {
                var part = at / rowHeight - Math.floor(at / rowHeight)
                var row = root.layers[Math.floor(at / rowHeight)]
                return row !== undefined && row.kind === "group" && part > 0.3 && part < 0.7
            }
            function drop() {
                var to = onto ? Math.floor(at / rowHeight) : over
                var layer = root.layers[held]
                var place = layer ? root.target(held, to, onto) : null
                held = -1
                if (place !== null)
                    root.layerMoved(layer.id, place.parent, place.index)
            }
            Repeater {
                model: root.layers.length
                delegate: Interactive {
                    id: row
                    required property int index
                    readonly property var own: root.layers[index] || ({ id: 0, name: "", kind: "", depth: 0, hidden: false, locked: false, selected: false })
                    readonly property string cutBy: {
                        var by = own.cut_by
                        var cutter = by === null || by === undefined ? undefined : root.layers.filter(function (layer) { return layer.id === by })[0]
                        return cutter ? cutter.name : ""
                    }
                    property bool naming: false
                    width: list.width
                    height: list.rowHeight
                    name: own.name + ", " + own.kind + (own.hidden ? qsTr(", hidden") : "") + (own.locked ? qsTr(", locked") : "") + (own.cuts ? qsTr(", is a mask") : "") + (cutBy !== "" ? qsTr(", cut by %1").arg(cutBy) : "") + (own.touched ? qsTr(", changed by the agent") : "")
                          + (own.maker === "generated" ? qsTr(", generated") : own.maker === "agent" ? qsTr(", made by the agent") : "")
                    selected: own.selected
                    keyActivates: !naming
                    onActivated: root.layerPicked(own.id, false)
                    Keys.onPressed: event => {
                        if (event.key === Qt.Key_F2) naming = true
                        else if ((event.modifiers & Qt.AltModifier) && event.key === Qt.Key_Up) root.arrangedFor(own, "forward")
                        else if ((event.modifiers & Qt.AltModifier) && event.key === Qt.Key_Down) root.arrangedFor(own, "backward")
                        else return
                        event.accepted = true
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: row.selected ? Theme.selectedFill : row.stateLayer
                        opacity: list.held === row.index ? 0.5 : 1
                    }
                    Rectangle { // where the held layer would go
                        visible: list.held >= 0 && (list.onto ? Math.floor(list.at / list.rowHeight) === row.index : list.over === row.index)
                        width: parent.width
                        height: list.onto ? parent.height : Theme.focusWidth
                        radius: list.onto ? Theme.radiusSmall : 0
                        color: list.onto ? Theme.transparent : Theme.accent
                        border.width: list.onto ? Theme.focusWidth : 0
                        border.color: Theme.accent
                    }
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: Theme.space1 + Math.min(row.own.depth, 6) * Theme.space3
                        spacing: Theme.space1
                        opacity: row.own.hidden ? Theme.disabledOpacity : 1
                        Item {
                            Layout.preferredWidth: list.rowHeight * 0.7
                            Layout.fillHeight: true
                            Icon { anchors.centerIn: parent; name: "grip-vertical"; size: Theme.iconSizeSmall; color: Theme.muted }
                            PointerPad {
                                anchors.fill: parent
                                cursor: Qt.SizeVerCursor
                                onPositioned: (x, y) => {
                                    list.held = row.index
                                    list.at = Math.max(0, Math.min(list.height, mapToItem(list, x, y).y))
                                }
                                onReleased: list.drop()
                            }
                        }
                        Icon { name: row.own.combine ? "blend" : root.icons[row.own.kind] || "square"; size: Theme.iconSizeSmall; color: Theme.muted }
                        Txt {
                            visible: !row.naming
                            text: row.own.name
                            elide: Text.ElideRight
                            Layout.fillWidth: true
                            TapHandler { onDoubleTapped: row.naming = true }
                        }
                        Icon { // a mask, and what it cuts
                            visible: (row.own.cuts === true || row.cutBy !== "") && !row.naming
                            name: row.own.cuts ? "square-dashed" : "scissors"
                            size: Theme.iconSizeSmall
                            color: Theme.muted
                        }
                        Icon { // who made it; in the accent colour when an agent changed it last
                            visible: (row.own.touched === true || row.own.maker === "agent" || row.own.maker === "generated") && !row.naming
                            name: row.own.maker === "generated" ? "sparkles" : "bot"
                            size: Theme.iconSizeSmall
                            color: row.own.touched ? Theme.accent : Theme.muted
                        }
                        Field {
                            visible: row.naming
                            Layout.fillWidth: true
                            name: qsTr("Name of the layer")
                            follows: row.own.name
                            onVisibleChanged: if (visible) forceActiveFocus()
                            onCommitted: text => {
                                row.naming = false
                                if (text !== row.own.name)
                                    root.layerChanged(row.own.id, { name: text })
                            }
                        }
                        IconBtn {
                            size: list.rowHeight
                            icon: row.own.hidden ? "eye-off" : "eye"
                            name: (row.own.hidden ? qsTr("Show %1") : qsTr("Hide %1")).arg(row.own.name)
                            onActivated: root.layerChanged(row.own.id, { hidden: !row.own.hidden })
                        }
                        IconBtn {
                            size: list.rowHeight
                            icon: row.own.locked ? "lock" : "lock-open"
                            name: (row.own.locked ? qsTr("Unlock %1") : qsTr("Lock %1")).arg(row.own.name)
                            onActivated: root.layerChanged(row.own.id, { locked: !row.own.locked })
                        }
                    }
                }
            }
        }
    }
    function arrangedFor(layer, how) {
        layerPicked(layer.id, false)
        arranged(how)
    }
}
