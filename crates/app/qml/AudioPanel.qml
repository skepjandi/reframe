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
        title: qsTr("Add audio from device")
        subtitle: qsTr("Music, voice notes or sound effects")
        name: qsTr("Add audio from device")
        onActivated: root.importRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "package"
        title: qsTr("Sounds and music in the library")
        subtitle: qsTr("Effects and loops you may use in any video")
        name: qsTr("Open sounds and music in the library")
        onActivated: root.libraryRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "sparkles"
        title: qsTr("Suggest sounds")
        subtitle: qsTr("Quiet effects on cuts, transitions and entrances")
        name: qsTr("Suggest sounds for cuts and entrances")
        onActivated: root.suggestRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "volume-2"
        title: qsTr("Extract audio from clip")
        subtitle: root.hasClip ? qsTr("Moves the clip's sound to its own track") : qsTr("Select a video clip first")
        name: qsTr("Extract audio from selected clip")
        enabled: root.hasClip
        onActivated: root.extractRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: root.recording ? "square" : "mic"
        title: root.recording ? qsTr("Stop and add the voice-over") : qsTr("Record voice-over")
        enabled: root.canRecord
        subtitle: !root.canRecord ? qsTr("Not on this device yet; import a recording instead")
                  : root.recording ? qsTr("Recording from the microphone") : qsTr("Records while the project plays, from the playhead")
        name: title
        danger: root.recording
        chevron: false
        onActivated: root.recording ? root.recordStopRequested() : root.recordRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        visible: root.recording
        icon: "x"
        title: qsTr("Discard the recording")
        name: title
        chevron: false
        onActivated: root.recordCancelRequested()
    }
    Item { Layout.fillHeight: true }
}
