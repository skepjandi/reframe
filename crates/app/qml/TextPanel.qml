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
            name: "Text to add"
            placeholder: "Your text"
            text: "Text"
            onAccepted: root.addRequested(text, "")
        }
        Btn {
            text: "Add"
            icon: "type"
            variant: "primary"
            name: "Add text clip"
            onActivated: root.addRequested(textValue.text, "")
        }
    }
    Txt {
        visible: root.presets.length > 0
        text: "Styles"
        muted: true
        small: true
        font.weight: Font.Medium
    }
    OptionGrid {
        visible: root.presets.length > 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: "Text styles"
        model: root.presets
        icon: "type"
        onPicked: id => root.addRequested(textValue.text, id)
    }
    Item { visible: root.presets.length === 0; Layout.fillHeight: true }
}
