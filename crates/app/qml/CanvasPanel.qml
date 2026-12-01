import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var presets: []
    property var project: ({})
    property var assets: []
    signal aspectPicked(string id)
    signal backgroundPicked(var background)

    spacing: Theme.space2
    Txt { text: "Canvas ratio"; font.weight: Font.Medium }
    OptionGrid {
        Layout.fillWidth: true
        Layout.preferredHeight: Theme.rowTall * 4
        name: "Canvas ratio"
        icon: "ratio"
        model: root.presets.map(function(preset) { return {id: preset.id, name: preset.label} })
        current: {
            for (var i = 0; i < root.presets.length; i++)
                if (root.presets[i].label === root.project.aspect)
                    return root.presets[i].id
            return ""
        }
        onPicked: id => root.aspectPicked(id)
    }
    Txt { text: "Background"; font.weight: Font.Medium }
    Segmented {
        Layout.fillWidth: true
        name: "Canvas background"
        model: [{value: "solid", label: "Colour"}, {value: "blur", label: "Blur"}, {value: "image", label: "Image"}]
        current: root.project.background && root.project.background.blur_main !== undefined ? 1
               : (root.project.background && root.project.background.image !== undefined ? 2 : 0)
        onPicked: (index, value) => {
            if (value === "blur") root.backgroundPicked({blur_main: {radius: Theme.defaultCanvasBlurRadius}})
            else if (value === "solid") root.backgroundPicked({solid: Format.hex(Theme.ground)})
            else {
                var images = root.assets.filter(function(asset) { return asset.kind === "image" })
                if (images.length > 0)
                    root.backgroundPicked({image: {asset: images[0].id}})
            }
        }
    }
    ColorPicker {
        visible: root.project.background && root.project.background.solid !== undefined
        Layout.fillWidth: true
        value: visible ? Qt.color(root.project.background.solid) : Theme.accent
        onPicked: color => root.backgroundPicked({solid: Format.hex(color)})
    }
    ParamSlider {
        visible: root.project.background && root.project.background.blur_main !== undefined
        Layout.fillWidth: true
        label: "Blur radius"
        from: 0
        to: 100
        step: 1
        decimals: 0
        value: root.project.background.blur_main ? root.project.background.blur_main.radius : Theme.defaultCanvasBlurRadius
        defaultValue: Theme.defaultCanvasBlurRadius
        onMoved: value => root.backgroundPicked({blur_main: {radius: value}})
    }
    Dropdown {
        visible: root.assets.some(function(asset) { return asset.kind === "image" })
        Layout.fillWidth: true
        name: "Background image"
        model: root.assets.filter(function(asset) { return asset.kind === "image" }).map(function(asset) { return asset.name })
        current: {
            var images = root.assets.filter(function(asset) { return asset.kind === "image" })
            if (!root.project.background || root.project.background.image === undefined)
                return -1
            return images.findIndex(function(asset) { return String(asset.id) === String(root.project.background.image.asset) })
        }
        onPicked: (index, value) => {
            var images = root.assets.filter(function(asset) { return asset.kind === "image" })
            if (index >= 0 && index < images.length)
                root.backgroundPicked({image: {asset: images[index].id}})
        }
    }
}
