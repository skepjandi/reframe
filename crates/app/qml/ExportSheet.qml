import QtQuick

// The phone's export sheet: choose resolution, frame rate and format, then Export; it then shows the
// running job (progress, cancel) and its outcome. The file goes to `destination` (shown to the user),
// so no file dialog is needed on a phone.
// Properties: status ({state, fraction, output, error}), presets (the registry's export presets),
//   resolutions, frameRates, canvasHeight/canvasWidth/canvasFps (the project), destination.
// Signals: startRequested(options {preset, short_side, fps_num, fps_den, crf, upscale?, cover}), cancelRequested().
BottomSheet {
    id: root
    property var status: ({ state: "idle", fraction: 0, output: "", error: "" })
    property var presets: []
    property var resolutions: [720, 1080]
    property var frameRates: [24, 30, 60]
    property var qualities: [{ label: "High", crf: 18 }, { label: "Balanced", crf: 23 }, { label: "Small", crf: 28 }]
    property var upscaleChoices: [{ value: 1, label: "Off" }, { value: 2, label: "2x (Lanczos + sharpen)" }]
    property int canvasWidth: 1080
    property int canvasHeight: 1920
    property real canvasFps: 30
    property string destination: ""
    property int resolutionIndex: 0
    property int rateIndex: 0
    property int presetIndex: 0
    property int qualityIndex: 1
    property int upscaleIndex: 0
    property bool includeCover: false
    property int rateModeIndex: 0
    property int bitrateMbps: 12
    property string playheadTicks: "0"
    property int coverIndex: 0
    signal startRequested(var options)
    signal cancelRequested

    readonly property string exportState: status.state
    readonly property var videoPresets: presets.filter(function (p) { return p.kind === "video" })
    readonly property bool running: exportState === "running"
    // a job ended while this sheet was open or closed and the user has not seen the outcome yet
    property bool resultPending: false
    readonly property bool showFinished: exportState === "finished" && resultPending
    readonly property bool showForm: !running && !showFinished

    title: running ? "Exporting" : (showFinished ? "Export complete" : "Export video")
    autoHeight: true
    onAboutToShow: _defaults()
    onExportStateChanged: if (exportState === "finished" || exportState === "failed" || exportState === "cancelled") resultPending = true
    onClosed: resultPending = false

    function _defaults() {
        var side = Math.min(canvasWidth, canvasHeight)
        var best = 0
        for (var i = 0; i < resolutions.length; i++)
            if (resolutions[i] <= side || i === 0)
                best = i
        resolutionIndex = best
        rateIndex = Math.max(0, frameRates.indexOf(Math.round(canvasFps)))
        presetIndex = 0
        qualityIndex = 1
        upscaleIndex = 0
        includeCover = false
        coverIndex = 0
        rateModeIndex = 0
    }
    function _resolutionLabel(h) { return h >= 2160 ? "4K" : (h >= 1440 ? "2K" : h + "p") }
    function _rate() { return frameRates[Math.min(rateIndex, frameRates.length - 1)] }
    function _options() {
        var preset = videoPresets[Math.min(presetIndex, videoPresets.length - 1)]
        var upscale = upscaleChoices[Math.min(upscaleIndex, upscaleChoices.length - 1)].value
        return {
            preset: preset ? preset.id : "",
            short_side: upscale > 1 ? undefined : resolutions[Math.min(resolutionIndex, resolutions.length - 1)],
            fps_num: _rate(),
            fps_den: 1,
            crf: rateModeIndex === 0 ? qualities[Math.min(qualityIndex, qualities.length - 1)].crf : undefined,
            bitrate_kbps: rateModeIndex === 1 ? bitrateMbps * 1000 : undefined,
            upscale: upscale > 1 ? upscale : undefined,
            cover_time: includeCover && coverIndex === 1 ? playheadTicks : undefined,
            cover: includeCover
        }
    }

    Column {
        id: content
        width: parent.width
        spacing: Theme.space3
        topPadding: Theme.space1

        // ---- choose
        Column {
            visible: root.showForm
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space3
            Txt {
                text: root.upscaleIndex > 0 ? "Resolution (the upscale sets the size)" : "Resolution"
                muted: true; small: true; font.weight: Font.Medium
            }
            Segmented {
                width: parent.width
                enabled: root.upscaleIndex === 0
                name: "Resolution"
                selection: root.resolutionIndex
                model: root.resolutions.map(function (h) { return { value: h, label: root._resolutionLabel(h) } })
                onPicked: index => root.resolutionIndex = index
            }
            Txt { text: "Frame rate"; muted: true; small: true; font.weight: Font.Medium }
            Segmented {
                width: parent.width
                name: "Frame rate"
                selection: root.rateIndex
                model: root.frameRates.map(function (f) { return { value: f, label: f + " fps" } })
                onPicked: index => root.rateIndex = index
            }
            Txt { text: "Format"; muted: true; small: true; font.weight: Font.Medium }
            Dropdown {
                width: parent.width
                name: "Format"
                current: root.presetIndex
                model: root.videoPresets.map(function (p) { return { value: p.id, label: p.label } })
                onPicked: index => root.presetIndex = index
            }
            Txt { text: "Rate control"; muted: true; small: true; font.weight: Font.Medium }
            Segmented {
                width: parent.width
                name: "Rate control"
                selection: root.rateModeIndex
                model: [{ value: "crf", label: "Quality" }, { value: "bitrate", label: "Bitrate" }]
                onPicked: index => root.rateModeIndex = index
            }
            Segmented {
                visible: root.rateModeIndex === 0
                width: parent.width
                name: "Export quality (CRF)"
                selection: root.qualityIndex
                model: root.qualities.map(function (q) { return { value: q.crf, label: q.label } })
                onPicked: index => root.qualityIndex = index
            }
            ParamSlider {
                visible: root.rateModeIndex === 1
                width: parent.width
                label: "Target bitrate"
                from: 1
                to: 60
                step: 1
                value: root.bitrateMbps
                suffix: " Mbps"
                onMoved: value => root.bitrateMbps = value
            }
            Txt { text: "Classical upscale (Lanczos + sharpen)"; muted: true; small: true; font.weight: Font.Medium }
            Dropdown {
                width: parent.width
                name: "Classical upscale"
                current: root.upscaleIndex
                model: root.upscaleChoices
                onPicked: index => root.upscaleIndex = index
            }
            Check {
                text: "Embed a cover frame"
                checked: root.includeCover
                onToggled: checked => root.includeCover = checked
            }
            Segmented {
                visible: root.includeCover
                width: parent.width
                name: "Cover frame time"
                selection: root.coverIndex
                model: [{ value: "first", label: "First frame" }, { value: "playhead", label: "Playhead" }]
                onPicked: index => root.coverIndex = index
            }
            Row {
                spacing: Theme.space2
                Icon { name: "hard-drive"; size: Theme.iconSizeSmall; color: Theme.muted; anchors.verticalCenter: parent.verticalCenter }
                Txt {
                    width: content.width - 2 * Theme.space4 - Theme.iconSizeSmall - Theme.space2
                    text: root.destination
                    muted: true
                    small: true
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
            Txt {
                visible: root.resultPending && (root.exportState === "failed" || root.exportState === "cancelled")
                width: parent.width
                text: root.exportState === "failed" ? "The export failed: " + (root.status.error || "unknown error") : "The export was cancelled."
                color: root.exportState === "failed" ? Theme.danger : Theme.muted
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
            Btn {
                width: parent.width
                implicitHeight: Theme.rowTall
                text: root.resultPending && (root.exportState === "failed" || root.exportState === "cancelled") ? "Try again" : "Export video"
                icon: "upload"
                variant: "primary"
                onActivated: root.startRequested(root._options())
            }
        }

        // ---- running
        Column {
            visible: root.exportState === "running"
            width: parent.width
            spacing: Theme.space3
            ProgressRing {
                anchors.horizontalCenter: parent.horizontalCenter
                size: Theme.rowTall + Theme.space6
                value: root.status.fraction
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: "Rendering. Keep reframe open until it finishes."
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                leftPadding: Theme.space4
                rightPadding: Theme.space4
            }
            Btn {
                x: Theme.space4
                width: parent.width - 2 * Theme.space4
                implicitHeight: Theme.rowTall
                text: "Cancel export"
                variant: "destructive"
                onActivated: root.cancelRequested()
            }
        }

        // ---- finished
        Column {
            visible: root.showFinished
            width: parent.width
            spacing: Theme.space3
            Icon {
                anchors.horizontalCenter: parent.horizontalCenter
                name: "circle-check"
                size: Theme.rowTall
                color: Theme.success
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: "Saved to " + (root.status.output || root.destination)
                muted: true
                wrapMode: Text.WrapAnywhere
                elide: Text.ElideNone
                leftPadding: Theme.space4
                rightPadding: Theme.space4
            }
            Btn {
                x: Theme.space4
                width: parent.width - 2 * Theme.space4
                implicitHeight: Theme.rowTall
                text: "Done"
                variant: "primary"
                onActivated: root.close()
            }
        }
    }
}
