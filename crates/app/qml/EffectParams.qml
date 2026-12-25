import QtQuick
import QtQuick.Layouts

// The clip's effects in the order they are applied, each with its switch, its place in the order and
// its parameters. Rows are kept by position, so a snapshot arriving during a drag does not replace
// the slider being dragged.
// Properties: effects. Signals: propertyEdited(path, value), keyframeToggled(path),
//   removeRequested(uid), moveRequested(uid, index).
ColumnLayout {
    id: root
    property var effects: []
    signal propertyEdited(string path, var value)
    signal keyframeToggled(string path)
    signal removeRequested(string uid)
    signal moveRequested(string uid, int index)
    readonly property var _noProperty: ({ path: "", label: "", type: "number", value: 0, default: 0, min: 0, max: 1,
                                          step: 0, keyframable: false, keyframed: false, key_here: false })
    spacing: Theme.space2
    Repeater {
        model: root.effects.length
        delegate: ColumnLayout {
            id: effect
            required property int index
            readonly property var modelData: root.effects[index] || ({ uid: "", name: "", enabled: false, available: true, properties: [] })
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                Txt { text: modelData.available ? modelData.name : qsTr("%1 (not available here)").arg(modelData.name)
                    font.weight: Font.Medium; Layout.fillWidth: true }
                Check {
                    name: qsTr("Enable %1").arg(modelData.name)
                    follows: modelData.enabled
                    onToggled: value => root.propertyEdited("effect." + modelData.uid + ".enabled", value)
                }
                IconBtn {
                    visible: root.effects.length > 1
                    icon: "chevron-up"
                    name: qsTr("Apply %1 earlier").arg(modelData.name)
                    enabled: effect.index > 0
                    onActivated: root.moveRequested(String(modelData.uid), effect.index - 1)
                }
                IconBtn {
                    visible: root.effects.length > 1
                    icon: "chevron-down"
                    name: qsTr("Apply %1 later").arg(modelData.name)
                    enabled: effect.index < root.effects.length - 1
                    onActivated: root.moveRequested(String(modelData.uid), effect.index + 1)
                }
                IconBtn {
                    icon: "trash"
                    name: qsTr("Remove %1").arg(modelData.name)
                    onActivated: root.removeRequested(String(modelData.uid))
                }
            }
            Repeater {
                model: effect.modelData.properties.length
                delegate: Item {
                    required property int index
                    readonly property var modelData: effect.modelData.properties[index] || root._noProperty
                    Layout.fillWidth: true
                    implicitHeight: control.item ? control.item.implicitHeight : Theme.controlHeight
                    Loader {
                        id: control
                        width: parent.width
                        sourceComponent: modelData.type === "bool" ? boolControl : numberControl
                    }
                    Component {
                        id: numberControl
                        ParamSlider {
                            label: modelData.label
                            from: modelData.min === null ? 0 : modelData.min
                            to: modelData.max === null ? 1 : modelData.max
                            step: modelData.step > 0 ? modelData.step : (to - from) / 100
                            decimals: 2
                            follows: Number(modelData.value)
                            defaultValue: Number(modelData.default)
                            keyframeable: modelData.keyframable
                            keyframeState: modelData.key_here ? "on" : (modelData.keyframed ? "between" : "off")
                            onMoved: value => root.propertyEdited(modelData.path, value)
                            onKeyframeToggled: root.keyframeToggled(modelData.path)
                        }
                    }
                    Component {
                        id: boolControl
                        Check {
                            text: modelData.label
                            follows: modelData.value === true
                            onToggled: value => root.propertyEdited(modelData.path, value)
                        }
                    }
                }
            }
        }
    }
}
