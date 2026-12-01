import QtQuick
import QtQuick.Layouts

// Caption tracks are manually entered/imported only; this panel never translates text.
ColumnLayout {
    id: root
    property var formats: []
    property string format: "srt"
    property var cues: []
    property int lane: 0
    property string language: "en"
    signal formatPicked(string format)
    signal lanePicked(int lane)
    signal importRequested(int lane, string language)
    signal exportRequested(int lane)
    signal addCueRequested(string text, int lane, string language)
    signal cueEdited(string id, string text)
    signal removeAllRequested

    spacing: Theme.space1
    Segmented {
        Layout.fillWidth: true
        name: "Caption language track"
        model: [{ value: 0, label: "Primary" }, { value: 1, label: "Second language" }]
        current: root.lane
        onPicked: (index, value) => root.lanePicked(value)
    }
    Field {
        Layout.fillWidth: true
        visible: root.lane > 0
        name: "Second language tag"
        text: root.language
        placeholder: "e.g. es"
        onEdited: value => root.language = value
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "captions"
        title: root.lane === 0 ? "Import primary captions" : "Import second-language captions"
        subtitle: "SRT, VTT, LRC or ASS; no translation"
        name: "Import captions"
        onActivated: root.importRequested(root.lane, root.lane === 0 ? "" : root.language)
    }
    Segmented {
        Layout.fillWidth: true
        name: "Caption export format"
        model: root.formats.map(function (f) { return { value: f, label: f.toUpperCase() } })
        current: root.formats.indexOf(root.format)
        onPicked: (index, value) => root.formatPicked(value)
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "download"
        title: "Export selected caption track"
        subtitle: root.cues.filter(function (cue) { return cue.lane === root.lane }).length
                  + " lines as " + root.format.toUpperCase()
        name: "Export selected caption track"
        enabled: root.cues.some(function (cue) { return cue.lane === root.lane })
        onActivated: root.exportRequested(root.lane)
    }
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: cueText
            Layout.fillWidth: true
            name: "New caption text"
            placeholder: "Caption text"
        }
        Btn {
            text: "Add"
            icon: "plus"
            name: "Add caption to selected track"
            enabled: cueText.text !== ""
            onActivated: {
                root.addCueRequested(cueText.text, root.lane, root.lane === 0 ? "" : root.language)
                cueText.text = ""
            }
        }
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
        model: root.cues.filter(function (cue) { return cue.lane === root.lane })
        boundsBehavior: Flickable.StopAtBounds
        delegate: Field {
            required property var modelData
            width: ListView.view.width
            name: "Edit caption"
            text: modelData.text
            onAccepted: root.cueEdited(String(modelData.id), text)
        }
    }
}
