import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The selected clip's properties. Desktop and tablet: sections with one row per property (label,
// then a field). Phone: an accordion of sections where numbers are full-width sliders, switches are
// tall rows and choices open an action sheet; `focusSection` opens that section first (the
// Speed and Volume tools open Speed and Audio).
// Properties: inspector (the inspector snapshot), focusSection, fonts (the families the font
//   property offers), kit (the colours of the brand kit, or null). Rows are kept by position, so a snapshot arriving in the middle of a drag
//   updates the control under the finger instead of replacing it. Signals: propertyEdited(path, value),
//   keyframeToggled(path).
ScrollArea {
    id: root
    name: qsTr("Details")
    property var inspector: ({ clip: null, sections: [] })
    property string focusSection: ""
    property var fonts: []
    property var kit: null
    property bool kitEverywhere: false // for every colour, not only those of text
    readonly property var _noSection: ({ id: "", label: "", properties: [] })
    readonly property var _noProperty: ({ path: "", label: "", type: "text", value: "", default: "", options: [],
                                          min: null, max: null, step: null, unit: null, keyframable: false,
                                          keyframed: false, key_here: false })
    signal propertyEdited(string path, var value)
    signal keyframeToggled(string path)

    function _decimals(step) {
        if (!(step > 0))
            return 2
        return Math.max(0, Math.min(3, Math.ceil(-Math.log(step) / Math.LN10 - 1e-9)))
    }
    function _isNumber(prop) {
        return prop.type === "number" || prop.type === "seconds"
    }
    function _text(prop) {
        return _isNumber(prop) ? Format.number(prop.value) : String(prop.value)
    }
    // A typed value; text that is not a number, or is out of range, is not sent as one.
    function _commit(prop, text) {
        if (!_isNumber(prop)) {
            propertyEdited(prop.path, text)
            return
        }
        var v = Format.parseNumber(text)
        if (isNaN(v))
            return
        propertyEdited(prop.path, Format.clamp(v, prop.min === null ? v : prop.min, prop.max === null ? v : prop.max))
    }
    function _fontOptions(current) {
        var list = [{ value: "sans-serif", label: qsTr("Default (Noto Sans)") }]
        var known = current === "sans-serif"
        for (var i = 0; i < fonts.length; i++) {
            list.push({ value: fonts[i], label: fonts[i] })
            known = known || fonts[i] === current
        }
        if (!known)
            list.push({ value: current, label: current + (fonts.length > 0 ? qsTr(" (not installed)") : "") })
        return list
    }
    function _indexOf(list, value) {
        for (var i = 0; i < list.length; i++)
            if (list[i].value === value)
                return i
        return -1
    }
    function _open(section, index) {
        return focusSection !== "" ? section.id === focusSection : index === 0
    }

    Column {
        id: sections
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.phone ? Theme.space1 : Theme.space2
        visible: root.inspector.clip !== null
        Repeater {
            model: root.inspector.sections.length
            delegate: Section {
                id: section
                required property int index
                readonly property var modelData: root.inspector.sections[index] || root._noSection
                title: modelData.label
                width: parent.width
                visible: !Theme.phone || root.focusSection === "" || modelData.id === root.focusSection
                showHeader: !(Theme.phone && root.focusSection !== "")
                expanded: Theme.phone ? root._open(modelData, index) : true
                ColumnLayout {
                    width: parent.width
                    spacing: Theme.phone ? Theme.space1 : Theme.space2
                    Repeater {
                        model: section.modelData.properties.length
                        delegate: Item {
                            id: rowHost
                            required property int index
                            readonly property var prop: section.modelData.properties[index] || root._noProperty
                            Layout.fillWidth: true
                            implicitHeight: rowLoader.item ? rowLoader.item.implicitHeight : Theme.controlHeight
                            Loader {
                                id: rowLoader
                                width: parent.width
                                sourceComponent: {
                                    if (rowHost.prop.type === "text" && rowHost.prop.path !== "") return boxRow
                                    if (!Theme.phone) return deskRow
                                    if (rowHost.prop.type === "bool") return switchRow
                                    if (rowHost.prop.type === "choice") return choiceRow
                                    if (rowHost.prop.type === "font") return fontRow
                                    if (rowHost.prop.type === "color") return colorRow
                                    if (rowHost.prop.path === "speed") return speedRow
                                    if ((rowHost.prop.type === "number" || rowHost.prop.type === "seconds")
                                            && rowHost.prop.min !== null && rowHost.prop.max !== null)
                                        return sliderRow
                                    return textRow
                                }
                            }
            // ---- desktop and tablet: label left, value right -------------------------------------------
            Component {
                id: deskRow
                RowLayout {
                    Txt { text: prop.label; muted: true; Layout.fillWidth: true }
                    Check {
                        visible: prop.type === "bool"
                        name: prop.label
                        follows: prop.value === true
                        onToggled: value => root.propertyEdited(prop.path, value)
                    }
                    Dropdown {
                        visible: prop.type === "choice"
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        model: prop.options.map(function (o) { return { value: o, label: Format.label(o) } })
                        selection: prop.options.indexOf(String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                    Dropdown {
                        visible: prop.type === "font"
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        model: prop.type === "font" ? root._fontOptions(String(prop.value)) : []
                        selection: root._indexOf(model, String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                    ColorField {
                        visible: prop.type === "color"
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        follows: visible ? String(prop.value) : ""
                        kit: root.kitEverywhere || prop.path.indexOf("text.") === 0 ? root.kit : null
                        onPicked: hex => root.propertyEdited(prop.path, hex)
                    }
                    Field {
                        visible: root._isNumber(prop)
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        mono: root._isNumber(prop)
                        follows: root._text(prop)
                        onCommitted: text => root._commit(prop, text)
                    }
                    KeyframeDiamond {
                        visible: prop.keyframable
                        keyframeState: prop.key_here ? "on" : (prop.keyframed ? "between" : "off")
                        Accessible.name: qsTr("Toggle keyframe for %1").arg(prop.label)
                        onToggled: root.keyframeToggled(prop.path)
                    }
                }
            }

            Component {
                id: boxRow
                ColumnLayout {
                    spacing: Theme.space1
                    Txt { text: prop.label; muted: !Theme.phone; font.weight: Theme.phone ? Font.Medium : Font.Normal }
                    TextBox {
                        Layout.fillWidth: true
                        name: prop.label
                        follows: root._text(prop)
                        onCommitted: text => root._commit(prop, text)
                    }
                }
            }

            // ---- phone: one control per property, full width -------------------------------------------
            Component {
                id: sliderRow
                StackedSlider {
                    label: prop.label
                    from: prop.min
                    to: prop.max
                    step: prop.step > 0 ? prop.step : (prop.max - prop.min) / 100
                    decimals: root._decimals(step)
                    suffix: prop.unit ? " " + prop.unit : ""
                    follows: Number(prop.value)
                    defaultValue: Number(prop.default)
                    keyframeable: prop.keyframable
                    keyframeState: prop.key_here ? "on" : (prop.keyframed ? "between" : "off")
                    onMoved: v => root.propertyEdited(prop.path, v)
                    onKeyframeToggled: root.keyframeToggled(prop.path)
                }
            }
            Component {
                id: speedRow
                Column {
                    readonly property var rates: [0.25, 0.5, 1, 1.5, 2, 4]
                    spacing: Theme.space1
                    Txt { text: prop.label; font.weight: Font.Medium; height: Theme.controlHeight }
                    Segmented {
                        width: parent.width
                        name: prop.label
                        selection: parent.rates.indexOf(Number(prop.value))
                        model: parent.rates.map(function (r) { return { value: r, label: r + "x" } })
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                }
            }
            Component {
                id: switchRow
                RowLayout {
                    Interactive {
                        Layout.fillWidth: true
                        implicitHeight: Theme.rowTall
                        name: prop.label
                        Accessible.role: Accessible.CheckBox
                        Accessible.checkable: true
                        Accessible.checked: prop.value === true
                        onActivated: root.propertyEdited(prop.path, !(prop.value === true))
                        Txt {
                            anchors.left: parent.left
                            anchors.right: toggle.left
                            anchors.verticalCenter: parent.verticalCenter
                            text: prop.label
                            font.weight: Font.Medium
                        }
                        Rectangle {  // visual only: the whole row is the control
                            id: toggle
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.rowTall - Theme.space3
                            height: Theme.iconSize + Theme.space2
                            radius: height / 2
                            color: prop.value === true ? Theme.accent : Theme.field
                            border.width: Theme.borderWidth
                            border.color: prop.value === true ? Theme.accent : Theme.outline
                            Rectangle {
                                width: parent.height - Theme.space2
                                height: width
                                radius: width / 2
                                y: Theme.space1
                                x: prop.value === true ? parent.width - width - Theme.space1 : Theme.space1
                                color: prop.value === true ? Theme.textOnAccent : Theme.muted
                            }
                        }
                    }
                    KeyframeDiamond {
                        visible: prop.keyframable
                        keyframeState: prop.key_here ? "on" : (prop.keyframed ? "between" : "off")
                        Accessible.name: qsTr("Toggle keyframe for %1").arg(prop.label)
                        onToggled: root.keyframeToggled(prop.path)
                    }
                }
            }
            Component {
                id: choiceRow
                Column {
                    spacing: Theme.space1
                    Txt { text: prop.label; font.weight: Font.Medium; height: Theme.controlHeight }
                    Dropdown {
                        width: parent.width
                        name: prop.label
                        model: prop.options.map(function (o) { return { value: o, label: Format.label(o) } })
                        selection: prop.options.indexOf(String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                }
            }
            Component {
                id: fontRow
                Column {
                    spacing: Theme.space1
                    Txt { text: prop.label; font.weight: Font.Medium; height: Theme.controlHeight }
                    Dropdown {
                        width: parent.width
                        name: prop.label
                        model: root._fontOptions(String(prop.value))
                        selection: root._indexOf(model, String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                }
            }
            Component {
                id: colorRow
                RowLayout {
                    Txt { text: prop.label; font.weight: Font.Medium; Layout.fillWidth: true }
                    ColorField {
                        name: prop.label
                        follows: String(prop.value)
                        kit: root.kitEverywhere || prop.path.indexOf("text.") === 0 ? root.kit : null
                        onPicked: hex => root.propertyEdited(prop.path, hex)
                    }
                    KeyframeDiamond {
                        visible: prop.keyframable
                        keyframeState: prop.key_here ? "on" : (prop.keyframed ? "between" : "off")
                        Accessible.name: qsTr("Toggle keyframe for %1").arg(prop.label)
                        onToggled: root.keyframeToggled(prop.path)
                    }
                }
            }
            Component {
                id: textRow
                Column {
                    spacing: Theme.space1
                    Txt { text: prop.label; font.weight: Font.Medium; height: Theme.controlHeight }
                    Field {
                        width: parent.width
                        name: prop.label
                        mono: root._isNumber(prop)
                        follows: root._text(prop)
                        onCommitted: text => root._commit(prop, text)
                    }
                }
            }
                        }
                    }
                }
            }
        }
    }
    EmptyState {
        visible: root.inspector.clip === null
        width: root.width
        height: Math.max(implicitHeight, root.height)
        icon: "sliders-horizontal"
        title: qsTr("Nothing selected")
        hint: qsTr("Select a clip to edit it")
    }
}
