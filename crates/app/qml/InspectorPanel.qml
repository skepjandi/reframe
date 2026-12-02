import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The selected clip's properties. Desktop and tablet: sections with one row per property (label,
// then a field). Phone: an accordion of sections where numbers are full-width sliders, switches are
// tall rows and choices open an action sheet; `focusSection` opens that section first (the
// Speed and Volume tools open Speed and Audio).
// Properties: inspector (the inspector snapshot), focusSection. Signals: propertyEdited(path, value),
//   keyframeToggled(path).
ScrollArea {
    id: root
    name: "Details"
    property var inspector: ({ clip: null, sections: [] })
    property string focusSection: ""
    signal propertyEdited(string path, var value)
    signal keyframeToggled(string path)

    function _decimals(step) {
        if (!(step > 0))
            return 2
        return Math.max(0, Math.min(3, Math.ceil(-Math.log(step) / Math.LN10 - 1e-9)))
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
            model: root.inspector.sections
            delegate: Section {
                id: section
                required property var modelData
                required property int index
                title: modelData.label
                width: parent.width
                visible: !Theme.phone || root.focusSection === "" || modelData.id === root.focusSection
                showHeader: !(Theme.phone && root.focusSection !== "")
                expanded: Theme.phone ? root._open(modelData, index) : true
                ColumnLayout {
                    width: parent.width
                    spacing: Theme.phone ? Theme.space1 : Theme.space2
                    Repeater {
                        model: section.modelData.properties
                        delegate: Item {
                            id: rowHost
                            required property var modelData
                            readonly property var prop: modelData
                            Layout.fillWidth: true
                            implicitHeight: rowLoader.item ? rowLoader.item.implicitHeight : Theme.controlHeight
                            Loader {
                                id: rowLoader
                                width: parent.width
                                sourceComponent: {
                                    if (!Theme.phone) return deskRow
                                    if (rowHost.prop.type === "bool") return switchRow
                                    if (rowHost.prop.type === "choice") return choiceRow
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
                        checked: prop.value === true
                        onToggled: value => root.propertyEdited(prop.path, value)
                    }
                    Dropdown {
                        visible: prop.type === "choice"
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        model: prop.options.map(function (o) { return { value: o, label: Format.label(o) } })
                        current: prop.options.indexOf(String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
                    }
                    Field {
                        visible: prop.type !== "bool" && prop.type !== "choice"
                        Layout.preferredWidth: Theme.space6 * 3 + Theme.space4
                        name: prop.label
                        mono: prop.type === "number" || prop.type === "seconds"
                        text: String(prop.value)
                        onAccepted: root.propertyEdited(prop.path,
                                prop.type === "number" || prop.type === "seconds" ? Number(text) : text)
                    }
                    KeyframeDiamond {
                        visible: prop.keyframable
                        keyframeState: prop.key_here ? "on" : (prop.keyframed ? "between" : "off")
                        Accessible.name: "Toggle keyframe for " + prop.label
                        onToggled: root.keyframeToggled(prop.path)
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
                    value: Number(prop.value)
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
                Interactive {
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
                        current: prop.options.indexOf(String(prop.value))
                        onPicked: (index, value) => root.propertyEdited(prop.path, value)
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
                        mono: prop.type === "number" || prop.type === "seconds"
                        text: String(prop.value)
                        onAccepted: root.propertyEdited(prop.path,
                                prop.type === "number" || prop.type === "seconds" ? Number(text) : text)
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
        title: "Nothing selected"
        hint: "Select a clip to edit it"
    }
}
