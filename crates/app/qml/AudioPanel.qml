import QtQuick
import QtQuick.Layouts

// Sound: bring in music or recordings, or lift the sound out of the selected video.
// Properties: hasClip. Signals: importRequested(), extractRequested().
ColumnLayout {
    id: root
    property bool hasClip: false
    signal importRequested
    signal extractRequested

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
        icon: "volume-2"
        title: "Extract audio from clip"
        subtitle: root.hasClip ? "Moves the clip's sound to its own track" : "Select a video clip first"
        name: "Extract audio from selected clip"
        enabled: root.hasClip
        onActivated: root.extractRequested()
    }
    Item { Layout.fillHeight: true }
}
