import QtQuick
import QtQuick.Layouts

// The canvas: its shape, size, frame rate and what shows behind the clips.
// The colours of the project: normal or HDR, and how finely and in which way they are calculated. HDR is
//   tried in the player first (project.tried_color) and applied from the card that says what changes.
// Properties: presets (aspect presets), project (the project snapshot), assets, sizes (short sides
//   in pixels), rates ([{num, den, label}]). Signals: aspectPicked(id), sizePicked(shortSide),
//   ratePicked(num, den), backgroundPicked(background),
//   colorTried(color) (null ends it), colorPicked(color).
// In an HDR project: canShowHdr (this system can), hdrWindow and hdrOnScreen (it is open, and the screen really
//   shows HDR), marking; hdrWindowToggled(bool), markingToggled(bool).
ScrollArea {
    id: root
    name: qsTr("Canvas")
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
    signal colorTried(var color)
    signal colorPicked(var color)
    property bool canShowHdr: false
    property bool hdrWindow: false
    property bool hdrOnScreen: false
    property bool marking: false
    signal hdrWindowToggled(bool on)
    signal markingToggled(bool on)
    readonly property var colors: project.color || ({ range: "normal", precision: "standard", blending: "classic" })
    readonly property var tried: project.tried_color || null
    readonly property bool hdr: colors.range === "hdr"
    readonly property var _changes: {
        if (tried === null)
            return []
        var videos = project.hdr_video_count || 0
        if (tried.range !== "hdr")
            return [qsTr("Highlights brighter than white are rolled off again, as before.")]
        return [videos === 1 ? qsTr("1 HDR video keeps its full highlights.")
                : videos > 1 ? qsTr("%1 HDR videos keep their full highlights.").arg(videos)
                : qsTr("There is no HDR video in this project yet. Nothing gets brighter."),
                qsTr("Titles, photos and normal video keep the brightness of a white page."),
                qsTr("Playback needs more power and memory."),
                qsTr("The player still shows normal colours. The export can keep the HDR.")]
    }
    function _with(key, value) {
        var next = Object.assign({}, colors)
        next[key] = value
        return next
    }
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
        Txt { text: qsTr("Canvas ratio"); font.weight: Font.Medium }
        OptionGrid {
            Layout.fillWidth: true
            Layout.preferredHeight: Theme.rowTall * 4
            name: qsTr("Canvas ratio")
            icon: "ratio"
            model: root.presets.map(function(preset) { return {id: preset.id, name: preset.label, shape: {w: preset.ratio_w, h: preset.ratio_h}} })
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
            Txt { text: qsTr("Size"); muted: true; Layout.fillWidth: true }
            Dropdown {
                name: qsTr("Canvas size")
                model: root._sizes.map(function (s) { return { value: s, label: s + "p" } })
                selection: root._sizes.indexOf(root.shortSide)
                onPicked: (index, value) => root.sizePicked(value)
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Txt { text: qsTr("Frame rate"); muted: true; Layout.fillWidth: true }
            Dropdown {
                name: qsTr("Canvas frame rate")
                model: root._rates.map(function (r) { return { value: r.num + "/" + r.den, label: qsTr("%1 fps").arg(r.label) } })
                selection: root._rateIndex(root._rates)
                onPicked: index => root.ratePicked(root._rates[index].num, root._rates[index].den)
            }
        }
        Txt { text: qsTr("Colours"); font.weight: Font.Medium }
        Segmented {
            Layout.fillWidth: true
            name: qsTr("Brightness range")
            model: [{ value: "normal", label: qsTr("Normal") }, { value: "hdr", label: qsTr("HDR") }]
            selection: (root.tried || root.colors).range === "hdr" ? 1 : 0
            onPicked: (index, value) => root.colorTried(value === root.colors.range ? null : root._with("range", value))
        }
        Rectangle {
            visible: root.tried !== null
            Layout.fillWidth: true
            implicitHeight: changes.implicitHeight + 2 * Theme.space3
            color: Theme.raised
            radius: Theme.radius
            border.color: Theme.outline
            border.width: Theme.borderWidth
            ColumnLayout {
                id: changes
                x: Theme.space3
                y: Theme.space3
                width: parent.width - 2 * Theme.space3
                spacing: Theme.space2
                Txt {
                    Layout.fillWidth: true
                    text: root.tried && root.tried.range === "hdr" ? qsTr("Trying HDR in the player") : qsTr("Trying normal colours in the player")
                    font.weight: Font.Medium
                    wrapMode: Text.WordWrap
                }
                Repeater {
                    model: root._changes
                    delegate: Txt {
                        required property string modelData
                        Layout.fillWidth: true
                        text: modelData
                        small: true
                        muted: true
                        wrapMode: Text.WordWrap
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    Btn {
                        Layout.fillWidth: true
                        text: qsTr("Keep as it was")
                        onActivated: root.colorTried(null)
                    }
                    Btn {
                        Layout.fillWidth: true
                        text: root.tried && root.tried.range === "hdr" ? qsTr("Use HDR") : qsTr("Use normal")
                        variant: "primary"
                        onActivated: root.colorPicked(root.tried)
                    }
                }
            }
        }
        Check {
            visible: root.hdr
            Layout.fillWidth: true
            text: qsTr("Mark what is brighter than white")
            follows: root.marking
            onToggled: on => root.markingToggled(on)
        }
        Check {
            visible: root.hdr && root.canShowHdr
            Layout.fillWidth: true
            text: qsTr("HDR picture in its own window")
            follows: root.hdrWindow
            onToggled: on => root.hdrWindowToggled(on)
        }
        Txt {
            visible: root.hdr && root.hdrWindow
            Layout.fillWidth: true
            text: root.hdrOnScreen ? qsTr("Drag across the picture to compare it with a normal screen.")
                                   : qsTr("This screen shows normal colours. Move the window to an HDR screen, or switch HDR on in the system settings.")
            small: true
            muted: true
            wrapMode: Text.WordWrap
        }
        Check {
            Layout.fillWidth: true
            text: qsTr("Finer steps, for 10-bit video")
            // HDR and mixing by light need them.
            enabled: !root.hdr && root.colors.blending !== "light"
            follows: !enabled || root.colors.precision === "high"
            onToggled: on => root.colorPicked(root._with("precision", on ? "high" : "standard"))
        }
        Check {
            Layout.fillWidth: true
            text: qsTr("Mix by light, like a camera")
            follows: root.colors.blending === "light"
            onToggled: on => root.colorPicked(root._with("blending", on ? "light" : "classic"))
        }
        Txt { text: qsTr("Background"); font.weight: Font.Medium }
        Segmented {
            Layout.fillWidth: true
            name: qsTr("Canvas background")
            model: [{value: "solid", label: qsTr("Colour")}, {value: "blur", label: qsTr("Blur")}, {value: "image", label: qsTr("Image")}]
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
            text: qsTr("Import an image into the media pool to use it as the background")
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
            label: qsTr("Blur radius")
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
            name: qsTr("Background image")
            model: root.images.map(function(asset) { return asset.name })
            selection: root.background.image === undefined ? -1 : root.images.findIndex(function(asset) {
                return String(asset.id) === String(root.background.image.asset)
            })
            onPicked: index => root.backgroundPicked({image: {asset: root.images[index].id}})
        }
    }
}
