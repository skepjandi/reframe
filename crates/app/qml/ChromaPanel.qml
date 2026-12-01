import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var inspector: ({})
    signal toggleRequested(bool enabled)
    signal propertyEdited(string path, var value)
    spacing: Theme.space2
    ActionRow {
        Layout.fillWidth: true
        icon: root.inspector.chroma_key ? "check" : "droplet"
        title: root.inspector.chroma_key ? "Remove chroma key" : "Enable chroma key"
        name: title
        onActivated: root.toggleRequested(!root.inspector.chroma_key)
    }
    ColorPicker {
        visible: root.inspector.chroma_key
        value: Qt.color(root.valueFor("chroma.color", Format.hex(Theme.accent)))
        alphaEnabled: false
        onPicked: color => root.propertyEdited("chroma.color", Format.hex(color))
    }
    ParamSlider {
        visible: root.inspector.chroma_key
        Layout.fillWidth: true
        label: "Intensity"
        from: 0
        to: 100
        step: 1
        decimals: 0
        value: root.valueFor("chroma.intensity", 40)
        defaultValue: 40
        suffix: "%"
        onMoved: value => root.propertyEdited("chroma.intensity", value)
    }
    ParamSlider {
        visible: root.inspector.chroma_key
        Layout.fillWidth: true
        label: "Shadow"
        from: 0
        to: 100
        step: 1
        decimals: 0
        value: root.valueFor("chroma.shadow", 0)
        defaultValue: 0
        suffix: "%"
        onMoved: value => root.propertyEdited("chroma.shadow", value)
    }
    function valueFor(path, fallback) {
        for (var i = 0; i < inspector.sections.length; i++)
            for (var j = 0; j < inspector.sections[i].properties.length; j++) {
                var prop = inspector.sections[i].properties[j]
                if (prop.path === path)
                    return prop.value
            }
        return fallback
    }
}
