import QtQuick
import QtQuick.Layouts

// Captions: import a subtitle file, export the project's captions in a format, remove them all.
// Properties: formats, format, cues [{text}]. Signals: formatPicked(format), importRequested(),
//   exportRequested(), removeAllRequested().
ColumnLayout {
    id: root
    property var formats: []
    property string format: "srt"
    property var cues: []
    signal formatPicked(string format)
    signal importRequested
    signal exportRequested
    signal removeAllRequested

    spacing: Theme.space1
    ActionRow {
        Layout.fillWidth: true
        icon: "captions"
        title: "Import captions"
        subtitle: "SRT, VTT, LRC or ASS file"
        name: "Import captions"
        onActivated: root.importRequested()
    }
    Segmented {
        Layout.fillWidth: true
        name: "Caption format"
        model: root.formats.map(function (f) { return { value: f, label: f.toUpperCase() } })
        current: root.formats.indexOf(root.format)
        onPicked: (index, value) => root.formatPicked(value)
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "download"
        title: "Export captions"
        subtitle: root.cues.length > 0 ? root.cues.length + " lines as " + root.format.toUpperCase() : "No captions yet"
        name: "Export captions"
        enabled: root.cues.length > 0
        onActivated: root.exportRequested()
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "trash"
        title: "Remove all captions"
        danger: true
        chevron: false
        name: "Remove all captions"
        enabled: root.cues.length > 0
        onActivated: root.removeAllRequested()
    }
    ListView {
        Layout.fillWidth: true
        Layout.fillHeight: true
        clip: true
        model: root.cues
        boundsBehavior: Flickable.StopAtBounds
        delegate: Txt {
            required property var modelData
            width: ListView.view.width
            height: Theme.controlHeight
            text: modelData.text
            leftPadding: Theme.space2
        }
    }
}
