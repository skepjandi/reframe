import QtQuick
import QtQuick.Layouts

// The player: an aspect-fit stage over black, with the transport underneath. The host puts the
// rendered frame (an Image or a frame item) in the stage by declaring it as a child; it fills
// `stageRect`. With `stageEmpty` the stage is an intentional empty state with an import action.
// Space plays and pauses, Left/Right step a frame, Home/End jump.
//
// Properties: aspect (width / height of the project canvas), playing, position and duration
//   (ticks), fpsNum, fpsDen, showSafeAreas, fullscreen, stageEmpty,
//   hasMedia (changes what the empty stage says), name.
//   Read-only: stageRect (the fitted frame inside this item, in this item's coordinates).
// Signals: playToggled(bool playing), seekRequested(ticks), stepRequested(frames),
//   fullscreenToggled(bool) (the host sets `fullscreen`), safeAreasToggled(bool), loopToggled(bool),
//   cropToggled(bool), pointPicked(x, y) while `picking`, importRequested().
// `compact` (the phone) drops the scrub bar and the transport: the host shows its own transport, the
//   timeline is the scrub surface, and the stage runs edge to edge. `keySequences` (id ->
//   sequences, the session's `shortcuts` snapshot) drives the keys; the defaults are the session's.
FocusScope {
    id: root
    property real aspect: 16 / 9
    property bool playing: false
    property real position: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool showSafeAreas: false
    property bool fullscreen: false
    property bool stageEmpty: true
    property bool hasMedia: false
    property string name: "Player"
    property bool compact: false
    // the keymap the keys below dispatch against; the defaults are the session's
    property var keySequences: ({ play: ["Space"], prev_frame: ["Left"], next_frame: ["Right"],
                                 start: ["Home"], end: ["End"] })
    readonly property rect stageRect: Qt.rect(stageArea.x + canvas.x, stageArea.y + canvas.y, canvas.width, canvas.height)
    signal playToggled(bool playing)
    signal seekRequested(real ticks)
    signal stepRequested(int frames)
    signal fullscreenToggled(bool fullscreen)
    signal safeAreasToggled(bool show)
    // the host's states behind the loop and crop buttons; `canCrop` shows the latter
    property bool looping: false
    property bool cropping: false
    property bool canCrop: false
    signal loopToggled(bool on)
    signal cropToggled(bool on)
    // while the host waits for a point of the picture: a tap reports it (0..1) instead of playing
    property bool picking: false
    signal pointPicked(real x, real y)
    signal importRequested
    // How playback keeps up (the session's `load`): "smooth", "reduced" or "behind". `offerCopies` stays
    // on after a video proved too heavy, until the user answers.
    property string load: "smooth"
    property bool soundPending: false // it plays without its sound effects until they are ready
    property bool offerCopies: false
    signal copiesRequested
    signal copiesDeclined

    // The largest rectangle of this aspect inside w x h.
    function fit(w, h, ratio) {
        if (!(ratio > 0) || !(w > 0) || !(h > 0))
            return Qt.size(0, 0)
        return ratio > w / h ? Qt.size(w, w / ratio) : Qt.size(h * ratio, h)
    }

    activeFocusOnTab: true
    Accessible.role: Accessible.Pane
    Accessible.name: name
    Keys.onPressed: event => {
        var id = KeyMatch.action(root.keySequences, event.key, event.modifiers)
        if (id === "play") playToggled(!playing)
        else if (id === "prev_frame") stepRequested(-1)
        else if (id === "next_frame") stepRequested(1)
        else if (id === "start") seekRequested(0)
        else if (id === "end") seekRequested(duration)
        else return
        event.accepted = true
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: Theme.space2

        Rectangle {
            id: stageArea
            Layout.fillWidth: true
            Layout.fillHeight: true
            color: Theme.stage
            radius: root.compact ? 0 : Theme.radiusSmall
            clip: true
            Item {
                id: canvas
                readonly property size fitted: root.fit(stageArea.width, stageArea.height, root.aspect)
                width: fitted.width
                height: fitted.height
                anchors.centerIn: parent
                clip: true

                Item {  // safe-area guides, on top of the frame
                    visible: root.showSafeAreas
                    anchors.fill: parent
                    z: 10
                    Accessible.ignored: true
                    Repeater {
                        model: [0.93, 0.9]
                        delegate: Rectangle {
                            required property real modelData
                            anchors.centerIn: parent
                            width: parent ? parent.width * modelData : 0
                            height: parent ? parent.height * modelData : 0
                            color: Theme.transparent
                            border.width: Theme.borderWidth
                            border.color: Theme.safeArea
                        }
                    }
                }
            }
            Item {  // eyedropper: over the frame and its handles
                visible: root.picking
                z: 20
                x: canvas.x
                y: canvas.y
                width: canvas.width
                height: canvas.height
                Accessible.role: Accessible.Button
                Accessible.name: "Pick a colour from the picture"
                HoverHandler { cursorShape: Qt.CrossCursor }
                TapHandler {
                    gesturePolicy: TapHandler.WithinBounds
                    onTapped: point => root.pointPicked(point.position.x / canvas.width, point.position.y / canvas.height)
                }
            }
            EmptyState {
                anchors.centerIn: parent
                visible: root.stageEmpty
                width: Math.min(parent.width - Theme.space4, 320)
                icon: "film"
                title: root.hasMedia ? "Nothing on the timeline" : "No media yet"
                hint: !root.hasMedia ? "Import a video to start editing"
                      : Theme.touch ? "Tap Media and add what you imported" : "Drag media to the timeline, or double-click it"
                Btn {
                    text: "Import media"
                    icon: "download"
                    variant: "primary"
                    name: "Import media"
                    onActivated: root.importRequested()
                }
            }
            Badge {
                visible: root.load !== "smooth" || root.soundPending
                z: 21
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.margins: Theme.space2
                text: root.load !== "smooth" ? "Lower quality to keep up" : "Preparing sound effects"
            }
            Rectangle {
                visible: root.offerCopies && !root.playing
                z: 21
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.margins: Theme.space2
                width: Math.min(parent.width - 2 * Theme.space2, offer.implicitWidth + 2 * Theme.space3)
                height: offer.implicitHeight + 2 * Theme.space2
                radius: Theme.radiusSmall
                color: Theme.raised
                border.width: Theme.borderWidth
                border.color: Theme.outline
                TapHandler {}    // a tap beside the buttons does not play
                RowLayout {
                    id: offer
                    anchors.fill: parent
                    anchors.leftMargin: Theme.space3
                    anchors.rightMargin: Theme.space3
                    spacing: Theme.space2
                    Txt {
                        Layout.fillWidth: true
                        text: "This video is too heavy to play smoothly."
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                    Btn { text: "Make small copies"; name: "Make small copies of the videos"; onActivated: root.copiesRequested() }
                    IconBtn { icon: "x"; name: "Not now"; onActivated: root.copiesDeclined() }
                }
            }
            TapHandler {
                enabled: !root.stageEmpty && !root.picking
                onTapped: { root.forceActiveFocus(); root.playToggled(!root.playing) }
            }
        }

        Scrubber {
            visible: !root.compact
            Layout.fillWidth: true
            value: root.position
            duration: root.duration
            fpsNum: root.fpsNum
            fpsDen: root.fpsDen
            name: root.name + " seek"
            keySequences: root.keySequences
            onSeekRequested: ticks => root.seekRequested(ticks)
        }

        RowLayout {
            visible: !root.compact
            Layout.fillWidth: true
            spacing: Theme.space1
            Timecode {
                ticks: root.position
                fpsNum: root.fpsNum
                fpsDen: root.fpsDen
                large: true
            }
            // the phone keeps only the frame stepper and play: the full row's implicit minimum
            // (two timecodes and seven buttons) is wider than a phone screen, and a layout child
            // never shrinks below its implicit width, so the row would push the stage and the
            // scrub bar off the window
            Txt {
                visible: !Theme.phone
                text: "/ " + Format.timecode(root.duration, root.fpsNum, root.fpsDen)
                mono: true
                muted: true
                elide: Text.ElideNone
                Accessible.ignored: true
            }
            Item { Layout.fillWidth: true }
            IconBtn { icon: "skip-back"; name: "Go to start"; visible: !Theme.phone; onActivated: root.seekRequested(0) }
            IconBtn { icon: "step-back"; name: "Previous frame"; onActivated: root.stepRequested(-1) }
            Btn {
                icon: root.playing ? "pause" : "play"
                text: ""
                variant: "primary"
                name: root.playing ? "Pause" : "Play"
                tip: name
                implicitWidth: Theme.touch ? Theme.hitMinTouch : Theme.controlProminent
                implicitHeight: implicitWidth
                onActivated: root.playToggled(!root.playing)
            }
            IconBtn { icon: "step-forward"; name: "Next frame"; onActivated: root.stepRequested(1) }
            IconBtn { icon: "skip-forward"; name: "Go to end"; visible: !Theme.phone; onActivated: root.seekRequested(root.duration) }
            Item { visible: !Theme.phone; Layout.fillWidth: true }
            IconBtn {
                icon: "repeat"
                name: "Loop playback"
                visible: !Theme.phone
                checkable: true
                follows: root.looping
                onToggled: v => root.loopToggled(v)
            }
            IconBtn {
                icon: "crop"
                name: "Crop the clip"
                visible: !Theme.phone && root.canCrop
                checkable: true
                follows: root.cropping
                onToggled: v => root.cropToggled(v)
            }
            IconBtn {
                icon: "frame"
                name: "Safe areas"
                visible: !Theme.phone
                checkable: true
                follows: root.showSafeAreas
                onToggled: v => { root.showSafeAreas = v; root.safeAreasToggled(v) }
            }
            IconBtn {
                icon: root.fullscreen ? "minimize" : "maximize"
                name: root.fullscreen ? "Exit full screen" : "Full screen"
                visible: !Theme.phone || root.fullscreen
                onActivated: root.fullscreenToggled(!root.fullscreen)
            }
        }
    }
}
