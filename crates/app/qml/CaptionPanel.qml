import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Caption tracks are manually entered/imported only; this panel never translates text. Rows are kept
// by position, so an edit's new snapshot updates the open row instead of replacing it.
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
    // `clip` is the clip a caption moves with, or null. Clips cut from one recording share captions, so
    // one id can be shown on several clips.
    signal cueTextEdited(string id, var clip, string text)
    signal cueTimeEdited(string id, var clip, real start, real end)
    signal cueSplitRequested(string id, var clip)
    signal cueMergeRequested(string id)
    signal cueRemoveRequested(string id)
    signal cueStyleEdited(string id, var style)
    signal removeAllRequested
    // Asks what attaching would do; the answer comes back in `attachPlan`.
    signal attachPlanRequested
    signal attachRequested
    property var attachPlan: null
    readonly property bool _loose: cues.some(function (cue) { return cue.clip === null })
    on_LooseChanged: attachPlan = null
    function _key(cue) { return cue.id + ":" + cue.clip }
    function _planText(plan) {
        if (plan.attached === 0)
            return "No caption lies on a clip with sound."
        var parts = [plan.attached === 1 ? "1 caption will move with its clip." : plan.attached + " captions will move with their clips."]
        if (plan.shortened > 0)
            parts.push(plan.shortened + (plan.shortened === 1 ? " reaches" : " reach") + " past the end of the clip and will be shortened.")
        if (plan.left > 0)
            parts.push(plan.left + (plan.left === 1 ? " has" : " have") + " no clip with sound and will stay in place.")
        return parts.join(" ")
    }
    property int fpsNum: 30
    property int fpsDen: 1
    property string expandedCue: ""
    readonly property var laneCues: cues.filter(function (cue) { return cue.lane === root.lane })
    readonly property var _noCue: ({ id: "", clip: null, text: "", start: 0, start_secs: 0, end_secs: 0,
                                     style: { color: "", size: 48, bold: false } })
    function _styled(cue, key, value) {
        var style = Object.assign({}, cue.style)
        style[key] = value
        cueStyleEdited(String(cue.id), style)
    }
    signal transcribeRequested
    property bool canTranscribe: false

    spacing: Theme.space1
    Segmented {
        Layout.fillWidth: true
        name: "Caption language track"
        model: [{ value: 0, label: "Primary" }, { value: 1, label: "Second language" }]
        selection: root.lane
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
        visible: root.lane === 0
        Layout.fillWidth: true
        icon: "mic"
        title: "Caption the speech"
        subtitle: root.canTranscribe ? "Writes captions from the selected clip or media" : "Select a clip with sound first"
        name: "Create captions from speech"
        enabled: root.canTranscribe
        onActivated: root.transcribeRequested()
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
        selection: root.formats.indexOf(root.format)
        onPicked: (index, value) => root.formatPicked(value)
    }
    ActionRow {
        Layout.fillWidth: true
        icon: "download"
        title: "Export selected caption track"
        subtitle: root.laneCues.length + " lines as " + root.format.toUpperCase()
        name: "Export selected caption track"
        enabled: root.laneCues.length > 0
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
        visible: root._loose && root.attachPlan === null
        icon: "link"
        title: "Attach captions to clips"
        subtitle: "They then follow every cut and move"
        name: "Attach captions to clips"
        onActivated: root.attachPlanRequested()
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: root._loose && root.attachPlan !== null
        spacing: Theme.space1
        Txt {
            objectName: "attachPlan"
            Layout.fillWidth: true
            text: root.attachPlan ? root._planText(root.attachPlan) : ""
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        RowLayout {
            Btn {
                text: "Attach"
                name: "Attach captions"
                visible: root.attachPlan !== null && root.attachPlan.attached > 0
                onActivated: root.attachRequested()
            }
            Btn {
                text: "Close"
                name: "Close attach captions"
                onActivated: root.attachPlan = null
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
        model: root.laneCues.length
        boundsBehavior: Flickable.StopAtBounds
        spacing: Theme.space1
        delegate: ColumnLayout {
            id: row
            required property int index
            readonly property var modelData: root.laneCues[index] || root._noCue
            width: ListView.view ? ListView.view.width : 0
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: Theme.rowTall
                radius: Theme.radiusSmall
                color: Theme.raised
                border.width: Theme.borderWidth
                border.color: Theme.border
                Interactive {
                    anchors.fill: parent
                    name: "Edit cue " + modelData.text + (modelData.clip !== null ? ", moves with its clip" : "")
                    onActivated: root.expandedCue = root.expandedCue === root._key(modelData) ? "" : root._key(modelData)
                    RowLayout {
                        anchors.fill: parent
                        anchors.margins: Theme.space1
                        Txt { text: modelData.text; elide: Text.ElideRight; Layout.fillWidth: true }
                        Icon {
                            visible: modelData.clip !== null
                            name: "link"
                            size: Theme.iconSizeSmall
                            color: Theme.muted
                        }
                        Timecode { ticks: modelData.start; fpsNum: root.fpsNum; fpsDen: root.fpsDen; muted: true }
                    }
                }
            }
            ColumnLayout {
                visible: root.expandedCue === root._key(modelData)
                Layout.fillWidth: true
                spacing: Theme.space1
                Field {
                    Layout.fillWidth: true
                    name: "Caption text"
                    follows: row.modelData.text
                    onCommitted: text => root.cueTextEdited(String(row.modelData.id), row.modelData.clip, text)
                }
                RowLayout {
                    Layout.fillWidth: true
                    Txt { text: "Start (s)"; muted: true }
                    NumberField {
                        name: "Cue start seconds"
                        follows: modelData.start_secs
                        from: 0
                        to: 100000
                        step: 0.01
                        decimals: 2
                        onEdited: value => root.cueTimeEdited(String(modelData.id), modelData.clip, value, modelData.end_secs)
                    }
                    Txt { text: "End (s)"; muted: true }
                    NumberField {
                        name: "Cue end seconds"
                        follows: modelData.end_secs
                        from: 0
                        to: 100000
                        step: 0.01
                        decimals: 2
                        onEdited: value => root.cueTimeEdited(String(modelData.id), modelData.clip, modelData.start_secs, value)
                    }
                }
                ColorPicker {
                    Layout.fillWidth: true
                    alphaEnabled: false
                    follows: Format.projectColor(row.modelData.style.color, Theme.text)
                    onPicked: color => root._styled(row.modelData, "color", Format.hex(color))
                }
                ParamSlider {
                    Layout.fillWidth: true
                    label: "Text size"
                    from: 1
                    to: 4000
                    step: 1
                    decimals: 0
                    follows: row.modelData.style.size
                    defaultValue: 48
                    onMoved: value => root._styled(row.modelData, "size", value)
                }
                Check {
                    text: "Bold"
                    name: "Bold caption"
                    follows: row.modelData.style.bold
                    onToggled: value => root._styled(row.modelData, "bold", value)
                }
                RowLayout {
                    Layout.fillWidth: true
                    IconBtn { icon: "scissors"; name: "Split cue at playhead"; onActivated: root.cueSplitRequested(String(modelData.id), modelData.clip) }
                    IconBtn { icon: "merge"; name: "Merge cue with next"; onActivated: root.cueMergeRequested(String(modelData.id)) }
                    IconBtn { icon: "trash"; name: "Remove cue"; onActivated: root.cueRemoveRequested(String(modelData.id)) }
                }
            }
        }
        ScrollBar.vertical: ThemedScrollBar {}
    }
}
