import QtQuick

// The phone's export sheet: choose resolution, frame rate and format, then Export; it then shows the
// running job (progress, cancel) and its outcome. The file goes to `destination` (shown to the user),
// so no file dialog is needed on a phone.
// Properties: status ({state, fraction, output, error}), presets (the registry's export presets),
//   resolutions, frameRates, canvasHeight/canvasWidth/canvasFps (the project), destination.
// Signals: startRequested(options {preset, short_side, fps_num, fps_den}), cancelRequested().
BottomSheet {
    id: root
    property var status: ({ state: "idle", fraction: 0, output: "", error: "" })
    property var presets: []
    property var resolutions: [720, 1080]
    property var frameRates: [24, 30, 60]
    property int canvasWidth: 1080
    property int canvasHeight: 1920
    property real canvasFps: 30
    property string destination: ""
    property int resolutionIndex: 0
    property int rateIndex: 0
    property int presetIndex: 0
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
    }
    function _resolutionLabel(h) { return h >= 2160 ? "4K" : (h >= 1440 ? "2K" : h + "p") }
    function _rate() { return frameRates[Math.min(rateIndex, frameRates.length - 1)] }
    function _options() {
        var preset = videoPresets[Math.min(presetIndex, videoPresets.length - 1)]
        return {
            preset: preset ? preset.id : "",
            short_side: resolutions[Math.min(resolutionIndex, resolutions.length - 1)],
            fps_num: _rate(),
            fps_den: 1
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
            Txt { text: "Resolution"; muted: true; small: true; font.weight: Font.Medium }
            Segmented {
                width: parent.width
                name: "Resolution"
                current: root.resolutionIndex
                model: root.resolutions.map(function (h) { return { value: h, label: root._resolutionLabel(h) } })
                onPicked: index => root.resolutionIndex = index
            }
            Txt { text: "Frame rate"; muted: true; small: true; font.weight: Font.Medium }
            Segmented {
                width: parent.width
                name: "Frame rate"
                current: root.rateIndex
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
                text: "Rendering. Keep Reframe open until it finishes."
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
