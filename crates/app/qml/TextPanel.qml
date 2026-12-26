import QtQuick
import QtQuick.Layouts

// Add a text clip: type the words, then Add text, or tap a style to add it in that style.
// Properties: presets [{id, name, category}]. Signals: addRequested(text, presetId) (preset "" = plain).
ColumnLayout {
    id: root
    property var presets: []
    signal addRequested(string text, string preset)

    spacing: Theme.space2
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: textValue
            Layout.fillWidth: true
            name: qsTr("Text to add")
            placeholder: qsTr("Your text")
            text: qsTr("Text")
            onAccepted: root.addRequested(text, "")
        }
        Btn {
            text: qsTr("Add")
            icon: "type"
            variant: "primary"
            name: qsTr("Add text clip")
            onActivated: root.addRequested(textValue.text, "")
        }
    }
    Txt {
        visible: root.presets.length > 0
        text: qsTr("Styles")
        muted: true
        small: true
        font.weight: Font.Medium
    }
    OptionGrid {
        visible: root.presets.length > 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: qsTr("Text styles")
        model: root.presets.map(function (preset) { return Object.assign({}, preset, { sample: preset.name }) })
        onPicked: id => root.addRequested(textValue.text, id)
    }
    Item { visible: root.presets.length === 0; Layout.fillHeight: true }
}
