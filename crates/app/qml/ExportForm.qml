import QtQuick
import QtQuick.Layouts

// The export settings controls: resolution, frame rate, codec, container, bitrate and audio, with
// the estimated file size. The host reads `value` and opens the export job; the options come from
// the media engine (`codecs`, `formats`), the defaults here are the common set.
//
// Properties: value {height, fps, codec, format, bitrateMbps, audio} (replaced as a whole on every
//   user change), duration (ticks, for the size estimate), codecs / formats ([{value, label}]),
//   resolutions (array of heights), frameRates (array of fps).
// Signals: edited(var value) on user input.
ColumnLayout {
    id: root
    property var value: ({ height: 1080, fps: 30, codec: "h264", format: "mp4", bitrateMbps: 12, audio: true })
    property real duration: 0
    property var codecs: [{ value: "h264", label: "H.264" }, { value: "hevc", label: "HEVC" },
                          { value: "vp9", label: "VP9" }, { value: "av1", label: "AV1" }]
    property var formats: [{ value: "mp4", label: "MP4" }, { value: "mov", label: "MOV" },
                           { value: "webm", label: "WebM" }]
    property var resolutions: [720, 1080, 1440, 2160]
    property var frameRates: [24, 25, 30, 50, 60]
    // estimated size in megabytes: Mbit/s x seconds / 8 (display only)
    readonly property real estimateMb: value.bitrateMbps * Format.ticksToSeconds(duration) / 8
    signal edited(var value)

    function _with(key, v) {
        var next = Object.assign({}, value)
        next[key] = v
        value = next
        edited(next)
    }
    function _index(list, v) {
        for (var i = 0; i < list.length; i++)
            if ((typeof list[i] === "object" ? list[i].value : list[i]) === v)
                return i
        return -1
    }

    spacing: Theme.space3
    Accessible.role: Accessible.Grouping
    Accessible.name: "Export settings"

    component FieldLabel: Txt {
        small: true
        muted: true
        font.weight: Font.Medium
        Layout.fillWidth: true
    }

    FieldLabel { text: "Resolution" }
    Dropdown {
        Layout.fillWidth: true
        name: "Resolution"
        model: root.resolutions.map(function (h) { return { value: h, label: h + "p" } })
        current: root._index(root.resolutions, root.value.height)
        onPicked: (i, v) => root._with("height", v)
    }
    FieldLabel { text: "Frame rate" }
    Segmented {
        Layout.fillWidth: true
        name: "Frame rate"
        model: root.frameRates.map(function (f) { return { value: f, label: String(f) } })
        selection: root._index(root.frameRates, root.value.fps)
        onPicked: (i, v) => root._with("fps", v)
    }
    FieldLabel { text: "Codec" }
    Dropdown {
        Layout.fillWidth: true
        name: "Codec"
        model: root.codecs
        current: root._index(root.codecs, root.value.codec)
        onPicked: (i, v) => root._with("codec", v)
    }
    FieldLabel { text: "Format" }
    Segmented {
        Layout.fillWidth: true
        name: "Format"
        model: root.formats
        selection: root._index(root.formats, root.value.format)
        onPicked: (i, v) => root._with("format", v)
    }
    ParamSlider {
        Layout.fillWidth: true
        label: "Bitrate"
        from: 1
        to: 100
        step: 1
        value: root.value.bitrateMbps
        defaultValue: 12
        suffix: " Mbps"
        onMoved: v => root._with("bitrateMbps", v)
    }
    Check {
        text: "Include audio"
        checked: root.value.audio
        onToggled: c => root._with("audio", c)
    }
    Txt {
        text: "About " + (root.estimateMb < 10 ? root.estimateMb.toFixed(1) : Math.round(root.estimateMb)) + " MB"
        mono: true
        muted: true
        Layout.fillWidth: true
    }
}
