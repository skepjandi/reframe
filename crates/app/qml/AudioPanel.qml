import QtQuick
import QtQuick.Layouts

// Sound: bring in music or recordings, record a voice-over at the playhead, or lift the sound out of
// the selected video.
// Properties: hasClip, recording. Signals: importRequested(), extractRequested(), recordRequested(),
//   recordStopRequested(), recordCancelRequested().
ColumnLayout {
    id: root
    property bool hasClip: false
    property bool recording: false
    // false where the app cannot use a microphone
    property bool canRecord: true
    signal recordRequested
    signal recordStopRequested
    signal recordCancelRequested
    signal importRequested
    signal extractRequested
    signal libraryRequested
    signal suggestRequested

    spacing: Theme.space1
    ActionRow {
        Layout.fillWidth: true
        icon: "audio-lines"
        title: "Add audio from device"
        subtitle: "Music, voice notes or sound effects"
        name: "Add audio from device"
        onActivated: root.importRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "package"
        title: "Sounds and music in the library"
        subtitle: "Effects and loops you may use in any video"
        name: "Open sounds and music in the library"
        onActivated: root.libraryRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "sparkles"
        title: "Suggest sounds"
        subtitle: "Quiet effects on cuts, transitions and entrances"
        name: "Suggest sounds for cuts and entrances"
        onActivated: root.suggestRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "volume-2"
        title: "Extract audio from clip"
        subtitle: root.hasClip ? "Moves the clip's sound to its own track" : "Select a video clip first"
        name: "Extract audio from selected clip"
        enabled: root.hasClip
        onActivated: root.extractRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: root.recording ? "square" : "mic"
        title: root.recording ? "Stop and add the voice-over" : "Record voice-over"
        enabled: root.canRecord
        subtitle: !root.canRecord ? "Not on this device yet; import a recording instead"
                  : root.recording ? "Recording from the microphone" : "Records while the project plays, from the playhead"
        name: title
        danger: root.recording
        chevron: false
        onActivated: root.recording ? root.recordStopRequested() : root.recordRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        visible: root.recording
        icon: "x"
        title: "Discard the recording"
        name: title
        chevron: false
        onActivated: root.recordCancelRequested()
    }
    Item { Layout.fillHeight: true }
}
