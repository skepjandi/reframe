import QtQuick
import QtQuick.Layouts

// The brand kit of the project: choosing one, changing its colours, type and shapes, and keeping it.
// Everything in the project that has a role in the kit follows.
// Properties: brand (the kit of the project or null), kits ([{id, name, own, brand}]), defaultKit
//   (the id new projects begin with, or ""), fonts, pictures ([{id, name}]). Signals: kitPicked(id),
//   brandEdited(brand), cleared(), saveRequested(), deleteRequested(id), defaultPicked(id),
//   importRequested(), exportRequested(), paletteRequested(asset), wantsFonts().
ScrollArea {
    id: root
    name: qsTr("Brand")
    property var brand: null
    property var kits: []
    property string defaultKit: ""
    property var fonts: []
    property var pictures: []
    readonly property var roles: [{ id: "background", label: qsTr("Background") }, { id: "surface", label: qsTr("Surface") },
                                  { id: "text", label: qsTr("Text") }, { id: "muted", label: qsTr("Muted text") },
                                  { id: "accent", label: qsTr("Accent") }]
    signal kitPicked(string id)
    signal brandEdited(var brand)
    signal cleared
    signal saveRequested
    signal deleteRequested(string id)
    signal defaultPicked(string id)
    signal importRequested
    signal exportRequested
    signal paletteRequested(string asset)

    // The kit with one part replaced; the project's own copy is not touched.
    function _with(key, value) {
        var next = JSON.parse(JSON.stringify(brand))
        next[key] = value
        return next
    }
    function _withPart(group, key, value) {
        var next = JSON.parse(JSON.stringify(brand))
        next[group][key] = value
        return next
    }
    readonly property var _current: {
        var name = brand ? brand.name : ""
        return kits.filter(function (kit) { return kit.name === name })[0] || null
    }
    function _indexOf(list, value) {
        for (var i = 0; i < list.length; i++)
            if (list[i].value === value)
                return i
        return -1
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2

        Txt { text: qsTr("Kits"); font.weight: Font.Medium }
        Repeater {
            model: root.kits
            delegate: Interactive {
                id: row
                required property var modelData
                name: modelData.name + (modelData.own ? qsTr(", your kit") : "")
                selected: root._current !== null && root._current.id === modelData.id
                Accessible.role: Accessible.RadioButton
                Accessible.name: name
                Accessible.checked: selected
                Layout.fillWidth: true
                implicitHeight: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight
                onActivated: root.kitPicked(modelData.id)
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: row.selected ? Theme.selectedFill : row.stateLayer
                }
                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: Theme.space2
                    anchors.rightMargin: Theme.space2
                    spacing: Theme.space2
                    Row {
                        spacing: 0
                        Repeater {
                            model: root.roles
                            delegate: Rectangle {
                                required property var modelData
                                width: Theme.space3
                                height: Theme.space4
                                color: Format.projectColor(row.modelData.brand.colors[modelData.id], Theme.field)
                            }
                        }
                    }
                    Txt { text: row.modelData.name; elide: Text.ElideRight; Layout.fillWidth: true }
                    Txt { visible: row.modelData.id === root.defaultKit; text: qsTr("New projects"); muted: true; small: true }
                }
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.space2
            Btn { text: qsTr("Open a kit file"); icon: "upload"; onActivated: root.importRequested() }
            Btn {
                visible: root._current !== null
                text: root._current !== null && root._current.id === root.defaultKit ? qsTr("Not for new projects") : qsTr("Use for new projects")
                icon: "star"
                onActivated: root.defaultPicked(root._current.id === root.defaultKit ? "" : root._current.id)
            }
            Btn {
                visible: root._current !== null && root._current.own
                text: qsTr("Delete this kit")
                icon: "trash"
                variant: "destructive"
                onActivated: root.deleteRequested(root._current.id)
            }
        }

        Txt {
            visible: root.brand === null
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            text: qsTr("Pick a kit to begin. Texts, captions and graphics that use its colours and fonts change with it.")
        }
        ColumnLayout {
            visible: root.brand !== null
            Layout.fillWidth: true
            spacing: Theme.space2
            RowLayout {
                Layout.fillWidth: true
                Txt { text: qsTr("Name"); muted: true; Layout.fillWidth: true }
                Field {
                    name: qsTr("Name of the kit")
                    Layout.preferredWidth: Theme.space6 * 5
                    follows: root.brand ? root.brand.name : ""
                    onCommitted: text => { if (text.trim() !== "") root.brandEdited(root._with("name", text.trim())) }
                }
            }
            Repeater {
                model: root.roles
                delegate: RowLayout {
                    id: colorRow
                    required property var modelData
                    Layout.fillWidth: true
                    Txt { text: colorRow.modelData.label; muted: true; Layout.fillWidth: true }
                    ColorField {
                        name: colorRow.modelData.label
                        alphaEnabled: false
                        follows: root.brand ? root.brand.colors[colorRow.modelData.id] : ""
                        onPicked: hex => root.brandEdited(root._withPart("colors", colorRow.modelData.id, hex))
                    }
                }
            }
            Repeater {
                model: [{ id: "heading", label: qsTr("Headings") }, { id: "body", label: qsTr("Body") }]
                delegate: RowLayout {
                    id: fontRow
                    required property var modelData
                    readonly property var type: root.brand ? root.brand[modelData.id] : ({ family: "", weight: 400 })
                    readonly property var families: {
                        var all = root.fonts.map(function (family) { return { value: family, label: family } })
                        return root._indexOf(all, type.family) >= 0 ? all : [{ value: type.family, label: type.family }].concat(all)
                    }
                    Layout.fillWidth: true
                    Txt { text: fontRow.modelData.label; muted: true; Layout.fillWidth: true; Layout.minimumWidth: implicitWidth }
                    Dropdown {
                        Layout.fillWidth: true // two of them side by side are wider than the panel
                        Layout.maximumWidth: implicitWidth
                        name: qsTr("Font for %1").arg(fontRow.modelData.label)
                        model: fontRow.families
                        selection: root._indexOf(fontRow.families, fontRow.type.family)
                        onPicked: (index, value) => root.brandEdited(root._withPart(fontRow.modelData.id, "family", value))
                    }
                    Dropdown {
                        Layout.preferredWidth: Theme.space6 * 2.5
                        readonly property var weights: {
                            var all = [100, 200, 300, 400, 500, 600, 700, 800, 900]
                            if (all.indexOf(fontRow.type.weight) < 0)
                                all = all.concat([fontRow.type.weight])
                            return all.map(function (weight) { return { value: weight, label: String(weight) } })
                        }
                        name: qsTr("Weight for %1").arg(fontRow.modelData.label)
                        model: weights
                        selection: root._indexOf(weights, fontRow.type.weight)
                        onPicked: (index, value) => root.brandEdited(root._withPart(fontRow.modelData.id, "weight", value))
                    }
                }
            }
            RowLayout {
                id: motionRow
                readonly property var feels: [{ value: "calm", label: qsTr("Calm") }, { value: "crisp", label: qsTr("Crisp") },
                                              { value: "playful", label: qsTr("Playful") }]
                Layout.fillWidth: true
                Txt { text: qsTr("Motion"); muted: true; Layout.fillWidth: true }
                Dropdown {
                    name: qsTr("Motion")
                    model: motionRow.feels
                    selection: root.brand ? root._indexOf(motionRow.feels, root.brand.motion) : -1
                    onPicked: (index, value) => root.brandEdited(root._with("motion", value))
                }
            }
            Dropdown {
                visible: root.pictures.length > 0
                Layout.fillWidth: true
                name: qsTr("Colours from a picture")
                placeholder: qsTr("Colours from a picture")
                model: root.pictures.map(function (picture) { return { value: String(picture.id), label: picture.name } })
                selection: -1
                onPicked: (index, value) => root.paletteRequested(value)
            }
            Flow {
                Layout.fillWidth: true
                spacing: Theme.space2
                Btn { text: qsTr("Save for other projects"); icon: "save"; onActivated: root.saveRequested() }
                Btn { text: qsTr("Share as a file"); icon: "share-2"; onActivated: root.exportRequested() }
                Btn { text: qsTr("Remove from project"); icon: "trash"; onActivated: root.cleared() }
            }
        }
    }
}
