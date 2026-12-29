import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Full-window reading surface. Rust runs its clock: scroll position, countdown and end. Closing it
// ends the reading, and with it a recording.
// Properties: script, fontSize, mirror, live (the `teleprompter` property of the bridge),
// recording, canRecord. Signals: playRequested(playing, lines), seekRequested(ticks),
// recordRequested(on).
Popup {
    id: root
    property string script: ""
    property real fontSize: 64
    property bool mirror: false
    property var live: ({})
    property bool recording: false
    property bool canRecord: true
    readonly property bool playing: !!live.playing
    readonly property int countdownSeconds: live.countdown_seconds || 0
    // how many lines the script takes at this width, which decides when it ends
    readonly property int lines: scriptText.lineCount
    signal playRequested(bool playing, int lines)
    signal seekRequested(real ticks)
    signal recordRequested(bool on)
    onClosed: {
        if (recording)
            recordRequested(false)
        else if (playing)
            playRequested(false, lines)
    }

    parent: Overlay.overlay
    width: Overlay.overlay.width
    height: Overlay.overlay.height
    padding: Theme.space4
    topPadding: Theme.space4 + WindowChrome.height
    Overlay.modal: Scrim { }
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    background: Rectangle {
        color: Theme.ground
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds } // see Modal.qml
    }

    contentItem: ColumnLayout {
        spacing: Theme.space3
        focus: true
        Keys.onSpacePressed: root.playRequested(!root.playing, root.lines)
        RowLayout {
            Layout.fillWidth: true
            Txt { Layout.fillWidth: true; text: qsTr("Teleprompter"); font.pixelSize: Theme.fontSizeTitle; font.weight: Font.DemiBold }
            IconBtn { icon: "x"; name: qsTr("Close teleprompter"); onActivated: root.close() }
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            Flickable {
                id: scrollArea
                anchors.fill: parent
                contentWidth: width
                contentHeight: scriptText.implicitHeight
                interactive: false // the clock moves it; the slider below seeks
                contentY: Math.min((root.live.position_lines || 0) * scriptText.implicitHeight / Math.max(1, root.lines),
                                   Math.max(0, contentHeight - height))
                Text {
                    id: scriptText
                    width: scrollArea.width
                    text: root.script
                    textFormat: Text.PlainText
                    wrapMode: Text.WordWrap
                    horizontalAlignment: Text.AlignHCenter
                    color: Theme.text
                    opacity: root.countdownSeconds > 0 && root.playing ? Theme.disabledOpacity : 1
                    font.family: Theme.fontFamily
                    font.pixelSize: root.fontSize
                    lineHeight: 1.4
                    lineHeightMode: Text.ProportionalHeight
                    transform: Scale { origin.x: scriptText.width / 2; xScale: root.mirror ? -1 : 1 }
                }
            }
            Txt {
                anchors.centerIn: parent
                visible: root.countdownSeconds > 0 && root.playing
                text: String(root.countdownSeconds)
                color: Theme.text
                font.pixelSize: Math.min(root.fontSize * 2, 180)
                font.weight: Font.Bold
                Accessible.name: qsTr("Countdown")
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Btn {
                text: root.playing ? qsTr("Pause") : qsTr("Play")
                icon: root.playing ? "pause" : "play"
                name: root.playing ? qsTr("Pause teleprompter scroll") : qsTr("Play teleprompter scroll")
                onActivated: root.playRequested(!root.playing, root.lines)
            }
            Btn {
                visible: root.canRecord
                text: root.recording ? qsTr("Stop") : qsTr("Record")
                icon: root.recording ? "square" : "mic"
                name: root.recording ? qsTr("Stop and add the voice-over") : qsTr("Record while reading")
                onActivated: root.recordRequested(!root.recording)
            }
            Scrubber {
                Layout.fillWidth: true
                value: root.live.time || 0
                duration: root.live.duration || 0
                name: qsTr("Scrub teleprompter position")
                onSeekRequested: ticks => root.seekRequested(ticks)
            }
        }
    }
}
