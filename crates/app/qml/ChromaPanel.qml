import QtQuick
import QtQuick.Layouts

// Chroma key: switch it on, pick the colour to remove (from the picker, or from the picture with the
// eyedropper) and tune the edge.
// Properties: inspector. Signals: toggleRequested(bool), propertyEdited(path, value),
//   eyedropperRequested().
ColumnLayout {
    id: root
    property var inspector: ({})
    signal toggleRequested(bool enabled)
    signal propertyEdited(string path, var value)
    signal eyedropperRequested
    spacing: Theme.space2
    ActionRow {
        Layout.fillWidth: true
        icon: root.inspector.chroma_key ? "check" : "droplet"
        title: root.inspector.chroma_key ? qsTr("Remove chroma key") : qsTr("Enable chroma key")
        name: title
        onActivated: root.toggleRequested(!root.inspector.chroma_key)
    }
    ColorPicker {
        visible: root.inspector.chroma_key === true
        Layout.fillWidth: true
        follows: Format.projectColor(root.valueFor("chroma.color", ""), Theme.accent)
        alphaEnabled: false
        eyedropper: true
        onEyedropperRequested: root.eyedropperRequested()
        onPicked: color => root.propertyEdited("chroma.color", Format.hex(color))
    }
    ParamSlider {
        visible: root.inspector.chroma_key === true
        Layout.fillWidth: true
        label: qsTr("Intensity")
        from: 0
        to: 100
        step: 1
        decimals: 0
        follows: root.valueFor("chroma.intensity", 40)
        defaultValue: 40
        suffix: "%"
        onMoved: value => root.propertyEdited("chroma.intensity", value)
    }
    ParamSlider {
        visible: root.inspector.chroma_key === true
        Layout.fillWidth: true
        label: qsTr("Shadow")
        from: 0
        to: 100
        step: 1
        decimals: 0
        follows: root.valueFor("chroma.shadow", 0)
        defaultValue: 0
        suffix: "%"
        onMoved: value => root.propertyEdited("chroma.shadow", value)
    }
    Item { Layout.fillHeight: true }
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
