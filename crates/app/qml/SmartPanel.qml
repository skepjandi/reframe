import QtQuick
import QtQuick.Layouts

// The smart tools. The ones that look at every picture or sound run in the background: `status`
// reports them, one at a time, with a cancel. The rest act at once.
// Properties: hasClip, hasSound, cutout, measuring ({stabilize, deflicker}: "running" or "failed"), mediaName ("" = no media chosen), status ({state, tool, fraction}),
//   proxies and transcription (their status snapshots), candidates (shorts found), reference (what
//   the colour match uses).
// Signals: startRequested(tool), cancelRequested(), actionRequested(action), shortPicked(start, end),
//   cutoutToggled(bool), proxiesToggled(bool).
ScrollArea {
    id: root
    name: "Smart tools"
    property bool hasClip: false
    property bool hasPicture: false
    property bool hasPhoto: false
    property bool onDevice: false
    property bool hasSound: false
    property bool cutout: false
    property var measuring: ({})
    property string mediaName: ""
    property var status: ({ state: "idle", tool: "", fraction: 0 })
    property var proxies: ({ state: "idle", fraction: 0, count: 0, totalAssets: 0, useProxies: false })
    property var transcription: ({ state: "idle", fraction: 0, done: 0, total: 0 })
    property var candidates: []
    readonly property bool busy: status.state === "running"
    readonly property var labels: ({
        stabilize: "Stabilizing", deflicker: "Removing flicker", auto_reframe: "Reframing", living_photo: "Taking the photo apart", color_match: "Matching colour",
        beat_markers: "Finding beats", remove_silences: "Finding silences", auto_cut: "Cutting to the music",
        find_shorts: "Looking for shorts"
    })
    signal startRequested(string tool)
    signal cancelRequested
    signal actionRequested(string action)
    signal shortPicked(string start, string end)
    signal cutoutToggled(bool on)
    signal proxiesToggled(bool on)

    component Heading: Txt {
        Layout.fillWidth: true
        muted: true
        small: true
        font.weight: Font.Medium
    }
    component Job: Progress {
        property string message: ""
        Layout.fillWidth: true
        label: message
        cancellable: true
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2
        Job {
            visible: root.busy
            message: root.labels[root.status.tool] || "Working"
            value: root.status.fraction
            onCanceled: root.cancelRequested()
        }
        Heading { text: root.hasClip ? "Selected clip" : "Select a clip on the timeline to use these" }
        Txt {
            objectName: "measuring"
            readonly property var states: [root.measuring.stabilize, root.measuring.deflicker]
            visible: states.indexOf("running") >= 0 || states.indexOf("failed") >= 0
            Layout.fillWidth: true
            text: states.indexOf("failed") >= 0 ? "This clip could not be measured, so it is shown as it was taken. Run the tool again."
                                                : "Measuring this clip. Until that is done it is shown as it was taken."
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Btn { Layout.fillWidth: true; text: root.measuring.stabilize === "failed" ? "Stabilize again" : "Stabilize"; name: "Stabilize selected clip"; enabled: root.hasPicture && !root.busy
            onActivated: root.startRequested("stabilize") }
        Btn { Layout.fillWidth: true; text: root.measuring.deflicker === "failed" ? "Remove flicker again" : "Remove flicker"; name: "Deflicker selected clip"; enabled: root.hasPicture && !root.busy
            onActivated: root.startRequested("deflicker") }
        Btn { Layout.fillWidth: true; text: "Follow the subject in this canvas"; name: "Auto reframe selected clip"; enabled: root.hasPicture && !root.busy
            onActivated: root.startRequested("auto_reframe") }
        Btn { Layout.fillWidth: true; text: "Bring the photo to life"; name: "Living photo from selected clip"; enabled: root.hasPhoto && !root.busy
            onActivated: root.startRequested("living_photo") }
        Btn { Layout.fillWidth: true; text: "Show it on a device"; name: "Put selected clip on a device"; enabled: root.hasClip && !root.onDevice
            onActivated: root.actionRequested("put_on_device") }
        Btn { Layout.fillWidth: true; text: "Half speed"; name: "Half-speed selected clip"; enabled: root.hasClip
            onActivated: root.actionRequested("slowmo") }
        Btn { Layout.fillWidth: true; text: "Remove silences"; enabled: root.hasSound && !root.busy
            onActivated: root.startRequested("remove_silences") }
        Btn { Layout.fillWidth: true; text: "Add beat markers"; enabled: root.hasSound && !root.busy
            onActivated: root.startRequested("beat_markers") }
        Toggle { text: "Cut out the background"; enabled: root.hasPicture; follows: root.cutout
            onToggled: on => root.cutoutToggled(on) }

        Heading { text: root.mediaName !== "" ? "With “" + root.mediaName + "”" : "Choose media in the Media tab to use these" }
        Btn { Layout.fillWidth: true; text: "Match the clip's colour to it"; name: "Match colour to selected media"
            enabled: root.hasPicture && root.mediaName !== "" && !root.busy
            onActivated: root.startRequested("color_match") }
        Btn { Layout.fillWidth: true; text: "Cut the project's videos to its beat"; name: "Auto-cut to selected media"
            enabled: root.mediaName !== "" && !root.busy
            onActivated: root.startRequested("auto_cut") }
        Btn { Layout.fillWidth: true; text: "Find shorts in it"; name: "Find shorts in selected media"
            enabled: root.mediaName !== "" && !root.busy
            onActivated: root.startRequested("find_shorts") }
        Repeater {
            model: root.candidates
            delegate: Btn {
                required property var modelData
                Layout.fillWidth: true
                icon: "plus"
                text: Format.duration(modelData.start) + " to " + Format.duration(modelData.end)
                      + " · " + Math.round(modelData.score * 100) + "%"
                name: "Add short " + text
                onActivated: root.shortPicked(String(modelData.start), String(modelData.end))
            }
        }

        Heading { text: "Captions" }
        Btn { Layout.fillWidth: true; text: "Caption the speech"; name: "Transcribe selected clip or media"
            enabled: (root.hasSound || root.mediaName !== "") && root.transcription.state !== "running"
            onActivated: root.actionRequested("transcribe") }
        Job {
            visible: root.transcription.state === "running"
            message: "Transcribing"
            value: root.transcription.fraction
            onCanceled: root.actionRequested("cancel_transcription")
        }
        Txt {
            visible: root.transcription.state === "failed"
            Layout.fillWidth: true
            text: root.transcription.error || ""
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }

        Heading { text: "Smoother editing" }
        Btn { Layout.fillWidth: true; text: "Make small copies of the videos"; name: "Generate proxies"
            enabled: root.proxies.state !== "running"
            onActivated: root.actionRequested("generate_proxies") }
        Job {
            visible: root.proxies.state === "running"
            message: "Making copies, " + root.proxies.count + " of " + root.proxies.totalAssets + " done"
            value: root.proxies.fraction
            onCanceled: root.actionRequested("cancel_proxies")
        }
        Txt {
            visible: root.proxies.state === "failed"
            Layout.fillWidth: true
            text: root.proxies.error || ""
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Toggle { text: "Use them in the player"; name: "Use proxies"; follows: root.proxies.useProxies === true
            onToggled: on => root.proxiesToggled(on) }
    }
}
