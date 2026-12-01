import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var effects: []
    signal propertyEdited(string path, var value)
    signal keyframeToggled(string path)
    signal removeRequested(string uid)
    spacing: Theme.space2
    Repeater {
        model: root.effects
        delegate: ColumnLayout {
            required property var modelData
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                Txt { text: modelData.name; font.weight: Font.Medium; Layout.fillWidth: true }
                Check {
                    name: "Enable " + modelData.name
                    checked: modelData.enabled
                    onToggled: value => root.propertyEdited("effect." + modelData.uid + ".enabled", value)
                }
                IconBtn {
                    icon: "trash"
                    name: "Remove " + modelData.name
                    onActivated: root.removeRequested(String(modelData.uid))
                }
            }
            Repeater {
                model: modelData.properties
                delegate: Item {
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: Theme.controlHeight
                    Loader {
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
                            value: Number(modelData.value)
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
                            name: modelData.label
                            checked: modelData.value === true
                            onToggled: value => root.propertyEdited(modelData.path, value)
                        }
                    }
                }
            }
        }
    }
}
