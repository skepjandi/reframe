import QtQuick

// The export settings: format, size, frame rate, quality, what part of the project, loudness and a
// cover picture. Settings that do not apply to the chosen format are hidden and not sent.
// Properties: presets (the registry's export presets), resolutions (short sides), frameRates
//   ([{num, den, label}]), canvasWidth / canvasHeight / canvasFps (the project), playheadTicks,
//   duration, ranges ([{label, start, end}], ticks as strings, or [{label, clip}]; the first is the whole timeline),
//   hdrProject, available (what this device can write: preset id -> colour names, from `export_colors`).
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
    property bool hdrProject: false
    property var available: ({})
    property bool phoneSheet: false
    readonly property var colorChoices: [
        { value: "normal", label: qsTr("Normal"), hint: qsTr("Plays everywhere.") },
        { value: "deep", label: qsTr("Normal, 10-bit"), hint: qsTr("Smoother skies and gradients. Not every older player shows it.") },
        { value: "hlg", label: qsTr("HDR (HLG)"), hint: qsTr("For phones, televisions and YouTube. Normal screens show it well too.") },
        { value: "pq", label: qsTr("HDR10 (PQ)"), hint: qsTr("For televisions and YouTube. It needs an HDR screen to look right.") }]
    readonly property var qualities: [{ value: 18, label: qsTr("High") }, { value: 23, label: qsTr("Balanced") }, { value: 28, label: qsTr("Smaller") }]
    readonly property var upscales: [{ value: 1, label: qsTr("Off") }, { value: 1.5, label: "1.5x" }, { value: 2, label: "2x" },
                                     { value: 3, label: "3x" }, { value: 4, label: "4x" }]

    property int presetIndex: 0
    // "" until the user chooses: HDR projects start with HLG where the device can write it
    property string pickedColors: ""
    property bool alsoNormal: false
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
    property bool transparent: false
    // what the video uses and what has to be said about it
    property var credits: ({ used: [], text: null })
    property bool writeCredits: true
    readonly property var restricted: credits.used.filter(function (one) { return one.terms === "non_commercial" || one.terms === "no_changes" })

    readonly property var preset: presets.length > presetIndex ? presets[presetIndex] : ({ id: "", kind: "video", extension: "mp4", label: "" })
    readonly property string extension: preset.extension
    readonly property bool picture: preset.kind !== "audio"
    readonly property bool sound: preset.kind === "video" || preset.kind === "audio"
    readonly property bool lossy: preset.lossy === true
    readonly property bool canCover: preset.kind === "video" && extension === "mp4"
    readonly property bool canUpscale: preset.kind === "video"
    readonly property var colorOptions: {
        var names = available[preset.id] || ["normal"]
        return colorChoices.filter(function (c) { return names.indexOf(c.value) >= 0 && (hdrProject || c.value === "normal" || c.value === "deep") })
    }
    readonly property int colorIndex: {
        var wanted = pickedColors !== "" ? pickedColors : hdrProject ? "hlg" : "normal"
        return Math.max(0, colorOptions.findIndex(function (c) { return c.value === wanted }))
    }
    // while the format changes, the index can be ahead of the list
    readonly property var colorChoice: colorOptions[colorIndex] || colorChoices[0]
    readonly property bool hdrFile: preset.kind === "video" && ["hlg", "pq"].indexOf(colorChoice.value) >= 0
    // the format cannot hold the project's highlights, or this device has no encoder that writes them
    readonly property bool losesHdr: hdrProject && preset.kind === "video"
            && !colorOptions.some(function (c) { return c.value === "hlg" })
    readonly property string hdrFormats: presets.filter(function (p) { return (available[p.id] || []).indexOf("hlg") >= 0 })
            .map(function (p) { return p.label }).join(", ")
    readonly property var _range: ranges.length > rangeIndex ? ranges[rangeIndex] : null

    function options() {
        var o = {}
        if (preset.id !== "")
            o.preset = preset.id
        if (preset.kind === "video" && colorChoice.value !== "normal")
            o.colors = colorChoice.value
        if (hdrFile && alsoNormal)
            o.also_normal = true
        if (rangeIndex > 0 && _range !== null) {
            if (_range.clip !== undefined) {
                o.clip = String(_range.clip)
            } else {
                o.start = String(_range.start)
                o.end = String(_range.end)
            }
        }
        if (preset.alpha === true && transparent)
            o.transparent = true
        if (sound && normalize)
            o.loudness = -14
        if (picture) {
            if (canUpscale && upscale > 1)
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
        if (credits.text && writeCredits)
            o.credits = true
        return o
    }

    spacing: Theme.space3

    component Caption: Txt {
        muted: true
        small: true
        font.weight: Font.Medium
    }

    Caption { text: qsTr("Format") }
    Dropdown {
        width: parent.width
        name: qsTr("Format")
        selection: root.presetIndex
        model: root.presets.map(function (p) { return { value: p.id, label: p.label } })
        onPicked: index => root.presetIndex = index
    }
    Check {
        visible: root.preset.alpha === true
        text: qsTr("No background")
        follows: root.transparent
        onToggled: on => root.transparent = on
    }
    Txt {
        visible: text !== ""
        width: parent.width
        text: root.preset.kind === "pictures" ? qsTr("Writes a folder with one PNG for every frame, without sound.")
            : root.preset.alpha === true && root.transparent && root.preset.id === "gif" ? qsTr("A GIF knows no half-transparent edges. WebP does.") : ""
        small: true
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Caption { visible: root.colorOptions.length > 1 && root.preset.kind === "video"; text: qsTr("Colours") }
    Dropdown {
        visible: root.colorOptions.length > 1 && root.preset.kind === "video"
        width: parent.width
        name: qsTr("Colours of the file")
        selection: root.colorIndex
        model: root.colorOptions.map(function (c) { return { value: c.value, label: c.label } })
        onPicked: (index, value) => root.pickedColors = value
    }
    Txt {
        visible: text !== ""
        width: parent.width
        text: root.preset.kind !== "video" ? ""
            : root.losesHdr ? qsTr("This format cannot keep the HDR of the project here; highlights are rolled off.")
                              + (root.hdrFormats !== "" ? " " + qsTr("HDR works with %1.").arg(root.hdrFormats) : "")
            : root.colorOptions.length > 1 ? root.colorChoice.hint : ""
        small: true
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Check {
        visible: root.hdrFile
        text: qsTr("Also write a normal version")
        follows: root.alsoNormal
        onToggled: on => root.alsoNormal = on
    }
    Caption { visible: root.picture; text: root.canUpscale && root.upscale > 1 ? qsTr("Size (the upscale sets it)") : qsTr("Size") }
    Dropdown {
        visible: root.picture
        width: parent.width
        enabled: !root.canUpscale || root.upscale === 1
        name: qsTr("Output resolution")
        selection: root.resolutionIndex + 1
        model: [{ value: 0, label: qsTr("Canvas size (%1p)").arg(Math.min(root.canvasWidth, root.canvasHeight)) }]
                .concat(root.resolutions.map(function (h) { return { value: h, label: h >= 2160 ? qsTr("4K (2160p)") : h + "p" } }))
        onPicked: index => root.resolutionIndex = index - 1
    }
    Caption { visible: root.picture; text: qsTr("Frame rate") }
    Dropdown {
        visible: root.picture
        width: parent.width
        name: qsTr("Frame rate")
        selection: root.rateIndex + 1
        model: [{ value: 0, label: qsTr("Canvas rate (%1 fps)").arg(Format.number(root.canvasFps)) }]
                .concat(root.frameRates.map(function (r) { return { value: r.label, label: qsTr("%1 fps").arg(r.label) } }))
        onPicked: index => root.rateIndex = index - 1
    }
    Caption { visible: root.lossy; text: qsTr("Quality") }
    Segmented {
        visible: root.lossy
        width: parent.width
        name: qsTr("Rate control")
        selection: root.byBitrate ? 1 : 0
        model: [{ value: "crf", label: qsTr("By look") }, { value: "bitrate", label: qsTr("By bitrate") }]
        onPicked: index => root.byBitrate = index === 1
    }
    Segmented {
        visible: root.lossy && !root.byBitrate
        width: parent.width
        name: qsTr("Export quality (CRF)")
        selection: root.qualities.findIndex(function (q) { return q.value === root.crf })
        model: root.qualities
        onPicked: (index, value) => root.crf = value
    }
    ParamSlider {
        visible: root.lossy && root.byBitrate
        width: parent.width
        label: qsTr("Target bitrate")
        from: 1
        to: 60
        step: 1
        defaultValue: 12
        follows: root.bitrateMbps
        suffix: " Mbps"
        onMoved: value => root.bitrateMbps = value
    }
    Section {
        visible: root.phoneSheet
        width: parent.width
        title: qsTr("More options")
        expanded: false
        Column {
            width: parent.width
            spacing: Theme.space3
            Caption { visible: root.canUpscale; text: qsTr("Upscale (Lanczos and sharpening)") }
            Dropdown {
                visible: root.canUpscale
                width: parent.width
                name: qsTr("Classical upscale")
                selection: root.upscales.findIndex(function (u) { return u.value === root.upscale })
                model: root.upscales
                onPicked: (index, value) => root.upscale = value
            }
            Caption { visible: root.ranges.length > 1; text: qsTr("Part") }
            Dropdown {
                visible: root.ranges.length > 1
                width: parent.width
                name: qsTr("Part to export")
                selection: root.rangeIndex
                model: root.ranges.map(function (r) { return r.label })
                onPicked: index => root.rangeIndex = index
            }
            Check {
                visible: root.sound
                text: qsTr("Even out loudness (-14 LUFS)")
                follows: root.normalize
                onToggled: on => root.normalize = on
            }
            Check {
                visible: root.canCover
                text: qsTr("Embed a cover frame")
                follows: root.includeCover
                onToggled: on => root.includeCover = on
            }
            Segmented {
                visible: root.canCover && root.includeCover
                width: parent.width
                name: qsTr("Cover frame time")
                selection: root.coverAtPlayhead ? 1 : 0
                model: [{ value: "first", label: qsTr("First frame") }, { value: "playhead", label: qsTr("Playhead") }]
                onPicked: index => root.coverAtPlayhead = index === 1
            }
        }
    }
    Caption { visible: root.canUpscale && !root.phoneSheet; text: qsTr("Upscale (Lanczos and sharpening)") }
    Dropdown {
        visible: root.canUpscale && !root.phoneSheet
        width: parent.width
        name: qsTr("Classical upscale")
        selection: root.upscales.findIndex(function (u) { return u.value === root.upscale })
        model: root.upscales
        onPicked: (index, value) => root.upscale = value
    }
    Caption { visible: root.ranges.length > 1 && !root.phoneSheet; text: qsTr("Part") }
    Dropdown {
        visible: root.ranges.length > 1 && !root.phoneSheet
        width: parent.width
        name: qsTr("Part to export")
        selection: root.rangeIndex
        model: root.ranges.map(function (r) { return r.label })
        onPicked: index => root.rangeIndex = index
    }
    Check {
        visible: root.sound && !root.phoneSheet
        text: qsTr("Even out loudness (-14 LUFS)")
        follows: root.normalize
        onToggled: on => root.normalize = on
    }
    Check {
        visible: root.canCover && !root.phoneSheet
        text: qsTr("Embed a cover frame")
        follows: root.includeCover
        onToggled: on => root.includeCover = on
    }
    Segmented {
        visible: root.canCover && root.includeCover && !root.phoneSheet
        width: parent.width
        name: qsTr("Cover frame time")
        selection: root.coverAtPlayhead ? 1 : 0
        model: [{ value: "first", label: qsTr("First frame") }, { value: "playhead", label: qsTr("Playhead") }]
        onPicked: index => root.coverAtPlayhead = index === 1
    }
    Check {
        visible: !!root.credits.text
        text: qsTr("Write a file with the credits beside it")
        follows: root.writeCredits
        onToggled: on => root.writeCredits = on
    }
    Txt {
        visible: root.restricted.length > 0
        width: parent.width
        color: Theme.danger
        text: qsTr("Check the licence before you publish: %1").arg(root.restricted.map(function (one) {
            return (one.terms === "non_commercial" ? qsTr("%1 (not for commercial use)") : qsTr("%1 (no changes allowed)")).arg(one.name)
        }).join(", "))
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        elide: Text.ElideNone
    }
}
