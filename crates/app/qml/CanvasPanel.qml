import QtQuick
import QtQuick.Layouts

// The canvas: its shape, size, frame rate and what shows behind the clips.
// Properties: presets (aspect presets), project (the project snapshot), assets, sizes (short sides
//   in pixels), rates ([{num, den, label}]). Signals: aspectPicked(id), sizePicked(shortSide),
//   ratePicked(num, den), backgroundPicked(background).
ScrollArea {
    id: root
    name: "Canvas"
    property var presets: []
    property var project: ({})
    property var assets: []
    property var sizes: [480, 720, 1080, 1440, 2160]
    property var rates: [{ num: 24000, den: 1001, label: "23.976" }, { num: 24, den: 1, label: "24" },
                         { num: 25, den: 1, label: "25" }, { num: 30000, den: 1001, label: "29.97" },
                         { num: 30, den: 1, label: "30" }, { num: 50, den: 1, label: "50" },
                         { num: 60000, den: 1001, label: "59.94" }, { num: 60, den: 1, label: "60" }]
    signal aspectPicked(string id)
    signal sizePicked(int shortSide)
    signal ratePicked(int num, int den)
    signal backgroundPicked(var background)
    readonly property var images: assets.filter(function(asset) { return asset.kind === "image" })
    readonly property var background: project.background || ({})
    readonly property int backgroundIndex: background.blur_main !== undefined ? 1 : (background.image !== undefined ? 2 : 0)
    readonly property int shortSide: Math.min(project.width || 0, project.height || 0)
    // the project's own size and rate are always in their lists, whatever they are
    readonly property var _sizes: sizes.indexOf(shortSide) >= 0 || shortSide === 0
            ? sizes : sizes.concat([shortSide]).sort(function (a, b) { return a - b })
    readonly property var _rates: _rateIndex(rates) >= 0 || !project.fps_num
            ? rates : rates.concat([{ num: project.fps_num, den: project.fps_den, label: Format.number(project.fps) }])
    function _rateIndex(list) {
        for (var i = 0; i < list.length; i++)
            if (list[i].num * project.fps_den === project.fps_num * list[i].den)
                return i
        return -1
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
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
        RowLayout {
            Layout.fillWidth: true
            Txt { text: "Size"; muted: true; Layout.fillWidth: true }
            Dropdown {
                name: "Canvas size"
                model: root._sizes.map(function (s) { return { value: s, label: s + "p" } })
                selection: root._sizes.indexOf(root.shortSide)
                onPicked: (index, value) => root.sizePicked(value)
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Txt { text: "Frame rate"; muted: true; Layout.fillWidth: true }
            Dropdown {
                name: "Canvas frame rate"
                model: root._rates.map(function (r) { return { value: r.num + "/" + r.den, label: r.label + " fps" } })
                selection: root._rateIndex(root._rates)
                onPicked: index => root.ratePicked(root._rates[index].num, root._rates[index].den)
            }
        }
        Txt { text: "Background"; font.weight: Font.Medium }
        Segmented {
            Layout.fillWidth: true
            name: "Canvas background"
            model: [{value: "solid", label: "Colour"}, {value: "blur", label: "Blur"}, {value: "image", label: "Image"}]
            selection: root.backgroundIndex
            onPicked: (index, value) => {
                if (value === "blur") root.backgroundPicked({blur_main: {radius: Theme.defaultCanvasBlurRadius}})
                else if (value === "solid") root.backgroundPicked({solid: Format.hex(Theme.ground)})
                else if (root.images.length > 0) root.backgroundPicked({image: {asset: root.images[0].id}})
            }
        }
        Txt {
            visible: root.images.length === 0
            Layout.fillWidth: true
            text: "Import an image into the media pool to use it as the background"
            small: true
            muted: true
            wrapMode: Text.WordWrap
        }
        ColorPicker {
            visible: root.background.solid !== undefined
            Layout.fillWidth: true
            follows: Format.projectColor(root.background.solid, Theme.ground)
            onPicked: color => root.backgroundPicked({solid: Format.hex(color)})
        }
        ParamSlider {
            visible: root.background.blur_main !== undefined
            Layout.fillWidth: true
            label: "Blur radius"
            from: 0
            to: 100
            step: 1
            decimals: 0
            follows: root.background.blur_main ? root.background.blur_main.radius : Theme.defaultCanvasBlurRadius
            defaultValue: Theme.defaultCanvasBlurRadius
            onMoved: value => root.backgroundPicked({blur_main: {radius: value}})
        }
        Dropdown {
            visible: root.background.image !== undefined
            Layout.fillWidth: true
            name: "Background image"
            model: root.images.map(function(asset) { return asset.name })
            selection: root.background.image === undefined ? -1 : root.images.findIndex(function(asset) {
                return String(asset.id) === String(root.background.image.asset)
            })
            onPicked: index => root.backgroundPicked({image: {asset: root.images[index].id}})
        }
    }
}
