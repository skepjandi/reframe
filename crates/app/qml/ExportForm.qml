import QtQuick

// The export settings: format, size, frame rate, quality, what part of the project, loudness and a
// cover picture. Settings that do not apply to the chosen format are hidden and not sent.
// Properties: presets (the registry's export presets), resolutions (short sides), frameRates
//   ([{num, den, label}]), canvasWidth / canvasHeight / canvasFps (the project), playheadTicks,
//   duration, ranges ([{label, start, end}], ticks as strings; the first is the whole timeline).
// `options()` returns the arguments of `start_export` without the output path; `extension` is
// the chosen format's.
Column {
    id: root
    property var presets: []
    property var resolutions: [480, 720, 1080, 1440, 2160]
    property var frameRates: [{ num: 24, den: 1, label: "24" }, { num: 25, den: 1, label: "25" },
                              { num: 30, den: 1, label: "30" }, { num: 50, den: 1, label: "50" },
                              { num: 60, den: 1, label: "60" }]
    property int canvasWidth: 1080
    property int canvasHeight: 1920
    property real canvasFps: 30
    property string playheadTicks: "0"
    property real duration: 0
    property var ranges: []
    readonly property var qualities: [{ value: 18, label: "High" }, { value: 23, label: "Balanced" }, { value: 28, label: "Smaller" }]
    readonly property var upscales: [{ value: 1, label: "Off" }, { value: 1.5, label: "1.5x" }, { value: 2, label: "2x" },
                                     { value: 3, label: "3x" }, { value: 4, label: "4x" }]

    property int presetIndex: 0
    // -1: the canvas's own size or rate
    property int resolutionIndex: -1
    property int rateIndex: -1
    property bool byBitrate: false
    property int crf: 23
    property int bitrateMbps: 12
    property real upscale: 1
    property int rangeIndex: 0
    property bool normalize: false
    property bool includeCover: false
    property bool coverAtPlayhead: false

    readonly property var preset: presets.length > presetIndex ? presets[presetIndex] : ({ id: "", kind: "video", extension: "mp4", label: "" })
    readonly property string extension: preset.extension
    readonly property bool picture: preset.kind !== "audio"
    readonly property bool sound: preset.kind !== "gif"
    readonly property bool lossy: preset.kind === "video" && extension !== "mkv"
    readonly property bool canCover: preset.kind === "video" && (extension === "mp4" || extension === "mov")
    readonly property var _range: ranges.length > rangeIndex ? ranges[rangeIndex] : null

    function options() {
        var o = {}
        if (preset.id !== "")
            o.preset = preset.id
        if (rangeIndex > 0 && _range !== null) {
            o.start = String(_range.start)
            o.end = String(_range.end)
        }
        if (sound && normalize)
            o.loudness = -14
        if (picture) {
            if (upscale > 1)
                o.upscale = upscale
            else if (resolutionIndex >= 0)
                o.short_side = resolutions[resolutionIndex]
            if (rateIndex >= 0) {
                o.fps_num = frameRates[rateIndex].num
                o.fps_den = frameRates[rateIndex].den
            }
        }
        if (lossy && byBitrate)
            o.bitrate_kbps = bitrateMbps * 1000
        else if (lossy)
            o.crf = crf
        if (canCover && includeCover) {
            o.cover = true
            if (coverAtPlayhead)
                o.cover_time = playheadTicks
        }
        return o
    }

    spacing: Theme.space3

    component Caption: Txt {
        muted: true
        small: true
        font.weight: Font.Medium
    }

    Caption { text: "Format" }
    Dropdown {
        width: parent.width
        name: "Format"
        selection: root.presetIndex
        model: root.presets.map(function (p) { return { value: p.id, label: p.label } })
        onPicked: index => root.presetIndex = index
    }
    Caption { visible: root.picture; text: root.upscale > 1 ? "Size (the upscale sets it)" : "Size" }
    Dropdown {
        visible: root.picture
        width: parent.width
        enabled: root.upscale === 1
        name: "Output resolution"
        selection: root.resolutionIndex + 1
        model: [{ value: 0, label: "Canvas size (" + Math.min(root.canvasWidth, root.canvasHeight) + "p)" }]
                .concat(root.resolutions.map(function (h) { return { value: h, label: h >= 2160 ? "4K (2160p)" : h + "p" } }))
        onPicked: index => root.resolutionIndex = index - 1
    }
    Caption { visible: root.picture; text: "Frame rate" }
    Dropdown {
        visible: root.picture
        width: parent.width
        name: "Frame rate"
        selection: root.rateIndex + 1
        model: [{ value: 0, label: "Canvas rate (" + Format.number(root.canvasFps) + " fps)" }]
                .concat(root.frameRates.map(function (r) { return { value: r.label, label: r.label + " fps" } }))
        onPicked: index => root.rateIndex = index - 1
    }
    Caption { visible: root.lossy; text: "Quality" }
    Segmented {
        visible: root.lossy
        width: parent.width
        name: "Rate control"
        selection: root.byBitrate ? 1 : 0
        model: [{ value: "crf", label: "By look" }, { value: "bitrate", label: "By bitrate" }]
        onPicked: index => root.byBitrate = index === 1
    }
    Segmented {
        visible: root.lossy && !root.byBitrate
        width: parent.width
        name: "Export quality (CRF)"
        selection: root.qualities.findIndex(function (q) { return q.value === root.crf })
        model: root.qualities
        onPicked: (index, value) => root.crf = value
    }
    ParamSlider {
        visible: root.lossy && root.byBitrate
        width: parent.width
        label: "Target bitrate"
        from: 1
        to: 60
        step: 1
        defaultValue: 12
        follows: root.bitrateMbps
        suffix: " Mbps"
        onMoved: value => root.bitrateMbps = value
    }
    Caption { visible: root.picture; text: "Upscale (Lanczos and sharpening)" }
    Dropdown {
        visible: root.picture
        width: parent.width
        name: "Classical upscale"
        selection: root.upscales.findIndex(function (u) { return u.value === root.upscale })
        model: root.upscales
        onPicked: (index, value) => root.upscale = value
    }
    Caption { visible: root.ranges.length > 1; text: "Part" }
    Dropdown {
        visible: root.ranges.length > 1
        width: parent.width
        name: "Part to export"
        selection: root.rangeIndex
        model: root.ranges.map(function (r) { return r.label })
        onPicked: index => root.rangeIndex = index
    }
    Check {
        visible: root.sound
        text: "Even out loudness (-14 LUFS)"
        follows: root.normalize
        onToggled: on => root.normalize = on
    }
    Check {
        visible: root.canCover
        text: "Embed a cover frame"
        follows: root.includeCover
        onToggled: on => root.includeCover = on
    }
    Segmented {
        visible: root.canCover && root.includeCover
        width: parent.width
        name: "Cover frame time"
        selection: root.coverAtPlayhead ? 1 : 0
        model: [{ value: "first", label: "First frame" }, { value: "playhead", label: "Playhead" }]
        onPicked: index => root.coverAtPlayhead = index === 1
    }
}
